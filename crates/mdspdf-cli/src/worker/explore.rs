use super::*;
use mdspdf_core::{
    ExtractedPage, HiddenTextSummary, MaxChars, PageProfileEntry, SearchHit, SearchQuery,
    VisualFallback, compact_page_ranges,
};
use std::collections::BTreeSet;

pub(super) fn run_info(
    task: &Job,
    info: &PdfInspection,
    extractor: &dyn TextExtractor,
    report: &mut Value,
    warnings: &mut Vec<Value>,
) -> Result<()> {
    let TaskSpec::Info { pages, deep } = &task.spec else {
        unreachable!("info dispatch requires an info task")
    };
    let selected = match pages.as_deref() {
        Some(spec) => Some(PageSelection::parse(
            Some(spec),
            info.pages,
            PageOrder::Set,
        )?),
        None => None,
    };
    report["pages"] = json!(info.pages);
    report["encrypted"] = json!(info.encrypted);
    report["pdf_version"] = json!(info.pdf_version);
    report["metadata"] = json!(info.metadata);
    report["signatures"] = json!(info.signatures);
    let page_slice = selected.as_ref().map(PageSelection::as_slice);
    match task.probe(extractor, page_slice, *deep) {
        Ok(probe) => {
            let needs_ocr: Vec<u32> = probe
                .pages
                .iter()
                .filter(|p| p.needs_ocr)
                .map(|p| p.page)
                .collect();
            let visual_only: Vec<u32> = probe
                .pages
                .iter()
                .filter(|p| p.is_visual_only && !p.needs_ocr)
                .map(|p| p.page)
                .collect();
            report["pages_needing_ocr"] = json!(needs_ocr);
            report["visual_only_pages"] = json!(visual_only);
            report["scanned_pages"] = json!(probe.scanned_pages);
            report["scan_mode"] = json!(probe.scan_mode);
            report["estimated_tokens"] = json!(probe.estimated_tokens);
            report["outline"] = json!(probe.outline);
            report["page_profile"] = json!(probe.compact_profile());
            emit_probe_warnings(&probe.pages, warnings);
            let input_label = display_clean_path(&task.originals[0]);
            let fallbacks = collect_probe_fallbacks(&input_label, &probe.pages);
            if !fallbacks.is_empty() {
                report["visual_fallbacks"] = json!(fallbacks);
            }
        }
        Err(err) => {
            report["pages_needing_ocr"] = Value::Null;
            warnings
                .push(json!({"code": "scan_detection_unavailable", "message": err.to_string()}));
        }
    }
    report["engines"]["pdfium"] = json!(versions::PDFIUM_VERSION);
    report["engines"]["opendataloader-rs"] = json!(versions::OPENDATALOADER_RS_VERSION);
    Ok(())
}

fn emit_probe_warnings(pages: &[PageProfileEntry], warnings: &mut Vec<Value>) {
    let encoding: Vec<u32> = pages
        .iter()
        .filter(|p| p.has_encoding_issues && !p.needs_ocr)
        .map(|p| p.page)
        .collect();
    if !encoding.is_empty() {
        warnings.push(json!({
            "code": "encoding_issues",
            "pages": encoding,
            "message": "page contains unmapped glyphs; readable text was kept, decorative dot leaders may be omitted, please verify against the original page"
        }));
    }
    let ocr_layer: Vec<u32> = pages
        .iter()
        .filter(|p| p.has_ocr_text_layer && !p.needs_ocr)
        .map(|p| p.page)
        .collect();
    if !ocr_layer.is_empty() {
        warnings.push(json!({
            "code": "ocr_text_layer",
            "pages": ocr_layer,
            "message": "page text comes from an embedded invisible OCR layer; quality depends on the original document's OCR accuracy"
        }));
    }
    let outlined: Vec<u32> = pages
        .iter()
        .filter(|p| p.has_vector_outlined_text)
        .map(|p| p.page)
        .collect();
    if !outlined.is_empty() {
        warnings.push(json!({
            "code": "vector_outlined_text",
            "pages": outlined,
            "message": "page contains extensive vector-outlined glyph paths without an extractable text layer; OCR is recommended"
        }));
    }
    emit_hidden_text_warning(pages.iter().map(|p| (p.page, p.hidden_text)), warnings);
}

pub(super) fn emit_hidden_text_warning(
    pages: impl Iterator<Item = (u32, HiddenTextSummary)>,
    warnings: &mut Vec<Value>,
) {
    let mut flagged_pages = Vec::new();
    let mut total_chars = 0u32;
    let mut reasons = BTreeSet::new();
    for (page, audit) in pages {
        if !audit.is_suspicious() {
            continue;
        }
        flagged_pages.push(page);
        total_chars = total_chars.saturating_add(audit.total_chars());
        for reason in audit.reasons() {
            reasons.insert(reason);
        }
    }
    if !flagged_pages.is_empty() {
        warnings.push(json!({
            "code": "hidden_text_filtered",
            "pages": flagged_pages,
            "filtered_chars": total_chars,
            "reasons": reasons.into_iter().collect::<Vec<_>>(),
            "message": "suspicious hidden text was filtered out to protect downstream readers from invisible content or prompt injection"
        }));
    }
}

