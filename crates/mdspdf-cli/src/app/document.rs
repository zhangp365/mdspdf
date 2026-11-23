use super::*;

pub(super) fn run_document_convert(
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
