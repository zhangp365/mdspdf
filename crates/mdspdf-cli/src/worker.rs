use anyhow::{Context, Result};
use engine_inspector::InspectorEngine;
use engine_qpdf::QpdfEngine;
use mdspdf_core::{
    ErrorCode, Failure, Operation, PageNumber, PageSelection, PdfEngine, PdfInspection,
    SplitChunkSize, TextExtractor, versions,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Serialize, Deserialize)]
pub enum Request {
    Task(Task),
    Check(Value),
    #[cfg(feature = "test-hooks")]
    Sleep {
        milliseconds: u64,
        pid_file: PathBuf,
        descendant: bool,
    },
    #[cfg(feature = "test-hooks")]
    Panic,
}

#[derive(Serialize, Deserialize)]
pub struct Task {
    pub operation: Operation,
    pub inputs: Vec<PathBuf>,
    pub originals: Vec<PathBuf>,
    pub output: Option<PathBuf>,
    pub pages: Option<String>,
    pub every: SplitChunkSize,
    pub degrees: u16,
    pub ignore_signatures: bool,
    pub allow_partial: bool,
}

pub fn execute(path: &Path) -> Result<()> {
    let request: Request = serde_json::from_slice(&fs::read(path)?)?;
    match request {
        Request::Task(_) => anyhow::bail!("Task 需要结构化响应路径"),
        Request::Check(config) => {
            let code = QpdfEngine.check(&config)?;
            std::process::exit(code);
        }
        #[cfg(feature = "test-hooks")]
        Request::Sleep {
            milliseconds,
            pid_file,
            descendant,
        } => run_sleep_hook(milliseconds, &pid_file, descendant),
        #[cfg(feature = "test-hooks")]
        Request::Panic => panic!("injected worker panic"),
    }
}

#[cfg(feature = "test-hooks")]
fn run_sleep_hook(milliseconds: u64, pid_file: &Path, descendant: bool) -> Result<()> {
    if descendant {
        let child_request = pid_file.with_extension("request.json");
        fs::write(
            &child_request,
            serde_json::to_vec(&Request::Sleep {
                milliseconds,
                pid_file: pid_file.with_extension("child"),
                descendant: false,
            })?,
        )?;
        let mut child = std::process::Command::new(std::env::current_exe()?)
            .arg("__worker")
            .arg(child_request)
            .spawn()?;
        fs::write(pid_file, format!("{} {}", std::process::id(), child.id()))?;
        std::thread::sleep(std::time::Duration::from_millis(milliseconds));
        child.wait()?;
    } else {
        fs::write(pid_file, std::process::id().to_string())?;
        std::thread::sleep(std::time::Duration::from_millis(milliseconds));
    }
    Ok(())
}

pub fn error(error: anyhow::Error) -> Failure {
    if let Some(failure) = error.downcast_ref::<Failure>() {
        return failure.clone();
    }
    if let Some(qpdf) = error.downcast_ref::<engine_qpdf::QpdfError>() {
        let code = match qpdf.kind {
            2 => ErrorCode::PasswordRequired,
            3 => ErrorCode::InvalidPdf,
            4 => ErrorCode::OutputWriteFailed,
            _ => ErrorCode::EngineFailed,
        };
        return Failure::from_code(code, qpdf.message.clone());
    }
    Failure::from_code(ErrorCode::EngineFailed, format!("{error:#}"))
}

pub fn respond(request: &Path, response: &Path) -> Result<()> {
    let outcome = std::panic::catch_unwind(|| -> Result<Value> {
        match serde_json::from_slice::<Request>(&fs::read(request)?)? {
            Request::Task(task) => perform(task, &QpdfEngine, &InspectorEngine),
            #[cfg(feature = "test-hooks")]
            Request::Panic => panic!("injected worker panic"),
            _ => anyhow::bail!("无效工作请求"),
        }
    });
    let outcome = match outcome {
        Ok(result) => result.map_err(error),
        Err(_) => Err(Failure::from_code(
            ErrorCode::InternalError,
            "工作进程 Rust panic",
        )),
    };
    fs::write(response, serde_json::to_vec(&outcome)?)?;
    Ok(())
}