pub(super) fn page_fallback_reasons(
    needs_ocr: bool,
    has_vector_outlined_text: bool,
    has_encoding_issues: bool,
    has_dense_math: bool,
    has_filtered_empty_output: bool,
) -> Vec<String> {
    let mut reasons = Vec::new();
    if has_vector_outlined_text {
        reasons.push("outlined_text".to_owned());
    } else if needs_ocr {
        reasons.push("scanned".to_owned());
    }
    if has_dense_math {
        reasons.push("dense_math".to_owned());
    }
    if has_encoding_issues {
        reasons.push("encoding_issues".to_owned());
    }
    if has_filtered_empty_output {
        reasons.push("filtered_empty_output".to_owned());
    }
    reasons
}

pub(super) fn build_visual_fallback(
    input_label: &str,
    page: u32,
    reasons: Vec<String>,
) -> VisualFallback {
    VisualFallback {
        page,
        reasons,
        command: vec![
            "mdspdf".to_owned(),
            "render".to_owned(),
            input_label.to_owned(),
            "--pages".to_owned(),
            page.to_string(),
            "-o".to_owned(),
            format!("page-{page}.png"),
        ],
    }
}

pub(super) fn collect_probe_fallbacks(
    input_label: &str,
    pages: &[PageProfileEntry],
) -> Vec<VisualFallback> {
    pages
        .iter()
        .filter_map(|page| {
            let reasons = page_fallback_reasons(
                page.needs_ocr,
                page.has_vector_outlined_text,
                page.has_encoding_issues,
                page.has_dense_math,
                false,
            );
            (!reasons.is_empty()).then(|| build_visual_fallback(input_label, page.page, reasons))
        })
        .collect()
}

pub(super) fn fallback_for_extracted_page(
    input_label: &str,
    page: &ExtractedPage,
) -> Option<VisualFallback> {
    let reasons = page_fallback_reasons(
        page.needs_ocr,
        page.has_vector_outlined_text,
        page.has_encoding_issues,
        page.has_dense_math,
        page.has_filtered_empty_output,
    );
    (!reasons.is_empty()).then(|| build_visual_fallback(input_label, page.page, reasons))
}

pub(super) fn format_visual_hint_comment(fallback: &VisualFallback) -> String {
    let reasons = fallback.reasons.join(", ");
    let quoted_cmd = fallback
        .command
        .iter()
        .map(|arg| shell_quote_arg(arg))
        .collect::<Vec<_>>()
        .join(" ");
    format!(
        "<!-- [mdspdf: Page {} contains {reasons}. Run '{quoted_cmd}' and inspect with your image viewer] -->",
        fallback.page
    )
}

fn shell_quote_arg(arg: &str) -> String {
    if arg.contains([' ', '\t', '"', '\'']) {
        format!("\"{}\"", arg.replace('"', "\\\""))
    } else {
        arg.to_owned()
    }
}

