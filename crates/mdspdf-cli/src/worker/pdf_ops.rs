use super::*;
pub(super) fn run_merge(
    task: &Job,
    inspections: &[PdfInspection],
    pdf: &dyn PdfEngine,
    report: &mut Value,
) -> Result<()> {
    let output = task.output.as_deref().context("missing output path")?;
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
    anyhow::ensure!(
        u64::from(written.pages) == expected,
        "merged PDF page count mismatch"
    );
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
    let output = task.output.as_deref().context("missing output path")?;
    pdf.extract_pages(task.source(0), output, &selected)?;
    let written = pdf.inspect(task.written(output), false)?;
    anyhow::ensure!(
        written.pages as usize == selected.len(),
        "extracted PDF page count mismatch"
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
    let output = task.output.as_deref().context("missing output directory")?;
    let TaskSpec::Split { every } = task.spec else {
        unreachable!()
    };
    let every = every.get();
    if info.pages.div_ceil(every) as usize > mdspdf_core::MAX_OUTPUT_FILES {
        return Err(Failure::from_code(
            ErrorCode::ResourceLimit,
            "split output exceeds 10000 files",
        )
        .into());
    }
    let mut bytes = 0u64;
    let mut parts = Vec::new();
    for first in (1..=info.pages).step_by(every as usize) {
        let last = first.saturating_add(every - 1).min(info.pages);
        let name = format!("part-{first:04}-{last:04}.pdf");
        let path = output.join(&name);
        let pages = (first..=last)
            .map(|n| PageNumber::try_from(n).expect("1-based page number"))
            .collect::<Vec<_>>();
        pdf.extract_pages(task.source(0), &path, &pages)?;
        let written = pdf.inspect(task.written(&path), false)?;
        anyhow::ensure!(
            written.pages == last - first + 1,
            "split part page count mismatch"
        );
        bytes = bytes.saturating_add(fs::metadata(&path)?.len());
        if bytes > mdspdf_core::MAX_OUTPUT_BYTES {
            return Err(Failure::from_code(
                ErrorCode::ResourceLimit,
                "total split output size exceeds limit",
            )
            .into());
        }
        let page_nums = (first..=last).collect::<Vec<_>>();
        parts.push(json!({"file": name, "pages": page_nums, "signatures": written.signatures}));
    }
    anyhow::ensure!(!parts.is_empty(), "cannot split a zero-page PDF");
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
    let output = task.output.as_deref().context("missing output path")?;
    let TaskSpec::Rotate { rotation, .. } = task.spec else {
        unreachable!()
    };
    let selected = PageSelection::parse(task.spec.pages(), info.pages, PageOrder::Set)?.into_vec();
    pdf.rotate(task.source(0), output, rotation, &selected)?;
    report["degrees"] = json!(rotation.degrees());
    report["rotated_pages"] = json!(selected);
    let written = pdf.inspect(task.written(output), false)?;
    anyhow::ensure!(
        written.pages == info.pages,
        "rotated PDF page count mismatch"
    );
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
            "qpdf structural validation failed; see stderr for diagnostics",
        )
        .into());
    }
    if code == 3 {
        warnings.push(json!({
            "code": "pdf_recovered",
            "message": "qpdf structural check reported warnings; see stderr for diagnostics"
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
    let output = task.output.as_deref().context("missing output path")?;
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
                    "input PDF is already encrypted; run decrypt before encrypt",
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
    anyhow::ensure!(
        written.pages == info.pages,
        "rewritten PDF page count mismatch"
    );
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
