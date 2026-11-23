use super::*;
pub(super) fn run_merge(
    task: &Job,
    inspections: &[PdfInspection],
    pdf: &dyn PdfEngine,
    report: &mut Value,
) -> Result<()> {
    let output = task.output.as_deref().context("缺少输出路径")?;
    pdf.merge(
        &task
            .inputs
            .iter()
            .enumerate()
            .map(|(i, _)| task.source(i))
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
    report["output_encrypted"] = json!(written.encrypted);
    report["signatures"] = json!(written.signatures);
    Ok(())
}

pub(super) fn run_extract_pages(
    task: &Job,
    info: &PdfInspection,
    pdf: &dyn PdfEngine,
    report: &mut Value,
) -> Result<()> {
    let selected =
        PageSelection::parse(task.spec.pages(), info.pages, PageOrder::Sequence)?.into_vec();
    let output = task.output.as_deref().context("缺少输出路径")?;
    pdf.extract_pages(task.source(0), output, &selected)?;
    let written = pdf.inspect(task.written(output), false)?;
    anyhow::ensure!(
        written.pages as usize == selected.len(),
        "选页产物页数不匹配"
    );
    let numbers = selected.iter().map(|p| p.get()).collect::<Vec<_>>();
    report["processed_pages"] = json!(numbers);
    report["pages"] = json!(selected.len());
    report["input_signatures"] = json!(info.signatures);
    report["output_encrypted"] = json!(written.encrypted);
    report["signatures"] = json!(written.signatures);
    Ok(())
}

pub(super) fn run_split(
    task: &Job,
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
        pdf.extract_pages(task.source(0), &path, &pages)?;
        let written = pdf.inspect(task.written(&path), false)?;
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
    task: &Job,
    info: &PdfInspection,
    pdf: &dyn PdfEngine,
    report: &mut Value,
) -> Result<()> {
    let output = task.output.as_deref().context("缺少输出路径")?;
    let TaskSpec::Rotate { rotation, .. } = task.spec else {
        unreachable!()
    };
    let selected = PageSelection::parse(task.spec.pages(), info.pages, PageOrder::Set)?.into_vec();
    pdf.rotate(task.source(0), output, rotation, &selected)?;
    report["degrees"] = json!(rotation.degrees());
    report["rotated_pages"] = json!(selected);
    let written = pdf.inspect(task.written(output), false)?;
    anyhow::ensure!(written.pages == info.pages, "旋转后页数不匹配");
    report["pages"] = json!(info.pages);
    report["input_signatures"] = json!(info.signatures);
    report["output_encrypted"] = json!(written.encrypted);
    report["signatures"] = json!(written.signatures);
    Ok(())
}

pub(super) fn run_validate(
    task: &Job,
    info: &PdfInspection,
    pdf: &dyn PdfEngine,
    report: &mut Value,
    warnings: &mut Vec<Value>,
) -> Result<()> {
    let mut config = json!({"inputFile": task.inputs[0], "check": ""});
    if let Some(password) = &task.password {
        config["password"] = json!(password.expose());
    }
    let code = pdf.check(&config)?;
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

pub(super) fn run_rewrite(
    task: &Job,
    info: &PdfInspection,
    pdf: &dyn PdfEngine,
    report: &mut Value,
    warnings: &mut Vec<Value>,
) -> Result<()> {
    let output = task.output.as_deref().context("缺少输出路径")?;
    let mut user = None;
    let mut owner = None;
    match &task.spec {
        TaskSpec::Optimize => pdf.optimize(task.source(0), output)?,
        TaskSpec::Decrypt => {
            pdf.decrypt(task.source(0), output)?;
            report["was_encrypted"] = json!(info.encrypted);
            if !info.encrypted {
                warnings.push(json!({"code":"input_not_encrypted"}));
            }
        }
        TaskSpec::Encrypt {
            user: user_path,
            owner: owner_path,
        } => {
            if info.encrypted {
                return Err(Failure::from_code(
                    ErrorCode::InvalidArguments,
                    "输入已加密，请先 decrypt 再 encrypt",
                )
                .into());
            }
            user = user_path.as_deref().map(Password::read).transpose()?;
            owner = Some(Password::read(owner_path)?);
            pdf.encrypt(
                task.source(0),
                output,
                user.as_ref(),
                owner.as_ref().unwrap(),
            )?;
            report["encryption"] = json!({"algorithm":"AES-256", "user_password": user.as_ref().is_some_and(|p| !p.expose().is_empty())});
        }
        _ => unreachable!(),
    }
    let open = PdfSource {
        path: output,
        password: user.as_ref().or(task.password.as_ref()),
    };
    let written = pdf.inspect(open, false)?;
    anyhow::ensure!(written.pages == info.pages, "改写后页数不匹配");
    report["pages"] = json!(written.pages);
    report["output_encrypted"] = json!(written.encrypted);
    report["input_signatures"] = json!(info.signatures);
    report["signatures"] = json!(written.signatures);
    if matches!(task.spec, TaskSpec::Optimize) {
        let before = fs::metadata(&task.inputs[0])?.len();
        let after = fs::metadata(output)?.len();
        report["input_bytes"] = json!(before);
        report["output_bytes"] = json!(after);
        report["saved_bytes"] = json!(i128::from(before) - i128::from(after));
        if after >= before {
            warnings.push(json!({"code":"no_size_reduction"}));
        }
    }
    drop(owner);
    Ok(())
}
