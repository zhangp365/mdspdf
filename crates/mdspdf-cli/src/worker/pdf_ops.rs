use super::*;
pub(super) fn run_merge(
    task: &Task,
    inspections: &[PdfInspection],
    pdf: &dyn PdfEngine,
    report: &mut Value,
) -> Result<()> {
    let output = task.output.as_deref().context("缺少输出路径")?;
    pdf.merge(
        &task
            .inputs
            .iter()
            .map(|p| p.as_path().into())
            .collect::<Vec<_>>(),
        output,
    )?;
    let expected = inspections.iter().map(|v| u64::from(v.pages)).sum::<u64>();
    let written = pdf.inspect(output.into(), false)?;
    anyhow::ensure!(u64::from(written.pages) == expected, "合并后页数不匹配");
    report["pages"] = json!(expected);
    report["input_signatures"] = json!(
        inspections
            .iter()
            .map(|v| &v.signatures)
            .collect::<Vec<_>>()
    );
    report["signatures"] = json!(written.signatures);
    Ok(())
}

pub(super) fn run_extract_pages(
    task: &Task,
    info: &PdfInspection,
    pdf: &dyn PdfEngine,
    report: &mut Value,
) -> Result<()> {
    let selected =
        PageSelection::parse(task.spec.pages(), info.pages, PageOrder::Sequence)?.into_vec();
    let output = task.output.as_deref().context("缺少输出路径")?;
    pdf.extract_pages(task.inputs[0].as_path().into(), output, &selected)?;
    let written = pdf.inspect(output.into(), false)?;
    anyhow::ensure!(
        written.pages as usize == selected.len(),
        "选页产物页数不匹配"
    );
    let numbers = selected.iter().map(|p| p.get()).collect::<Vec<_>>();
    report["processed_pages"] = json!(numbers);
    report["pages"] = json!(selected.len());
    report["input_signatures"] = json!(info.signatures);
    report["signatures"] = json!(written.signatures);
    Ok(())
}

pub(super) fn run_split(
    task: &Task,
    info: &PdfInspection,
    pdf: &dyn PdfEngine,
    report: &mut Value,
) -> Result<()> {
    let output = task.output.as_deref().context("缺少输出目录")?;
    let TaskSpec::Split { every } = task.spec else {
        unreachable!()
    };
    let every = every.get();
    if info.pages.div_ceil(every) as usize > mdspdf_core::MAX_OUTPUT_FILES {
        return Err(Failure::from_code(ErrorCode::ResourceLimit, "拆分产物超过 10000 份").into());
    }
    let mut bytes = 0u64;
    let mut parts = Vec::new();
    for first in (1..=info.pages).step_by(every as usize) {
        let last = first.saturating_add(every - 1).min(info.pages);
        let name = format!("part-{first:04}-{last:04}.pdf");
        let path = output.join(&name);
        let pages = (first..=last)
            .map(|n| PageNumber::try_from(n).expect("一基页码"))
            .collect::<Vec<_>>();
        pdf.extract_pages(task.inputs[0].as_path().into(), &path, &pages)?;
        let written = pdf.inspect(path.as_path().into(), false)?;
        anyhow::ensure!(written.pages == last - first + 1, "拆分产物页数不匹配");
        bytes = bytes.saturating_add(fs::metadata(&path)?.len());
        if bytes > mdspdf_core::MAX_OUTPUT_BYTES {
            return Err(
                Failure::from_code(ErrorCode::ResourceLimit, "拆分产物总大小超过上限").into(),
            );
        }
        let page_nums = (first..=last).collect::<Vec<_>>();
        parts.push(json!({"file": name, "pages": page_nums, "signatures": written.signatures}));
    }
    anyhow::ensure!(!parts.is_empty(), "不能拆分零页 PDF");
    report["parts"] = json!(parts);
    report["input_signatures"] = json!(info.signatures);
    Ok(())
}

pub(super) fn run_rotate(
    task: &Task,
    info: &PdfInspection,
    pdf: &dyn PdfEngine,
    report: &mut Value,
) -> Result<()> {
    let output = task.output.as_deref().context("缺少输出路径")?;
    let TaskSpec::Rotate { rotation, .. } = task.spec else {
        unreachable!()
    };
    pdf.rotate(task.inputs[0].as_path().into(), output, rotation)?;
    let written = pdf.inspect(output.into(), false)?;
    anyhow::ensure!(written.pages == info.pages, "旋转后页数不匹配");
    report["pages"] = json!(info.pages);
    report["input_signatures"] = json!(info.signatures);
    report["signatures"] = json!(written.signatures);
    Ok(())
}

pub(super) fn run_validate(
    task: &Task,
    info: &PdfInspection,
    pdf: &dyn PdfEngine,
    report: &mut Value,
    warnings: &mut Vec<Value>,
) -> Result<()> {
    let code = pdf.check(&json!({"inputFile": task.inputs[0], "check": ""}))?;
    if code == 2 {
        return Err(Failure::from_code(
            ErrorCode::InvalidPdf,
            "qpdf 结构校验失败，请查看标准错误诊断",
        )
        .into());
    }
    if code == 3 {
        warnings.push(json!({
            "code": "pdf_recovered",
            "message": "qpdf 结构检查有警告，请查看标准错误诊断"
        }));
    }
    report["pages"] = json!(info.pages);
    Ok(())
}
