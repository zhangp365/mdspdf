use super::*;
use mdspdf_core::{ExtractedPage, LineRange, TextPageLocation, TextPageStatus};
use std::{borrow::Cow, fmt::Write as _};

/// 视觉页（纯图/图表页）在当前交付模式下的告知方式。
#[derive(Clone, Copy, PartialEq, Eq)]
enum VisualPageNotice {
    /// 探测类入口（如 info）：仅报告字段，不产出交付语义告警。
    Silent,
    /// 带切图模式：根据 Markdown 实际内联结果报告。
    WithImages,
    /// 纯文本 / 标准输出模式：不提供页面图片。
    Omitted,
}

fn visual_only_page_numbers(pages: &[mdspdf_core::ExtractedPage]) -> Vec<u32> {
    pages
        .iter()
        .filter(|p| p.is_visual_only && !p.needs_ocr)
        .map(|p| p.page)
        .collect()
}

fn record_extractor_engines(report: &mut Value) {
    report["engines"]["pdfium"] = json!(versions::PDFIUM_VERSION);
    report["engines"]["opendataloader-rs"] = json!(versions::OPENDATALOADER_RS_VERSION);
}

pub(super) fn run_info(
    task: &Job,
    info: &PdfInspection,
    extractor: &dyn TextExtractor,
    report: &mut Value,
    warnings: &mut Vec<Value>,
) -> Result<()> {
    report["pages"] = json!(info.pages);
    report["encrypted"] = json!(info.encrypted);
    report["pdf_version"] = json!(info.pdf_version);
    report["metadata"] = json!(info.metadata);
    report["signatures"] = json!(info.signatures);
    let selected = (1..=info.pages)
        .map(|page| PageNumber::try_from(page).expect("1-based page number"))
        .collect::<Vec<_>>();
    match task.extract(extractor, &selected, false) {
        Ok(pages) => {
            report["pages_needing_ocr"] = json!(
                pages
                    .iter()
                    .filter(|p| p.needs_ocr)
                    .map(|p| p.page)
                    .collect::<Vec<_>>()
            );
            report["visual_only_pages"] = json!(visual_only_page_numbers(&pages));
            emit_page_quality_warnings(&pages, warnings, VisualPageNotice::Silent);
        }
        Err(e) => {
            report["pages_needing_ocr"] = Value::Null;
            warnings.push(json!({"code": "scan_detection_unavailable", "message": e.to_string()}));
        }
    }
    record_extractor_engines(report);
    Ok(())
}

fn emit_page_quality_warnings(
    pages: &[mdspdf_core::ExtractedPage],
    warnings: &mut Vec<Value>,
    visual_notice: VisualPageNotice,
) {
    let encoding_pages: Vec<u32> = pages
        .iter()
        .filter(|p| p.has_encoding_issues && !p.needs_ocr)
        .map(|p| p.page)
        .collect();
    if !encoding_pages.is_empty() {
        warnings.push(json!({
            "code": "encoding_issues",
            "pages": encoding_pages,
            "message": "page contains unmapped glyphs; readable text was kept, decorative dot leaders may be omitted, please verify against the original page"
        }));
    }
    let ocr_layer_pages: Vec<u32> = pages
        .iter()
        .filter(|p| p.has_ocr_text_layer && !p.needs_ocr)
        .map(|p| p.page)
        .collect();
    if !ocr_layer_pages.is_empty() {
        warnings.push(json!({
            "code": "ocr_text_layer",
            "pages": ocr_layer_pages,
            "message": "page text comes from an embedded invisible OCR layer; quality depends on the original document's OCR accuracy"
        }));
    }
    let outlined_pages: Vec<u32> = pages
        .iter()
        .filter(|p| p.has_vector_outlined_text)
        .map(|p| p.page)
        .collect();
    if !outlined_pages.is_empty() {
        warnings.push(json!({
            "code": "vector_outlined_text",
            "pages": outlined_pages,
            "message": "page contains extensive vector-outlined glyph paths without an extractable text layer; OCR is recommended"
        }));
    }
    let filtered_empty_pages: Vec<u32> = pages
        .iter()
        .filter(|p| p.has_filtered_empty_output && !p.needs_ocr)
        .map(|p| p.page)
        .collect();
    if !filtered_empty_pages.is_empty() {
        warnings.push(json!({
            "code": "filtered_empty_output",
            "pages": filtered_empty_pages,
            "message": "raw text layer contains visible characters, but output is empty after layout filtering; verify the original page or use OCR"
        }));
    }
    emit_visual_only_warning(pages, warnings, visual_notice);
}

