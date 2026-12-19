use crate::{
    app,
    cli::{Args, ExplicitCommand},
    worker::Request,
};
use mdspdf_core::{Budget, ErrorCode, Failure, TimeoutSeconds, console, versions};
use serde_json::{Value, json};
use std::{
    ffi::OsString,
    fs,
    io::{self, IsTerminal},
    path::{Path, PathBuf},
};

const PANDOC_HELP: &str = "mdspdf pandoc [LOCAL_INPUT] [-f FORMAT] [-t FORMAT] [-o FILE]\nSupported options: --defaults FILE, --reference-doc FILE, --template FILE, --resource-path PATH,\n--standalone/-s, --toc, --number-sections, --metadata/-M, --variable/-V,\n--wrap, --columns, --highlight-style, --print-default-data-file=reference.docx.\nSupports stdin/stdout and preserves system Pandoc streams and normal exit codes.\nFormats: gfm, markdown, commonmark, plain, docx, html, html5 (including built-in dialect extensions).\nDefaults keys: input-files, output-file, from/to, reader/writer, reference-doc, template,\nresource-path, standalone, toc/table-of-contents, number-sections, metadata, variables, wrap, columns, highlight-style.\nIn defaults files, ${.} resolves to the defaults file directory; nested defaults, filters, custom readers/writers, and PDF output are not supported.\n";

const QPDF_HELP: &str = "mdspdf qpdf [--show-npages | --check | --show-pages | --show-encryption | --check-linearization | --is-encrypted | --requires-password | --show-object=N[,G]] in.pdf\nExamples: mdspdf qpdf --show-npages in.pdf; mdspdf qpdf --check in.pdf\nSupports --with-images (with --show-pages). Inspection only; use mdspdf native commands for writing. Preserves qpdf streams and normal exit codes.\n";

const TEXT_FORMATS: &[&str] = &[
    "gfm",
    "markdown",
    "markdown_strict",
    "markdown_phpextra",
    "markdown_mmd",
    "commonmark",
    "commonmark_x",
    "plain",
    "html",
    "html5",
];

const PANDOC_SWITCHES: &[&str] = &[
    "--standalone",
    "-s",
    "--toc",
    "--table-of-contents",
    "--number-sections",
    "-N",
    "--version",
];

const PANDOC_VALUE_OPTIONS: &[&str] = &[
    "-o",
    "--output",
    "-f",
    "--from",
    "-t",
    "--to",
    "-d",
    "--defaults",
    "--reference-doc",
    "--template",
    "--resource-path",
    "-M",
    "--metadata",
    "-V",
    "--variable",
    "--wrap",
    "--columns",
    "--highlight-style",
    "--print-default-data-file",
];

const DEFAULTS_KEYS: &[&str] = &[
    "input-files",
    "output-file",
    "from",
    "to",
    "reader",
    "writer",
    "reference-doc",
    "template",
    "resource-path",
    "standalone",
    "toc",
    "table-of-contents",
    "number-sections",
    "metadata",
    "variables",
    "wrap",
    "columns",
    "highlight-style",
];

fn unsupported(message: impl Into<String>) -> Failure {
    Failure::from_code(ErrorCode::UnsupportedOption, message)
}

pub fn print_help(command: ExplicitCommand) {
    if command == ExplicitCommand::Pandoc {
        let _ = console::write_stdout_text(&format!(
            "{PANDOC_HELP}Install Pandoc {}+: {}\n{}\nAfter installation, run `pandoc --version` and retry the command.\n",
            versions::PANDOC_MIN_VERSION,
            versions::PANDOC_INSTALL_URL,
            versions::PANDOC_PLATFORM_INSTALL
        ));
    } else {
        let _ = console::write_stdout_text(QPDF_HELP);
    }
}

