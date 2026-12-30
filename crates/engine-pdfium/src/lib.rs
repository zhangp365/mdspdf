use anyhow::Result;
mod encoding;
mod render;
use encoding::{AssetOutputFormat, Completion, EncodeTask, EncodingQueue};
use mdspdf_core::{
    BaselineReport, DocumentProbeReport, ErrorCode, ExportedImageSummary, ExtractedDocument,
    ExtractedPage, Failure, HeadingLocation, HiddenTextSummary, ImageExportOptions, ImageItem,
    ImageKind, LineRange, MarkdownIndexEntries, OutlineNode, PageNumber, PageProfileEntry,
    PageSearchInput, SearchFileOutcome, SearchMatcher, SearchQuery, TableContinuation,
    TableLocation, TextExtractOptions, TextExtractor, collect_page_search_hits, section_for_page,
    versions,
};
use opendataloader_rs::{
    DocumentOutput, MarkdownConfig,
    model::{
        AssetExportConfig, AssetWriteResult, DocumentProbe, ExportImagePayload,
        ExportedPixelFormat, ExtractError, HiddenTextAudit, ImageAssetSink, ImageFingerprint,
        LayoutConfig, OwnedExportImagePayload, PageIndex,
    },
    pdfium::{visit_search_text_bytes, visit_search_text_file},
};
pub use render::{RenderDestination, RenderOptions};
use serde_json::json;
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    time::Instant,
};

const ENGINE_LABEL: &str = "pdfium 149.0.7809.0 + opendataloader-rs 0.1.0";

#[derive(Clone, Copy, Debug, Default)]
pub struct PdfiumEngine;

impl TextExtractor for PdfiumEngine {
    fn extract_with_options(
        &self,
        input: &Path,
        pages: &[PageNumber],
        options: TextExtractOptions,
    ) -> Result<Vec<ExtractedPage>> {
        let indices = to_page_indices(pages);
        let output = opendataloader_rs::extract_file_with_config(
            input,
            Some(&indices),
            &LayoutConfig {
                filter_watermarks: options.filter_watermarks,
                ..LayoutConfig::default()
            },
            &MarkdownConfig {
                collect_index: options.collect_index,
                ..MarkdownConfig::default()
            },
        )?;
        Ok(to_extracted_pages(output))
    }

    fn extract_memory_with_options(
        &self,
        input: &[u8],
        pages: &[PageNumber],
        options: TextExtractOptions,
    ) -> Result<Vec<ExtractedPage>> {
        let indices = to_page_indices(pages);
        let output = opendataloader_rs::extract_bytes_with_config(
            input,
            Some(&indices),
            &LayoutConfig {
                filter_watermarks: options.filter_watermarks,
                ..LayoutConfig::default()
            },
            &MarkdownConfig {
                collect_index: options.collect_index,
                ..MarkdownConfig::default()
            },
        )?;
        Ok(to_extracted_pages(output))
    }

