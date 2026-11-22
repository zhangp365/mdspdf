mod advanced;
mod app;
mod cli;
mod worker;

use mdspdf_core::Failure;
use std::{
    io::{self, Write},
    path::Path,
};

fn main() -> std::process::ExitCode {
    let raw = std::env::args_os().collect::<Vec<_>>();
    #[cfg(feature = "test-hooks")]
    if raw.get(1).is_some_and(|s| s == "--version")
        && let Some(version) = std::env::var_os("MDSPDF_TEST_PANDOC_VERSION")
    {
        if version == "exit:9" {
            return std::process::ExitCode::from(9);
        }
        println!("pandoc {}", version.to_string_lossy());
        return std::process::ExitCode::SUCCESS;
    }
    if raw.get(1).is_some_and(|s| s == "__worker") {
        let outcome = std::panic::catch_unwind(|| {
            if let Some(response) = raw.get(3) {
                worker::respond(Path::new(&raw[2]), Path::new(response))
            } else {
                worker::execute(Path::new(&raw[2]))
            }
        });
        return std::process::ExitCode::from(match outcome {
            Ok(Ok(())) => 0,
            Ok(Err(e)) => {
                eprintln!("{e:#}");
                5
            }
            Err(_) => 1,
        });
    }
    let explicit = cli::explicit(&raw);
    let is_advanced = explicit
        .as_ref()
        .is_some_and(|(_, s)| ["qpdf", "pandoc"].contains(&s.as_str()));
    let json = if is_advanced {
        explicit
            .as_ref()
            .is_some_and(|(i, _)| cli::requested_json(&raw[..*i]))
    } else {
        cli::requested_json(&raw)
    };
    let mut operation = explicit.as_ref().map(|(_, s)| s.clone());
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(
        || -> Result<u8, Failure> {
            #[cfg(feature = "test-hooks")]
            if raw.get(1).is_some_and(|s| s == "__panic") {
                panic!("injected Rust panic");
            }
            if operation.as_deref() == Some("help") {
                let mut requested = raw.clone();
                requested.remove(explicit.as_ref().unwrap().0);
                let topic = cli::explicit(&requested);
                if let Some((index, _)) = &topic {
                    requested.remove(*index);
                }
                let args = cli::Args::parse_args(&requested)
                    .map_err(|error| cli::parse_error(error, &raw))?;
                if !args.inputs.is_empty() || topic.as_ref().is_some_and(|(_, s)| s == "help") {
                    return Err(Failure::new(
                        2,
                        "invalid_arguments",
                        "未知帮助主题，请使用 mdspdf help 或 mdspdf help COMMAND",
                    ));
                }
                let topic = topic.as_ref().map(|(_, s)| s.as_str());
                if let Some(command @ ("qpdf" | "pandoc")) = topic {
                    advanced::print_help(command);
                } else {
                    cli::print_help(topic);
                }
                return Ok(0);
            }
            if is_advanced {
                return advanced::execute(&raw, explicit.as_ref().unwrap(), json);
            }
            let mut normalized = raw.clone();
            if let Some((index, _)) = &explicit {
                normalized.remove(*index);
            }
            let mut args = cli::Args::parse_args(&normalized)
                .map_err(|error| cli::parse_error(error, &raw))?;
            if args.help {
                cli::print_help(operation.as_deref());
                return Ok(0);
            }
            if args.version {
                println!(
                    "mdspdf {}\nqpdf 12.4.2\npdf-inspector 1.26.1\nPandoc >= 3.10（按需使用系统版本）",
                    env!("CARGO_PKG_VERSION")
                );
                return Ok(0);
            }
            args.infer_output(operation.as_deref());
            let route = cli::route(&args, operation.as_deref())?;
            operation = Some(route.operation.clone());
            if route.operation == "skill" {
                print!("{}", include_str!("../../../assets/SKILL.md"));
                return Ok(0);
            }
            let report = app::execute(&args, &route, &raw)?;
            let code = if report["status"] == "partial" { 7 } else { 0 };
            if json {
                write_json(&report)
                    .map_err(|e| Failure::new(5, "output_write_failed", e.to_string()))?;
            } else if route.operation == "info" {
                println!(
                    "{} 页；PDF {}；加密：{}",
                    report["pages"],
                    report["pdf_version"].as_str().unwrap_or("?"),
                    report["encrypted"]
                );
                println!(
                    "标题：{}",
                    report["metadata"]["Title"].as_str().unwrap_or("未设置")
                );
                println!(
                    "作者：{}",
                    report["metadata"]["Author"].as_str().unwrap_or("未设置")
                );
                println!(
                    "需 OCR 页面：{}；签名：{}",
                    report["pages_needing_ocr"], report["signatures"]
                );
            } else if route.operation == "doctor" {
                println!("{}", serde_json::to_string_pretty(&report).unwrap());
            } else if report["outputs"].as_array().is_some_and(|s| !s.is_empty()) {
                eprintln!("已生成 {}", report["outputs"]);
            }
            if !json {
                for warning in report["warnings"].as_array().into_iter().flatten() {
                    eprintln!("警告：{warning}");
                }
            }
            Ok(code)
        },
    ));
    let code = match outcome {
        Ok(Ok(code)) => code,
        Ok(Err(error)) => {
            if json {
                let _ = write_json(&error.report(operation.as_deref()));
            }
            eprintln!("{error}");
            error.exit
        }
        Err(_) => {
            let error = Failure::new(1, "internal_error", "已捕获 Rust panic");
            if json {
                let _ = write_json(&error.report(operation.as_deref()));
            }
            eprintln!("{error}");
            1
        }
    };
    std::process::ExitCode::from(code)
}

fn write_json(value: &serde_json::Value) -> io::Result<()> {
    let mut out = io::stdout().lock();
    serde_json::to_writer(&mut out, value)?;
    out.write_all(b"\n")
}
