use crate::{
    cli::{Args, Format, Route},
    worker::{Request, Task},
};
use mdspdf_core::{Deadline, DirectoryOutput, Failure, Output, ProcessError};
use serde_json::{Value, json};
use std::{
    ffi::OsString,
    fs::{self, File},
    io::{self, IsTerminal},
    path::{Path, PathBuf},
    time::Duration,
};

pub fn process_error(error: anyhow::Error) -> Failure {
    if error.chain().any(|e| {
        matches!(
            e.downcast_ref::<ProcessError>(),
            Some(ProcessError::Timeout)
        )
    }) {
        return Failure::new(6, "resource_limit", "任务超时，已终止子进程组");
    }
    Failure::new(5, "engine_failed", format!("{error:#}"))
}

pub fn input(path: &Path) -> Result<PathBuf, Failure> {
    let path = fs::canonicalize(path).map_err(|e| {
        Failure::new(
            2,
            "path_unreachable",
            format!("无法访问 {}：{e}", path.display()),
        )
    })?;
    if !path.is_file() {
        return Err(Failure::new(
            2,
            "path_unreachable",
            format!("输入须为文件：{}", path.display()),
        ));
    }
    File::open(&path).map_err(|e| Failure::new(2, "path_unreachable", e.to_string()))?;
    Ok(path)
}

pub fn discover(deadline: Deadline, raw: &[OsString]) -> Result<engine_pandoc::Pandoc, Failure> {
    engine_pandoc::Pandoc::discover(deadline).map_err(|error| {
        if let Some(dep) = error.downcast_ref::<engine_pandoc::DependencyError>() {
            Failure::new(8,dep.code,dep.message.clone()).with_details(json!({"dependency":{"name":"pandoc","minimum_version":"3.10","found_version":dep.found_version,"install_url":"https://pandoc.org/installing.html"},"suggestions":[raw.iter().map(|s|s.to_string_lossy()).collect::<Vec<_>>()]}))
        } else { process_error(error) }
    })
}

pub fn work(request: &Request, task: &Path, deadline: Deadline) -> Result<Value, Failure> {
    let file = task.join("request.json");
    let response = task.join("response.json");
    fs::write(
        &file,
        serde_json::to_vec(request)
            .map_err(|e| Failure::new(1, "internal_error", e.to_string()))?,
    )
    .map_err(|e| Failure::new(5, "output_write_failed", e.to_string()))?;
    let program =
        std::env::current_exe().map_err(|e| Failure::new(1, "internal_error", e.to_string()))?;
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
        eprint!("{log}");
    }
    serde_json::from_slice::<Result<Value, Failure>>(
        &fs::read(response).map_err(|e| Failure::new(5, "engine_failed", e.to_string()))?,
    )
    .map_err(|e| Failure::new(1, "internal_error", e.to_string()))?
}