fn emit_visual_only_warning(
    pages: &[mdspdf_core::ExtractedPage],
    warnings: &mut Vec<Value>,
    notice: VisualPageNotice,
) {
    match notice {
        VisualPageNotice::Silent => {}
        VisualPageNotice::WithImages => {
            let mut embedded = Vec::new();
            let mut missing = Vec::new();
            for page in pages
                .iter()
                .filter(|page| page.is_visual_only && !page.needs_ocr)
            {
                if page.has_inline_image {
                    embedded.push(page.page);
                } else {
                    missing.push(page.page);
                }
            }
            push_visual_warning(
                warnings,
                "visual_only_pages",
                embedded,
                "page is primarily images or charts and was exported and linked inline as an image",
            );
            push_visual_warning(
                warnings,
                "visual_only_pages_not_exported",
                missing,
                "these visual-only pages failed to embed images inline; please verify against the original pages",
            );
        }
        VisualPageNotice::Omitted => push_visual_warning(
            warnings,
            "visual_only_pages_omitted",
            visual_only_page_numbers(pages),
            "images on these visual-only pages were omitted in plain-text or stdout mode while keeping extractable text; convert to file-based Markdown, DOCX, or HTML to keep images",
        ),
    }
}

fn push_visual_warning(warnings: &mut Vec<Value>, code: &str, pages: Vec<u32>, message: &str) {
    if !pages.is_empty() {
        warnings.push(json!({"code": code, "pages": pages, "message": message}));
    }
}

pub(super) fn run_convert(
    task: &Job,
    info: &PdfInspection,
    extractor: &dyn TextExtractor,
    report: &mut Value,
    warnings: &mut Vec<Value>,
) -> Result<()> {
    let style = OutputStyle::from_spec(&task.spec);
    let selection = PageSelection::parse(task.spec.pages(), info.pages, PageOrder::Set)?;
    let pages = selection.as_slice();
    let media_plan = media_extraction_plan(&task.spec);
    let (extracted, image_summary) = match &media_plan {
        Some((subdir, link_prefix)) => {
            let output_dir = task.workspace.join(subdir);
            fs::create_dir(&output_dir)?;
            let options = mdspdf_core::ImageExportOptions {
                output_dir: &output_dir,
                link_prefix,
                max_bytes: mdspdf_core::MAX_OUTPUT_BYTES,
                max_files: mdspdf_core::MAX_OUTPUT_FILES,
                collect_index: style.markdown_index,
                collect_images: style.markdown_index,
                label_images: style.markers,
                filter_watermarks: task.spec.filter_watermarks(),
            };
            let doc = task
                .extract_with_images(extractor, pages, &options)
                .map_err(map_extract_error)?;
            if doc.images.embedded == 0 {
                let _ = fs::remove_dir_all(&output_dir);
            }
            (doc.pages, Some(doc.images))
        }
        None => (
            task.extract(extractor, pages, style.markdown_index)
                .map_err(map_extract_error)?,
            None,
        ),
    };
    let notice = if image_summary.is_some() {
        VisualPageNotice::WithImages
    } else {
        VisualPageNotice::Omitted
    };
    report_readable_pages(task, &extracted, report, warnings, notice)?;
    if let Some(summary) = image_summary {
        record_image_summary(&task.spec, &summary, report);
        if style.markdown_index && report.get("images").is_some() {
            report["images"]["items"] = json!(
                extracted
                    .iter()
                    .flat_map(|page| &page.images)
                    .collect::<Vec<_>>()
            );
        }
    }
    let content = assemble_pages(extracted, style, notice, report);
    let output = task.output.as_deref().context("missing output path")?;
    fs::write(output, content)?;
    Ok(())
}