pub fn execute(
    raw: &[OsString],
    index: usize,
    command: ExplicitCommand,
    json_mode: bool,
) -> Result<u8, Failure> {
    if json_mode {
        return Err(unsupported(
            "advanced entrypoints preserve engine streams; use native mdspdf commands for JSON reports",
        ));
    }
    let timeout = parse_prefix_timeout(&raw[..index])?;
    let deadline = Budget::after(timeout.as_duration());
    let forwarded = &raw[index + 1..];
    let value_options = if command == ExplicitCommand::Pandoc {
        PANDOC_VALUE_OPTIONS
    } else {
        &[]
    };
    if requests_help(forwarded, value_options) {
        print_help(command);
        return Ok(0);
    }
    if command == ExplicitCommand::Qpdf {
        return qpdf(raw, index, deadline);
    }
    let task = mdspdf_core::create_task_dir()
        .map_err(|e| Failure::from_code(ErrorCode::OutputWriteFailed, e.to_string()))?;
    let (forwarded, binary_stdout) = pandoc_args(forwarded, task.path(), Some(&raw[..=index]))?;
    if binary_stdout && io::stdout().is_terminal() {
        return Err(Failure::from_code(
            ErrorCode::BinaryStdoutRequiresRedirect,
            "binary or unknown-type Pandoc stdout must be redirected",
        ));
    }
    let pandoc = app::discover(deadline, raw)?;
    let code = pandoc
        .advanced(&forwarded, deadline)
        .map_err(app::process_error)?;
    Ok(code.clamp(0, 255) as u8)
}

fn parse_prefix_timeout(prefix: &[OsString]) -> Result<TimeoutSeconds, Failure> {
    let args = Args::parse_args(prefix)
        .map_err(|e| Failure::from_code(ErrorCode::InvalidArguments, e.to_string()))?;
    let has_other = !args.inputs.is_empty()
        || args.output.is_some()
        || args.from.is_some()
        || args.to.is_some()
        || args.pages.is_some()
        || args.every.is_some()
        || args.degrees.is_some()
        || args.password_file.is_some()
        || args.user_password_file.is_some()
        || args.owner_password_file.is_some()
        || args.docx_template.is_some()
        || args.reference_doc.is_some()
        || args.resource_path.is_some()
        || args.force
        || args.ignore_signatures
        || args.allow_partial
        || args.per_page
        || args.summary;
    if has_other {
        return Err(Failure::from_code(
            ErrorCode::InvalidArguments,
            "only --timeout-seconds is accepted before advanced subcommands; place engine options after the subcommand",
        ));
    }
    TimeoutSeconds::new(args.timeout_seconds)
}

fn requests_help(args: &[OsString], value_options: &[&str]) -> bool {
    let mut i = 0;
    while i < args.len() {
        let text = args[i].to_string_lossy();
        if text == "--" {
            break;
        }
        if value_options.contains(&text.as_ref()) {
            i += 2;
            continue;
        }
        if text == "--help" || text == "-h" {
            return true;
        }
        i += 1;
    }
    false
}

fn qpdf(raw: &[OsString], command_index: usize, deadline: Budget) -> Result<u8, Failure> {
    let mut config = json!({});
    let mut input = None;
    let mut positional = false;
    let mut action = false;
    for (index, arg) in raw.iter().enumerate().skip(command_index + 1) {
        let text = arg
            .to_str()
            .ok_or_else(|| unsupported("qpdf arguments must be valid UTF-8"))?;
        if text == "--" && !positional {
            if (!action || index + 2 < raw.len())
                && raw
                    .get(index + 1)
                    .and_then(|arg| arg.to_str())
                    .is_some_and(|option| {
                        option.starts_with("--") && parse_qpdf_option(option).is_ok()
                    })
            {
                let retry = raw
                    .iter()
                    .enumerate()
                    .filter(|&(i, _)| i != index)
                    .map(|(_, arg)| arg.to_string_lossy())
                    .collect::<Vec<_>>();
                return Err(Failure::from_code(
                    ErrorCode::InvalidArguments,
                    "do not place -- before qpdf options. Put inspection options directly after qpdf, e.g. `mdspdf qpdf --show-npages in.pdf`",
                ).with_details(json!({"suggestions": [retry]})));
            }
            positional = true;
            continue;
        }
        if text.starts_with('-') && !positional {
            let (json_key, value, is_action) = parse_qpdf_option(text)?;
            action |= is_action;
            config[json_key] = json!(value);
            continue;
        }
        if input.is_some() {
            return Err(Failure::from_code(
                ErrorCode::InvalidArguments,
                "qpdf inspection accepts only one input file",
            ));
        }
        input = Some(app::input(Path::new(arg))?);
    }
    if !action {
        return Err(Failure::from_code(
            ErrorCode::InvalidArguments,
            "a qpdf inspection option is required, e.g. `mdspdf qpdf --show-npages in.pdf` or `mdspdf qpdf --check in.pdf`; see `mdspdf qpdf --help` for all options",
        ));
    }
    let input = input.ok_or_else(|| {
        Failure::from_code(ErrorCode::InvalidArguments, "missing qpdf input file")
    })?;
    config["inputFile"] = json!(input);
    run_qpdf_check(config, deadline)
}

