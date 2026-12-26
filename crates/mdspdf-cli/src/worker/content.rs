use super::*;
use mdspdf_core::{ExtractedPage, LineRange, MaxChars, TextPageLocation, TextPageStatus};
use std::{borrow::Cow, fmt::Write as _};

#[derive(Clone, Copy, PartialEq, Eq)]
enum VisualPageNotice {
    WithImages,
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
    explore::emit_hidden_text_warning(pages.iter().map(|p| (p.page, p.hidden_text)), warnings);
}

fn emit_visual_only_warning(
    pages: &[mdspdf_core::ExtractedPage],
    warnings: &mut Vec<Value>,
    notice: VisualPageNotice,
) {
    match notice {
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
    let input_label = display_clean_path(&task.originals[0]);
    let fallbacks: Vec<_> = extracted
        .iter()
        .filter_map(|page| explore::fallback_for_extracted_page(&input_label, page))
        .collect();
    if !fallbacks.is_empty() {
        report["visual_fallbacks"] = json!(fallbacks);
    }
    let content = assemble_pages(
        task,
        &input_label,
        info.pages,
        extracted,
        style,
        notice,
        report,
    );
    let output = task.output.as_deref().context("missing output path")?;
    fs::write(output, content)?;
    Ok(())
}

struct OutputStyle {
    plain: bool,
    markers: bool,
    visual_hints: bool,
    markdown_index: bool,
    text_index: bool,
    max_chars: Option<MaxChars>,
}

impl OutputStyle {
    fn from_spec(spec: &TaskSpec) -> Self {
        match spec {
            TaskSpec::ExtractText {
                page_markers,
                json_index,
                max_chars,
                ..
            } => Self {
                plain: true,
                markers: *page_markers,
                visual_hints: false,
                markdown_index: false,
                text_index: *json_index,
                max_chars: *max_chars,
            },
            TaskSpec::ConvertPdf {
                target,
                page_markers,
                visual_hints,
                json_index,
                max_chars,
                ..
            } => Self {
                plain: matches!(target, PdfTarget::Text),
                markers: *page_markers,
                visual_hints: *visual_hints,
                markdown_index: *json_index,
                text_index: false,
                max_chars: *max_chars,
            },
            _ => unreachable!("only content delivery tasks have an output style"),
        }
    }
}

fn assemble_pages(
    task: &Job,
    input_label: &str,
    total_doc_pages: u32,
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
    let mut truncation = style
        .max_chars
        .map(|limit| explore::TruncationState::new(limit, total_doc_pages));
    let track = style.text_index || style.markdown_index;
    let separator = match (style.plain, style.markers) {
        (true, false) => "\x0c",
        (true, true) => "\x0c\n",
        (false, _) => "\n\n",
    };
    for page in pages {
        if truncation.as_ref().is_some_and(|state| state.truncated) {
            if let Some(state) = truncation.as_mut() {
                state.remaining_pages.push(page.page);
            }
            continue;
        }
        let delivered = can_deliver(&page, notice);
        let mut body = extract_page_body(&page, delivered, style.plain);
        let hint = (style.visual_hints && !style.plain)
            .then(|| {
                explore::fallback_for_extracted_page(input_label, &page)
                    .map(|fb| explore::format_visual_hint_comment(&fb))
            })
            .flatten();
        if let Some(state) = truncation.as_mut()
            && !accept_page_into_budget(state, page.page, &mut body, hint.as_deref())
        {
            continue;
        }
        let marked = style.markers && delivered && (!style.plain || !body.is_empty());
        write_page_prefix(
            &mut output,
            &mut position,
            track,
            separator,
            style.plain,
            page.page,
            marked,
            hint.as_deref(),
            !body.is_empty(),
        );
        let start = position;
        output.push_str(&body);
        if track {
            position.advance(&body);
        }
        record_page_location(
            &page,
            &body,
            start,
            position,
            &mut markdown_index,
            &mut text_pages,
        );
    }
    if let Some(state) = truncation {
        state.finish(task, &mut output, report);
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

fn extract_page_body<'a>(page: &'a ExtractedPage, delivered: bool, plain: bool) -> Cow<'a, str> {
    if !delivered {
        Cow::Borrowed("")
    } else if plain {
        Cow::Owned(text::plain_text(&page.markdown))
    } else {
        Cow::Borrowed(page.markdown.trim())
    }
}

fn accept_page_into_budget(
    state: &mut explore::TruncationState,
    page: u32,
    body: &mut Cow<'_, str>,
    hint: Option<&str>,
) -> bool {
    let page_chars = body.chars().count() + hint.map_or(0, |h| h.chars().count());
    let limit = state.max_chars.get();
    if !state.shown_pages.is_empty() && state.used_chars.saturating_add(page_chars) > limit {
        state.truncated = true;
        state.remaining_pages.push(page);
        return false;
    }
    if state.shown_pages.is_empty() && page_chars > limit {
        *body = Cow::Owned(state.truncate_single_page(body, limit));
        state.truncated = true;
    }
    state.used_chars = state.used_chars.saturating_add(body.chars().count());
    state.shown_pages.push(page);
    true
}

#[allow(clippy::too_many_arguments)]
fn write_page_prefix(
    output: &mut String,
    position: &mut text::Position,
    track: bool,
    separator: &str,
    plain: bool,
    page: u32,
    marked: bool,
    hint: Option<&str>,
    has_body: bool,
) {
    if !marked && hint.is_none() && !has_body {
        return;
    }
    if !output.is_empty() {
        output.push_str(separator);
        if track {
            position.advance(separator);
        }
    }
    if marked {
        let marker_start = output.len();
        if plain {
            let _ = writeln!(output, "=== Page {page} ===");
        } else {
            let _ = write!(output, "<!-- page: {page} -->");
            if hint.is_some() || has_body {
                output.push_str("\n\n");
            }
        }
        if track {
            position.advance(&output[marker_start..]);
        }
    }
    if let Some(hint_comment) = hint {
        let hint_start = output.len();
        output.push_str(hint_comment);
        if has_body {
            output.push_str("\n\n");
        }
        if track {
            position.advance(&output[hint_start..]);
        }
    }
}

fn record_page_location(
    page: &ExtractedPage,
    body: &str,
    start: text::Position,
    position: text::Position,
    markdown_index: &mut Option<content_index::MarkdownIndex>,
    text_pages: &mut Option<Vec<TextPageLocation>>,
) {
    let nonempty = !body.is_empty();
    let lines = nonempty.then_some(LineRange {
        start_line: start.line,
        end_line: position.line,
    });
    if let Some(index) = markdown_index {
        let leading = page.markdown[..page.markdown.len() - page.markdown.trim_start().len()]
            .bytes()
            .filter(|b| *b == b'\n')
            .count();
        index.record(page.page, lines, leading, page.index.clone());
    }
    if let Some(text_pages) = text_pages {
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
            let suggestions = needs_ocr_suggestions(task, &needs_ocr, has_readable_content);
            return Err(Failure::from_code(ErrorCode::NeedsOcr, message)
                .with_details(json!({
                    "skipped_pages": skipped,
                    "processed_pages": [],
                    "pages_needing_ocr": needs_ocr,
                    "suggestions": suggestions,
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

fn needs_ocr_suggestions(
    task: &Job,
    needs_ocr: &[u32],
    has_readable_content: bool,
) -> Vec<Vec<String>> {
    let mut suggestions = Vec::new();
    let input = task
        .originals
        .first()
        .or_else(|| task.inputs.first())
        .map(|p| display_clean_path(p))
        .unwrap_or_else(|| "input.pdf".to_owned());
    if has_readable_content {
        let mut retry = vec![
            "mdspdf".to_owned(),
            task.spec.operation().as_str().to_owned(),
            input.clone(),
        ];
        if let Some(pages) = task.spec.pages() {
            retry.push("--pages".to_owned());
            retry.push(pages.to_owned());
        }
        let default_out = if task.spec.operation() == Operation::ExtractText {
            "out.txt".to_owned()
        } else {
            "out.md".to_owned()
        };
        let out = task
            .output
            .as_deref()
            .filter(|p| {
                !p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with(".mdspdf-"))
            })
            .map(display_clean_path)
            .unwrap_or(default_out);
        retry.push("-o".to_owned());
        retry.push(out);
        retry.push("--allow-partial".to_owned());
        suggestions.push(retry);
    }
    if !needs_ocr.is_empty() {
        let page_range = mdspdf_core::compact_page_ranges(needs_ocr);
        let out = if needs_ocr.len() == 1 {
            format!("page-{}.png", needs_ocr[0])
        } else {
            "pages/".to_owned()
        };
        suggestions.push(vec![
            "mdspdf".to_owned(),
            "render".to_owned(),
            input,
            "--pages".to_owned(),
            page_range,
            "-o".to_owned(),
            out,
        ]);
    }
    suggestions
}
