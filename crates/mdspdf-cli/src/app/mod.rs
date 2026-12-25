mod bridge;
mod document;
mod docx;
mod pdf;
mod staging;
use crate::{
    cli::{Args, Route},
    worker::{PdfTarget, Request, Task, TaskSpec},
};
use bridge::*;
use document::*;
use docx::*;
use mdspdf_core::{
    Budget, ConvertRequest, DirectoryOutput, DocumentConverter, ErrorCode, Failure, Format,
    Operation, Output, OutputError, ProcessError, Rotation, SplitChunkSize, TimeoutSeconds,
    console, display_clean_path, versions,
};
use pdf::run_pdf_pipeline;
use serde_json::{Value, json};
use staging::*;
use std::{
    ffi::OsString,
    fs::{self, File},
    io::{self, IsTerminal},
    path::{Path, PathBuf},
};

pub fn process_error(error: anyhow::Error) -> Failure {
    for cause in error.chain() {
        match cause.downcast_ref::<ProcessError>() {
            Some(ProcessError::Interrupted) => {
                return Failure::from_code(
                    ErrorCode::Interrupted,
                    "task cancelled; no output was committed",
                );
            }
            Some(ProcessError::Timeout) => {
                return Failure::from_code(
                    ErrorCode::ResourceLimit,
                    "task timed out; child process group terminated",
                );
            }
            Some(ProcessError::OutputLimit) => {
                return Failure::from_code(
                    ErrorCode::ResourceLimit,
                    "child process log exceeded size limit; child process group terminated",
                );
            }
            _ => {}
        }
    }
    Failure::from_code(ErrorCode::EngineFailed, format!("{error:#}"))
}

pub fn input(path: &Path) -> Result<PathBuf, Failure> {
    let path = fs::canonicalize(path).map_err(|e| {
        Failure::from_code(
            ErrorCode::PathUnreachable,
            format!("cannot access {}: {e}", display_clean_path(path)),
        )
    })?;
    if !path.is_file() {
        return Err(Failure::from_code(
            ErrorCode::PathUnreachable,
            format!("input must be a file: {}", display_clean_path(&path)),
        ));
    }
    File::open(&path).map_err(|e| Failure::from_code(ErrorCode::PathUnreachable, e.to_string()))?;
    Ok(path)
}

pub fn discover(deadline: Budget, raw: &[OsString]) -> Result<engine_pandoc::Pandoc, Failure> {
    engine_pandoc::Pandoc::discover(deadline).map_err(|error| {
        if let Some(dep) = error.downcast_ref::<engine_pandoc::DependencyError>() {
            let code = if dep.code == "dependency_missing" {
                ErrorCode::DependencyMissing
            } else {
                ErrorCode::DependencyIncompatible
            };
            let retry = raw
                .iter()
                .map(|s| s.to_string_lossy().into_owned())
                .collect::<Vec<_>>();
            Failure::from_code(code, dep.message.clone()).with_details(json!({
                "dependency": {
                    "name": "pandoc",
                    "minimum_version": versions::PANDOC_MIN_VERSION,
                    "found_version": dep.found_version,
                    "install_url": versions::PANDOC_INSTALL_URL
                },
                "suggestions": [retry]
            }))
        } else {
            process_error(error)
        }
    })
}

pub fn worker_policy() -> mdspdf_core::WorkerPolicy {
    #[cfg(feature = "test-hooks")]
    {
        mdspdf_core::WorkerPolicy::with_test_env()
    }
    #[cfg(not(feature = "test-hooks"))]
    {
        mdspdf_core::WorkerPolicy::strict()
    }
}

pub fn work(request: &Request, task: &Path, deadline: Budget) -> Result<Value, Failure> {
    let file = task.join("request.json");
    let response = task.join("response.json");
    let payload = serde_json::to_vec(request)
        .map_err(|e| Failure::from_code(ErrorCode::InternalError, e.to_string()))?;
    fs::write(&file, payload)
        .map_err(|e| Failure::from_code(ErrorCode::OutputWriteFailed, e.to_string()))?;
    #[cfg(feature = "test-hooks")]
    if let Some(path) = std::env::var_os("MDSPDF_TEST_REQUEST_COPY") {
        fs::copy(&file, path).map_err(|e| process_error(e.into()))?;
    }
    let program = std::env::current_exe()
        .map_err(|e| Failure::from_code(ErrorCode::InternalError, e.to_string()))?;
    let log = mdspdf_core::run_worker(
        &program,
        &[
            "__worker".into(),
            file.into_os_string(),
            response.as_os_str().to_owned(),
        ],
        deadline,
        worker_policy(),
    )
    .map_err(|e| process_error(e.into()))?;
    if !log.trim().is_empty() {
        let _ = console::write_stderr_text(&log);
    }
    let bytes = fs::read(response)
        .map_err(|e| Failure::from_code(ErrorCode::EngineFailed, e.to_string()))?;
    serde_json::from_slice::<Result<Value, Failure>>(&bytes)
        .map_err(|e| Failure::from_code(ErrorCode::InternalError, e.to_string()))?
}

