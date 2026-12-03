use super::*;

pub(super) struct StagedOutput {
    pub(super) file: Option<Output>,
    pub(super) dir: Option<DirectoryOutput>,
    pub(super) temp_path: PathBuf,
    pub(super) to_stdout: bool,
}

impl StagedOutput {
    pub(super) fn work_path(&self) -> &Path {
        self.dir
            .as_ref()
            .map(DirectoryOutput::path)
            .or_else(|| self.file.as_ref().map(Output::path))
            .unwrap_or(&self.temp_path)
    }
}

pub(super) fn prepare_staged_output(
    args: &Args,
    route: &Route,
    protected: &[PathBuf],
    task_dir: &Path,
) -> Result<StagedOutput, Failure> {
    let to_stdout = args.output.as_deref() == Some(Path::new("-"))
        || matches!(route.operation, Operation::Convert | Operation::ExtractText)
            && args.output.is_none();
    let binary = route.operation.is_pdf_file_output() || route.target == Some(Format::Docx);
    if to_stdout && binary && io::stdout().is_terminal() {
        return Err(Failure::from_code(
            ErrorCode::BinaryStdoutRequiresRedirect,
            "二进制输出须通过管道或文件重定向，或使用 -o FILE",
        ));
    }
    let file =
        if !to_stdout && !matches!(route.operation, Operation::Split | Operation::ExtractImages) {
            args.output
                .as_deref()
                .map(|path| prepare_file(path, protected, args.force))
                .transpose()?
        } else {
            None
        };
    let dir = if matches!(route.operation, Operation::Split | Operation::ExtractImages) {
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

pub(super) fn snapshot_inputs(
    inputs: &[PathBuf],
    task_dir: &Path,
) -> Result<Vec<PathBuf>, Failure> {
    let mut snapshots = Vec::with_capacity(inputs.len());
    for (i, path) in inputs.iter().enumerate() {
        let snapshot = task_dir.join(format!("input-{i}.pdf"));
        fs::copy(path, &snapshot)
            .map_err(|e| Failure::from_code(ErrorCode::PathUnreachable, e.to_string()))?;
        snapshots.push(snapshot);
    }
    Ok(snapshots)
}

pub(super) fn commit_output(staged: StagedOutput, report: &mut Value) -> Result<(), Failure> {
    #[cfg(feature = "test-hooks")]
    if std::env::var_os("MDSPDF_TEST_FAIL_COMMIT").is_some() {
        return Err(Failure::from_code(
            ErrorCode::OutputWriteFailed,
            "injected commit write failure",
        ));
    }
    if let Some(file_output) = staged.file {
        let bytes = fs::metadata(file_output.path())
            .map_err(|e| Failure::from_code(ErrorCode::OutputWriteFailed, e.to_string()))?
            .len();
        let path = file_output.commit().map_err(map_commit_error)?;
        report["outputs"] = json!([path]);
        report["output_bytes"] = json!(bytes);
    } else if let Some(dir_output) = staged.dir {
        let path = dir_output.commit().map_err(map_commit_error)?;
        report["output_directory"] = json!(path);
        let parts = report
            .get("parts")
            .or_else(|| report.get("images"))
            .and_then(Value::as_array)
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
        let size = file
            .metadata()
            .map_err(|e| Failure::from_code(ErrorCode::OutputWriteFailed, e.to_string()))?
            .len();
        if size > mdspdf_core::MAX_OUTPUT_BYTES {
            return Err(Failure::from_code(
                ErrorCode::ResourceLimit,
                "stdout 产物大小超过上限",
            ));
        }
        io::copy(&mut file, &mut io::stdout().lock())
            .map_err(|e| Failure::from_code(ErrorCode::OutputWriteFailed, e.to_string()))?;
    }
    Ok(())
}

pub(super) fn prepare_file(
    path: &Path,
    inputs: &[PathBuf],
    force: bool,
) -> Result<Output, Failure> {
    Output::prepare_with_force(path, inputs, force).map_err(map_prepare_error)
}

pub(super) fn map_prepare_error(err: OutputError) -> Failure {
    match err {
        OutputError::OutputExists(_) => {
            Failure::from_code(ErrorCode::OutputExists, err.to_string())
        }
        OutputError::SameAsInput | OutputError::InvalidDestination(_) => {
            Failure::from_code(ErrorCode::InvalidArguments, err.to_string())
        }
        OutputError::OutputTooLarge(_) | OutputError::TooManyFiles(_) => {
            Failure::from_code(ErrorCode::ResourceLimit, err.to_string())
        }
        OutputError::EmptyOutput => Failure::from_code(ErrorCode::EngineFailed, err.to_string()),
        OutputError::Io(_) => Failure::from_code(ErrorCode::PathUnreachable, err.to_string()),
    }
}

pub(super) fn map_commit_error(err: OutputError) -> Failure {
    match err {
        OutputError::OutputTooLarge(_) | OutputError::TooManyFiles(_) => {
            Failure::from_code(ErrorCode::ResourceLimit, err.to_string())
        }
        OutputError::EmptyOutput => Failure::from_code(ErrorCode::EngineFailed, err.to_string()),
        _ => Failure::from_code(ErrorCode::OutputWriteFailed, err.to_string()),
    }
}
