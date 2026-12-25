mod advanced;
mod app;
mod cli;
mod licenses;
mod worker;

use cli::ExplicitCommand;
use mdspdf_core::{ErrorCode, Failure, Operation, console, versions};
#[cfg(target_os = "macos")]
use std::os::unix::process::ExitStatusExt;
use std::{
    ffi::OsString,
    io::{self, Write},
    path::Path,
    process::ExitCode,
};

fn main() -> ExitCode {
    let raw = std::env::args_os().collect::<Vec<_>>();
    #[cfg(feature = "test-hooks")]
    if let Some(code) = maybe_pandoc_version_hook(&raw) {
        return code;
    }
    if raw.get(1).is_some_and(|s| s == "__worker") {
        return run_worker(&raw);
    }
    #[cfg(target_os = "macos")]
    if raw.get(1).is_some_and(|s| s == "__guard") {
        return run_guard(&raw);
    }
    #[cfg(target_os = "macos")]
    if let Ok(exe) = std::env::current_exe() {
        mdspdf_core::register_guard_exe(exe);
    }
    if let Err(error) = mdspdf_core::cancel::install() {
        let _ = console::write_stderr_text(&format!(
            "failed to install cancellation handler: {error}\n"
        ));
        return ExitCode::from(1);
    }
    #[cfg(feature = "test-hooks")]
    install_cancel_hook();
    let explicit = cli::explicit(&raw);
    let is_advanced = explicit
        .is_some_and(|(_, cmd)| matches!(cmd, ExplicitCommand::Qpdf | ExplicitCommand::Pandoc));
    let json = if is_advanced {
        explicit.is_some_and(|(i, _)| cli::requested_json(&raw[..i]))
    } else {
        cli::requested_json(&raw)
    };
    let mut operation = explicit.map(|(_, cmd)| cmd.as_str().to_owned());
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        dispatch(&raw, explicit, is_advanced, json, &mut operation)
    }));
    let code = match outcome {
        Ok(Ok(code)) => code,
        Ok(Err(mut error)) => {
            if let Some(suggestions) = error
                .details
                .get_mut("suggestions")
                .and_then(serde_json::Value::as_array_mut)
            {
                let program_path = raw[0].to_string_lossy();
                for suggestion in suggestions {
                    if let Some(program) = suggestion.get_mut(0)
                        && program
                            .as_str()
                            .is_some_and(|program| program == program_path)
                    {
                        *program = serde_json::json!("mdspdf");
                    }
                }
            }
            if json {
                let _ = write_json(&error.report(operation.as_deref()));
            }
            let _ = console::write_stderr_text(&format!("{error}\n"));
            if !json && let Some(suggestions) = error.details["suggestions"].as_array() {
                for suggestion in suggestions {
                    let _ = console::write_stderr_text(&format!("Retry arguments: {suggestion}\n"));
                }
            }
            error.exit
        }
        Err(_) => {
            let error = Failure::from_code(ErrorCode::InternalError, "caught Rust panic");
            if json {
                let _ = write_json(&error.report(operation.as_deref()));
            }
            let _ = console::write_stderr_text(&format!("{error}\n"));
            1
        }
    };
    ExitCode::from(code)
}

#[cfg(feature = "test-hooks")]
fn maybe_pandoc_version_hook(raw: &[OsString]) -> Option<ExitCode> {
    if raw.get(1).is_none_or(|s| s != "--version")
        && Path::new(&raw[0])
            .file_stem()
            .is_some_and(|s| s == "pandoc")
    {
        if let Some(ready) = std::env::var_os("MDSPDF_TEST_PANDOC_READY") {
            let _ = std::fs::write(ready, std::process::id().to_string());
        }
        if let Ok(ms) = std::env::var("MDSPDF_TEST_PANDOC_SLEEP_MS") {
            std::thread::sleep(std::time::Duration::from_millis(ms.parse().unwrap()));
        }
    }
    if raw.get(1).is_some_and(|s| s == "--version")
        && let Some(version) = std::env::var_os("MDSPDF_TEST_PANDOC_VERSION")
    {
        if version == "exit:9" {
            return Some(ExitCode::from(9));
        }
        let _ = console::write_stdout_text(&format!("pandoc {}\n", version.to_string_lossy()));
        return Some(ExitCode::SUCCESS);
    }
    None
}