struct OutputStyle {
    plain: bool,
    markers: bool,
    markdown_index: bool,
    text_index: bool,
}

impl OutputStyle {
    fn from_spec(spec: &TaskSpec) -> Self {
        match spec {
            TaskSpec::ExtractText {
                page_markers,
                json_index,
                ..
            } => Self {
                plain: true,
                markers: *page_markers,
                markdown_index: false,
                text_index: *json_index,
            },
            TaskSpec::ConvertPdf {
                target,
                page_markers,
                json_index,
                ..
            } => Self {
                plain: matches!(target, PdfTarget::Text),
                markers: *page_markers,
                markdown_index: *json_index,
                text_index: false,
            },
            _ => unreachable!("only content delivery tasks have an output style"),
        }
    }
}

fn assemble_pages(
    pages: Vec<ExtractedPage>,
    style: OutputStyle,
    notice: VisualPageNotice,
    report: &mut Value,
) -> String {
    let mut output = String::new();
    let mut text_pages = style.text_index.then(Vec::new);
    let mut markdown_index = style
        .markdown_index
        .then(content_index::MarkdownIndex::default);
    let mut position = text::Position::default();
    let track = style.text_index || style.markdown_index;
    let separator = match (style.plain, style.markers) {
        (true, false) => "\x0c",
        (true, true) => "\x0c\n",
        (false, _) => "\n\n",
    };
    for page in pages {
        let delivered = can_deliver(&page, notice);
        let body = if !delivered {
            Cow::Borrowed("")
        } else if style.plain {
            Cow::Owned(text::plain_text(&page.markdown))
        } else {
            Cow::Borrowed(page.markdown.trim())
        };
        let marked = style.markers && delivered && (!style.plain || !body.is_empty());
        if marked || !body.is_empty() {
            if !output.is_empty() {
                output.push_str(separator);
                if track {
                    position.advance(separator);
                }
            }
            if marked {
                let marker_start = output.len();
                if style.plain {
                    let _ = writeln!(output, "=== Page {} ===", page.page);
                } else {
                    let _ = write!(output, "<!-- page: {} -->", page.page);
                    if !body.is_empty() {
                        output.push_str("\n\n");
                    }
                }
                if track {
                    position.advance(&output[marker_start..]);
                }
            }
        }
        let start = position;
        output.push_str(&body);
        if track {
            position.advance(&body);
        }
        let nonempty = !body.is_empty();
        let lines = nonempty.then_some(LineRange {
            start_line: start.line,
            end_line: position.line,
        });
        if let Some(index) = &mut markdown_index {
            let leading = page.markdown[..page.markdown.len() - page.markdown.trim_start().len()]
                .bytes()
                .filter(|b| *b == b'\n')
                .count();
            index.record(page.page, lines, leading, page.index);
        }
        if let Some(text_pages) = &mut text_pages {
            text_pages.push(TextPageLocation {
                page: page.page,
                start_line: lines.map(|lines| lines.start_line),
                end_line: lines.map(|lines| lines.end_line),
                start_column: nonempty.then_some(start.column),
                end_column: nonempty.then_some(position.column - 1),
                status: if page.needs_ocr {
                    TextPageStatus::NeedsOcr
                } else if nonempty {
                    TextPageStatus::Ok
                } else {
                    TextPageStatus::Empty
                },
            });
        }
    }
    if let Some(index) = markdown_index {
        report["index"] = json!(index.finish());
    }
    if let Some(text_pages) = text_pages {
        report["pages"] = json!(text_pages);
    }
    output.push('\n');
    output
}

fn media_extraction_plan(spec: &TaskSpec) -> Option<(&'static str, String)> {
    match spec {
        TaskSpec::ConvertPdf {
            no_images: true, ..
        } => None,
        TaskSpec::ConvertPdf {
            target: PdfTarget::Docx | PdfTarget::Html,
            ..
        } => Some(("media", "media".to_owned())),
        TaskSpec::ConvertPdf {
            target: PdfTarget::Gfm {
                assets_dir: Some(dir_name),
            },
            ..
        } => Some(("assets", dir_name.clone())),
        _ => None,
    }
}

