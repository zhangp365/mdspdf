use super::*;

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
    match task.extract(extractor, &selected) {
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
    _pdf: &dyn PdfEngine,
    report: &mut Value,
    warnings: &mut Vec<Value>,
) -> Result<()> {
    let media_plan = media_extraction_plan(&task.spec);
    let (extracted, image_summary) = match &media_plan {
        Some((subdir, link_prefix)) => {
            let output_dir = task.workspace.join(subdir);
            fs::create_dir(&output_dir)?;
            let doc = extract_pages_with_images(
                task,
                info,
                extractor,
                &output_dir,
                link_prefix,
                report,
                warnings,
            )?;
            if doc.images.embedded == 0 {
                let _ = fs::remove_dir_all(&output_dir);
            }
            (doc.pages, Some(doc.images))
        }
        None => (
            readable_pages(task, info, extractor, report, warnings)?,
            None,
        ),
    };
    if let Some(summary) = image_summary {
        record_image_summary(&task.spec, &summary, report);
    }
    let plain = matches!(
        task.spec,
        TaskSpec::ExtractText { .. }
            | TaskSpec::ConvertPdf {
                target: PdfTarget::Text,
                ..
            }
    );
    let mut markdown = String::new();
    for page in extracted {
        let page_body = if plain {
            text::plain_text(&page.markdown)
        } else {
            page.markdown.trim().to_owned()
        };
        if page_body.is_empty() {
            continue;
        }
        if !markdown.is_empty() {
            markdown.push_str(if plain { "\x0c" } else { "\n\n" });
        }
        markdown.push_str(&page_body);
    }
    markdown.push('\n');
    let output = task.output.as_deref().context("missing output path")?;
    fs::write(output, markdown)?;
    Ok(())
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

fn extract_pages_with_images(
    task: &Job,
    info: &PdfInspection,
    extractor: &dyn TextExtractor,
    output_dir: &Path,
    link_prefix: &str,
    report: &mut Value,
    warnings: &mut Vec<Value>,
) -> Result<mdspdf_core::ExtractedDocument> {
    let pages = PageSelection::parse(task.spec.pages(), info.pages, PageOrder::Set)?.into_vec();
    let options = mdspdf_core::ImageExportOptions {
        output_dir,
        link_prefix,
        max_bytes: mdspdf_core::MAX_OUTPUT_BYTES,
        max_files: mdspdf_core::MAX_OUTPUT_FILES,
    };
    let doc = task
        .extract_with_images(extractor, &pages, &options)
        .map_err(map_extract_error)?;
    let pages = finalize_readable_pages(
        task,
        doc.pages,
        report,
        warnings,
        VisualPageNotice::WithImages,
    )?;
    Ok(mdspdf_core::ExtractedDocument {
        pages,
        images: doc.images,
    })
}

fn readable_pages(
    task: &Job,
    info: &PdfInspection,
    extractor: &dyn TextExtractor,
    report: &mut Value,
    warnings: &mut Vec<Value>,
) -> Result<Vec<mdspdf_core::ExtractedPage>> {
    let pages = PageSelection::parse(task.spec.pages(), info.pages, PageOrder::Set)?.into_vec();
    let extracted = task.extract(extractor, &pages).map_err(map_extract_error)?;
    finalize_readable_pages(task, extracted, report, warnings, VisualPageNotice::Omitted)
}

fn map_extract_error(err: anyhow::Error) -> anyhow::Error {
    if err.downcast_ref::<Failure>().is_some() {
        err
    } else {
        Failure::from_code(ErrorCode::InvalidInput, format!("{err:#}")).into()
    }
}

fn finalize_readable_pages(
    task: &Job,
    extracted: Vec<mdspdf_core::ExtractedPage>,
    report: &mut Value,
    warnings: &mut Vec<Value>,
    visual_notice: VisualPageNotice,
) -> Result<Vec<mdspdf_core::ExtractedPage>> {
    let can_deliver = |page: &mdspdf_core::ExtractedPage| {
        !page.needs_ocr || (visual_notice == VisualPageNotice::WithImages && page.has_inline_image)
    };
    let mut needs_ocr = Vec::new();
    let mut ocr_as_image = Vec::new();
    let mut processed = Vec::new();
    let mut skipped = Vec::new();
    for page in &extracted {
        if page.needs_ocr {
            needs_ocr.push(page.page);
        }
        if can_deliver(page) {
            processed.push(page.page);
            if page.needs_ocr {
                ocr_as_image.push(page.page);
            }
        } else {
            skipped.push(page.page);
        }
    }
    let has_readable_content = extracted
        .iter()
        .any(|page| !page.needs_ocr && !page.is_visual_only && !page.markdown.trim().is_empty());
    if !skipped.is_empty() && (!task.spec.allow_partial() || !has_readable_content) {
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
    report["processed_pages"] = json!(processed);
    report["skipped_pages"] = json!(skipped);
    if !needs_ocr.is_empty() {
        report["pages_needing_ocr"] = json!(needs_ocr);
    }
    record_extractor_engines(report);
    if !skipped.is_empty() {
        report["status"] = json!("partial");
        warnings.push(json!({"code": "needs_ocr", "pages": skipped}));
    }
    let visual_pages = visual_only_page_numbers(&extracted);
    if !visual_pages.is_empty() {
        report["visual_only_pages"] = json!(visual_pages);
    }
    push_visual_warning(
        warnings,
        "ocr_pages_embedded",
        ocr_as_image,
        "these pages were preserved in page order as full-page images; run OCR on the original pages to extract text",
    );
    emit_page_quality_warnings(&extracted, warnings, visual_notice);
    Ok(extracted.into_iter().filter(can_deliver).collect())
}