fn run_worker(raw: &[OsString]) -> ExitCode {
    let mut index = 2;
    if raw.get(index).is_some_and(|s| s == "--parent") {
        let Some(pid) = raw
            .get(index + 1)
            .and_then(|s| s.to_str())
            .and_then(|s| s.parse::<u32>().ok())
        else {
            let _ = console::write_stderr_text("invalid_arguments: invalid parent process PID\n");
            return ExitCode::from(2);
        };
        #[cfg(target_os = "macos")]
        if let Err(error) = mdspdf_core::watch_parent_exit(pid) {
            let _ = console::write_stderr_text(&format!(
                "failed to watch parent process exit: {error}\n"
            ));
            return ExitCode::from(1);
        }
        #[cfg(not(target_os = "macos"))]
        let _ = pid;
        index += 2;
    }
    let Some(request) = raw.get(index) else {
        let _ = console::write_stderr_text("invalid_arguments: missing worker request path\n");
        return ExitCode::from(2);
    };
    #[cfg(not(feature = "test-hooks"))]
    let _ = mdspdf_core::apply_worker_sandbox();
    let response = raw.get(index + 1);
    let outcome = std::panic::catch_unwind(|| {
        if let Some(response) = response {
            worker::respond(Path::new(request), Path::new(response))
        } else {
            worker::execute(Path::new(request))
        }
    });
    ExitCode::from(match outcome {
        Ok(Ok(())) => 0,
        Ok(Err(e)) => {
            let _ = console::write_stderr_text(&format!("{e:#}\n"));
            5
        }
        Err(_) => 1,
    })
}

#[cfg(target_os = "macos")]
fn run_guard(raw: &[OsString]) -> ExitCode {
    let Some(pid) = raw
        .get(2)
        .filter(|s| *s == "--parent")
        .and_then(|_| raw.get(3))
        .and_then(|s| s.to_str())
        .and_then(|s| s.parse::<u32>().ok())
    else {
        let _ =
            console::write_stderr_text("invalid_arguments: guard mode requires a valid --parent\n");
        return ExitCode::from(2);
    };
    if raw.get(4).is_none_or(|s| s != "--") || raw.len() < 6 {
        let _ =
            console::write_stderr_text("invalid_arguments: guard mode requires a target command\n");
        return ExitCode::from(2);
    }
    let target = match mdspdf_core::validate_guard_invocation(pid, Path::new(&raw[5]), &raw[6..]) {
        Ok(path) => path,
        Err(reason) => {
            let _ = console::write_stderr_text(&format!("invalid_arguments: {reason}\n"));
            return ExitCode::from(2);
        }
    };
    if let Err(error) = mdspdf_core::watch_parent_exit(pid) {
        let _ =
            console::write_stderr_text(&format!("failed to watch parent process exit: {error}\n"));
        return ExitCode::from(1);
    }
    match std::process::Command::new(target).args(&raw[6..]).status() {
        Ok(status) => {
            let code = status
                .code()
                .or_else(|| status.signal().map(|s| 128 + s))
                .unwrap_or(1);
            ExitCode::from(code.clamp(0, 255) as u8)
        }
        Err(error) => {
            let _ = console::write_stderr_text(&format!(
                "failed to launch guarded child process: {error}\n"
            ));
            ExitCode::from(127)
        }
    }
}

fn dispatch(
    raw: &[OsString],
    explicit: Option<(usize, ExplicitCommand)>,
    is_advanced: bool,
    json: bool,
    operation: &mut Option<String>,
) -> Result<u8, Failure> {
    #[cfg(feature = "test-hooks")]
    if raw.get(1).is_some_and(|s| s == "__panic") {
        panic!("injected Rust panic");
    }
    let explicit_cmd = explicit.map(|(_, cmd)| cmd);
    let native_args = if let Some((index, _)) = explicit.filter(|_| is_advanced) {
        &raw[..index]
    } else {
        raw
    };
    cli::reject_raw_password_args(native_args, explicit_cmd)?;
    if let Some((index, ExplicitCommand::Help)) = explicit {
        return run_help(raw, index);
    }
    if is_advanced {
        let (index, cmd) = explicit.ok_or_else(|| {
            Failure::from_code(ErrorCode::InternalError, "missing advanced command")
        })?;
        return advanced::execute(raw, index, cmd, json);
    }
    let mut normalized = raw.to_vec();
    if let Some((index, _)) = explicit {
        normalized.remove(index);
    }
    let mut args = cli::Args::parse_args(&normalized)
        .map_err(|error| cli::parse_error(error, raw, explicit_cmd))?;
    if args.help {
        cli::print_help_command(explicit_cmd);
        return Ok(0);
    }
    if args.version {
        let text = format!(
            "mdspdf {} ({}, {})\nqpdf {}\nPDFium {}\nopendataloader-rs {}\nPandoc >= {} (uses system binary on demand)\n",
            env!("CARGO_PKG_VERSION"),
            env!("MDSPDF_TARGET_TRIPLE"),
            env!("MDSPDF_GIT_COMMIT"),
            versions::QPDF_VERSION,
            versions::PDFIUM_VERSION,
            versions::OPENDATALOADER_RS_VERSION,
            versions::PANDOC_MIN_VERSION
        );
        let _ = console::write_stdout_text(&text);
        return Ok(0);
    }
    args.infer_output(explicit_cmd);
    let route = cli::route(&args, explicit_cmd, raw)?;
    *operation = Some(route.operation.as_str().to_owned());
    if route.operation == Operation::Licenses {
        return render_licenses(json, args.summary);
    }
    let report = app::execute(&args, &route, raw)?;
    render_result(route.operation, &args, &report, json)
}

