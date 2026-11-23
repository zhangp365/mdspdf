use super::*;
pub(super) fn run_info(
    task: &Job,
    info: &PdfInspection,
    inspector: &dyn TextExtractor,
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
    match task.extract(inspector, &selected) {
        Ok(pages) => {
            report["pages_needing_ocr"] = json!(
                pages
                    .iter()
                    .filter(|p| p.needs_ocr)
                    .map(|p| p.page)
                    .collect::<Vec<_>>()
            );
        }
        Err(e) => {
            report["pages_needing_ocr"] = Value::Null;
            warnings.push(json!({"code": "scan_detection_unavailable", "message": e.to_string()}));
        }
    }
    report["engines"]["pdf-inspector"] = json!(versions::INSPECTOR_VERSION);
    Ok(())
}

pub(super) fn run_convert(
    task: &Job,
    info: &PdfInspection,
    inspector: &dyn TextExtractor,
    pdf: &dyn PdfEngine,
    report: &mut Value,
    warnings: &mut Vec<Value>,
) -> Result<()> {
    let extracted = readable_pages(task, info, inspector, report, warnings)?;
    let processed = extracted.iter().map(|p| p.page).collect::<Vec<_>>();
    let media = if matches!(
        task.spec,
        TaskSpec::ConvertPdf {
            target: PdfTarget::Docx,
            ..
        }
    ) {
        Some(docx_media(task, pdf, &processed, report, warnings)?)
    } else {
        None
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
        if !markdown.is_empty() {
            markdown.push_str(if plain { "\x0c" } else { "\n\n" });
        }
        if plain {
            markdown.push_str(&text::plain_text(&page.markdown));
        } else {
            markdown.push_str(page.markdown.trim());
            if let Some(media) = &media {
                for image in media.iter().filter(|i| {
                    i["pages"]
                        .as_array()
                        .is_some_and(|p| p.contains(&json!(page.page)))
                }) {
                    markdown.push_str(&format!(
                        "\n\n![](media/{})",
                        image["file"].as_str().context("无效图片名")?
                    ));
                }
            }
        }
    }
    markdown.push('\n');
    let output = task.output.as_deref().context("缺少输出路径")?;
    fs::write(output, markdown)?;
    Ok(())
}

pub(super) fn run_baseline(task: &Job, inspector: &dyn TextExtractor) -> Result<()> {
    let output = task.output.as_deref().context("缺少输出路径")?;
    let report = if let Some(bytes) = &task.decrypted {
        inspector.baseline_memory(bytes.as_ref())?
    } else {
        inspector.baseline(&task.inputs[0])?
    };
    fs::write(output, serde_json::to_vec_pretty(&report)?)?;
    Ok(())
}

fn docx_media(
    task: &Job,
    pdf: &dyn PdfEngine,
    processed: &[u32],
    report: &mut Value,
    warnings: &mut Vec<Value>,
) -> Result<Vec<Value>> {
    let pages = processed
        .iter()
        .map(|p| PageNumber::try_from(*p).expect("一基页码"))
        .collect::<Vec<_>>();
    let output = task.workspace.join("media");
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
            skipped.push(
                json!({"file":image["file"], "pages":image["pages"],"reason":"decorative_image"}),
            );
        } else {
            media.push(image.clone());
        }
    }
    if !media.is_empty() {
        warnings.push(json!({"code":"image_position_approximate"}));
    }
    let occurrences = media
        .iter()
        .map(|i| i["pages"].as_array().map_or(0, Vec::len))
        .sum::<usize>();
    report["images"] = json!({"embedded":media.len(),"occurrences":occurrences,"skipped":skipped});
    Ok(media)
}

fn readable_pages(
    task: &Job,
    info: &PdfInspection,
    inspector: &dyn TextExtractor,
    report: &mut Value,
    warnings: &mut Vec<Value>,
) -> Result<Vec<mdspdf_core::ExtractedPage>> {
    let pages = PageSelection::parse(task.spec.pages(), info.pages, PageOrder::Set)?.into_vec();
    let extracted = task
        .extract(inspector, &pages)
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
    report["engines"]["pdf-inspector"] = json!(versions::INSPECTOR_VERSION);
    if !skipped.is_empty() {
        report["status"] = json!("partial");
        warnings.push(json!({"code": "needs_ocr", "pages": skipped}));
    }
    Ok(extracted.into_iter().filter(|p| !p.needs_ocr).collect())
}