pub fn execute(args: &Args, route: &Route, raw: &[OsString]) -> Result<Value, Failure> {
    validate_scope(args, route)?;
    let timeout = TimeoutSeconds::new(args.timeout_seconds)?;
    let deadline = Budget::after(timeout.as_duration());
    let task_dir = mdspdf_core::create_task_dir()
        .map_err(|e| Failure::from_code(ErrorCode::OutputWriteFailed, e.to_string()))?;
    if route.operation == Operation::Doctor {
        return doctor(task_dir.path(), deadline, raw);
    }
    let inputs = args
        .inputs
        .iter()
        .map(|p| input(p))
        .collect::<Result<Vec<_>, _>>()?;
    let reference = args.reference_doc.as_deref().map(input).transpose()?;
    let mut protected = inputs.clone();
    protected.extend(reference.iter().cloned());
    for password in [
        &args.password_file,
        &args.user_password_file,
        &args.owner_password_file,
    ]
    .into_iter()
    .flatten()
    {
        protected.push(input(password)?);
    }
    let staged = prepare_staged_output(args, route, &protected, task_dir.path())?;
    let needs_pandoc = route.operation == Operation::Convert
        && !matches!(
            (route.source, route.target),
            (Some(Format::Pdf), Some(Format::Gfm | Format::Txt))
        );
    let pandoc = if needs_pandoc {
        Some(discover(deadline, raw)?)
    } else {
        None
    };
    let mut report = if route.operation == Operation::Convert && route.source != Some(Format::Pdf) {
        let converter = pandoc.as_ref().ok_or_else(|| {
            Failure::from_code(ErrorCode::InternalError, "missing Pandoc instance")
        })?;
        run_document_convert(
            args,
            route,
            &inputs[0],
            staged.work_path(),
            reference.as_deref(),
            converter,
            deadline,
        )?
    } else {
        run_pdf_pipeline(
            args,
            route,
            &inputs,
            &staged,
            task_dir.path(),
            pandoc.as_ref().map(|p| p as &dyn DocumentConverter),
            deadline,
        )?
    };
    deadline.check().map_err(|e| process_error(e.into()))?;
    commit_output(staged, task_dir.path(), &mut report)?;
    Ok(report)
}

fn validate_scope(args: &Args, route: &Route) -> Result<(), Failure> {
    if args.docx_template.is_some() && route.source != Some(Format::Pdf) {
        return Err(Failure::from_code(
            ErrorCode::InvalidArguments,
            "--docx-template is only supported for PDF to DOCX conversion",
        ));
    }
    if (args.reference_doc.is_some() || args.docx_template.is_some())
        && route.target != Some(Format::Docx)
    {
        return Err(Failure::from_code(
            ErrorCode::InvalidArguments,
            "--reference-doc is only applicable to DOCX output",
        ));
    }
    Ok(())
}