fn perform(task: Task, pdf: &dyn PdfEngine, inspector: &dyn TextExtractor) -> Result<Value> {
    let strict = task.operation.is_pdf_rewrite();
    let (inspections, mut warnings) = inspect_inputs(&task, pdf, strict)?;
    let mut report = json!({
        "schema_version": 1,
        "status": "ok",
        "operation": task.operation.as_str(),
        "outputs": [],
        "engines": {"qpdf": versions::QPDF_VERSION},
        "warnings": []
    });
    enforce_signature_policy(&task, &inspections, &mut report, &mut warnings)?;
    match task.operation {
        Operation::Info => run_info(
            &task,
            &inspections[0],
            inspector,
            &mut report,
            &mut warnings,
        )?,
        Operation::Merge => run_merge(&task, &inspections, pdf, &mut report)?,
        Operation::ExtractPages => run_extract_pages(&task, &inspections[0], pdf, &mut report)?,
        Operation::Split => run_split(&task, &inspections[0], pdf, &mut report)?,
        Operation::Rotate => run_rotate(&task, &inspections[0], pdf, &mut report)?,
        Operation::Convert => run_convert(
            &task,
            &inspections[0],
            inspector,
            &mut report,
            &mut warnings,
        )?,
        Operation::Validate => {
            run_validate(&task, &inspections[0], pdf, &mut report, &mut warnings)?
        }
        Operation::Baseline => run_baseline(&task, inspector)?,
        _ => anyhow::bail!("未知工作操作"),
    }
    report["warnings"] = json!(warnings);
    Ok(report)
}

fn inspect_inputs(
    task: &Task,
    pdf: &dyn PdfEngine,
    strict: bool,
) -> Result<(Vec<PdfInspection>, Vec<Value>)> {
    let mut inspections = Vec::with_capacity(task.inputs.len());
    let mut warnings = Vec::new();
    for (i, input) in task.inputs.iter().enumerate() {
        let info = pdf
            .inspect(input, strict)
            .map_err(|e| error(e).with_details(json!({"input": task.originals[i]})))?;
        for message in &info.qpdf_warnings {
            warnings.push(json!({
                "code": "pdf_recovered",
                "input": task.originals[i],
                "message": message
            }));
        }
        if let Some(message) = &info.signature_warning {
            warnings.push(json!({
                "code": "signature_check_unavailable",
                "input": task.originals[i],
                "message": message
            }));
        }
        inspections.push(info);
    }
    Ok((inspections, warnings))
}

fn enforce_signature_policy(
    task: &Task,
    inspections: &[PdfInspection],
    report: &mut Value,
    warnings: &mut Vec<Value>,
) -> Result<()> {
    if !task.operation.is_pdf_rewrite() {
        return Ok(());
    }
    let affected = inspections
        .iter()
        .enumerate()
        .filter(|(_, info)| info.has_signatures())
        .map(|(i, _)| task.originals[i].clone())
        .collect::<Vec<_>>();
    if affected.is_empty() {
        return Ok(());
    }
    if !task.ignore_signatures {
        return Err(Failure::from_code(
            ErrorCode::SignedPdf,
            "输入含签名，改写可能使其失效；请告知用户影响，由用户决定是否传入 --ignore-signatures",
        )
        .with_details(json!({"affected_inputs": affected}))
        .into());
    }
    warnings.push(json!({"code": "signatures_may_be_invalidated", "inputs": affected}));
    report["affected_inputs"] = json!(affected);
    Ok(())
}