pub fn execute(args: &Args, route: &Route, raw: &[OsString]) -> Result<Value, Failure> {
    if [
        "extract-text",
        "encrypt",
        "decrypt",
        "optimize",
        "extract-images",
    ]
    .contains(&route.operation.as_str())
    {
        return Err(Failure::new(2, "unsupported_option", "此操作按 M2 实施"));
    }
    if route.operation == "convert"
        && !matches!(
            (route.source, route.target),
            (
                Some(Format::Pdf),
                Some(Format::Gfm | Format::Markdown | Format::Html)
            ) | (Some(Format::Gfm | Format::Markdown), Some(Format::Docx))
        )
    {
        return Err(Failure::new(2, "unsupported_option", "此转换按 M2 实施"));
    }
    if args.reference_doc.is_some() && route.target != Some(Format::Docx) {
        return Err(Failure::new(
            2,
            "invalid_arguments",
            "--reference-doc 仅适用于 DOCX 输出",
        ));
    }
    let deadline = Deadline::after(Duration::from_secs(args.timeout_seconds));
    let task_dir =
        tempfile::tempdir().map_err(|e| Failure::new(5, "output_write_failed", e.to_string()))?;
    if route.operation == "doctor" {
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
    let to_stdout = args.output.as_deref() == Some(Path::new("-"))
        || route.operation == "convert" && args.output.is_none();
    let binary = ["merge", "extract-pages", "rotate"].contains(&route.operation.as_str())
        || route.target == Some(Format::Docx);
    if to_stdout && binary && io::stdout().is_terminal() {
        return Err(Failure::new(
            2,
            "binary_stdout_requires_redirect",
            "二进制输出须通过管道或文件重定向，或使用 -o FILE",
        ));
    }
    let file_output = if !to_stdout && route.operation != "split" {
        args.output
            .as_deref()
            .map(|path| prepare_file(path, &protected, args.force))
            .transpose()?
    } else {
        None
    };
    let dir_output = if route.operation == "split" {
        let path = args.output.as_ref().unwrap();
        Some(DirectoryOutput::prepare(path).map_err(|e| {
            Failure::new(
                2,
                if path.exists() {
                    "output_exists"
                } else {
                    "path_unreachable"
                },
                format!("{e:#}"),
            )
        })?)
    } else {
        None
    };
    let temporary_output = task_dir.path().join("artifact");
    let output = dir_output
        .as_ref()
        .map(DirectoryOutput::path)
        .or_else(|| file_output.as_ref().map(Output::path))
        .unwrap_or(&temporary_output);
    let needs_pandoc = route.operation == "convert" && route.target != Some(Format::Gfm);
    let pandoc = if needs_pandoc {
        Some(discover(deadline, raw)?)
    } else {
        None
    };
    let mut report;
    if route.operation == "convert" && route.source != Some(Format::Pdf) {
        let pandoc = pandoc.as_ref().unwrap();
        if args.resource_path.is_some() || route.source == Some(Format::Markdown) {
            let mut command = vec![
                inputs[0].as_os_str().to_owned(),
                format!("--from={}", route.source.unwrap().name()).into(),
                "--to=docx".into(),
                "--output".into(),
                output.as_os_str().to_owned(),
                "--resource-path".into(),
                args.resource_path
                    .clone()
                    .unwrap_or_else(|| inputs[0].parent().unwrap().as_os_str().to_owned()),
            ];
            if let Some(reference) = &reference {
                command.extend([
                    OsString::from("--reference-doc"),
                    reference.as_os_str().to_owned(),
                ]);
            }
            mdspdf_core::run(pandoc.executable(), &command, deadline)
                .map_err(|e| process_error(e.into()))?;
        } else {
            pandoc
                .to_docx(&inputs[0], output, reference.as_deref(), deadline)
                .map_err(process_error)?;
        }
        verify_docx(output)?;
        report = json!({"schema_version":1,"status":"ok","operation":"convert","outputs":[],"engines":{"pandoc":pandoc.version()},"warnings":[]});
    } else {
        let mut snapshots = Vec::with_capacity(inputs.len());
        for (i, path) in inputs.iter().enumerate() {
            let snapshot = task_dir.path().join(format!("input-{i}.pdf"));
            fs::copy(path, &snapshot)
                .map_err(|e| Failure::new(2, "path_unreachable", e.to_string()))?;
            snapshots.push(snapshot);
        }
        let extracted = task_dir.path().join("extracted.md");
        let worker_output = if route.operation == "convert" && needs_pandoc {
            &extracted
        } else {
            output
        };
        report = work(
            &Request::Task(Task {
                operation: route.operation.clone(),
                inputs: snapshots,
                originals: inputs.clone(),
                output: Some(worker_output.to_owned()),
                pages: args.pages.clone(),
                every: args.every.unwrap_or(1),
                degrees: args.degrees.unwrap_or(90),
                ignore_signatures: args.ignore_signatures,
                allow_partial: args.allow_partial,
            }),
            task_dir.path(),
            deadline,
        )?;
        if let Some(pandoc) = &pandoc {
            pandoc
                .convert(
                    &extracted,
                    output,
                    "gfm",
                    route.target.unwrap().name(),
                    deadline,
                )
                .map_err(process_error)?;
            report["engines"]["pandoc"] = json!(pandoc.version());
        }
    }
    if deadline.expired() {
        return Err(Failure::new(6, "resource_limit", "任务超时，未提交产物"));
    }
    if let Some(staged) = file_output {
        let bytes = fs::metadata(staged.path())
            .map_err(|e| Failure::new(5, "output_write_failed", e.to_string()))?
            .len();
        let path = staged
            .commit()
            .map_err(|e| Failure::new(5, "output_write_failed", format!("{e:#}")))?;
        report["outputs"] = json!([path]);
        report["output_bytes"] = json!(bytes);
    } else if let Some(staged) = dir_output {
        let path = staged
            .commit()
            .map_err(|e| Failure::new(5, "output_write_failed", format!("{e:#}")))?;
        report["outputs"] = json!(
            report["parts"]
                .as_array()
                .unwrap()
                .iter()
                .map(|p| path.join(p["file"].as_str().unwrap()))
                .collect::<Vec<_>>()
        );
    } else if to_stdout {
        let mut file = File::open(output)
            .map_err(|e| Failure::new(5, "output_write_failed", e.to_string()))?;
        io::copy(&mut file, &mut io::stdout().lock())
            .map_err(|e| Failure::new(5, "output_write_failed", e.to_string()))?;
    }
    Ok(report)
}

fn prepare_file(path: &Path, inputs: &[PathBuf], force: bool) -> Result<Output, Failure> {
    if path.exists() && !force {
        return Err(Failure::new(
            2,
            "output_exists",
            format!("目标已存在：{}", path.display()),
        ));
    }
    Output::prepare_with_force(path, inputs, force)
        .map_err(|e| Failure::new(2, "path_unreachable", format!("{e:#}")))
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
    check().map_err(|e| Failure::new(5, "engine_failed", format!("{e:#}")))
}

fn doctor(task: &Path, deadline: Deadline, raw: &[OsString]) -> Result<Value, Failure> {
    let sample = task.join("sample.pdf");
    fs::write(&sample, include_bytes!("../../../assets/probe.pdf"))
        .map_err(|e| Failure::new(5, "output_write_failed", e.to_string()))?;
    let report = work(
        &Request::Task(Task {
            operation: "info".into(),
            inputs: vec![sample.clone()],
            originals: vec![sample],
            output: None,
            pages: None,
            every: 1,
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
                .map_err(|e| Failure::new(5, "output_write_failed", e.to_string()))?;
            pandoc
                .to_docx(&md, &docx, None, deadline)
                .map_err(process_error)?;
            verify_docx(&docx)?;
            json!({"available":true,"path":pandoc.executable(),"version":pandoc.version()})
        }
        Err(error) if error.exit == 8 => {
            json!({"available":false,"error":error.report(Some("doctor"))})
        }
        Err(error) => return Err(error),
    };
    Ok(
        json!({"schema_version":1,"status":"ok","operation":"doctor","outputs":[],"pdf_operations":{"available":pdf_ok,"engines":report["engines"]},"document_conversion":pandoc,"warnings":[]}),
    )
}
