use crate::{
    cli::{Args, Route},
    worker::{Request, Task},
};
use mdspdf_core::{
    ConvertRequest, Deadline, DirectoryOutput, DocumentConverter, ErrorCode, Failure, Format,
    Operation, Output, OutputError, ProcessError, SplitChunkSize, TimeoutSeconds, console,
    versions,
};
use serde_json::{Value, json};
use std::{
    ffi::OsString,
    fs::{self, File},
    io::{self, IsTerminal},
    path::{Path, PathBuf},
};

pub fn process_error(error: anyhow::Error) -> Failure {
    for cause in error.chain() {
        match cause.downcast_ref::<ProcessError>() {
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

pub fn discover(deadline: Deadline, raw: &[OsString]) -> Result<engine_pandoc::Pandoc, Failure> {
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

pub fn work(request: &Request, task: &Path, deadline: Deadline) -> Result<Value, Failure> {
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

struct StagedOutput {
    file: Option<Output>,
    dir: Option<DirectoryOutput>,
    temp_path: PathBuf,
    to_stdout: bool,
}

impl StagedOutput {
    fn work_path(&self) -> &Path {
        self.dir
            .as_ref()
            .map(DirectoryOutput::path)
            .or_else(|| self.file.as_ref().map(Output::path))
            .unwrap_or(&self.temp_path)
    }
}

pub fn execute(args: &Args, route: &Route, raw: &[OsString]) -> Result<Value, Failure> {
    validate_m1_scope(args, route)?;
    let timeout = TimeoutSeconds::new(args.timeout_seconds)?;
    let deadline = Deadline::after(timeout.as_duration());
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
    let staged = prepare_staged_output(args, route, &protected, task_dir.path())?;
    let needs_pandoc = route.operation == Operation::Convert && route.target != Some(Format::Gfm);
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
    if deadline.expired() {
        return Err(Failure::from_code(
            ErrorCode::ResourceLimit,
            "任务超时，未提交产物",
        ));
    }
    commit_output(staged, &mut report)?;
    Ok(report)
}

fn validate_m1_scope(args: &Args, route: &Route) -> Result<(), Failure> {
    if route.operation.is_m2_planned() {
        return Err(Failure::from_code(
            ErrorCode::UnsupportedOption,
            "此操作按 M2 实施",
        ));
    }
    if route.operation == Operation::Convert
        && !matches!(
            (route.source, route.target),
            (
                Some(Format::Pdf),
                Some(Format::Gfm | Format::Markdown | Format::Html)
            ) | (Some(Format::Gfm | Format::Markdown), Some(Format::Docx))
        )
    {
        return Err(Failure::from_code(
            ErrorCode::UnsupportedOption,
            "此转换按 M2 实施",
        ));
    }
    if args.reference_doc.is_some() && route.target != Some(Format::Docx) {
        return Err(Failure::from_code(
            ErrorCode::InvalidArguments,
            "--reference-doc 仅适用于 DOCX 输出",
        ));
    }
    Ok(())
}

fn prepare_staged_output(
    args: &Args,
    route: &Route,
    protected: &[PathBuf],
    task_dir: &Path,
) -> Result<StagedOutput, Failure> {
    let to_stdout = args.output.as_deref() == Some(Path::new("-"))
        || route.operation == Operation::Convert && args.output.is_none();
    let binary = route.operation.is_pdf_file_output() || route.target == Some(Format::Docx);
    if to_stdout && binary && io::stdout().is_terminal() {
        return Err(Failure::from_code(
            ErrorCode::BinaryStdoutRequiresRedirect,
            "二进制输出须通过管道或文件重定向，或使用 -o FILE",
        ));
    }
    let file = if !to_stdout && route.operation != Operation::Split {
        args.output
            .as_deref()
            .map(|path| prepare_file(path, protected, args.force))
            .transpose()?
    } else {
        None
    };
    let dir = if route.operation == Operation::Split {
        let path = args
            .output
            .as_deref()
            .ok_or_else(|| Failure::from_code(ErrorCode::InvalidArguments, "缺少输出目录"))?;
        Some(DirectoryOutput::prepare(path).map_err(map_prepare_error)?)
    } else {
        None
    };
    Ok(StagedOutput {
        file,
        dir,
        temp_path: task_dir.join("artifact"),
        to_stdout,
    })
}

fn run_document_convert(
    args: &Args,
    route: &Route,
    input: &Path,
    output: &Path,
    reference: Option<&Path>,
    pandoc: &dyn DocumentConverter,
    deadline: Deadline,
) -> Result<Value, Failure> {
    let from = route
        .source
        .ok_or_else(|| Failure::from_code(ErrorCode::InternalError, "缺少源格式"))?
        .name();
    pandoc
        .convert(
            &ConvertRequest {
                input,
                output,
                from,
                to: Format::Docx.name(),
                resource_path: args.resource_path.as_ref(),
                reference_doc: reference,
            },
            deadline,
        )
        .map_err(process_error)?;
    verify_docx(output)?;
    Ok(json!({
        "schema_version": 1,
        "status": "ok",
        "operation": Operation::Convert.as_str(),
        "outputs": [],
        "engines": {"pandoc": pandoc.version()},
        "warnings": []
    }))
}

fn run_pdf_pipeline(
    args: &Args,
    route: &Route,
    inputs: &[PathBuf],
    output: &Path,
    task_dir: &Path,
    pandoc: Option<&dyn DocumentConverter>,
    deadline: Deadline,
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
    let every = match args.every {
        Some(n) => SplitChunkSize::try_from(n)
            .map_err(|msg| Failure::from_code(ErrorCode::InvalidArguments, msg))?,
        None => SplitChunkSize::one(),
    };
    let mut report = work(
        &Request::Task(Task {
            operation: route.operation,
            inputs: worker_inputs,
            originals: inputs.to_vec(),
            output: Some(worker_output.to_owned()),
            pages: args.pages.clone(),
            every,
            degrees: args.degrees.unwrap_or(90),
            ignore_signatures: args.ignore_signatures,
            allow_partial: args.allow_partial,
        }),
        task_dir,
        deadline,
    )?;
    if let Some(pandoc) = pandoc {
        let to = route
            .target
            .ok_or_else(|| Failure::from_code(ErrorCode::InternalError, "缺少目标格式"))?
            .name();
        pandoc
            .convert(
                &ConvertRequest {
                    input: &extracted,
                    output,
                    from: Format::Gfm.name(),
                    to,
                    resource_path: args.resource_path.as_ref(),
                    reference_doc: None,
                },
                deadline,
            )
            .map_err(process_error)?;
        report["engines"]["pandoc"] = json!(pandoc.version());
    }
    Ok(report)
}

fn snapshot_inputs(inputs: &[PathBuf], task_dir: &Path) -> Result<Vec<PathBuf>, Failure> {
    let mut snapshots = Vec::with_capacity(inputs.len());
    for (i, path) in inputs.iter().enumerate() {
        let snapshot = task_dir.join(format!("input-{i}.pdf"));
        fs::copy(path, &snapshot)
            .map_err(|e| Failure::from_code(ErrorCode::PathUnreachable, e.to_string()))?;
        snapshots.push(snapshot);
    }
    Ok(snapshots)
}

fn commit_output(staged: StagedOutput, report: &mut Value) -> Result<(), Failure> {
    if let Some(file_output) = staged.file {
        let bytes = fs::metadata(file_output.path())
            .map_err(|e| Failure::from_code(ErrorCode::OutputWriteFailed, e.to_string()))?
            .len();
        let path = file_output.commit().map_err(map_commit_error)?;
        report["outputs"] = json!([path]);
        report["output_bytes"] = json!(bytes);
    } else if let Some(dir_output) = staged.dir {
        let path = dir_output.commit().map_err(map_commit_error)?;
        let parts = report["parts"]
            .as_array()
            .ok_or_else(|| Failure::from_code(ErrorCode::InternalError, "缺少拆分产物清单"))?;
        let mut outputs = Vec::with_capacity(parts.len());
        for part in parts {
            let name = part["file"]
                .as_str()
                .ok_or_else(|| Failure::from_code(ErrorCode::InternalError, "拆分产物名无效"))?;
            outputs.push(path.join(name));
        }
        report["outputs"] = json!(outputs);
    } else if staged.to_stdout {
        let mut file = File::open(&staged.temp_path)
            .map_err(|e| Failure::from_code(ErrorCode::OutputWriteFailed, e.to_string()))?;
        io::copy(&mut file, &mut io::stdout().lock())
            .map_err(|e| Failure::from_code(ErrorCode::OutputWriteFailed, e.to_string()))?;
    }
    Ok(())
}

fn prepare_file(path: &Path, inputs: &[PathBuf], force: bool) -> Result<Output, Failure> {
    Output::prepare_with_force(path, inputs, force).map_err(map_prepare_error)
}

fn map_prepare_error(err: OutputError) -> Failure {
    match err {
        OutputError::OutputExists(_) => {
            Failure::from_code(ErrorCode::OutputExists, err.to_string())
        }
        OutputError::SameAsInput | OutputError::InvalidDestination(_) => {
            Failure::from_code(ErrorCode::InvalidArguments, err.to_string())
        }
        OutputError::OutputTooLarge(_) => {
            Failure::from_code(ErrorCode::ResourceLimit, err.to_string())
        }
        OutputError::EmptyOutput => Failure::from_code(ErrorCode::EngineFailed, err.to_string()),
        OutputError::Io(_) => Failure::from_code(ErrorCode::PathUnreachable, err.to_string()),
    }
}

fn map_commit_error(err: OutputError) -> Failure {
    match err {
        OutputError::OutputTooLarge(_) => {
            Failure::from_code(ErrorCode::ResourceLimit, err.to_string())
        }
        OutputError::EmptyOutput => Failure::from_code(ErrorCode::EngineFailed, err.to_string()),
        _ => Failure::from_code(ErrorCode::OutputWriteFailed, err.to_string()),
    }
}

fn verify_docx(path: &Path) -> Result<(), Failure> {
    let check = || -> anyhow::Result<()> {
        let mut archive = zip::ZipArchive::new(File::open(path)?)?;
        for entry in [
            "[Content_Types].xml",
            "word/document.xml",
            "word/_rels/document.xml.rels",
        ] {
            anyhow::ensure!(
                archive.by_name(entry)?.size() > 0,
                "DOCX 缺少必要条目：{entry}"
            );
        }
        Ok(())
    };
    check().map_err(|e| Failure::from_code(ErrorCode::EngineFailed, format!("{e:#}")))
}

fn doctor(task: &Path, deadline: Deadline, raw: &[OsString]) -> Result<Value, Failure> {
    let sample = task.join("sample.pdf");
    fs::write(&sample, include_bytes!("../../../assets/probe.pdf"))
        .map_err(|e| Failure::from_code(ErrorCode::OutputWriteFailed, e.to_string()))?;
    let report = work(
        &Request::Task(Task {
            operation: Operation::Info,
            inputs: vec![sample.clone()],
            originals: vec![sample],
            output: None,
            pages: None,
            every: SplitChunkSize::one(),
            degrees: 90,
            ignore_signatures: false,
            allow_partial: false,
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