pub(super) fn run_search(
    task: &Job,
    pdf: &dyn PdfEngine,
    extractor: &dyn TextExtractor,
    report: &mut Value,
    warnings: &mut Vec<Value>,
) -> Result<()> {
    let TaskSpec::Search { query, pages } = &task.spec else {
        unreachable!("search dispatch requires a search task")
    };
    let mut all_matches: Vec<SearchHit> = Vec::new();
    let mut truncated = false;
    let mut files_searched = 0usize;
    let global_limit = query.max_matches.get();
    for (idx, input_path) in task.inputs.iter().enumerate() {
        let remaining = global_limit.saturating_sub(all_matches.len());
        if remaining == 0 {
            truncated = true;
            break;
        }
        let mut file_query = query.clone();
        file_query.max_matches = mdspdf_core::MaxMatches::new(remaining)?;
        let display = display_clean_path(&task.originals[idx]);
        let outcome = search_single_file(
            task,
            idx,
            input_path,
            &display,
            pages.as_deref(),
            &file_query,
            pdf,
            extractor,
            warnings,
        )?;
        let Some(outcome) = outcome else {
            continue;
        };
        files_searched += 1;
        truncated |= outcome.truncated;
        all_matches.extend(outcome.matches);
    }
    report["pattern"] = json!(query.pattern);
    report["files_searched"] = json!(files_searched);
    report["total_matches"] = json!(all_matches.len());
    report["truncated"] = json!(truncated);
    report["matches"] = json!(all_matches);
    report["engines"]["pdfium"] = json!(versions::PDFIUM_VERSION);
    report["engines"]["opendataloader-rs"] = json!(versions::OPENDATALOADER_RS_VERSION);
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn search_single_file(
    task: &Job,
    idx: usize,
    input_path: &Path,
    display: &str,
    pages_spec: Option<&str>,
    query: &SearchQuery,
    pdf: &dyn PdfEngine,
    extractor: &dyn TextExtractor,
    warnings: &mut Vec<Value>,
) -> Result<Option<mdspdf_core::SearchFileOutcome>> {
    let multi = task.inputs.len() > 1;
    let selected = if let Some(spec) = pages_spec {
        let page_count = match pdf.inspect(task.source(idx), false) {
            Ok(info) => info.pages,
            Err(err) if multi => {
                warnings.push(json!({
                    "code": "search_file_skipped",
                    "input": display,
                    "message": error(err).message
                }));
                return Ok(None);
            }
            Err(err) => return Err(err),
        };
        Some(PageSelection::parse(
            Some(spec),
            page_count,
            PageOrder::Set,
        )?)
    } else {
        None
    };
    let page_slice = selected.as_ref().map(PageSelection::as_slice);
    let result = if task.password.is_some() {
        let decrypted = pdf.decrypt_to_memory(task.source(idx))?;
        extractor.search_memory(decrypted.as_ref(), display, page_slice, query)
    } else {
        match extractor.search(input_path, display, page_slice, query) {
            Ok(outcome) => Ok(outcome),
            Err(err) => {
                retry_search_decrypted(task, idx, display, page_slice, query, pdf, extractor, err)
            }
        }
    };
    match result {
        Ok(outcome) => Ok(Some(outcome)),
        Err(err) if multi => {
            warnings.push(json!({
                "code": "search_file_skipped",
                "input": display,
                "message": error(err).message
            }));
            Ok(None)
        }
        Err(err) => Err(err),
    }
}

#[allow(clippy::too_many_arguments)]
fn retry_search_decrypted(
    task: &Job,
    idx: usize,
    display: &str,
    pages: Option<&[PageNumber]>,
    query: &SearchQuery,
    pdf: &dyn PdfEngine,
    extractor: &dyn TextExtractor,
    original_err: anyhow::Error,
) -> Result<mdspdf_core::SearchFileOutcome> {
    let info = pdf.inspect(task.source(idx), false)?;
    if info.encrypted {
        let decrypted = pdf.decrypt_to_memory(task.source(idx))?;
        extractor.search_memory(decrypted.as_ref(), display, pages, query)
    } else {
        Err(original_err)
    }
}

pub(super) struct TruncationState {
    pub(super) max_chars: MaxChars,
    pub(super) total_doc_pages: u32,
    pub(super) shown_pages: Vec<u32>,
    pub(super) remaining_pages: Vec<u32>,
    pub(super) truncated: bool,
    pub(super) used_chars: usize,
}

impl TruncationState {
    pub(super) fn new(max_chars: MaxChars, total_doc_pages: u32) -> Self {
        Self {
            max_chars,
            total_doc_pages,
            shown_pages: Vec::new(),
            remaining_pages: Vec::new(),
            truncated: false,
            used_chars: 0,
        }
    }

    pub(super) fn truncate_single_page(&self, text: &str, budget: usize) -> String {
        let mut end = 0usize;
        let mut last_nl = None;
        let nl_floor = budget.saturating_mul(4) / 5;
        for (count, (idx, ch)) in text.char_indices().enumerate() {
            if count >= budget {
                break;
            }
            end = idx + ch.len_utf8();
            if ch == '\n' && count >= nl_floor {
                last_nl = Some(idx);
            }
        }
        let cut = last_nl.unwrap_or(end);
        text[..cut].trim_end().to_owned()
    }

    pub(super) fn finish(&self, task: &Job, output: &mut String, report: &mut Value) {
        if !self.truncated {
            return;
        }
        let shown_spec = compact_page_ranges(&self.shown_pages);
        let window = self.shown_pages.len().max(1);
        let next_slice = &self.remaining_pages[..self.remaining_pages.len().min(window)];
        let next_spec = if next_slice.is_empty() {
            String::new()
        } else {
            compact_page_ranges(next_slice)
        };
        let char_count = output.chars().count();
        let notice = if next_spec.is_empty() {
            format!(
                "\n\n[Truncated: showing partial page {shown_spec} of {} (~{char_count} chars). Increase --max-chars or narrow --pages]",
                self.total_doc_pages
            )
        } else {
            format!(
                "\n\n[Truncated: showing pages {shown_spec} of {} (~{char_count} chars). Re-run with --pages {next_spec}]",
                self.total_doc_pages
            )
        };
        output.push_str(&notice);
        report["truncated"] = json!(true);
        report["max_chars"] = json!(self.max_chars.get());
        report["shown_pages"] = json!(self.shown_pages);
        report["remaining_pages"] = json!(self.remaining_pages);
        if !next_spec.is_empty() {
            let op = task.spec.operation().as_str();
            let input = display_clean_path(&task.originals[0]);
            report["next_command"] = json!([
                "mdspdf",
                op,
                input,
                "--pages",
                next_spec,
                "--max-chars",
                self.max_chars.get().to_string()
            ]);
        }
    }
}
