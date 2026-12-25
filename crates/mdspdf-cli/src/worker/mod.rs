mod content;
mod content_index;
mod explore;
mod images;
mod pdf_ops;
pub(crate) mod text;
use anyhow::{Context, Result};
use content::*;
use engine_pdfium::PdfiumEngine;
use engine_qpdf::QpdfEngine;
use mdspdf_core::{
    CropBox, DecryptedPdf, DocumentProbeReport, ErrorCode, Failure, ImageFormat, MaxChars,
    Operation, PageNumber, PageOrder, PageSelection, Password, PdfEngine, PdfInspection, PdfSource,
    RenderDpi, Rotation, SearchQuery, SplitChunkSize, TextExtractOptions, TextExtractor,
    display_clean_path, versions,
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
    #[cfg(feature = "test-hooks")]
    ProbeIsolation {
        secret_env: String,
    },
}

#[derive(Serialize, Deserialize)]
pub enum PdfTarget {
    Gfm { assets_dir: Option<String> },
    Html,
    Text,
    Docx,
}

#[derive(Serialize, Deserialize)]
pub enum TaskSpec {
    Info {
        #[serde(default)]
        pages: Option<String>,
        #[serde(default)]
        deep: bool,
    },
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
        #[serde(default)]
        keep_watermarks: bool,
        page_markers: bool,
        json_index: bool,
        #[serde(default)]
        max_chars: Option<MaxChars>,
    },
    ExtractImages {
        pages: Option<String>,
    },
    Render {
        pages: Option<String>,
        format: ImageFormat,
        dpi: RenderDpi,
        directory: bool,
        #[serde(default)]
        crop: Option<CropBox>,
        #[serde(default)]
        rotation: Option<Rotation>,
    },
    ConvertPdf {
        pages: Option<String>,
        allow_partial: bool,
        no_images: bool,
        #[serde(default)]
        keep_watermarks: bool,
        target: PdfTarget,
        page_markers: bool,
        json_index: bool,
        #[serde(default)]
        max_chars: Option<MaxChars>,
        #[serde(default)]
        visual_hints: bool,
    },
    Search {
        query: SearchQuery,
        #[serde(default)]
        pages: Option<String>,
    },
    Baseline,
}

