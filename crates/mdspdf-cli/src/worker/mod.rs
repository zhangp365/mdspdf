mod content;
mod pdf_ops;
use anyhow::{Context, Result};
use content::*;
use engine_inspector::InspectorEngine;
use engine_qpdf::QpdfEngine;
use mdspdf_core::{
    ErrorCode, Failure, Operation, PageNumber, PageOrder, PageSelection, PdfEngine, PdfInspection,
    Rotation, SplitChunkSize, TextExtractor, versions,
};
use pdf_ops::*;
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
pub enum PdfTarget {
    Gfm,
    Text,
    Docx,
}

#[derive(Serialize, Deserialize)]
pub enum TaskSpec {
    Info,
    Validate,
    Merge,
    ExtractPages {
        pages: String,
    },
    Split {
        every: SplitChunkSize,
    },
    Rotate {
        rotation: Rotation,
        pages: Option<String>,
    },
    Optimize,
    Encrypt {
        user: Option<PathBuf>,
        owner: PathBuf,
    },
    Decrypt,
    ExtractText {
        pages: Option<String>,
        allow_partial: bool,
    },
    ExtractImages {
        pages: Option<String>,
    },
    ConvertPdf {
        pages: Option<String>,
        allow_partial: bool,
        target: PdfTarget,
    },
    Baseline,
}

impl TaskSpec {
    pub fn operation(&self) -> Operation {
        match self {
            Self::Info => Operation::Info,
            Self::Validate => Operation::Validate,
            Self::Merge => Operation::Merge,
            Self::ExtractPages { .. } => Operation::ExtractPages,
            Self::Split { .. } => Operation::Split,
            Self::Rotate { .. } => Operation::Rotate,
            Self::Optimize => Operation::Optimize,
            Self::Encrypt { .. } => Operation::Encrypt,
            Self::Decrypt => Operation::Decrypt,
            Self::ExtractText { .. } => Operation::ExtractText,
            Self::ExtractImages { .. } => Operation::ExtractImages,
            Self::ConvertPdf { .. } => Operation::Convert,
            Self::Baseline => Operation::Baseline,
        }
    }
    fn pages(&self) -> Option<&str> {
        match self {
            Self::ExtractPages { pages } => Some(pages),
            Self::Rotate { pages, .. }
            | Self::ExtractText { pages, .. }
            | Self::ExtractImages { pages }
            | Self::ConvertPdf { pages, .. } => pages.as_deref(),
            _ => None,
        }
    }
    fn allow_partial(&self) -> bool {
        matches!(
            self,
            Self::ExtractText {
                allow_partial: true,
                ..
            } | Self::ConvertPdf {
                allow_partial: true,
                ..
            }
        )
    }
}

#[derive(Serialize, Deserialize)]
pub struct Task {
    pub spec: TaskSpec,
    pub inputs: Vec<PathBuf>,
    pub originals: Vec<PathBuf>,
    pub output: Option<PathBuf>,
    pub password_file: Option<PathBuf>,
    pub ignore_signatures: bool,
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
    #[cfg(feature = "test-hooks")]
    if let Ok(value) = std::env::var("MDSPDF_TEST_WORKER_SLEEP_MS")
        && let Ok(ms) = value.parse::<u64>()
    {
        std::thread::sleep(std::time::Duration::from_millis(ms));
    }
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
    let strict = task.spec.operation().is_pdf_rewrite();
    let (inspections, mut warnings) = inspect_inputs(&task, pdf, strict)?;
    let mut report = json!({
        "schema_version": 1,
        "status": "ok",
        "operation": task.spec.operation().as_str(),
        "outputs": [],
        "engines": {"qpdf": versions::QPDF_VERSION},
        "warnings": []
    });
    enforce_signature_policy(&task, &inspections, &mut report, &mut warnings)?;
    match task.spec.operation() {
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
            .inspect(input.as_path().into(), strict)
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
    if !task.spec.operation().is_pdf_rewrite() {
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
