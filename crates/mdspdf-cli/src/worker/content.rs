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
    pdf: &dyn PdfEngine,
    report: &mut Value,
    warnings: &mut Vec<Value>,
) -> Result<()> {
    let extracted = readable_pages(task, info, extractor, report, warnings)?;
    let processed = extracted.iter().map(|p| p.page).collect::<Vec<_>>();
    let media_plan = media_extraction_plan(&task.spec);
    let media = match &media_plan {
        Some((subdir, link_prefix)) => Some((
            link_prefix.as_str(),
            extract_page_media(task, pdf, &processed, subdir, report, warnings)?,
        )),
        None => None,
    };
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
        let mut page_body = if plain {
            text::plain_text(&page.markdown)
        } else {
            page.markdown.trim().to_owned()
        };
        if !plain && let Some((prefix, items)) = &media {
            append_page_image_links(&mut page_body, page.page, prefix, items)?;
        }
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

fn append_page_image_links(
    page_body: &mut String,
    page: u32,
    prefix: &str,
    media: &[Value],
) -> Result<()> {
    for image in media.iter().filter(|i| {
        i["pages"]
            .as_array()
            .is_some_and(|p| p.contains(&json!(page)))
    }) {
        if !page_body.is_empty() {
            page_body.push_str("\n\n");
        }
        let file = image["file"].as_str().context("无效图片名")?;
        page_body.push_str(&format_image_link(prefix, file));
    }
    Ok(())
}

fn format_image_link(prefix: &str, file: &str) -> String {
    let target = format!("{prefix}/{file}");
    if target
        .chars()
        .any(|ch| ch.is_whitespace() || matches!(ch, '(' | ')' | '<' | '>'))
    {
        format!("![](<{target}>)")
    } else {
        format!("![]({target})")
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

fn extract_page_media(
    task: &Job,
    pdf: &dyn PdfEngine,
    processed: &[u32],
    subdir: &str,
    report: &mut Value,
    warnings: &mut Vec<Value>,
) -> Result<Vec<Value>> {
    let pages = processed
        .iter()
        .map(|p| PageNumber::try_from(*p).expect("一基页码"))
        .collect::<Vec<_>>();
    let output = task.workspace.join(subdir);
    fs::create_dir(&output)?;
    let manifest = images::extract(task, pdf, &pages, &output, warnings)?;
    warnings.retain(|w| w["code"] != "no_images");
    let mut skipped = manifest["skipped_images"]
        .as_array()
        .context("无效图片清单")?
        .clone();
    let mut media = Vec::new();
    for image in manifest["images"].as_array().context("无效图片清单")? {
        if image["width"].as_u64().unwrap_or(0) < 16 || image["height"].as_u64().unwrap_or(0) < 16 {
            if let Some(file) = image["file"].as_str() {
                let _ = fs::remove_file(output.join(file));
            }
            skipped.push(
                json!({"file":image["file"], "pages":image["pages"],"reason":"decorative_image"}),
            );
        } else {
            media.push(image.clone());
        }
    }
    if media.is_empty() {
        let _ = fs::remove_dir_all(&output);
    } else {
        warnings.push(json!({"code":"image_position_approximate"}));
    }
    let occurrences = media
        .iter()
        .map(|i| i["pages"].as_array().map_or(0, Vec::len))
        .sum::<usize>();
    if matches!(
        task.spec,
        TaskSpec::ConvertPdf {
            target: PdfTarget::Docx,
            ..
        }
    ) || !media.is_empty()
        || !skipped.is_empty()
    {
        report["images"] =
            json!({"embedded":media.len(),"occurrences":occurrences,"skipped":skipped});
    }
    Ok(media)
}

fn readable_pages(
    task: &Job,
    info: &PdfInspection,
    extractor: &dyn TextExtractor,
    report: &mut Value,
    warnings: &mut Vec<Value>,
) -> Result<Vec<mdspdf_core::ExtractedPage>> {
    let pages = PageSelection::parse(task.spec.pages(), info.pages, PageOrder::Set)?.into_vec();
    let extracted = task
        .extract(extractor, &pages)
        .map_err(|e| Failure::from_code(ErrorCode::InvalidInput, format!("{e:#}")))?;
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
