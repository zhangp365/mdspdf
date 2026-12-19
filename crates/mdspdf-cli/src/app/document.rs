use super::*;

pub(super) fn run_document_convert(
    args: &Args,
    route: &Route,
    input: &Path,
    output: &Path,
    reference: Option<&Path>,
    pandoc: &dyn DocumentConverter,
    budget: Budget,
) -> Result<Value, Failure> {
    let source = route.source.expect("source format already validated");
    let target = route.target.expect("target format already validated");
    let temporary = mdspdf_core::create_task_dir().map_err(|e| process_error(e.into()))?;
    let mut count = 0;
    let stripped = temporary.path().join("source.json");
    let (from, input_path) = if matches!(source, Format::Docx | Format::Html)
        && matches!(target, Format::Gfm | Format::Markdown | Format::Txt)
    {
        count = strip_images(input, &stripped, source, pandoc, budget)?;
        ("json", stripped)
    } else if source == Format::Gfm
        && matches!(target, Format::Docx | Format::Markdown | Format::Txt)
    {
        match bridge_gfm_html_tables(input, temporary.path(), pandoc, budget)? {
            Some(path) => ("json", path),
            None => (source.name(), input.to_path_buf()),
        }
    } else {
        (source.name(), input.to_path_buf())
    };
    pandoc
        .convert(
            &ConvertRequest {
                input: &input_path,
                output,
                from,
                to: target.name(),
                resource_path: args.resource_path.as_ref(),
                reference_doc: reference,
                title: input.file_stem().and_then(|s| s.to_str()),
            },
            budget,
        )
        .map_err(process_error)?;
    verify_artifact(output, target)?;
    let warnings = if count > 0 {
        vec![json!({"code":"images_not_extracted", "count":count})]
    } else {
        vec![]
    };
    Ok(
        json!({"schema_version":1,"status":"ok","operation":"convert","outputs":[],
        "engines":{"pandoc":pandoc.version()},"warnings":warnings}),
    )
}

fn strip_images(
    input: &Path,
    output: &Path,
    source: Format,
    pandoc: &dyn DocumentConverter,
    budget: Budget,
) -> Result<usize, Failure> {
    pandoc
        .convert(
            &ConvertRequest {
                input,
                output,
                from: source.name(),
                to: "json",
                resource_path: None,
                reference_doc: None,
                title: None,
            },
            budget,
        )
        .map_err(process_error)?;
    let bytes = fs::read(output).map_err(|e| process_error(e.into()))?;
    let mut ast: Value = serde_json::from_slice(&bytes).map_err(|e| process_error(e.into()))?;
    let count = remove_images(&mut ast);
    fs::write(
        output,
        serde_json::to_vec(&ast).map_err(|e| process_error(e.into()))?,
    )
    .map_err(|e| process_error(e.into()))?;
    Ok(count)
}

fn remove_images(value: &mut Value) -> usize {
    let mut count = 0;
    if value.get("t").and_then(Value::as_str) == Some("Image") {
        let alt = value["c"][1].take();
        *value = json!({"t":"Span","c":[["",[],[]],alt]});
        count += 1;
    }
    match value {
        Value::Array(a) => count += a.iter_mut().map(remove_images).sum::<usize>(),
        Value::Object(o) => count += o.values_mut().map(remove_images).sum::<usize>(),
        _ => (),
    }
    count
}

pub(super) fn verify_artifact(path: &Path, target: Format) -> Result<(), Failure> {
    if target == Format::Docx {
        return verify_docx(path);
    }
    let metadata = fs::metadata(path).map_err(|e| process_error(e.into()))?;
    if metadata.len() > mdspdf_core::MAX_OUTPUT_BYTES {
        return Err(Failure::from_code(
            ErrorCode::ResourceLimit,
            "output size exceeds limit",
        ));
    }
    let text = fs::read_to_string(path).map_err(|e| process_error(e.into()))?;
    if target == Format::Html && !text.to_ascii_lowercase().contains("<html") {
        return Err(Failure::from_code(
            ErrorCode::EngineFailed,
            "HTML output is missing a complete document structure",
        ));
    }
    Ok(())
}