    fn extract_with_images(
        &self,
        input: &Path,
        pages: &[PageNumber],
        options: &ImageExportOptions<'_>,
    ) -> Result<ExtractedDocument> {
        let indices = to_page_indices(pages);
        let (layout_cfg, md_cfg, asset_cfg) = image_export_configs(options);
        let mut sink = FileAssetSink::new(options, pages.len() > 1);
        let output = opendataloader_rs::extract_file_with_assets(
            input,
            Some(&indices),
            &layout_cfg,
            &md_cfg,
            &asset_cfg,
            &mut sink,
        )
        .map_err(|err| map_asset_error(err, &sink))?;
        sink.finish().map_err(|err| map_asset_error(err, &sink))?;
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
        let (layout_cfg, md_cfg, asset_cfg) = image_export_configs(options);
        let mut sink = FileAssetSink::new(options, pages.len() > 1);
        let output = opendataloader_rs::extract_bytes_with_assets(
            input,
            Some(&indices),
            &layout_cfg,
            &md_cfg,
            &asset_cfg,
            &mut sink,
        )
        .map_err(|err| map_asset_error(err, &sink))?;
        sink.finish().map_err(|err| map_asset_error(err, &sink))?;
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

    fn probe(
        &self,
        input: &Path,
        pages: Option<&[PageNumber]>,
        deep: bool,
    ) -> Result<DocumentProbeReport> {
        let indices = pages.map(to_page_indices);
        let probe = opendataloader_rs::probe_file(input, indices.as_deref(), deep)?;
        Ok(to_probe_report(probe))
    }

    fn probe_memory(
        &self,
        input: &[u8],
        pages: Option<&[PageNumber]>,
        deep: bool,
    ) -> Result<DocumentProbeReport> {
        let indices = pages.map(to_page_indices);
        let probe = opendataloader_rs::probe_bytes(input, indices.as_deref(), deep)?;
        Ok(to_probe_report(probe))
    }

    fn search(
        &self,
        input: &Path,
        display_file: &str,
        pages: Option<&[PageNumber]>,
        query: &SearchQuery,
    ) -> Result<SearchFileOutcome> {
        run_search(SearchSource::File(input), display_file, pages, query)
    }

    fn search_memory(
        &self,
        input: &[u8],
        display_file: &str,
        pages: Option<&[PageNumber]>,
        query: &SearchQuery,
    ) -> Result<SearchFileOutcome> {
        run_search(SearchSource::Memory(input), display_file, pages, query)
    }
}

fn image_export_configs(
    options: &ImageExportOptions<'_>,
) -> (LayoutConfig, MarkdownConfig, AssetExportConfig) {
    let layout_cfg = LayoutConfig {
        filter_watermarks: options.filter_watermarks,
        ..LayoutConfig::default()
    };
    let md_cfg = MarkdownConfig {
        image_link_prefix: Some(options.link_prefix.to_owned()),
        collect_index: options.collect_index,
        collect_images: options.collect_images,
        label_images: options.label_images,
        ..MarkdownConfig::default()
    };
    (layout_cfg, md_cfg, AssetExportConfig::default())
}

fn map_asset_error(err: ExtractError, sink: &FileAssetSink) -> anyhow::Error {
    if sink.quota_exceeded {
        Failure::from_code(
            ErrorCode::ResourceLimit,
            "extracted images exceed directory quota",
        )
        .into()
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
    encoding_enabled: bool,
    encodings: Option<EncodingQueue>,
}

impl FileAssetSink {
    fn new(options: &ImageExportOptions<'_>, encoding_enabled: bool) -> Self {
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
            encoding_enabled,
            encodings: None,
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

    fn account_completion(&mut self, completed: Completion) -> Result<(), ExtractError> {
        let size = completed.result?;
        self.written_bytes = self.written_bytes.saturating_add(size);
        if self.written_bytes > self.max_bytes {
            let _ = fs::remove_file(completed.path);
            self.quota_exceeded = true;
            return Err(ExtractError::Asset("image byte quota exceeded".to_owned()));
        }
        Ok(())
    }

    fn poll(&mut self) -> Result<(), ExtractError> {
        while let Some(done) = self.encodings.as_mut().and_then(EncodingQueue::poll) {
            self.account_completion(done)?;
        }
        Ok(())
    }

    fn finish(&mut self) -> Result<(), ExtractError> {
        let mut error = None;
        while self.encodings.as_ref().is_some_and(EncodingQueue::pending) {
            match self.encodings.as_mut().expect("encoder").wait() {
                Ok(done) => {
                    if let Err(err) = self.account_completion(done) {
                        error.get_or_insert(err);
                    }
                }
                Err(err) => {
                    error.get_or_insert(err);
                    break;
                }
            }
        }
        self.encodings.take(); // Join before publishing Markdown or releasing the stage.
        error.map_or(Ok(()), Err)
    }

    fn encode_png(&mut self, task: EncodeTask) -> Result<(), ExtractError> {
        if !self.encoding_enabled
            || (self.encodings.is_none() && task.image.data.len() < 64 * 1024)
            || EncodingQueue::oversized(&task)
        {
            self.finish()?;
            return self.account_completion(EncodingQueue::synchronous(task));
        }
        if self.encodings.is_none() {
            self.encodings = Some(EncodingQueue::new()?);
        }
        while !self.encodings.as_ref().expect("encoder").fits(&task) {
            let done = self.encodings.as_mut().expect("encoder").wait()?;
            self.account_completion(done)?;
        }
        self.encodings.as_mut().expect("encoder").submit(task)
    }
}

impl ImageAssetSink for FileAssetSink {
    fn write_image(
        &mut self,
        payload: ExportImagePayload<'_>,
    ) -> Result<AssetWriteResult, ExtractError> {
        self.write_owned_image(payload.into_owned())
    }

    fn write_owned_image(
        &mut self,
        payload: OwnedExportImagePayload,
    ) -> Result<AssetWriteResult, ExtractError> {
        self.poll()?;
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
        let (ext, output_format) = match payload.format {
            ExportedPixelFormat::Jpeg => ("jpg", None),
            ExportedPixelFormat::Rgb8 if payload.is_ocr_page => {
                ("jpg", Some(AssetOutputFormat::Jpg))
            }
            ExportedPixelFormat::Rgb8 | ExportedPixelFormat::Rgba8 => {
                ("png", Some(AssetOutputFormat::Png))
            }
        };
        let file_name = self.next_file_name(payload.page, ext);
        let path = self.output_dir.join(&file_name);
        let result = AssetWriteResult {
            file_name,
            width: payload.width,
            height: payload.height,
        };
        let fingerprint = payload.fingerprint;
        let is_vector_figure = payload.is_vector_figure;
        match payload.format {
            ExportedPixelFormat::Jpeg => {
                fs::write(&path, &payload.data)?;
                let size = fs::metadata(&path)?.len();
                self.written_bytes = self.written_bytes.saturating_add(size);
                if self.written_bytes > self.max_bytes {
                    let _ = fs::remove_file(&path);
                    self.quota_exceeded = true;
                    return Err(ExtractError::Asset("image byte quota exceeded".to_owned()));
                }
            }
            ExportedPixelFormat::Rgb8 | ExportedPixelFormat::Rgba8 => {
                self.encode_png(EncodeTask {
                    path,
                    image: payload,
                    output_format: output_format.expect("output format"),
                })?;
            }
        }
        self.written_files += 1;
        self.occurrences += 1;
        if is_vector_figure {
            self.vector_figures += 1;
        }
        self.dedup.insert(fingerprint, result.clone());
        Ok(result)
    }

    fn record_skipped(&mut self, page: PageIndex, reason: &str) {
        self.skipped.push(json!({
            "pages": [page.one_based()],
            "reason": reason,
        }));
    }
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
            is_visual_only: page.is_visual_only,
            has_inline_image: page.has_inline_image,
            has_dense_math: page.has_dense_math,
            hidden_text: to_hidden_summary(page.hidden_text),
            index: page
                .index
                .map(|index| to_index(page.page.one_based(), index)),
            images: page
                .images
                .into_iter()
                .map(|image| ImageItem {
                    page: image.page.one_based(),
                    path: image.file,
                    kind: match image.kind {
                        opendataloader_rs::markdown::ImageKind::Embedded => ImageKind::Embedded,
                        opendataloader_rs::markdown::ImageKind::VectorFigure => {
                            ImageKind::VectorFigure
                        }
                        opendataloader_rs::markdown::ImageKind::OcrPage => ImageKind::OcrPage,
                    },
                    caption: image.caption,
                })
                .collect(),
        })
        .collect()
}

fn to_index(
    page: u32,
    index: opendataloader_rs::markdown::PageMarkdownIndex,
) -> MarkdownIndexEntries {
    MarkdownIndexEntries {
        headings: index
            .headings
            .into_iter()
            .map(|heading| HeadingLocation {
                level: heading.level,
                text: heading.text,
                line: heading.line,
                page,
            })
            .collect(),
        tables: index
            .tables
            .into_iter()
            .map(|table| TableLocation {
                page,
                lines: LineRange {
                    start_line: table.start_line,
                    end_line: table.end_line,
                },
                caption: table.caption,
                continuation: table
                    .continuation
                    .into_iter()
                    .map(|(page, start_line, end_line)| TableContinuation {
                        page: page.one_based(),
                        lines: LineRange {
                            start_line,
                            end_line,
                        },
                    })
                    .collect(),
            })
            .collect(),
    }
}

fn to_hidden_summary(audit: HiddenTextAudit) -> HiddenTextSummary {
    HiddenTextSummary {
        tiny_chars: audit.tiny_chars,
        out_of_page_chars: audit.out_of_page_chars,
        invisible_mode_chars: audit.invisible_mode_chars,
        low_contrast_chars: audit.low_contrast_chars,
        dropped_spans: audit.dropped_spans,
    }
}

fn to_outline_nodes(items: Vec<opendataloader_rs::model::OutlineItem>) -> Vec<OutlineNode> {
    items
        .into_iter()
        .map(|item| OutlineNode {
            title: item.title,
            level: item.level,
            page: item.page.map(PageIndex::one_based),
        })
        .collect()
}

fn to_probe_report(probe: DocumentProbe) -> DocumentProbeReport {
    DocumentProbeReport {
        page_count: probe.page_count,
        scanned_pages: probe.scanned_pages,
        scan_mode: probe.scan_mode.as_str().to_owned(),
        estimated_tokens: probe.estimated_tokens,
        outline: to_outline_nodes(probe.outline),
        pages: probe
            .pages
            .into_iter()
            .map(|page| PageProfileEntry {
                page: page.page.one_based(),
                char_count: page.char_count,
                estimated_tokens: page.estimated_tokens,
                needs_ocr: page.needs_ocr,
                is_visual_only: page.is_visual_only,
                has_encoding_issues: page.has_encoding_issues,
                has_ocr_text_layer: page.has_ocr_text_layer,
                has_vector_outlined_text: page.has_vector_outlined_text,
                has_dense_math: page.has_dense_math,
                has_dense_table: page.has_dense_table,
                hidden_text: to_hidden_summary(page.hidden_text),
            })
            .collect(),
    }
}

enum SearchSource<'a> {
    File(&'a Path),
    Memory(&'a [u8]),
}

fn run_search(
    source: SearchSource<'_>,
    display_file: &str,
    pages: Option<&[PageNumber]>,
    query: &SearchQuery,
) -> Result<SearchFileOutcome> {
    let matcher = SearchMatcher::compile(query)?;
    let indices = pages.map(to_page_indices);
    let max_matches = query.max_matches.get();
    let context = query.context_lines.get();
    let mut matches = Vec::new();
    let mut truncated = false;
    let visit_fn = |page: PageIndex, text: &str| -> Result<bool, anyhow::Error> {
        let remaining = max_matches.saturating_sub(matches.len());
        if collect_page_search_hits(
            &matcher,
            PageSearchInput {
                file: display_file,
                page: page.one_based(),
                section: None,
                text,
            },
            context,
            remaining,
            &mut matches,
        ) {
            truncated = true;
            return Ok(false);
        }
        Ok(true)
    };
    let (page_count, raw_outline) = match source {
        SearchSource::File(path) => visit_search_text_file(path, indices.as_deref(), visit_fn)?,
        SearchSource::Memory(bytes) => {
            visit_search_text_bytes(bytes, indices.as_deref(), visit_fn)?
        }
    };
    let outline = to_outline_nodes(raw_outline);
    if !outline.is_empty() {
        for hit in &mut matches {
            hit.section = section_for_page(&outline, hit.page);
        }
    }
    Ok(SearchFileOutcome {
        file: display_file.to_owned(),
        pages: page_count,
        matches,
        truncated,
    })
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

#[cfg(test)]
mod asset_tests {
    use super::*;
    use std::io::BufReader;

    fn image(page: u32, key: u64, alpha: bool) -> OwnedExportImagePayload {
        let channels = if alpha { 4 } else { 3 };
        let mut data = vec![0; 256 * 256 * channels];
        for (i, p) in data.chunks_exact_mut(channels).enumerate() {
            p[0] = i as u8;
            p[1] = (i / 256) as u8;
            p[2] = 123;
            if alpha {
                p[3] = (i % 128) as u8;
            }
        }
        OwnedExportImagePayload {
            page: PageIndex::from_zero_based(page),
            width: 256,
            height: 256,
            format: if alpha {
                ExportedPixelFormat::Rgba8
            } else {
                ExportedPixelFormat::Rgb8
            },
            data,
            fingerprint: ImageFingerprint::new(key),
            is_vector_figure: true,
            is_ocr_page: false,
        }
    }

    #[test]
    fn queued_assets_keep_names_dedup_and_lossless_pixels() {
        let dir = tempfile::tempdir().unwrap();
        let options = ImageExportOptions::new(dir.path(), "assets", u64::MAX, 10);
        let mut sink = FileAssetSink::new(&options, true);
        let a = sink.write_owned_image(image(0, 1, false)).unwrap();
        let duplicate = sink.write_owned_image(image(2, 1, false)).unwrap();
        let b = sink.write_owned_image(image(1, 2, true)).unwrap();
        assert_eq!(a, duplicate);
        assert_eq!(a.file_name, "p0001-01.png");
        assert_eq!(b.file_name, "p0002-01.png");
        sink.finish().unwrap();
        for (asset, original) in [(a, image(0, 1, false)), (b, image(1, 2, true))] {
            let mut reader = png::Decoder::new(BufReader::new(
                fs::File::open(dir.path().join(asset.file_name)).unwrap(),
            ))
            .read_info()
            .unwrap();
            let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
            reader.next_frame(&mut pixels).unwrap();
            assert_eq!(pixels, original.data);
        }
        let summary = sink.into_summary();
        assert_eq!(
            (
                summary.embedded,
                summary.occurrences,
                summary.vector_figures
            ),
            (2, 3, 3)
        );
    }

    #[test]
    fn an_oversized_task_drains_the_queue_and_uses_synchronous_fallback() {
        let dir = tempfile::tempdir().unwrap();
        let options = ImageExportOptions::new(dir.path(), "assets", u64::MAX, 10);
        let mut sink = FileAssetSink::new(&options, true);
        sink.write_owned_image(image(0, 1, false)).unwrap();
        let mut large = image(1, 2, false);
        large.width = 2500;
        large.height = 2300;
        large.data = vec![127; large.width as usize * large.height as usize * 3];
        sink.write_owned_image(large).unwrap();
        assert!(sink.encodings.is_none());
        sink.finish().unwrap();
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
    }

    #[test]
    fn deferred_byte_quota_failure_is_reported_before_success() {
        let dir = tempfile::tempdir().unwrap();
        let options = ImageExportOptions::new(dir.path(), "assets", 1, 10);
        let mut sink = FileAssetSink::new(&options, true);
        sink.write_owned_image(image(0, 1, false)).unwrap();
        assert!(sink.finish().is_err());
        assert!(sink.quota_exceeded);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn encoder_io_failure_is_joined_and_returned() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing");
        let options = ImageExportOptions::new(&missing, "assets", u64::MAX, 10);
        let mut sink = FileAssetSink::new(&options, true);
        sink.write_owned_image(image(0, 1, false)).unwrap();
        assert!(sink.finish().is_err());
        assert!(sink.encodings.is_none());
    }

    #[test]
    fn reserved_assets_already_count_toward_file_quota() {
        let dir = tempfile::tempdir().unwrap();
        let options = ImageExportOptions::new(dir.path(), "assets", u64::MAX, 1);
        let mut sink = FileAssetSink::new(&options, true);
        sink.write_owned_image(image(0, 1, false)).unwrap();
        assert!(sink.write_owned_image(image(1, 2, false)).is_err());
        assert!(sink.quota_exceeded);
        sink.finish().unwrap();
    }
}
