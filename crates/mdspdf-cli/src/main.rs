mod worker;

use anyhow::{Context, Result, ensure};
use clap::{Parser, Subcommand};
use engine_qpdf::Rotation;
use mdspdf_core::{Deadline, Output, ProcessError, run};
use std::{
    ffi::OsString,
    fs::{self, File},
    path::{Path, PathBuf},
    time::Duration,
};
use worker::Request;

#[derive(Parser)]
#[command(
    name = "mdspdf",
    version,
    about = "M0 原型：静态 qpdf 与系统 Pandoc 验证",
    long_about = "M0 原型，尚未提供完整 Agent CLI 或签名保护。请使用测试文件。\n\n示例：\n  mdspdf merge a.pdf b.pdf -o merged.pdf\n  mdspdf rotate a.pdf --degrees 90 -o rotated.pdf\n  mdspdf convert notes.md -o notes.docx --reference-doc style.docx\n  mdspdf baseline a.pdf -o baseline.json"
)]
struct Cli {
    #[arg(long, global = true, default_value = "60", value_parser = clap::value_parser!(u64).range(1..=86400))]
    timeout_seconds: u64,
    #[command(subcommand)]
    command: Operation,
}

#[derive(Subcommand)]
enum Operation {
    /// 合并 PDF，按输入顺序保留全部页面
    Merge {
        #[arg(required = true, num_args = 2..)]
        inputs: Vec<PathBuf>,
        #[arg(short, long)]
        output: PathBuf,
    },
    /// 顺时针旋转全部页面（90、180、270）
    Rotate {
        input: PathBuf,
        #[arg(long)]
        degrees: u16,
        #[arg(short, long)]
        output: PathBuf,
    },
    /// 中文 Markdown → DOCX；图片相对输入目录解析
    Convert {
        input: PathBuf,
        #[arg(short, long)]
        output: PathBuf,
        #[arg(long)]
        reference_doc: Option<PathBuf>,
    },
    /// 采集单份 PDF 的 Markdown、OCR 提示与提取耗时，供人工评分
    Baseline {
        input: PathBuf,
        #[arg(short, long)]
        output: PathBuf,
    },
    #[command(name = "__worker", hide = true)]
    Worker { request: PathBuf },
}

fn main() -> std::process::ExitCode {
    let outcome = std::panic::catch_unwind(|| execute(Cli::parse()));
    let code = match outcome {
        Ok(Ok(())) => 0,
        Ok(Err(error)) => {
            eprintln!("{error:#}");
            if error.chain().any(|e| {
                matches!(
                    e.downcast_ref::<ProcessError>(),
                    Some(ProcessError::Timeout)
                )
            }) {
                6
            } else if let Some(code) = error.downcast_ref::<ExitCode>() {
                code.0
            } else {
                5
            }
        }
        Err(_) => {
            eprintln!("internal_error: Rust panic");
            1
        }
    };
    std::process::ExitCode::from(code)
}

#[derive(Debug)]
struct ExitCode(u8);
impl std::fmt::Display for ExitCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "退出码 {}", self.0)
    }
}
impl std::error::Error for ExitCode {}

fn input_file(path: &Path) -> Result<PathBuf> {
    let path =
        fs::canonicalize(path).with_context(|| format!("无法访问输入：{}", path.display()))?;
    ensure!(path.is_file(), "输入须为文件：{}", path.display());
    File::open(&path)?;
    Ok(path)
}

fn prepare(output: &Path, inputs: &[PathBuf]) -> Result<Output> {
    Output::prepare(output, inputs).map_err(|e| e.context(ExitCode(2)))
}

fn execute(cli: Cli) -> Result<()> {
    if let Operation::Worker { request } = &cli.command {
        return worker::execute(request);
    }
    let deadline = Deadline::after(Duration::from_secs(cli.timeout_seconds));
    let task = tempfile::tempdir()?;
    let output = match cli.command {
        Operation::Worker { .. } => unreachable!(),
        Operation::Merge { inputs, output } => {
            let inputs = inputs
                .iter()
                .map(|p| input_file(p))
                .collect::<Result<Vec<_>>>()
                .map_err(|e| e.context(ExitCode(2)))?;
            let staged = prepare(&output, &inputs)?;
            work(
                &Request::Merge {
                    inputs,
                    output: staged.path().to_owned(),
                },
                task.path(),
                deadline,
            )?;
            staged
        }
        Operation::Rotate {
            input,
            degrees,
            output,
        } => {
            Rotation::new(degrees).map_err(|e| e.context(ExitCode(2)))?;
            let input = input_file(&input).map_err(|e| e.context(ExitCode(2)))?;
            let staged = prepare(&output, std::slice::from_ref(&input))?;
            work(
                &Request::Rotate {
                    input,
                    output: staged.path().to_owned(),
                    degrees,
                },
                task.path(),
                deadline,
            )?;
            staged
        }
        Operation::Baseline { input, output } => {
            let input = input_file(&input).map_err(|e| e.context(ExitCode(2)))?;
            let staged = prepare(&output, std::slice::from_ref(&input))?;
            work(
                &Request::Baseline {
                    input,
                    output: staged.path().to_owned(),
                },
                task.path(),
                deadline,
            )?;
            staged
        }
        Operation::Convert {
            input,
            output,
            reference_doc,
        } => {
            if !input
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("md") || e.eq_ignore_ascii_case("gfm"))
            {
                return Err(anyhow::anyhow!("M0 convert 仅接受 Markdown 输入").context(ExitCode(2)));
            }
            if !output
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("docx"))
            {
                return Err(anyhow::anyhow!("M0 convert 仅支持 DOCX 输出").context(ExitCode(2)));
            }
            let input = input_file(&input).map_err(|e| e.context(ExitCode(2)))?;
            let reference = reference_doc
                .as_deref()
                .map(input_file)
                .transpose()
                .map_err(|e| e.context(ExitCode(2)))?;
            let mut inputs = vec![input.clone()];
            inputs.extend(reference.iter().cloned());
            let staged = prepare(&output, &inputs)?;
            let pandoc =
                engine_pandoc::Pandoc::discover(deadline).map_err(|e| e.context(ExitCode(8)))?;
            pandoc.to_docx(&input, staged.path(), reference.as_deref(), deadline)?;
            verify_docx(staged.path())?;
            eprintln!("Pandoc {}", pandoc.version());
            staged
        }
    };
    ensure!(!deadline.expired(), ProcessError::Timeout);
    let path = output.commit()?;
    println!("已生成 {}", path.display());
    Ok(())
}

fn work(request: &Request, task: &Path, deadline: Deadline) -> Result<()> {
    let file = task.join("request.json");
    fs::write(&file, serde_json::to_vec(request)?)?;
    let log = run(
        &std::env::current_exe()?,
        &[OsString::from("__worker"), file.into_os_string()],
        deadline,
    )?;
    if !log.trim().is_empty() {
        eprint!("{log}");
    }
    Ok(())
}

fn verify_docx(path: &Path) -> Result<()> {
    let mut archive = zip::ZipArchive::new(File::open(path)?)?;
    for entry in [
        "[Content_Types].xml",
        "word/document.xml",
        "word/_rels/document.xml.rels",
    ] {
        ensure!(
            archive.by_name(entry)?.size() > 0,
            "DOCX 缺少必要条目：{entry}"
        );
    }
    Ok(())
}