fn record_image_summary(
    spec: &TaskSpec,
    summary: &mdspdf_core::ExportedImageSummary,
    report: &mut Value,
) {
    let is_docx = matches!(
        spec,
        TaskSpec::ConvertPdf {
            target: PdfTarget::Docx,
            ..
        }
    );
    if is_docx || summary.embedded > 0 || !summary.skipped.is_empty() {
        report["images"] = json!({
            "embedded": summary.embedded,
            "occurrences": summary.occurrences,
            "vector_figures": summary.vector_figures,
            "skipped": summary.skipped,
        });
    }
}

pub(super) fn run_baseline(task: &Job, extractor: &dyn TextExtractor) -> Result<()> {
    let output = task.output.as_deref().context("missing output path")?;
    let report = if let Some(bytes) = &task.decrypted {
        extractor.baseline_memory(bytes.as_ref())?
    } else {
        extractor.baseline(&task.inputs[0])?
    };
    fs::write(output, serde_json::to_vec_pretty(&report)?)?;
    Ok(())
}

fn map_extract_error(err: anyhow::Error) -> anyhow::Error {
    if err.downcast_ref::<Failure>().is_some() {
        err
    } else {
        Failure::from_code(ErrorCode::InvalidInput, format!("{err:#}")).into()
    }
}

fn can_deliver(page: &ExtractedPage, notice: VisualPageNotice) -> bool {
    !page.needs_ocr || (notice == VisualPageNotice::WithImages && page.has_inline_image)
}

fn report_readable_pages(
    task: &Job,
    extracted: &[ExtractedPage],
    report: &mut Value,
    warnings: &mut Vec<Value>,
    visual_notice: VisualPageNotice,
) -> Result<()> {
    let mut needs_ocr = Vec::new();
    let mut ocr_as_image = Vec::new();
    let mut processed = Vec::new();
    let mut skipped = Vec::new();
    for page in extracted {
        if page.needs_ocr {
            needs_ocr.push(page.page);
        }
        if can_deliver(page, visual_notice) {
            processed.push(page.page);
            if page.needs_ocr {
                ocr_as_image.push(page.page);
            }
        } else {
            skipped.push(page.page);
        }
    }
    let extract_text = task.spec.operation() == Operation::ExtractText;
    if !skipped.is_empty() {
        let has_readable_content = extracted.iter().any(|page| {
            !page.needs_ocr
                && !page.is_visual_only
                && !page.markdown.trim().is_empty()
                && (!extract_text || !text::plain_text(&page.markdown).is_empty())
        });
        if !task.spec.allow_partial() || !has_readable_content {
            let message = if has_readable_content {
                "some pages require OCR and no output was committed; select readable pages or pass --allow-partial with an output file"
            } else {
                "selected pages contain no deliverable text and require OCR; no output was committed"
            };
            return Err(Failure::from_code(ErrorCode::NeedsOcr, message)
                .with_details(json!({
                    "skipped_pages": skipped,
                    "processed_pages": [],
                    "pages_needing_ocr": needs_ocr,
                }))
                .into());
        }
    }
    report["processed_pages"] = json!(processed);
    report["skipped_pages"] = json!(skipped);
    if !needs_ocr.is_empty() {
        report["pages_needing_ocr"] = json!(needs_ocr);
    }
    record_extractor_engines(report);
    if !skipped.is_empty() {
        report["status"] = json!("partial");
        if extract_text {
            warnings.push(
                json!({"code": "partial_extraction", "skipped_pages": skipped,
                "message": "readable text was written; skipped pages require OCR"}),
            );
        } else {
            warnings.push(json!({"code": "needs_ocr", "pages": skipped}));
        }
    }
    let visual_pages = visual_only_page_numbers(extracted);
    if !visual_pages.is_empty() {
        report["visual_only_pages"] = json!(visual_pages);
    }
    push_visual_warning(
        warnings,
        "ocr_pages_embedded",
        ocr_as_image,
        "these pages were preserved in page order as full-page images; run OCR on the original pages to extract text",
    );
    emit_page_quality_warnings(extracted, warnings, visual_notice);
    Ok(())
}