fn render_licenses(json: bool, summary: bool) -> Result<u8, Failure> {
    if summary {
        if json {
            let report = licenses::summary_report()?;
            write_json(&report)
                .map_err(|e| Failure::from_code(ErrorCode::OutputWriteFailed, e.to_string()))?;
        } else {
            let text = licenses::format_summary_text()?;
            let _ = console::write_stdout_text(&text);
        }
        return Ok(0);
    }
    if json {
        let report = licenses::report()?;
        write_json(&report)
            .map_err(|e| Failure::from_code(ErrorCode::OutputWriteFailed, e.to_string()))?;
    } else {
        let text = licenses::format_text()?;
        let _ = console::write_stdout_text(&text);
    }
    Ok(0)
}

fn run_help(raw: &[OsString], help_index: usize) -> Result<u8, Failure> {
    let mut requested = raw.to_vec();
    requested.remove(help_index);
    let topic = cli::explicit(&requested);
    if let Some((index, _)) = topic {
        requested.remove(index);
    }
    let args =
        cli::Args::parse_args(&requested).map_err(|error| cli::parse_error(error, raw, None))?;
    if !args.inputs.is_empty() || topic.is_some_and(|(_, cmd)| cmd == ExplicitCommand::Help) {
        return Err(Failure::from_code(
            ErrorCode::InvalidArguments,
            "unknown help topic; use `mdspdf help` or `mdspdf help COMMAND`",
        ));
    }
    match topic.map(|(_, cmd)| cmd) {
        Some(cmd @ (ExplicitCommand::Qpdf | ExplicitCommand::Pandoc)) => {
            advanced::print_help(cmd);
        }
        other => cli::print_help_command(other),
    }
    Ok(0)
}

fn render_result(
    operation: Operation,
    args: &cli::Args,
    report: &serde_json::Value,
    json: bool,
) -> Result<u8, Failure> {
    let code = if report["status"] == "partial" && operation != Operation::ExtractText {
        7
    } else {
        0
    };
    if json {
        write_json(report)
            .map_err(|e| Failure::from_code(ErrorCode::OutputWriteFailed, e.to_string()))?;
        return Ok(code);
    }
    if operation == Operation::Info {
        let text = format_info_text(report, args.outline);
        let _ = console::write_stdout_text(&text);
    } else if operation == Operation::Search {
        let text = format_search_text(report);
        let _ = console::write_stdout_text(&text);
    } else if operation == Operation::Doctor {
        let pretty = serde_json::to_string_pretty(report)
            .map_err(|e| Failure::from_code(ErrorCode::InternalError, e.to_string()))?;
        let _ = console::write_stdout_text(&format!("{pretty}\n"));
    } else if let Some(summary) = output_summary(operation, report) {
        let _ = console::write_stderr_text(&summary);
    } else if report["outputs"].as_array().is_some_and(|s| !s.is_empty()) {
        let _ = console::write_stderr_text(&format!("Generated {}\n", report["outputs"]));
    }
    for warning in report["warnings"].as_array().into_iter().flatten() {
        let _ = console::write_stderr_text(&format!("Warning: {warning}\n"));
    }
    Ok(code)
}

fn format_info_text(report: &serde_json::Value, outline_only: bool) -> String {
    let outline = report["outline"].as_array();
    if outline_only {
        return format_outline_lines(outline);
    }
    let mut text = format!(
        "{} pages; PDF {}; encrypted: {}\nTitle: {}\nAuthor: {}\nPages needing OCR: {}; visual-only pages: {}; signatures: {}\n",
        report["pages"],
        report["pdf_version"].as_str().unwrap_or("?"),
        report["encrypted"],
        report["metadata"]["Title"].as_str().unwrap_or("(not set)"),
        report["metadata"]["Author"].as_str().unwrap_or("(not set)"),
        report["pages_needing_ocr"],
        report["visual_only_pages"],
        report["signatures"]
    );
    if let Some(tokens) = report["estimated_tokens"].as_u64() {
        text.push_str(&format!(
            "Estimated tokens: ~{tokens} (scan: {})\n",
            report["scan_mode"].as_str().unwrap_or("full")
        ));
    }
    if let Some(items) = outline
        && !items.is_empty()
    {
        text.push_str(&format!("Outline ({} entries):\n", items.len()));
        text.push_str(&format_outline_lines(Some(items)));
    }
    text
}