fn parse_qpdf_option(text: &str) -> Result<(&'static str, &str, bool), Failure> {
    let (key, value) = text.split_once('=').unwrap_or((text, ""));
    let json_key = match key {
        "--show-npages" => "showNpages",
        "--check" => "check",
        "--show-pages" => "showPages",
        "--show-encryption" => "showEncryption",
        "--check-linearization" => "checkLinearization",
        "--is-encrypted" => "isEncrypted",
        "--requires-password" => "requiresPassword",
        "--show-object" => "showObject",
        "--with-images" => "withImages",
        _ => {
            return Err(unsupported(format!(
                "unsupported qpdf option {key}; see `mdspdf qpdf --help`"
            )));
        }
    };
    if key == "--show-object" {
        let valid = !value.is_empty()
            && value.split(',').count() <= 2
            && value
                .split(',')
                .all(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()));
        if !valid {
            return Err(Failure::from_code(
                ErrorCode::InvalidArguments,
                "--show-object must be N or N,G",
            ));
        }
    } else if !value.is_empty() {
        return Err(Failure::from_code(
            ErrorCode::InvalidArguments,
            "this qpdf inspection option does not take a value",
        ));
    }
    Ok((json_key, value, key != "--with-images"))
}

fn run_qpdf_check(config: Value, deadline: Budget) -> Result<u8, Failure> {
    let task = mdspdf_core::create_task_dir()
        .map_err(|e| Failure::from_code(ErrorCode::OutputWriteFailed, e.to_string()))?;
    let file = task.path().join("check.json");
    let bytes = serde_json::to_vec(&Request::Check(config))
        .map_err(|e| Failure::from_code(ErrorCode::InternalError, e.to_string()))?;
    fs::write(&file, bytes)
        .map_err(|e| Failure::from_code(ErrorCode::OutputWriteFailed, e.to_string()))?;
    let exe = std::env::current_exe()
        .map_err(|e| Failure::from_code(ErrorCode::InternalError, e.to_string()))?;
    let code =
        mdspdf_core::run_inherited(&exe, &["__worker".into(), file.into_os_string()], deadline)
            .map_err(|e| app::process_error(e.into()))?;
    Ok(code.clamp(0, 255) as u8)
}

fn check_format(value: &str) -> Result<(), Failure> {
    let base = value.split(['+', '-']).next().unwrap_or("");
    if base != "docx" && !TEXT_FORMATS.contains(&base) {
        return Err(unsupported(format!(
            "unsupported Pandoc reader/writer: {value}; custom readers/writers and PDF output are not supported"
        )));
    }
    Ok(())
}

fn local_file(value: &str) -> Result<PathBuf, Failure> {
    if value.contains("://") {
        return Err(unsupported(
            "only local input files and resources are supported",
        ));
    }
    app::input(Path::new(value))
}

fn validate_resource_path(value: &str) -> Result<(), Failure> {
    if value.contains("://") {
        return Err(unsupported(
            "only local resource search paths are supported",
        ));
    }
    Ok(())
}

fn output_format(
    value: &str,
    writer: &mut Option<String>,
    output: &mut Option<String>,
) -> Result<(), Failure> {
    if Path::new(value)
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("pdf"))
    {
        return Err(unsupported(
            "Pandoc advanced entrypoint does not support PDF output",
        ));
    }
    *output = Some(value.into());
    if writer.is_none() {
        *writer = Path::new(value)
            .extension()
            .and_then(|s| s.to_str())
            .map(|s| s.to_ascii_lowercase());
    }
    Ok(())
}

fn split_option(text: &str) -> (&str, Option<&str>) {
    if let Some((k, v)) = text.split_once('=') {
        return (k, Some(v));
    }
    if text.len() > 2
        && text
            .get(..2)
            .is_some_and(|key| ["-o", "-f", "-t", "-d", "-M", "-V"].contains(&key))
    {
        return (&text[..2], Some(&text[2..]));
    }
    (text, None)
}

