use opendataloader_rs::model::{ExtractError, OwnedExportImagePayload};
use std::{
    fs::{self, File},
    io::BufWriter,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, SyncSender},
    thread::{self, JoinHandle},
};

const ENCODE_BUDGET: usize = 64 * 1024 * 1024;

#[derive(Clone, Copy)]
struct PixelBytes(usize);

pub(super) struct EncodeTask {
    pub path: PathBuf,
    pub image: OwnedExportImagePayload,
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
}

trait AssetEncoder {
    fn encode(&self, task: EncodeTask) -> Completion;
}

struct PngEncoder;

impl AssetEncoder for PngEncoder {
    fn encode(&self, task: EncodeTask) -> Completion {
        let charge = task.charge();
        let image = task.image;
        let color = match image.format {
            opendataloader_rs::model::ExportedPixelFormat::Rgb8 => png::ColorType::Rgb,
            opendataloader_rs::model::ExportedPixelFormat::Rgba8 => png::ColorType::Rgba,
            _ => {
                return Completion {
                    path: task.path,
                    result: Err(ExtractError::Asset("invalid PNG task".into())),
                    charge,
                };
            }
        };
        let result =
            write_png(&task.path, image.width, image.height, color, &image.data).and_then(|()| {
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
        }
    }
}

/// PDFium stays on the caller thread. One encoder overlaps its work with rendering.
/// Completion delivery is unbounded (small metadata only), so a full work channel
/// cannot deadlock against a blocked completion channel.
pub(super) struct EncodingQueue {
    sender: Option<SyncSender<EncodeTask>>,
    completed: Receiver<Completion>,
    worker: Option<JoinHandle<()>>,
    in_flight: PixelBytes,
    pending: usize,
}

impl EncodingQueue {
    pub fn new() -> Result<Self, ExtractError> {
        let (sender, work) = mpsc::sync_channel::<EncodeTask>(1);
        let (done, completed) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("mdspdf-png".into())
            .spawn(move || {
                for task in work {
                    if done.send(PngEncoder.encode(task)).is_err() {
                        break;
                    }
                }
            })?;
        Ok(Self {
            sender: Some(sender),
            completed,
            worker: Some(worker),
            in_flight: PixelBytes(0),
            pending: 0,
        })
    }

    pub fn fits(&self, task: &EncodeTask) -> bool {
        self.in_flight.0.saturating_add(task.charge().0) <= ENCODE_BUDGET
    }

    pub fn oversized(task: &EncodeTask) -> bool {
        task.charge().0 > ENCODE_BUDGET
    }

    pub fn pending(&self) -> bool {
        self.pending != 0
    }

    pub fn submit(&mut self, task: EncodeTask) -> Result<(), ExtractError> {
        let charge = task.charge();
        self.sender
            .as_ref()
            .expect("open encoder")
            .send(task)
            .map_err(|_| ExtractError::Asset("PNG encoder stopped".into()))?;
        self.in_flight.0 += charge.0;
        self.pending += 1;
        Ok(())
    }

    fn account(&mut self, result: Completion) -> Completion {
        self.pending -= 1;
        self.in_flight.0 -= result.charge.0;
        result
    }

    pub fn poll(&mut self) -> Option<Completion> {
        self.completed.try_recv().ok().map(|r| self.account(r))
    }

    pub fn wait(&mut self) -> Result<Completion, ExtractError> {
        let result = self
            .completed
            .recv()
            .map_err(|_| ExtractError::Asset("PNG encoder stopped".into()))?;
        Ok(self.account(result))
    }

    pub fn synchronous(task: EncodeTask) -> Completion {
        PngEncoder.encode(task)
    }
}

impl Drop for EncodingQueue {
    fn drop(&mut self) {
        self.sender.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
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
