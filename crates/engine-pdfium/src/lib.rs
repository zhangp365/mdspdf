use anyhow::Result;
use mdspdf_core::{
    BaselineReport, ErrorCode, ExportedImageSummary, ExtractedDocument, ExtractedPage, Failure,
    ImageExportOptions, PageNumber, TextExtractor, versions,
};
use opendataloader_rs::{
    DocumentOutput, MarkdownConfig,
    model::{
        AssetExportConfig, AssetWriteResult, ExportImagePayload, ExportedPixelFormat, ExtractError,
        ImageAssetSink, ImageFingerprint, LayoutConfig, PageIndex,
    },
};
use serde_json::json;
use std::{
    collections::HashMap,
    fs::{self, File},
    io::BufWriter,
    path::{Path, PathBuf},
    time::Instant,
};

const ENGINE_LABEL: &str = "pdfium 149.0.7809.0 + opendataloader-rs 0.1.0";

#[derive(Clone, Copy, Debug, Default)]
pub struct PdfiumEngine;

impl TextExtractor for PdfiumEngine {
    fn extract(&self, input: &Path, pages: &[PageNumber]) -> Result<Vec<ExtractedPage>> {
        let indices = to_page_indices(pages);
        let output = opendataloader_rs::extract_file(input, Some(&indices))?;
        Ok(to_extracted_pages(output))
    }

    fn extract_memory(&self, input: &[u8], pages: &[PageNumber]) -> Result<Vec<ExtractedPage>> {
        let indices = to_page_indices(pages);
        let output = opendataloader_rs::extract_bytes(input, Some(&indices))?;
        Ok(to_extracted_pages(output))
    }

    fn extract_with_images(
        &self,
        input: &Path,
        pages: &[PageNumber],
        options: &ImageExportOptions<'_>,
    ) -> Result<ExtractedDocument> {
        let indices = to_page_indices(pages);
        let (layout_cfg, md_cfg, asset_cfg) = image_export_configs(options.link_prefix);
        let mut sink = FileAssetSink::new(options);
        let output = opendataloader_rs::extract_file_with_assets(
            input,
            Some(&indices),
            &layout_cfg,
            &md_cfg,
            &asset_cfg,
            &mut sink,
        )
        .map_err(|err| map_asset_error(err, &sink))?;
        Ok(ExtractedDocument {
            pages: to_extracted_pages(output),
            images: sink.into_summary(),
        })
    }

    fn extract_memory_with_images(
        &self,
        input: &[u8],
        pages: &[PageNumber],
        options: &ImageExportOptions<'_>,
    ) -> Result<ExtractedDocument> {
        let indices = to_page_indices(pages);
        let (layout_cfg, md_cfg, asset_cfg) = image_export_configs(options.link_prefix);
        let mut sink = FileAssetSink::new(options);
        let output = opendataloader_rs::extract_bytes_with_assets(
            input,
            Some(&indices),
            &layout_cfg,
            &md_cfg,
            &asset_cfg,
            &mut sink,
        )
        .map_err(|err| map_asset_error(err, &sink))?;
        Ok(ExtractedDocument {
            pages: to_extracted_pages(output),
            images: sink.into_summary(),
        })
    }

    fn baseline(&self, input: &Path) -> Result<BaselineReport> {
        let started = Instant::now();
        let output = opendataloader_rs::extract_file(input, None)?;
        Ok(to_baseline_report(output, started.elapsed().as_millis()))
    }

    fn baseline_memory(&self, input: &[u8]) -> Result<BaselineReport> {
        let started = Instant::now();
        let output = opendataloader_rs::extract_bytes(input, None)?;
        Ok(to_baseline_report(output, started.elapsed().as_millis()))
    }
}

fn image_export_configs(link_prefix: &str) -> (LayoutConfig, MarkdownConfig, AssetExportConfig) {
    let layout_cfg = LayoutConfig {
        detect_vector_figures: true,
        filter_repeated_logos: true,
        ..LayoutConfig::default()
    };
    let md_cfg = MarkdownConfig {
        image_link_prefix: Some(link_prefix.to_owned()),
        ..MarkdownConfig::default()
    };
    (layout_cfg, md_cfg, AssetExportConfig::default())
}

fn map_asset_error(err: ExtractError, sink: &FileAssetSink) -> anyhow::Error {
    if sink.quota_exceeded {
        Failure::from_code(ErrorCode::ResourceLimit, "图片产物超过目录配额").into()
    } else {
        err.into()
    }
}

struct FileAssetSink {
    output_dir: PathBuf,
    max_bytes: u64,
    max_files: usize,
    written_bytes: u64,
    written_files: usize,
    occurrences: usize,
    vector_figures: usize,
    page_counts: HashMap<u32, u32>,
    dedup: HashMap<ImageFingerprint, AssetWriteResult>,
    skipped: Vec<serde_json::Value>,
    quota_exceeded: bool,
}