struct PandocState {
    result: Vec<OsString>,
    writer: Option<String>,
    output: Option<String>,
    print_data: bool,
}

const PANDOC_REMOVABLE_VALUE_OPTIONS: &[&str] = &[
    "--toc-depth",
    "--shift-heading-level-by",
    "--top-level-division",
    "--tab-stop",
    "--eol",
];

const PANDOC_REMOVABLE_SWITCHES: &[&str] = &[
    "--embed-resources",
    "--self-contained",
    "--strip-comments",
    "--ascii",
    "--preserve-tabs",
];

fn pandoc_args(
    args: &[OsString],
    task: &Path,
    raw_prefix: Option<&[OsString]>,
) -> Result<(Vec<OsString>, bool), Failure> {
    let mut state = PandocState {
        result: Vec::new(),
        writer: None,
        output: None,
        print_data: false,
    };
    let mut i = 0;
    let mut positional = false;
    while i < args.len() {
        let text = args[i]
            .to_str()
            .ok_or_else(|| unsupported("Pandoc arguments must be valid UTF-8"))?;
        if text == "--" && !positional {
            positional = true;
            state.result.push(args[i].clone());
            i += 1;
            continue;
        }
        if !text.starts_with('-') || text == "-" || positional {
            if text != "-" {
                local_file(text)?;
            }
            state.result.push(args[i].clone());
            i += 1;
            continue;
        }
        i = consume_pandoc_option(args, i, text, task, raw_prefix, &mut state)?;
    }
    let binary = is_binary_stdout(&state);
    Ok((state.result, binary))
}

fn suggest_pandoc_without_option(
    args: &[OsString],
    index: usize,
    key: &str,
    inline: Option<&str>,
    task: &Path,
    raw_prefix: &[OsString],
) -> Option<Vec<String>> {
    let remove_count = if PANDOC_REMOVABLE_VALUE_OPTIONS.contains(&key) {
        if inline.is_some() {
            1
        } else if args.get(index + 1).is_some() {
            2
        } else {
            1
        }
    } else if PANDOC_REMOVABLE_SWITCHES.contains(&key) {
        1
    } else {
        return None;
    };
    let mut candidate = Vec::with_capacity(args.len().saturating_sub(remove_count));
    candidate.extend_from_slice(&args[..index]);
    if index + remove_count < args.len() {
        candidate.extend_from_slice(&args[index + remove_count..]);
    }
    if pandoc_args(&candidate, task, None).is_err() {
        return None;
    }
    let mut retry = raw_prefix
        .iter()
        .map(|s| s.to_string_lossy().into_owned())
        .collect::<Vec<_>>();
    retry.extend(candidate.iter().map(|s| s.to_string_lossy().into_owned()));
    Some(retry)
}

fn consume_pandoc_option(
    args: &[OsString],
    index: usize,
    text: &str,
    task: &Path,
    raw_prefix: Option<&[OsString]>,
    state: &mut PandocState,
) -> Result<usize, Failure> {
    let (key, inline) = split_option(text);
    if PANDOC_SWITCHES.contains(&key) {
        if inline.is_some() {
            return Err(unsupported("this flag does not take a value"));
        }
        state.result.push(args[index].clone());
        return Ok(index + 1);
    }
    if !PANDOC_VALUE_OPTIONS.contains(&key) {
        let removable = PANDOC_REMOVABLE_VALUE_OPTIONS.contains(&key)
            || PANDOC_REMOVABLE_SWITCHES.contains(&key);
        let message = if removable {
            format!(
                "unsupported Pandoc option {key}; remove it and retry (e.g. keep --standalone --toc), or see `mdspdf pandoc --help` for all supported options"
            )
        } else {
            format!("unsupported Pandoc option {key}; see `mdspdf pandoc --help`")
        };
        let mut failure = unsupported(message);
        if let Some(prefix) = raw_prefix
            && let Some(retry) =
                suggest_pandoc_without_option(args, index, key, inline, task, prefix)
        {
            failure = failure.with_details(json!({"suggestions": [retry]}));
        }
        return Err(failure);
    }
    let (value, next) = match inline {
        Some(v) => (v, index + 1),
        None => {
            let v = args
                .get(index + 1)
                .and_then(|s| s.to_str())
                .ok_or_else(|| {
                    Failure::from_code(
                        ErrorCode::InvalidArguments,
                        format!("{key} requires a value"),
                    )
                })?;
            (v, index + 2)
        }
    };
    match key {
        "-f" | "--from" => check_format(value)?,
        "-t" | "--to" => {
            check_format(value)?;
            state.writer = Some(value.into());
        }
        "-o" | "--output" => output_format(value, &mut state.writer, &mut state.output)?,
        "--reference-doc" | "--template" => {
            local_file(value)?;
        }
        "--resource-path" => validate_resource_path(value)?,
        "--print-default-data-file" => {
            if value != "reference.docx" {
                return Err(unsupported("only reference.docx export is supported"));
            }
            state.print_data = true;
        }
        "-d" | "--defaults" => {
            let path = local_file(value)?;
            let normalized = defaults(&path, &mut state.writer, &mut state.output)?;
            let staged = task.join(format!("defaults-{index}.yaml"));
            fs::write(&staged, normalized)
                .map_err(|e| Failure::from_code(ErrorCode::OutputWriteFailed, e.to_string()))?;
            state
                .result
                .extend([OsString::from("--defaults"), staged.into_os_string()]);
            return Ok(next);
        }
        _ => {}
    }
    state
        .result
        .extend([OsString::from(key), OsString::from(value)]);
    Ok(next)
}