fn run_info(
    task: &Task,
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
    match inspector.extract(&task.inputs[0], &selected) {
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

fn run_merge(
    task: &Task,
    inspections: &[PdfInspection],
    pdf: &dyn PdfEngine,
    report: &mut Value,
) -> Result<()> {
    let output = task.output.as_deref().context("缺少输出路径")?;
    pdf.merge(&task.inputs, output)?;
    let expected = inspections.iter().map(|v| u64::from(v.pages)).sum::<u64>();
    let written = pdf.inspect(output, false)?;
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

fn run_extract_pages(
    task: &Task,
    info: &PdfInspection,
    pdf: &dyn PdfEngine,
    report: &mut Value,
) -> Result<()> {
    let selected = PageSelection::parse(task.pages.as_deref(), info.pages, true)?.into_vec();
    let output = task.output.as_deref().context("缺少输出路径")?;
    pdf.extract_pages(&task.inputs[0], output, &selected)?;
    let written = pdf.inspect(output, false)?;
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

fn run_split(
    task: &Task,
    info: &PdfInspection,
    pdf: &dyn PdfEngine,
    report: &mut Value,
) -> Result<()> {
    let output = task.output.as_deref().context("缺少输出目录")?;
    let every = task.every.get();
    let mut parts = Vec::new();
    for first in (1..=info.pages).step_by(every as usize) {
        let last = first.saturating_add(every - 1).min(info.pages);
        let name = format!("part-{first:04}-{last:04}.pdf");
        let path = output.join(&name);
        let pages = (first..=last)
            .map(|n| PageNumber::try_from(n).expect("一基页码"))
            .collect::<Vec<_>>();
        pdf.extract_pages(&task.inputs[0], &path, &pages)?;
        let written = pdf.inspect(&path, false)?;
        anyhow::ensure!(written.pages == last - first + 1, "拆分产物页数不匹配");
        let page_nums = (first..=last).collect::<Vec<_>>();
        parts.push(json!({"file": name, "pages": page_nums, "signatures": written.signatures}));
    }
    anyhow::ensure!(!parts.is_empty(), "不能拆分零页 PDF");
    report["parts"] = json!(parts);
    report["input_signatures"] = json!(info.signatures);
    Ok(())
}

fn run_rotate(
    task: &Task,
    info: &PdfInspection,
    pdf: &dyn PdfEngine,
    report: &mut Value,
) -> Result<()> {
    let output = task.output.as_deref().context("缺少输出路径")?;
    pdf.rotate(&task.inputs[0], output, task.degrees)?;
    let written = pdf.inspect(output, false)?;
    anyhow::ensure!(written.pages == info.pages, "旋转后页数不匹配");
    report["pages"] = json!(info.pages);
    report["input_signatures"] = json!(info.signatures);
    report["signatures"] = json!(written.signatures);
    Ok(())
}

fn run_convert(
    task: &Task,
    info: &PdfInspection,
    inspector: &dyn TextExtractor,
    report: &mut Value,
    warnings: &mut Vec<Value>,
) -> Result<()> {
    let pages = PageSelection::parse(task.pages.as_deref(), info.pages, false)?.into_vec();
    let extracted = inspector
        .extract(&task.inputs[0], &pages)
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
    if !skipped.is_empty() && (!task.allow_partial || processed.is_empty()) {
        return Err(Failure::from_code(
            ErrorCode::NeedsOcr,
            "所选页面需要 OCR，未提交产物；可选择可读页或指定 --allow-partial 和输出文件",
        )
        .with_details(json!({"skipped_pages": skipped, "processed_pages": []}))
        .into());
    }
    let mut markdown = String::new();
    for page in extracted.into_iter().filter(|p| !p.needs_ocr) {
        if !markdown.is_empty() {
            markdown.push_str("\n\n");
        }
        markdown.push_str(page.markdown.trim());
    }
    markdown.push('\n');
    let output = task.output.as_deref().context("缺少输出路径")?;
    fs::write(output, markdown)?;
    report["processed_pages"] = json!(processed);
    report["skipped_pages"] = json!(skipped);
    report["engines"]["pdf-inspector"] = json!(versions::INSPECTOR_VERSION);
    if !skipped.is_empty() {
        report["status"] = json!("partial");
        warnings.push(json!({"code": "needs_ocr", "pages": skipped}));
    }
    Ok(())
}

fn run_validate(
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

fn run_baseline(task: &Task, inspector: &dyn TextExtractor) -> Result<()> {
    let output = task.output.as_deref().context("缺少输出路径")?;
    let report = inspector.baseline(&task.inputs[0])?;
    fs::write(output, serde_json::to_vec_pretty(&report)?)?;
    Ok(())
}