impl TaskSpec {
    pub fn operation(&self) -> Operation {
        match self {
            Self::Info { .. } => Operation::Info,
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
            Self::Render { .. } => Operation::Render,
            Self::ConvertPdf { .. } => Operation::Convert,
            Self::Search { .. } => Operation::Search,
            Self::Baseline => Operation::Baseline,
        }
    }
    fn pages(&self) -> Option<&str> {
        match self {
            Self::ExtractPages { pages } => Some(pages),
            Self::Info { pages, .. }
            | Self::Rotate { pages, .. }
            | Self::ExtractText { pages, .. }
            | Self::ExtractImages { pages }
            | Self::Render { pages, .. }
            | Self::ConvertPdf { pages, .. }
            | Self::Search { pages, .. } => pages.as_deref(),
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
    fn filter_watermarks(&self) -> bool {
        matches!(
            self,
            Self::ExtractText {
                keep_watermarks: false,
                ..
            } | Self::ConvertPdf {
                keep_watermarks: false,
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

struct Job {
    task: Task,
    workspace: PathBuf,
    password: Option<Password>,
    decrypted: Option<DecryptedPdf>,
}
impl std::ops::Deref for Job {
    type Target = Task;
    fn deref(&self) -> &Task {
        &self.task
    }
}
impl Job {
    fn source(&self, index: usize) -> PdfSource<'_> {
        PdfSource {
            path: &self.inputs[index],
            password: self.password.as_ref(),
        }
    }
    fn written<'a>(&'a self, path: &'a Path) -> PdfSource<'a> {
        PdfSource {
            path,
            password: self.password.as_ref(),
        }
    }
    fn extract(
        &self,
        extractor: &dyn TextExtractor,
        pages: &[PageNumber],
        collect_index: bool,
    ) -> Result<Vec<mdspdf_core::ExtractedPage>> {
        let options = TextExtractOptions {
            collect_index,
            filter_watermarks: self.spec.filter_watermarks()
                || matches!(self.spec, TaskSpec::Info { .. }),
        };
        if let Some(bytes) = &self.decrypted {
            extractor.extract_memory_with_options(bytes.as_ref(), pages, options)
        } else {
            extractor.extract_with_options(&self.inputs[0], pages, options)
        }
    }
    fn probe(
        &self,
        extractor: &dyn TextExtractor,
        pages: Option<&[PageNumber]>,
        deep: bool,
    ) -> Result<DocumentProbeReport> {
        if let Some(bytes) = &self.decrypted {
            extractor.probe_memory(bytes.as_ref(), pages, deep)
        } else {
            extractor.probe(&self.inputs[0], pages, deep)
        }
    }
    fn extract_with_images(
        &self,
        extractor: &dyn TextExtractor,
        pages: &[PageNumber],
        options: &mdspdf_core::ImageExportOptions<'_>,
    ) -> Result<mdspdf_core::ExtractedDocument> {
        if let Some(bytes) = &self.decrypted {
            extractor.extract_memory_with_images(bytes.as_ref(), pages, options)
        } else {
            extractor.extract_with_images(&self.inputs[0], pages, options)
        }
    }
}

pub fn execute(path: &Path) -> Result<()> {
    let request: Request = serde_json::from_slice(&fs::read(path)?)?;
    match request {
        Request::Task(_) => anyhow::bail!("Task requires a structured response path"),
        Request::Check(config) => {
            let _ = mdspdf_core::apply_worker_sandbox();
            let code = QpdfEngine.check(&config)?;
            std::process::exit(code);
        }
        #[cfg(feature = "test-hooks")]
        Request::Sleep {
            milliseconds,
            pid_file,
            descendant,
        } => {
            if !descendant {
                let _ = mdspdf_core::apply_worker_sandbox();
            }
            run_sleep_hook(milliseconds, &pid_file, descendant)
        }
        #[cfg(feature = "test-hooks")]
        Request::Panic => panic!("injected worker panic"),
        #[cfg(feature = "test-hooks")]
        Request::ProbeIsolation { .. } => anyhow::bail!("ProbeIsolation requires a response path"),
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
            6 => ErrorCode::ResourceLimit,
            _ => ErrorCode::EngineFailed,
        };
        return Failure::from_code(code, qpdf.message.clone());
    }
    Failure::from_code(ErrorCode::EngineFailed, format!("{error:#}"))
}

#[cfg(feature = "test-hooks")]
fn probe_isolation(secret_env: &str, status: mdspdf_core::SandboxStatus) -> Value {
    let has_secret_env = std::env::var_os(secret_env).is_some();
    let spawn_blocked = std::env::current_exe()
        .ok()
        .map(|exe| {
            std::process::Command::new(exe)
                .arg("--version")
                .status()
                .is_err()
        })
        .unwrap_or(false);
    let network_blocked = std::net::TcpListener::bind("127.0.0.1:0").is_err();
    json!({
        "sandbox_applied": status == mdspdf_core::SandboxStatus::Applied,
        "has_secret_env": has_secret_env,
        "spawn_blocked": spawn_blocked,
        "network_blocked": network_blocked,
    })
}

pub fn respond(request: &Path, response: &Path) -> Result<()> {
    let _sandbox_status = mdspdf_core::apply_worker_sandbox();
    #[cfg(feature = "test-hooks")]
    if let Some(path) = std::env::var_os("MDSPDF_TEST_WORKER_READY") {
        fs::write(path, std::process::id().to_string())?;
    }
    #[cfg(feature = "test-hooks")]
    if let Ok(value) = std::env::var("MDSPDF_TEST_WORKER_SLEEP_MS")
        && let Ok(ms) = value.parse::<u64>()
    {
        std::thread::sleep(std::time::Duration::from_millis(ms));
    }
    #[cfg(feature = "test-hooks")]
    if std::env::var_os("MDSPDF_TEST_WORKER_CPP_EXCEPTION").is_some() {
        let err = engine_qpdf::inject_exception(false).unwrap_err();
        let outcome: Result<Value, Failure> = Err(error(err));
        fs::write(response, serde_json::to_vec(&outcome)?)?;
        return Ok(());
    }
    let outcome = std::panic::catch_unwind(|| -> Result<Value> {
        #[cfg(feature = "test-hooks")]
        if std::env::var_os("MDSPDF_TEST_WORKER_PANIC").is_some() {
            panic!("injected worker respond panic");
        }
        match serde_json::from_slice::<Request>(&fs::read(request)?)? {
            Request::Task(task) => perform(
                task,
                &QpdfEngine,
                &PdfiumEngine,
                request.parent().context("missing task directory")?,
            ),
            #[cfg(feature = "test-hooks")]
            Request::Panic => panic!("injected worker panic"),
            #[cfg(feature = "test-hooks")]
            Request::ProbeIsolation { secret_env } => {
                Ok(probe_isolation(&secret_env, _sandbox_status))
            }
            _ => anyhow::bail!("invalid worker request"),
        }
    });
    let outcome = match outcome {
        Ok(result) => result.map_err(error),
        Err(_) => Err(Failure::from_code(
            ErrorCode::InternalError,
            "worker process Rust panic",
        )),
    };
    fs::write(response, serde_json::to_vec(&outcome)?)?;
    Ok(())
}

fn perform(
    task: Task,
    pdf: &dyn PdfEngine,
    extractor: &dyn TextExtractor,
    workspace: &Path,
) -> Result<Value> {
    let password = if matches!(task.spec, TaskSpec::Encrypt { .. }) {
        None
    } else {
        task.password_file
            .as_deref()
            .map(Password::read)
            .transpose()?
    };
    let mut task = Job {
        task,
        workspace: workspace.to_owned(),
        password,
        decrypted: None,
    };
    if matches!(task.spec, TaskSpec::Search { .. }) {
        let mut report = json!({
            "schema_version": 1,
            "status": "ok",
            "operation": Operation::Search.as_str(),
            "outputs": [],
            "engines": {"qpdf": versions::QPDF_VERSION},
            "warnings": []
        });
        let mut warnings = Vec::new();
        explore::run_search(&task, pdf, extractor, &mut report, &mut warnings)?;
        report["warnings"] = json!(warnings);
        return Ok(report);
    }
    let strict = task.spec.operation().is_pdf_rewrite();
    let (inspections, mut warnings) = inspect_inputs(&task, pdf, strict)?;
    if task.spec.filter_watermarks()
        && let Some(stripped) = pdf.strip_watermarks_to_memory(task.source(0))?
    {
        task.decrypted = Some(stripped);
    } else if inspections[0].encrypted
        && matches!(
            task.spec,
            TaskSpec::Info { .. }
                | TaskSpec::ConvertPdf { .. }
                | TaskSpec::ExtractText { .. }
                | TaskSpec::Render { .. }
                | TaskSpec::Baseline
        )
    {
        task.decrypted = Some(pdf.decrypt_to_memory(task.source(0))?);
    }
    let mut report = json!({
        "schema_version": 1,
        "status": "ok",
        "operation": task.spec.operation().as_str(),
        "outputs": [],
        "engines": {"qpdf": versions::QPDF_VERSION},
        "warnings": []
    });
    enforce_signature_policy(&task, &inspections, &mut report, &mut warnings)?;
    dispatch(
        &task,
        &inspections,
        pdf,
        extractor,
        &mut report,
        &mut warnings,
    )?;
    if matches!(task.spec, TaskSpec::Merge) && inspections.iter().any(|i| i.encrypted) {
        warnings.push(json!({"code":"encryption_not_preserved"}));
    }
    if matches!(task.spec, TaskSpec::Split { .. }) {
        report["output_encrypted"] = json!(inspections[0].encrypted);
    }
    report["warnings"] = json!(warnings);
    Ok(report)
}

fn inspect_inputs(
    task: &Job,
    pdf: &dyn PdfEngine,
    strict: bool,
) -> Result<(Vec<PdfInspection>, Vec<Value>)> {
    let mut inspections = Vec::with_capacity(task.inputs.len());
    let mut warnings = Vec::new();
    for (i, _) in task.inputs.iter().enumerate() {
        let info = pdf.inspect(task.source(i), strict).map_err(|e| {
            if matches!(task.spec, TaskSpec::Encrypt { .. })
                && (e
                    .downcast_ref::<Failure>()
                    .is_some_and(|f| f.code == "password_required"))
            {
                Failure::from_code(
                    ErrorCode::InvalidArguments,
                    "input PDF is already encrypted; run decrypt before encrypt",
                )
            } else {
                error(e).with_details(json!({"input": task.originals[i]}))
            }
        })?;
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
    task: &Job,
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
        .map(|(i, _)| display_clean_path(&task.originals[i]))
        .collect::<Vec<_>>();
    if affected.is_empty() {
        return Ok(());
    }
    if !task.ignore_signatures {
        return Err(Failure::from_code(
            ErrorCode::SignedPdf,
            "input PDF contains digital signatures that may be invalidated by rewriting; inform the user and pass --ignore-signatures if approved",
        )
        .with_details(json!({"affected_inputs": affected}))
        .into());
    }
    warnings.push(json!({"code": "signatures_may_be_invalidated", "inputs": affected}));
    report["affected_inputs"] = json!(affected);
    Ok(())
}

fn dispatch(
    task: &Job,
    inspections: &[PdfInspection],
    pdf: &dyn PdfEngine,
    extractor: &dyn TextExtractor,
    report: &mut Value,
    warnings: &mut Vec<Value>,
) -> Result<()> {
    match task.spec.operation() {
        Operation::Info => explore::run_info(task, &inspections[0], extractor, report, warnings)?,
        Operation::Merge => run_merge(task, inspections, pdf, report)?,
        Operation::ExtractPages => run_extract_pages(task, &inspections[0], pdf, report)?,
        Operation::Split => run_split(task, &inspections[0], pdf, report)?,
        Operation::Rotate => run_rotate(task, &inspections[0], pdf, report)?,
        Operation::Optimize | Operation::Encrypt | Operation::Decrypt => {
            run_rewrite(task, &inspections[0], pdf, report, warnings)?
        }
        Operation::Convert | Operation::ExtractText => {
            run_convert(task, &inspections[0], extractor, report, warnings)?
        }
        Operation::Validate => run_validate(task, &inspections[0], pdf, report, warnings)?,
        Operation::ExtractImages => {
            let pages =
                PageSelection::parse(task.spec.pages(), inspections[0].pages, PageOrder::Set)?
                    .into_vec();
            let manifest = images::extract(
                task,
                pdf,
                &pages,
                task.output
                    .as_deref()
                    .context("missing image output directory")?,
                warnings,
            )?;
            report["images"] = manifest["images"].clone();
            report["skipped_images"] = manifest["skipped_images"].clone();
        }
        Operation::Baseline => run_baseline(task, extractor)?,
        Operation::Render => run_render(task, &inspections[0], report)?,
        _ => anyhow::bail!("unknown worker operation"),
    }
    Ok(())
}

fn run_render(task: &Job, info: &PdfInspection, report: &mut Value) -> Result<()> {
    let TaskSpec::Render {
        pages,
        format,
        dpi,
        directory,
        crop,
        rotation,
    } = &task.spec
    else {
        unreachable!("render dispatch requires a render task")
    };
    let pages = PageSelection::parse(pages.as_deref(), info.pages, PageOrder::Set)?;
    let output = task.output.as_deref().context("missing render output")?;
    let destination = if *directory {
        engine_pdfium::RenderDestination::Directory(output)
    } else {
        engine_pdfium::RenderDestination::File(output)
    };
    let rendered = PdfiumEngine.render(
        &task.inputs[0],
        task.decrypted.as_ref().map(AsRef::as_ref),
        pages.as_slice(),
        destination,
        engine_pdfium::RenderOptions {
            dpi: *dpi,
            format: *format,
            crop: *crop,
            rotation: *rotation,
        },
    )?;
    report["engines"]["pdfium"] = json!(versions::PDFIUM_VERSION);
    report["format"] = json!(format);
    report["dpi"] = json!(dpi);
    if let Some(crop) = crop {
        report["crop"] = json!(crop);
    }
    if let Some(rotation) = rotation {
        report["rotation"] = json!(rotation.degrees());
    }
    report["pages"] = json!(rendered);
    Ok(())
}