fn is_binary_stdout(state: &PandocState) -> bool {
    let writing_stdout = state.output.as_deref().is_none_or(|s| s == "-");
    if !writing_stdout {
        return false;
    }
    if state.print_data {
        return true;
    }
    state.writer.as_deref().is_some_and(|w| {
        let base = w.split(['+', '-']).next().unwrap_or("");
        !TEXT_FORMATS.contains(&base) && !matches!(base, "md" | "txt")
    })
}

fn normalize_defaults_dir(path: &Path) -> String {
    let directory = path
        .parent()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    #[cfg(windows)]
    if let Some(unc) = directory.strip_prefix("\\\\?\\UNC\\") {
        return format!("\\\\{unc}");
    } else if let Some(stripped) = directory.strip_prefix("\\\\?\\") {
        return stripped.to_owned();
    }
    directory
}

fn defaults(
    path: &Path,
    writer: &mut Option<String>,
    output: &mut Option<String>,
) -> Result<String, Failure> {
    let directory = normalize_defaults_dir(path);
    let text = fs::read_to_string(path)
        .map_err(|e| Failure::from_code(ErrorCode::PathUnreachable, e.to_string()))?;
    let yaml: serde_yaml::Value = serde_yaml::from_str(&text).map_err(|e| {
        Failure::from_code(
            ErrorCode::InvalidArguments,
            format!("invalid defaults file: {e}"),
        )
    })?;
    let mut value = serde_json::to_value(yaml)
        .map_err(|e| Failure::from_code(ErrorCode::InvalidArguments, e.to_string()))?;
    let map = value.as_object_mut().ok_or_else(|| {
        Failure::from_code(
            ErrorCode::InvalidArguments,
            "defaults file must be a key-value mapping",
        )
    })?;
    for (key, entry) in map {
        if !DEFAULTS_KEYS.contains(&key.as_str()) {
            return Err(unsupported(format!("unsupported defaults key: {key}")));
        }
        if matches!(
            key.as_str(),
            "input-files" | "output-file" | "reference-doc" | "template" | "resource-path"
        ) {
            expand_path_entry(key, entry, &directory, writer, output)?;
        } else if matches!(key.as_str(), "from" | "to" | "reader" | "writer") {
            let format = entry.as_str().ok_or_else(|| {
                Failure::from_code(
                    ErrorCode::InvalidArguments,
                    "defaults format value must be a string",
                )
            })?;
            check_format(format)?;
            if key == "to" || key == "writer" {
                *writer = Some(format.into());
            }
        }
    }
    serde_json::to_string(&value)
        .map_err(|e| Failure::from_code(ErrorCode::InternalError, e.to_string()))
}