fn format_outline_lines(outline: Option<&Vec<serde_json::Value>>) -> String {
    let Some(items) = outline.filter(|list| !list.is_empty()) else {
        return "(no outline)\n".to_owned();
    };
    let mut out = String::new();
    for item in items.iter().take(64) {
        let level = item["level"].as_u64().unwrap_or(1).saturating_sub(1) as usize;
        let indent = "  ".repeat(level.min(8));
        let title = item["title"].as_str().unwrap_or("");
        if let Some(page) = item["page"].as_u64() {
            out.push_str(&format!("{indent}- {title} (p.{page})\n"));
        } else {
            out.push_str(&format!("{indent}- {title}\n"));
        }
    }
    if items.len() > 64 {
        out.push_str(&format!(
            "... ({} more outline entries; pass --json for full outline)\n",
            items.len() - 64
        ));
    }
    out
}

fn format_search_text(report: &serde_json::Value) -> String {
    let Some(matches) = report["matches"].as_array() else {
        return String::new();
    };
    if matches.is_empty() {
        return String::new();
    }
    let multi = report["files_searched"].as_u64().unwrap_or(1) > 1;
    let mut out = String::new();
    for hit in matches {
        let prefix = if multi {
            format!("{}:", hit["file"].as_str().unwrap_or(""))
        } else {
            String::new()
        };
        let page = hit["page"].as_u64().unwrap_or(0);
        let section = hit["section"]
            .as_str()
            .map(|s| format!(" [{s}]"))
            .unwrap_or_default();
        if let Some(before) = hit["context_before"].as_array() {
            for line in before {
                if let Some(text) = line.as_str() {
                    out.push_str(&format!("{prefix}p.{page}- {text}\n"));
                }
            }
        }
        out.push_str(&format!(
            "{prefix}p.{page}{section}: {}\n",
            hit["text"].as_str().unwrap_or("")
        ));
        if let Some(after) = hit["context_after"].as_array() {
            for line in after {
                if let Some(text) = line.as_str() {
                    out.push_str(&format!("{prefix}p.{page}- {text}\n"));
                }
            }
        }
    }
    if report["truncated"].as_bool().unwrap_or(false) {
        out.push_str(&format!(
            "[Truncated at {} matches; pass -m/--max-matches N to see more]\n",
            matches.len()
        ));
    }
    out
}

fn output_summary(operation: Operation, report: &serde_json::Value) -> Option<String> {
    let output = report["outputs"].get(0);
    let destination = output.map_or_else(|| "stdout".to_owned(), ToString::to_string);
    match operation {
        Operation::Rotate => Some(format!(
            "rotate: rotated {} pages by {} degrees clockwise. Output: {destination}\n",
            report["rotated_pages"].as_array()?.len(),
            report["degrees"].as_u64()?,
        )),
        Operation::Split => {
            let parts = report["parts"].as_array()?;
            let pages: usize = parts
                .iter()
                .filter_map(|part| part["pages"].as_array().map(Vec::len))
                .sum();
            Some(format!(
                "split: split {pages} pages into {} files. Output directory: {}\n",
                parts.len(),
                report["output_directory"],
            ))
        }
        Operation::ExtractPages => Some(format!(
            "extract-pages: extracted {} pages. Output: {destination}\n",
            report["pages"].as_u64()?,
        )),
        Operation::Baseline => Some(format!(
            "baseline: wrote extraction baseline. Output: {destination}\n"
        )),
        _ => None,
    }
}

fn write_json(value: &serde_json::Value) -> io::Result<()> {
    let mut out = io::stdout().lock();
    serde_json::to_writer(&mut out, value)?;
    out.write_all(b"\n")
}

#[cfg(feature = "test-hooks")]
fn install_cancel_hook() {
    if let Ok(value) = std::env::var("MDSPDF_TEST_CANCEL_AFTER_MS")
        && let Ok(ms) = value.parse::<u64>()
    {
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(ms));
            mdspdf_core::cancel::request();
        });
    }
}