impl FileAssetSink {
    fn new(options: &ImageExportOptions<'_>) -> Self {
        Self {
            output_dir: options.output_dir.to_path_buf(),
            max_bytes: options.max_bytes,
            max_files: options.max_files,
            written_bytes: 0,
            written_files: 0,
            occurrences: 0,
            vector_figures: 0,
            page_counts: HashMap::new(),
            dedup: HashMap::new(),
            skipped: Vec::new(),
            quota_exceeded: false,
        }
    }

    fn next_file_name(&mut self, page: PageIndex, ext: &str) -> String {
        let page_num = page.one_based();
        let seq = self.page_counts.entry(page_num).or_insert(0);
        *seq = seq.saturating_add(1);
        format!("p{page_num:04}-{seq:02}.{ext}")
    }

    fn into_summary(self) -> ExportedImageSummary {
        ExportedImageSummary {
            embedded: self.written_files,
            occurrences: self.occurrences,
            vector_figures: self.vector_figures,
            skipped: self.skipped,
        }
    }
}

impl ImageAssetSink for FileAssetSink {
    fn write_image(
        &mut self,
        payload: ExportImagePayload<'_>,
    ) -> Result<AssetWriteResult, ExtractError> {
        if let Some(existing) = self.dedup.get(&payload.fingerprint) {
            self.occurrences += 1;
            if payload.is_vector_figure {
                self.vector_figures += 1;
            }
            return Ok(existing.clone());
        }
        if self.written_files >= self.max_files {
            self.quota_exceeded = true;
            return Err(ExtractError::Asset("image count quota exceeded".to_owned()));
        }
        let ext = match payload.format {
            ExportedPixelFormat::Jpeg => "jpg",
            ExportedPixelFormat::Rgb8 | ExportedPixelFormat::Rgba8 => "png",
        };
        let file_name = self.next_file_name(payload.page, ext);
        let path = self.output_dir.join(&file_name);
        match payload.format {
            ExportedPixelFormat::Jpeg => {
                fs::write(&path, payload.data)?;
            }
            ExportedPixelFormat::Rgb8 => {
                write_png(
                    &path,
                    payload.width,
                    payload.height,
                    png::ColorType::Rgb,
                    payload.data,
                )?;
            }
            ExportedPixelFormat::Rgba8 => {
                write_png(
                    &path,
                    payload.width,
                    payload.height,
                    png::ColorType::Rgba,
                    payload.data,
                )?;
            }
        }
        let size = fs::metadata(&path)?.len();
        self.written_bytes = self.written_bytes.saturating_add(size);
        if self.written_bytes > self.max_bytes {
            let _ = fs::remove_file(&path);
            self.quota_exceeded = true;
            return Err(ExtractError::Asset("image byte quota exceeded".to_owned()));
        }
        self.written_files += 1;
        self.occurrences += 1;
        if payload.is_vector_figure {
            self.vector_figures += 1;
        }
        let result = AssetWriteResult {
            file_name,
            width: payload.width,
            height: payload.height,
        };
        self.dedup.insert(payload.fingerprint, result.clone());
        Ok(result)
    }

    fn record_skipped(&mut self, page: PageIndex, reason: &str) {
        self.skipped.push(json!({
            "pages": [page.one_based()],
            "reason": reason,
        }));
    }
}

fn write_png(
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

fn to_page_indices(pages: &[PageNumber]) -> Vec<PageIndex> {
    pages
        .iter()
        .map(|page| PageIndex::from_zero_based(page.index()))
        .collect()
}

fn to_extracted_pages(output: DocumentOutput) -> Vec<ExtractedPage> {
    output
        .pages
        .into_iter()
        .map(|page| ExtractedPage {
            page: page.page.one_based(),
            markdown: page.markdown,
            needs_ocr: page.needs_ocr,
            has_encoding_issues: page.has_encoding_issues,
            has_ocr_text_layer: page.has_ocr_text_layer,
            has_vector_outlined_text: page.has_vector_outlined_text,
            has_filtered_empty_output: page.has_filtered_empty_output,
        })
        .collect()
}

fn to_baseline_report(output: DocumentOutput, elapsed_ms: u128) -> BaselineReport {
    debug_assert_eq!(versions::PDFIUM_VERSION, "149.0.7809.0");
    debug_assert_eq!(versions::OPENDATALOADER_RS_VERSION, "0.1.0");
    let pages_needing_ocr = output.pages_needing_ocr_one_based();
    let markdown = output.combined_markdown();
    BaselineReport {
        engine: ENGINE_LABEL,
        pages: output.page_count,
        elapsed_ms,
        pages_needing_ocr,
        has_encoding_issues: output.has_encoding_issues,
        markdown: Some(markdown),
    }
}