fn expand_path_entry(
    key: &str,
    entry: &mut Value,
    directory: &str,
    writer: &mut Option<String>,
    output: &mut Option<String>,
) -> Result<(), Failure> {
    let mut expand = |v: &mut Value| -> Result<(), Failure> {
        let text = v.as_str().ok_or_else(|| {
            Failure::from_code(
                ErrorCode::InvalidArguments,
                "defaults path value must be a string",
            )
        })?;
        let expanded = text.replace("${.}", directory);
        if matches!(key, "input-files" | "reference-doc" | "template") && expanded != "-" {
            local_file(&expanded)?;
        }
        if key == "resource-path" {
            validate_resource_path(&expanded)?;
        }
        if key == "output-file" {
            output_format(&expanded, writer, output)?;
        }
        *v = json!(expanded);
        Ok(())
    };
    if let Some(values) = entry.as_array_mut() {
        for item in values {
            expand(item)?;
        }
    } else {
        expand(entry)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qpdf_options_after_separator_suggest_a_direct_retry() {
        for option in [
            "--show-npages",
            "--check",
            "--show-pages",
            "--show-object=1,0",
        ] {
            let raw = [
                "mdspdf",
                "--timeout-seconds",
                "5",
                "qpdf",
                "--",
                option,
                "source.pdf",
            ]
            .map(OsString::from);
            let error =
                qpdf(&raw, 3, Budget::after(std::time::Duration::from_secs(5))).unwrap_err();
            assert_eq!(error.code, "invalid_arguments");
            assert!(
                error
                    .message
                    .contains("do not place -- before qpdf options")
            );
            assert_eq!(
                error.details["suggestions"],
                json!([[
                    "mdspdf",
                    "--timeout-seconds",
                    "5",
                    "qpdf",
                    option,
                    "source.pdf"
                ]])
            );
        }
    }

    #[test]
    fn help_detection_respects_double_dash_and_value_options() {
        let words = |items: &[&str]| items.iter().map(OsString::from).collect::<Vec<_>>();
        assert!(requests_help(&words(&["--help"]), PANDOC_VALUE_OPTIONS));
        assert!(!requests_help(&words(&["--", "-h"]), PANDOC_VALUE_OPTIONS));
        assert!(!requests_help(
            &words(&["-M", "-h", "in.md"]),
            PANDOC_VALUE_OPTIONS
        ));
    }

    #[test]
    fn text_markdown_dialects_are_not_binary_stdout() {
        for writer in [
            "markdown_strict",
            "markdown_phpextra",
            "markdown_mmd",
            "gfm",
        ] {
            let state = PandocState {
                result: Vec::new(),
                writer: Some(writer.into()),
                output: None,
                print_data: false,
            };
            assert!(!is_binary_stdout(&state), "{writer}");
        }
        let docx = PandocState {
            result: Vec::new(),
            writer: Some("docx".into()),
            output: None,
            print_data: false,
        };
        assert!(is_binary_stdout(&docx));
    }

    #[test]
    fn pandoc_unsupported_option_suggests_retry_for_removable_flags_only() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("notes.md");
        fs::write(&input, "# Title\n\nBody\n").unwrap();
        let task = dir.path().join("task");
        fs::create_dir(&task).unwrap();
        let prefix = vec![OsString::from("mdspdf"), OsString::from("pandoc")];

        let with_toc_depth = vec![
            OsString::from("--standalone"),
            OsString::from("--toc"),
            OsString::from("--toc-depth=3"),
            OsString::from("-o"),
            OsString::from("notes.html"),
            input.as_os_str().to_os_string(),
        ];
        let err = pandoc_args(&with_toc_depth, &task, Some(&prefix)).unwrap_err();
        assert_eq!(err.exit, 2);
        assert_eq!(err.code, "unsupported_option");
        assert!(err.message.contains("--toc-depth"));
        assert!(err.message.contains("--standalone --toc"));
        assert_eq!(
            err.details["suggestions"],
            json!([[
                "mdspdf",
                "pandoc",
                "--standalone",
                "--toc",
                "-o",
                "notes.html",
                input.to_string_lossy()
            ]])
        );

        let with_filter = vec![
            OsString::from("--lua-filter=evil.lua"),
            OsString::from("-o"),
            OsString::from("notes.html"),
            input.as_os_str().to_os_string(),
        ];
        let filter_err = pandoc_args(&with_filter, &task, Some(&prefix)).unwrap_err();
        assert_eq!(filter_err.code, "unsupported_option");
        assert!(filter_err.details.is_null());
    }
}
