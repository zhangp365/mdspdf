use mdspdf_core::{ImageFormat, PageNumber, RenderedPage};
use opendataloader_rs::model::{ExportedPixelFormat, ExtractError, OwnedExportImagePayload};
use std::{
    fs::{self, File},
    io::{BufWriter, Write},
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, SyncSender},
    thread::{self, JoinHandle},
};

const ENCODE_BUDGET_PER_WORKER: usize = 64 * 1024 * 1024;
const MAX_WORKERS: usize = 4;
const MAX_ENCODE_BUDGET: usize = 192 * 1024 * 1024;
pub(super) const JPEG_QUALITY: u8 = 90;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum AssetOutputFormat {
    Png,
    Jpg,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
struct PixelBytes(usize);

#[derive(Clone, Copy, Debug)]
struct WorkerId(usize);

pub(super) struct EncodeTask {
    pub path: PathBuf,
    pub image: OwnedExportImagePayload,
    pub output_format: AssetOutputFormat,
}

impl EncodeTask {
    fn charge(&self) -> PixelBytes {
        // Input, filtered/compressed buffers and encoder overhead. Oversized tasks
        // are handled synchronously after draining, rather than waiting forever.
        PixelBytes(
            self.image
                .data
                .len()
                .saturating_mul(4)
                .saturating_add(1024 * 1024),
        )
    }
}

pub(super) struct Completion {
    pub path: PathBuf,
    pub result: Result<u64, ExtractError>,
    charge: PixelBytes,
    worker: WorkerId,
}

trait AssetEncoder {
    fn encode(&self, worker: WorkerId, task: EncodeTask) -> Completion;
}

struct ImageAssetEncoder;

impl AssetEncoder for ImageAssetEncoder {
    fn encode(&self, worker: WorkerId, task: EncodeTask) -> Completion {
        let charge = task.charge();
        let image = task.image;
        let result = match (task.output_format, image.format) {
            (AssetOutputFormat::Jpg, ExportedPixelFormat::Rgb8) => write_jpeg(
                &task.path,
                image.width,
                image.height,
                &image.data,
                JPEG_QUALITY,
            ),
            (AssetOutputFormat::Png, ExportedPixelFormat::Rgb8) => write_png(
                &task.path,
                image.width,
                image.height,
                png::ColorType::Rgb,
                &image.data,
            ),
            (AssetOutputFormat::Png, ExportedPixelFormat::Rgba8) => write_png(
                &task.path,
                image.width,
                image.height,
                png::ColorType::Rgba,
                &image.data,
            ),
            _ => Err(ExtractError::Asset("invalid image encode task".into())),
        }
        .and_then(|()| {
            fs::metadata(&task.path)
                .map(|m| m.len())
                .map_err(Into::into)
        });
        if result.is_err() {
            let _ = fs::remove_file(&task.path);
        }
        Completion {
            path: task.path,
            result,
            charge,
            worker,
        }
    }
}

struct WorkerSlot<T> {
    sender: Option<SyncSender<T>>,
    handle: Option<JoinHandle<()>>,
    in_flight: PixelBytes,
}

fn default_worker_count() -> usize {
    thread::available_parallelism()
        .map(std::num::NonZeroUsize::get)
        .unwrap_or(2)
        .clamp(2, MAX_WORKERS)
}

fn queue_budget(worker_count: usize) -> usize {
    ENCODE_BUDGET_PER_WORKER
        .saturating_mul(worker_count)
        .min(MAX_ENCODE_BUDGET)
}

/// PDFium stays on the caller thread. A multi-worker channel pool overlaps image encoding
/// with page rendering while avoiding shared-ownership locks (`Arc<Mutex<_>>`).
pub(super) struct EncodingQueue {
    workers: Vec<WorkerSlot<EncodeTask>>,
    completed: Receiver<Completion>,
    in_flight: PixelBytes,
    budget: usize,
    pending: usize,
}

impl EncodingQueue {
    pub fn new() -> Result<Self, ExtractError> {
        let count = default_worker_count();
        let (done, completed) = mpsc::channel();
        let mut workers = Vec::with_capacity(count);
        for idx in 0..count {
            let (sender, work) = mpsc::sync_channel::<EncodeTask>(2);
            let worker_done = done.clone();
            let worker_id = WorkerId(idx);
            let handle = thread::Builder::new()
                .name(format!("mdspdf-enc-{idx}"))
                .spawn(move || {
                    for task in work {
                        if worker_done
                            .send(ImageAssetEncoder.encode(worker_id, task))
                            .is_err()
                        {
                            break;
                        }
                    }
                })?;
            workers.push(WorkerSlot {
                sender: Some(sender),
                handle: Some(handle),
                in_flight: PixelBytes(0),
            });
        }
        Ok(Self {
            workers,
            completed,
            in_flight: PixelBytes(0),
            budget: queue_budget(count),
            pending: 0,
        })
    }

    pub fn fits(&self, task: &EncodeTask) -> bool {
        self.in_flight.0.saturating_add(task.charge().0) <= self.budget
    }

    pub fn oversized(task: &EncodeTask) -> bool {
        task.charge().0 > ENCODE_BUDGET_PER_WORKER
    }

    pub fn pending(&self) -> bool {
        self.pending != 0
    }

    pub fn submit(&mut self, task: EncodeTask) -> Result<(), ExtractError> {
        let charge = task.charge();
        let idx = self
            .workers
            .iter()
            .enumerate()
            .min_by_key(|(_, slot)| slot.in_flight)
            .map(|(i, _)| i)
            .expect("at least one encoder worker");
        self.workers[idx]
            .sender
            .as_ref()
            .expect("open encoder")
            .send(task)
            .map_err(|_| ExtractError::Asset("image encoder stopped".into()))?;
        self.workers[idx].in_flight.0 += charge.0;
        self.in_flight.0 += charge.0;
        self.pending += 1;
        Ok(())
    }

    fn account(&mut self, result: Completion) -> Completion {
        self.pending -= 1;
        self.in_flight.0 -= result.charge.0;
        if let Some(slot) = self.workers.get_mut(result.worker.0) {
            slot.in_flight.0 -= result.charge.0;
        }
        result
    }

    pub fn poll(&mut self) -> Option<Completion> {
        self.completed.try_recv().ok().map(|r| self.account(r))
    }

    pub fn wait(&mut self) -> Result<Completion, ExtractError> {
        let result = self
            .completed
            .recv()
            .map_err(|_| ExtractError::Asset("image encoder stopped".into()))?;
        Ok(self.account(result))
    }

    pub fn synchronous(task: EncodeTask) -> Completion {
        ImageAssetEncoder.encode(WorkerId(0), task)
    }
}

impl Drop for EncodingQueue {
    fn drop(&mut self) {
        for slot in &mut self.workers {
            slot.sender.take();
        }
        for slot in &mut self.workers {
            if let Some(handle) = slot.handle.take() {
                let _ = handle.join();
            }
        }
    }
}

pub(super) struct RenderEncodeTask {
    pub slot_index: usize,
    pub page: PageNumber,
    pub path: PathBuf,
    pub file: Option<String>,
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<u8>,
    pub format: ImageFormat,
}

impl RenderEncodeTask {
    fn charge(&self) -> PixelBytes {
        PixelBytes(self.rgb.len().saturating_mul(3).saturating_add(1024 * 1024))
    }
}

pub(super) struct RenderCompletion {
    pub slot_index: usize,
    pub result: Result<RenderedPage, ExtractError>,
    charge: PixelBytes,
    worker: WorkerId,
}

fn encode_render_task(worker: WorkerId, task: RenderEncodeTask) -> RenderCompletion {
    let charge = task.charge();
    let result = write_rendered_image(&task.path, task.width, task.height, &task.rgb, task.format)
        .and_then(|()| {
            let bytes = fs::metadata(&task.path)?.len();
            Ok(RenderedPage {
                page: task.page,
                file: task.file,
                width: task.width,
                height: task.height,
                bytes,
            })
        });
    if result.is_err() {
        let _ = fs::remove_file(&task.path);
    }
    RenderCompletion {
        slot_index: task.slot_index,
        result,
        charge,
        worker,
    }
}

pub(super) struct RenderEncodingQueue {
    workers: Vec<WorkerSlot<RenderEncodeTask>>,
    completed: Receiver<RenderCompletion>,
    in_flight: PixelBytes,
    budget: usize,
    pending: usize,
}

impl RenderEncodingQueue {
    pub fn new() -> Result<Self, ExtractError> {
        let count = default_worker_count();
        let (done, completed) = mpsc::channel();
        let mut workers = Vec::with_capacity(count);
        for idx in 0..count {
            let (sender, work) = mpsc::sync_channel::<RenderEncodeTask>(2);
            let worker_done = done.clone();
            let worker_id = WorkerId(idx);
            let handle = thread::Builder::new()
                .name(format!("mdspdf-ren-{idx}"))
                .spawn(move || {
                    for task in work {
                        if worker_done
                            .send(encode_render_task(worker_id, task))
                            .is_err()
                        {
                            break;
                        }
                    }
                })?;
            workers.push(WorkerSlot {
                sender: Some(sender),
                handle: Some(handle),
                in_flight: PixelBytes(0),
            });
        }
        Ok(Self {
            workers,
            completed,
            in_flight: PixelBytes(0),
            budget: queue_budget(count),
            pending: 0,
        })
    }

    pub fn fits(&self, task: &RenderEncodeTask) -> bool {
        self.in_flight.0.saturating_add(task.charge().0) <= self.budget
    }

    pub fn oversized(task: &RenderEncodeTask) -> bool {
        task.charge().0 > ENCODE_BUDGET_PER_WORKER
    }

    pub fn pending(&self) -> bool {
        self.pending != 0
    }

    pub fn submit(&mut self, task: RenderEncodeTask) -> Result<(), ExtractError> {
        let charge = task.charge();
        let idx = self
            .workers
            .iter()
            .enumerate()
            .min_by_key(|(_, slot)| slot.in_flight)
            .map(|(i, _)| i)
            .expect("at least one render encoder worker");
        self.workers[idx]
            .sender
            .as_ref()
            .expect("open render encoder")
            .send(task)
            .map_err(|_| ExtractError::Asset("render encoder stopped".into()))?;
        self.workers[idx].in_flight.0 += charge.0;
        self.in_flight.0 += charge.0;
        self.pending += 1;
        Ok(())
    }

    fn account(&mut self, result: RenderCompletion) -> RenderCompletion {
        self.pending -= 1;
        self.in_flight.0 -= result.charge.0;
        if let Some(slot) = self.workers.get_mut(result.worker.0) {
            slot.in_flight.0 -= result.charge.0;
        }
        result
    }

    pub fn poll(&mut self) -> Option<RenderCompletion> {
        self.completed.try_recv().ok().map(|r| self.account(r))
    }

    pub fn wait(&mut self) -> Result<RenderCompletion, ExtractError> {
        let result = self
            .completed
            .recv()
            .map_err(|_| ExtractError::Asset("render encoder stopped".into()))?;
        Ok(self.account(result))
    }
}

impl Drop for RenderEncodingQueue {
    fn drop(&mut self) {
        for slot in &mut self.workers {
            slot.sender.take();
        }
        for slot in &mut self.workers {
            if let Some(handle) = slot.handle.take() {
                let _ = handle.join();
            }
        }
    }
}

pub(super) fn write_png(
    path: &Path,
    width: u32,
    height: u32,
    color: png::ColorType,
    pixels: &[u8],
) -> Result<(), ExtractError> {
    let file = File::create(path)?;
    let mut encoder = png::Encoder::new(BufWriter::new(file), width, height);
    encoder.set_color(color);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    let mut writer = encoder
        .write_header()
        .map_err(|e| ExtractError::Asset(e.to_string()))?;
    writer
        .write_image_data(pixels)
        .map_err(|e| ExtractError::Asset(e.to_string()))?;
    writer
        .finish()
        .map_err(|e| ExtractError::Asset(e.to_string()))?;
    Ok(())
}

pub(super) fn write_jpeg(
    path: &Path,
    width: u32,
    height: u32,
    rgb: &[u8],
    quality: u8,
) -> Result<(), ExtractError> {
    let w =
        u16::try_from(width).map_err(|_| ExtractError::Asset("JPEG width exceeds 65535".into()))?;
    let h = u16::try_from(height)
        .map_err(|_| ExtractError::Asset("JPEG height exceeds 65535".into()))?;
    let mut writer = BufWriter::new(File::create(path)?);
    jpeg_encoder::Encoder::new(&mut writer, quality)
        .encode(rgb, w, h, jpeg_encoder::ColorType::Rgb)
        .map_err(|e| ExtractError::Asset(e.to_string()))?;
    writer.flush()?;
    Ok(())
}

pub(super) fn write_rendered_image(
    path: &Path,
    width: u32,
    height: u32,
    rgb: &[u8],
    format: ImageFormat,
) -> Result<(), ExtractError> {
    match format {
        ImageFormat::Png => write_png(path, width, height, png::ColorType::Rgb, rgb),
        ImageFormat::Jpg => write_jpeg(path, width, height, rgb, JPEG_QUALITY),
        ImageFormat::Webp => {
            let mut writer = BufWriter::new(File::create(path)?);
            image_webp::WebPEncoder::new(&mut writer)
                .encode(rgb, width, height, image_webp::ColorType::Rgb8)
                .map_err(|e| ExtractError::Asset(e.to_string()))?;
            writer.flush()?;
            Ok(())
        }
    }
}