fn doctor(task: &Path, deadline: Budget, raw: &[OsString]) -> Result<Value, Failure> {
    let sample = task.join("sample.pdf");
    fs::write(&sample, include_bytes!("../../../../assets/probe.pdf"))
        .map_err(|e| Failure::from_code(ErrorCode::OutputWriteFailed, e.to_string()))?;
    let report = work(
        &Request::Task(Task {
            spec: TaskSpec::Info,
            inputs: vec![sample.clone()],
            originals: vec![sample],
            output: None,
            password_file: None,
            ignore_signatures: false,
        }),
        task,
        deadline,
    )?;
    let pdf_ok = report["pages"] == 1
        && report["pages_needing_ocr"]
            .as_array()
            .is_some_and(|p| p.is_empty())
        && report["engines"]["pdfium"].as_str() == Some(versions::PDFIUM_VERSION)
        && report["engines"]["opendataloader-rs"].as_str()
            == Some(versions::OPENDATALOADER_RS_VERSION);
    let pandoc = match discover(deadline, raw) {
        Ok(pandoc) => {
            let md = task.join("probe.md");
            let docx = task.join("probe.docx");
            fs::write(&md, "# mdspdf\n\nprobe")
                .map_err(|e| Failure::from_code(ErrorCode::OutputWriteFailed, e.to_string()))?;
            pandoc
                .convert(
                    &ConvertRequest {
                        input: &md,
                        output: &docx,
                        from: Format::Gfm.name(),
                        to: Format::Docx.name(),
                        resource_path: None,
                        reference_doc: None,
                        title: Some("mdspdf"),
                    },
                    deadline,
                )
                .map_err(process_error)?;
            verify_docx(&docx)?;
            json!({"available": true, "path": display_clean_path(pandoc.executable()), "version": pandoc.version()})
        }
        Err(error) if error.exit == 8 => {
            json!({"available": false, "error": error.report(Some(Operation::Doctor.as_str()))})
        }
        Err(error) => return Err(error),
    };
    Ok(json!({
        "schema_version": 1,
        "status": "ok",
        "operation": Operation::Doctor.as_str(),
        "outputs": [],
        "pdf_operations": {
            "available": pdf_ok,
            "engines": report["engines"],
            "pdfium": {
                "available": pdf_ok,
                "static": true,
                "version": versions::PDFIUM_VERSION
            },
            "layout_engine": {
                "name": "opendataloader-rs",
                "available": pdf_ok,
                "version": versions::OPENDATALOADER_RS_VERSION
            }
        },
        "document_conversion": pandoc,
        "warnings": []
    }))
}

fn task_spec(
    args: &Args,
    route: &Route,
    assets_dir_name: Option<&str>,
) -> Result<TaskSpec, Failure> {
    Ok(match route.operation {
        Operation::Info => TaskSpec::Info,
        Operation::Validate => TaskSpec::Validate,
        Operation::Merge => TaskSpec::Merge,
        Operation::ExtractPages => TaskSpec::ExtractPages {
            pages: args.pages.clone().unwrap_or_default(),
        },
        Operation::Split => TaskSpec::Split {
            every: SplitChunkSize::try_from(args.every.unwrap_or(1))
                .map_err(|m| Failure::from_code(ErrorCode::InvalidArguments, m))?,
        },
        Operation::Rotate => TaskSpec::Rotate {
            rotation: Rotation::new(args.degrees.unwrap_or(90))?,
            pages: args.pages.clone(),
        },
        Operation::Convert => TaskSpec::ConvertPdf {
            pages: args.pages.clone(),
            allow_partial: args.allow_partial,
            no_images: args.no_images,
            keep_watermarks: args.keep_watermarks,
            page_markers: args.page_markers,
            json_index: args.json && matches!(route.target, Some(Format::Gfm | Format::Markdown)),
            target: match route.target {
                Some(Format::Docx) => PdfTarget::Docx,
                Some(Format::Html) => PdfTarget::Html,
                Some(Format::Txt) => PdfTarget::Text,
                _ => PdfTarget::Gfm {
                    assets_dir: assets_dir_name.map(str::to_owned),
                },
            },
        },
        Operation::Baseline => TaskSpec::Baseline,
        Operation::ExtractImages => TaskSpec::ExtractImages {
            pages: args.pages.clone(),
        },
        Operation::Render => {
            let render = route.render.expect("render output already resolved");
            TaskSpec::Render {
                pages: args.pages.clone(),
                format: render.format,
                dpi: render.dpi,
                directory: render.directory,
            }
        }
        Operation::ExtractText => TaskSpec::ExtractText {
            pages: args.pages.clone(),
            allow_partial: args.allow_partial,
            keep_watermarks: args.keep_watermarks,
            page_markers: args.page_markers,
            json_index: args.json,
        },
        Operation::Optimize => TaskSpec::Optimize,
        Operation::Decrypt => TaskSpec::Decrypt,
        Operation::Encrypt => {
            let user = args.encrypt_user_password_file().cloned();
            let owner = args
                .owner_password_file
                .as_ref()
                .or(user.as_ref())
                .cloned()
                .expect("password arguments already validated");
            TaskSpec::Encrypt { user, owner }
        }
        _ => {
            return Err(Failure::from_code(
                ErrorCode::UnsupportedOption,
                "this command does not use the PDF worker process",
            ));
        }
    })
}
