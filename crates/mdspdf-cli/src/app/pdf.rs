use super::*;

pub(super) fn run_pdf_pipeline(
    args: &Args,
    route: &Route,
    resolved: &ResolvedInputs,
    staged: &StagedOutput,
    task_dir: &Path,
    pandoc: Option<&dyn DocumentConverter>,
    deadline: Budget,
) -> Result<Value, Failure> {
    let inputs = &resolved.paths;
    let originals = &resolved.originals;
    let output = staged.work_path();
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
            spec: task_spec(args, route, staged.assets_dir_name.as_deref())?,
            inputs: worker_inputs,
            originals: originals.to_vec(),
            output: Some(worker_output.to_owned()),
            password_file: args.password_file.clone(),
            ignore_signatures: args.ignore_signatures,
        }),
        task_dir,
        deadline,
    )?;
    if let Some(pandoc) = pandoc {
        PdfConversion {
            args,
            route,
            inputs,
            extracted: &extracted,
            output,
            task_dir,
            deadline,
        }
        .finish(pandoc, &mut report)?;
    }
    Ok(report)
}

struct PdfConversion<'a> {
    args: &'a Args,
    route: &'a Route,
    inputs: &'a [PathBuf],
    extracted: &'a Path,
    output: &'a Path,
    task_dir: &'a Path,
    deadline: Budget,
}
impl PdfConversion<'_> {
    fn finish(&self, pandoc: &dyn DocumentConverter, report: &mut Value) -> Result<(), Failure> {
        let Self {
            args,
            route,
            inputs,
            extracted,
            output,
            task_dir,
            deadline,
        } = *self;
        let to = route
            .target
            .ok_or_else(|| Failure::from_code(ErrorCode::InternalError, "missing target format"))?
            .name();
        let reference = if route.target == Some(Format::Docx) {
            let (path, label) = docx::reference(args, extracted, task_dir)?;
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
        let bridged = bridge_gfm_html_tables(extracted, task_dir, pandoc, deadline)?;
        let (from, input_path) = match bridged.as_deref() {
            Some(path) => ("json", path),
            None => (Format::Gfm.name(), extracted),
        };
        pandoc
            .convert(
                &ConvertRequest {
                    input: input_path,
                    output,
                    from,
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
        verify_artifact(
            output,
            route.target.expect("target format already validated"),
        )?;
        if route.target == Some(Format::Docx) {
            verify_media(output, report["images"]["embedded"].as_u64().unwrap_or(0))?;
        }
        report["engines"]["pandoc"] = json!(pandoc.version());
        Ok(())
    }
}
