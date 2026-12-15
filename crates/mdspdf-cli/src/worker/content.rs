use super::*;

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
        .map(|page| PageNumber::try_from(page).expect("一基页码"))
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
            emit_page_quality_warnings(&pages, warnings);
        }
        Err(e) => {
            report["pages_needing_ocr"] = Value::Null;
            warnings.push(json!({"code": "scan_detection_unavailable", "message": e.to_string()}));
        }
    }
    record_extractor_engines(report);
    Ok(())
}

fn emit_page_quality_warnings(pages: &[mdspdf_core::ExtractedPage], warnings: &mut Vec<Value>) {
    let encoding_pages: Vec<u32> = pages
        .iter()
        .filter(|p| p.has_encoding_issues && !p.needs_ocr)
        .map(|p| p.page)
        .collect();
    if !encoding_pages.is_empty() {
        warnings.push(json!({
            "code": "encoding_issues",
            "pages": encoding_pages,
            "message": "页面存在无法映射的字形，已保留可读正文；装饰性点引导线可能被省略，请核对原页"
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
            "message": "页面文本来自内嵌隐形 OCR 层，质量取决于原文档 OCR 精度"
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
            "message": "页面含大量矢量转曲字形路径且缺少可提取文字层，建议 OCR 处理"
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
            "message": "页面原始文本层含可见字符，但过滤排版后输出为空，请核对原页或改用 OCR"
        }));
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
    for page in extracted.into_iter().filter(|p| !p.needs_ocr) {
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
    let output = task.output.as_deref().context("缺少输出路径")?;
    fs::write(output, markdown)?;
    Ok(())
}

fn media_extraction_plan(spec: &TaskSpec) -> Option<(&'static str, String)> {
    match spec {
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
    let output = task.output.as_deref().context("缺少输出路径")?;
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
    let pages = finalize_readable_pages(task, doc.pages, report, warnings)?;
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
    finalize_readable_pages(task, extracted, report, warnings)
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
) -> Result<Vec<mdspdf_core::ExtractedPage>> {
    let skipped = extracted
        .iter()
        .filter(|p| p.needs_ocr)
        .map(|p| p.page)
        .collect::<Vec<_>>();
    let processed = extracted
        .iter()
        .filter(|p| !p.needs_ocr)
        .map(|p| p.page)
        .collect::<Vec<_>>();
    if !skipped.is_empty() && (!task.spec.allow_partial() || processed.is_empty()) {
        return Err(Failure::from_code(
            ErrorCode::NeedsOcr,
            "所选页面需要 OCR，未提交产物；可选择可读页或指定 --allow-partial 和输出文件",
        )
        .with_details(json!({"skipped_pages": skipped, "processed_pages": []}))
        .into());
    }
    report["processed_pages"] = json!(processed);
    report["skipped_pages"] = json!(skipped);
    record_extractor_engines(report);
    if !skipped.is_empty() {
        report["status"] = json!("partial");
        warnings.push(json!({"code": "needs_ocr", "pages": skipped}));
    }
    emit_page_quality_warnings(&extracted, warnings);
    Ok(extracted.into_iter().filter(|p| !p.needs_ocr).collect())
}
