mod document;
mod docx;
mod staging;
use crate::{
    cli::{Args, Route},
    worker::{PdfTarget, Request, Task, TaskSpec},
};
use document::*;
use docx::*;
use mdspdf_core::{
    Budget, ConvertRequest, DirectoryOutput, DocumentConverter, ErrorCode, Failure, Format,
    Operation, Output, OutputError, ProcessError, Rotation, SplitChunkSize, TimeoutSeconds,
    console, versions,
};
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
                return Failure::from_code(ErrorCode::Interrupted, "任务已取消，未提交产物");
            }
            Some(ProcessError::Timeout) => {
                return Failure::from_code(ErrorCode::ResourceLimit, "任务超时，已终止子进程组");
            }
            Some(ProcessError::OutputLimit) => {
                return Failure::from_code(
                    ErrorCode::ResourceLimit,
                    "子进程日志超过大小上限，已终止子进程组",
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
            format!("无法访问 {}：{e}", path.display()),
        )
    })?;
    if !path.is_file() {
        return Err(Failure::from_code(
            ErrorCode::PathUnreachable,
            format!("输入须为文件：{}", path.display()),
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

pub fn work(request: &Request, task: &Path, deadline: Budget) -> Result<Value, Failure> {
    let file = task.join("request.json");
    let response = task.join("response.json");
    let payload = serde_json::to_vec(request)
        .map_err(|e| Failure::from_code(ErrorCode::InternalError, e.to_string()))?;
    fs::write(&file, payload)
        .map_err(|e| Failure::from_code(ErrorCode::OutputWriteFailed, e.to_string()))?;
    let program = std::env::current_exe()
        .map_err(|e| Failure::from_code(ErrorCode::InternalError, e.to_string()))?;
    let log = mdspdf_core::run(
        &program,
        &[
            "__worker".into(),
            file.into_os_string(),
            response.as_os_str().to_owned(),
        ],
        deadline,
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
    let task_dir = tempfile::tempdir()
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
    for password in [&args.password_file, &args.owner_password_file]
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
        let converter = pandoc
            .as_ref()
            .ok_or_else(|| Failure::from_code(ErrorCode::InternalError, "缺少 Pandoc 实例"))?;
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
            staged.work_path(),
            task_dir.path(),
            pandoc.as_ref().map(|p| p as &dyn DocumentConverter),
            deadline,
        )?
    };
    deadline.check().map_err(|e| process_error(e.into()))?;
    commit_output(staged, &mut report)?;
    Ok(report)
}

fn validate_scope(args: &Args, route: &Route) -> Result<(), Failure> {
    if (args.reference_doc.is_some() || args.docx_template.is_some())
        && route.target != Some(Format::Docx)
    {
        return Err(Failure::from_code(
            ErrorCode::InvalidArguments,
            "--reference-doc 仅适用于 DOCX 输出",
        ));
    }
    Ok(())
}

fn run_pdf_pipeline(
    args: &Args,
    route: &Route,
    inputs: &[PathBuf],
    output: &Path,
    task_dir: &Path,
    pandoc: Option<&dyn DocumentConverter>,
    deadline: Budget,
) -> Result<Value, Failure> {
    let worker_inputs = if route.operation.is_pdf_rewrite() {
        snapshot_inputs(inputs, task_dir)?
    } else {
        inputs.to_vec()
    };
    let extracted = task_dir.join("extracted.md");
    let worker_output = if route.operation == Operation::Convert && pandoc.is_some() {
        &extracted
    } else {
        output
    };
    let mut report = work(
        &Request::Task(Task {
            spec: task_spec(args, route)?,
            inputs: worker_inputs,
            originals: inputs.to_vec(),
            output: Some(worker_output.to_owned()),
            password_file: args.password_file.clone(),
            ignore_signatures: args.ignore_signatures,
        }),
        task_dir,
        deadline,
    )?;
    if let Some(pandoc) = pandoc {
        let to = route
            .target
            .ok_or_else(|| Failure::from_code(ErrorCode::InternalError, "缺少目标格式"))?
            .name();
        let reference = if route.target == Some(Format::Docx) {
            let (path, label) = docx::reference(args, &extracted, task_dir)?;
            report["template"] = json!(label);
            Some(path)
        } else {
            None
        };
        let resource_paths = std::env::join_paths(
            std::iter::once(task_dir.to_owned())
                .chain(args.resource_path.iter().flat_map(std::env::split_paths)),
        )
        .map_err(|e| Failure::from_code(ErrorCode::InvalidArguments, e.to_string()))?;
        pandoc
            .convert(
                &ConvertRequest {
                    input: &extracted,
                    output,
                    from: Format::Gfm.name(),
                    to,
                    resource_path: Some(&resource_paths),
                    reference_doc: reference.as_deref(),
                    title: inputs
                        .first()
                        .and_then(|p| p.file_stem())
                        .and_then(|s| s.to_str()),
                },
                deadline,
            )
            .map_err(process_error)?;
        verify_artifact(output, route.target.expect("已校验目标格式"))?;
        if route.target == Some(Format::Docx) {
            verify_media(output, report["images"]["embedded"].as_u64().unwrap_or(0))?;
        }
        report["engines"]["pandoc"] = json!(pandoc.version());
    }
    Ok(report)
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
            .is_some_and(|p| p.is_empty());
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
            json!({"available": true, "path": pandoc.executable(), "version": pandoc.version()})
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
        "pdf_operations": {"available": pdf_ok, "engines": report["engines"]},
        "document_conversion": pandoc,
        "warnings": []
    }))
}

fn task_spec(args: &Args, route: &Route) -> Result<TaskSpec, Failure> {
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
            target: match route.target {
                Some(Format::Docx) => PdfTarget::Docx,
                Some(Format::Txt) => PdfTarget::Text,
                _ => PdfTarget::Gfm,
            },
        },
        Operation::Baseline => TaskSpec::Baseline,
        Operation::ExtractImages => TaskSpec::ExtractImages {
            pages: args.pages.clone(),
        },
        Operation::ExtractText => TaskSpec::ExtractText {
            pages: args.pages.clone(),
            allow_partial: args.allow_partial,
        },
        Operation::Optimize => TaskSpec::Optimize,
        Operation::Decrypt => TaskSpec::Decrypt,
        Operation::Encrypt => TaskSpec::Encrypt {
            user: args.password_file.clone(),
            owner: args
                .owner_password_file
                .as_ref()
                .or(args.password_file.as_ref())
                .cloned()
                .expect("已校验密码参数"),
        },
        _ => {
            return Err(Failure::from_code(
                ErrorCode::UnsupportedOption,
                "此操作按 M2 实施",
            ));
        }
    })
}
