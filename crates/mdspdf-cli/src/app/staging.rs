use super::*;

pub(super) struct StagedOutput {
    pub(super) file: Option<Output>,
    pub(super) dir: Option<DirectoryOutput>,
    pub(super) temp_path: PathBuf,
    pub(super) to_stdout: bool,
    pub(super) assets_dir_name: Option<String>,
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
            "binary stdout must be piped or redirected to a file, or use -o FILE",
        ));
    }
    let directory = matches!(route.operation, Operation::Split | Operation::ExtractImages)
        || route.render.is_some_and(|output| output.directory);
    let file = if !to_stdout && !directory {
        args.output
            .as_deref()
            .map(|path| prepare_file(path, protected, args.force))
            .transpose()?
    } else {
        None
    };
    let dir = if directory {
        let path = args.output.as_deref().ok_or_else(|| {
            Failure::from_code(ErrorCode::InvalidArguments, "missing output directory")
        })?;
        if route.operation == Operation::Render && args.force {
            check_render_overwrite(path, protected)?;
        }
        Some(DirectoryOutput::prepare_with_force(path, args.force).map_err(map_prepare_error)?)
    } else {
        None
    };
    let assets_dir_name = if route.operation == Operation::Convert
        && route.source == Some(Format::Pdf)
        && matches!(route.target, Some(Format::Gfm | Format::Markdown))
        && !args.no_images
    {
        file.as_ref()
            .map(|f| markdown_assets_dir_name(f.destination()))
    } else {
        None
    };
    Ok(StagedOutput {
        file,
        dir,
        temp_path: task_dir.join("artifact"),
        to_stdout,
        assets_dir_name,
    })
}

fn check_render_overwrite(path: &Path, protected: &[PathBuf]) -> Result<(), Failure> {
    let path_error =
        |error: io::Error| Failure::from_code(ErrorCode::PathUnreachable, error.to_string());
    if !path.try_exists().map_err(path_error)? || !path.is_dir() {
        return Ok(());
    }
    let canonical = path.canonicalize().map_err(path_error)?;
    if protected.iter().any(|input| input.starts_with(&canonical)) {
        return Err(Failure::from_code(
            ErrorCode::InvalidArguments,
            "render directory contains an input file",
        ));
    }
    verify_render_directory(path).map_err(map_prepare_error)
}

fn verify_render_directory(path: &Path) -> Result<(), OutputError> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_dir() || meta.file_type().is_symlink() {
        return Err(OutputError::InvalidDestination(
            "render output must be a regular directory",
        ));
    }
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let name = entry.file_name();
        let rendered_image = name
            .to_str()
            .and_then(|name| name.strip_prefix("page-"))
            .and_then(|name| name.split_once('.'))
            .is_some_and(|(page, ext)| {
                page.len() >= 4
                    && page.bytes().all(|b| b.is_ascii_digit())
                    && mdspdf_core::ImageFormat::parse(ext).is_some()
            });
        if !entry.file_type()?.is_file() || !rendered_image {
            return Err(OutputError::OutputExists(path.to_path_buf()));
        }
    }
    Ok(())
}

fn markdown_assets_dir_name(destination: &Path) -> String {
    match destination
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
    {
        Some(stem) => format!("{stem}_assets"),
        None => "assets".to_owned(),
    }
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

pub(super) fn commit_output(
    staged: StagedOutput,
    task_dir: &Path,
    report: &mut Value,
) -> Result<(), Failure> {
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
        let mut committed_assets = None;
        if let Some(assets_name) = staged.assets_dir_name.as_deref() {
            let source_assets = task_dir.join("assets");
            if source_assets.is_dir() {
                committed_assets = commit_sidecar_assets(
                    &source_assets,
                    file_output.destination(),
                    assets_name,
                    file_output.force(),
                )?;
            }
        }
        let path = match file_output.commit() {
            Ok(path) => path,
            Err(err) => {
                if let Some((assets_path, false)) = committed_assets {
                    let _ = fs::remove_dir_all(assets_path);
                }
                return Err(map_commit_error(err));
            }
        };
        if let Some((assets_path, _)) = committed_assets {
            report["images"]["directory"] = json!(display_clean_path(&assets_path));
            if let Some(items) = report["images"]["items"].as_array_mut() {
                for item in items {
                    if let Some(file) = item["path"].as_str() {
                        item["path"] = json!(display_clean_path(&assets_path.join(file)));
                    }
                }
            }
        }
        let path = display_clean_path(&path);
        if report["operation"] == Operation::Render.as_str() {
            report["pages"][0]["path"] = json!(path);
        }
        report["outputs"] = json!([path]);
        report["output_bytes"] = json!(bytes);
    } else if let Some(dir_output) = staged.dir {
        let render = report["operation"] == Operation::Render.as_str();
        let parts = report
            .get("parts")
            .or_else(|| report.get(if render { "pages" } else { "images" }))
            .and_then(Value::as_array)
            .ok_or_else(|| {
                Failure::from_code(
                    ErrorCode::InternalError,
                    "missing directory output manifest",
                )
            })?;
        let names = parts
            .iter()
            .map(|part| {
                part["file"].as_str().ok_or_else(|| {
                    Failure::from_code(
                        ErrorCode::InternalError,
                        "invalid directory output file name",
                    )
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        let path = if render {
            dir_output.commit_validated(verify_render_directory)
        } else {
            dir_output.commit()
        }
        .map_err(map_commit_error)?;
        let outputs = names
            .iter()
            .map(|name| display_clean_path(&path.join(name)))
            .collect::<Vec<_>>();
        report["output_directory"] = json!(display_clean_path(&path));
        if render {
            for (page, path) in report["pages"]
                .as_array_mut()
                .expect("render manifest validated")
                .iter_mut()
                .zip(&outputs)
            {
                page.as_object_mut()
                    .expect("render page validated")
                    .remove("file");
                page["path"] = json!(path);
            }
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
                "stdout output exceeds size limit",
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

fn commit_sidecar_assets(
    source_dir: &Path,
    output_file: &Path,
    assets_name: &str,
    force: bool,
) -> Result<Option<(PathBuf, bool)>, Failure> {
    let entries: Vec<_> = fs::read_dir(source_dir)
        .map_err(|e| Failure::from_code(ErrorCode::OutputWriteFailed, e.to_string()))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| Failure::from_code(ErrorCode::OutputWriteFailed, e.to_string()))?;
    if entries.is_empty() {
        return Ok(None);
    }
    let parent = output_file.parent().ok_or_else(|| {
        Failure::from_code(
            ErrorCode::InvalidArguments,
            "missing output parent directory",
        )
    })?;
    let target = parent.join(assets_name);
    let existed = target.try_exists().unwrap_or(false);
    let staged_dir =
        DirectoryOutput::prepare_with_force(&target, force).map_err(map_prepare_error)?;
    for entry in entries {
        let file_name = entry.file_name();
        let source = entry.path();
        let destination = staged_dir.path().join(file_name);
        // These are private conversion intermediates. Moving within a volume
        // avoids writing every asset twice; cross-volume stages retain copying.
        if fs::rename(&source, &destination).is_err() {
            fs::copy(&source, &destination)
                .map_err(|e| Failure::from_code(ErrorCode::OutputWriteFailed, e.to_string()))?;
        }
    }
    let committed = staged_dir.commit().map_err(map_commit_error)?;
    Ok(Some((committed, existed)))
}
