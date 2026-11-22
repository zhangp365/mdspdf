use crate::{app, cli, worker::Request};
use mdspdf_core::{Deadline, Failure};
use serde_json::{Value, json};
use std::{
    ffi::OsString,
    fs,
    io::{self, IsTerminal},
    path::{Path, PathBuf},
    time::Duration,
};

const PANDOC_HELP: &str = "mdspdf pandoc [本地输入] [-f FORMAT] [-t FORMAT] [-o FILE]\n支持 --defaults FILE、--reference-doc FILE、--template FILE、--resource-path PATH、\n--standalone/-s、--toc、--number-sections、--metadata/-M、--variable/-V、\n--wrap、--columns、--highlight-style、--print-default-data-file=reference.docx。\n支持 stdin/stdout，保留系统 Pandoc 标准流与正常退出码。\n格式：gfm、markdown、commonmark、plain、docx、html、html5（含内置方言扩展）。\n配置键：input-files、output-file、from/to、reader/writer、reference-doc、template、\nresource-path、standalone、toc/table-of-contents、number-sections、metadata、variables、wrap、columns、highlight-style。\ndefaults 中 ${.} 指向配置文件目录；不支持嵌套配置、过滤器、自定义读写器和 PDF 输出。\nPandoc 3.10+ 安装：https://pandoc.org/installing.html\nWindows: winget install --source winget --exact --id JohnMacFarlane.Pandoc\n安装后运行 pandoc --version，再重试原命令。\n";

fn unsupported(message: impl Into<String>) -> Failure {
    Failure::new(2, "unsupported_option", message)
}

pub fn print_help(command: &str) {
    if command == "pandoc" {
        print!("{PANDOC_HELP}");
    } else {
        println!(
            "mdspdf qpdf [--show-npages | --check | --show-pages | --show-encryption | --check-linearization | --is-encrypted | --requires-password | --show-object=N[,G]] in.pdf\n支持 --with-images（与 --show-pages 配合）。仅提供检查；写入请用 mdspdf 自有命令。保留 qpdf 标准流与正常退出码。"
        );
    }
}

pub fn execute(
    raw: &[OsString],
    command: &(usize, String),
    json_mode: bool,
) -> Result<u8, Failure> {
    if json_mode {
        return Err(unsupported(
            "高级入口保留引擎标准流；JSON 报告请使用 mdspdf 自有命令",
        ));
    }
    let prefix = raw[..command.0].to_vec();
    let args = cli::Args::parse_args(&prefix)
        .map_err(|e| Failure::new(2, "invalid_arguments", e.to_string()))?;
    if !args.inputs.is_empty()
        || args.output.is_some()
        || args.from.is_some()
        || args.to.is_some()
        || args.pages.is_some()
        || args.every.is_some()
        || args.degrees.is_some()
        || args.reference_doc.is_some()
        || args.resource_path.is_some()
        || args.force
        || args.ignore_signatures
        || args.allow_partial
    {
        return Err(Failure::new(
            2,
            "invalid_arguments",
            "高级入口前仅接受 --timeout-seconds；引擎参数请放在子命令后",
        ));
    }
    let deadline = Deadline::after(Duration::from_secs(args.timeout_seconds));
    let forwarded = &raw[command.0 + 1..];
    if forwarded.iter().any(|s| s == "--help" || s == "-h") {
        print_help(&command.1);
        return Ok(0);
    }
    if command.1 == "qpdf" {
        return qpdf(forwarded, deadline);
    }
    let task =
        tempfile::tempdir().map_err(|e| Failure::new(5, "output_write_failed", e.to_string()))?;
    let (forwarded, binary_stdout) = pandoc_args(forwarded, task.path())?;
    if binary_stdout && io::stdout().is_terminal() {
        return Err(Failure::new(
            2,
            "binary_stdout_requires_redirect",
            "二进制或无法判定类型的 Pandoc stdout 须重定向",
        ));
    }
    let pandoc = app::discover(deadline, raw)?;
    let code = pandoc
        .advanced(&forwarded, deadline)
        .map_err(app::process_error)?;
    Ok(code.clamp(0, 255) as u8)
}

fn qpdf(args: &[OsString], deadline: Deadline) -> Result<u8, Failure> {
    let mut config = json!({});
    let mut input = None;
    let mut positional = false;
    let mut action = false;
    for arg in args {
        let text = arg
            .to_str()
            .ok_or_else(|| unsupported("qpdf 参数须为 UTF-8"))?;
        if text == "--" && !positional {
            positional = true;
            continue;
        }
        if text.starts_with('-') && !positional {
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
                        "不支持 qpdf 选项 {key}；请查看 mdspdf qpdf --help"
                    )));
                }
            };
            if key == "--show-object" {
                if value.is_empty()
                    || !value
                        .split(',')
                        .all(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
                    || value.split(',').count() > 2
                {
                    return Err(Failure::new(
                        2,
                        "invalid_arguments",
                        "--show-object 须为 N 或 N,G",
                    ));
                }
            } else if !value.is_empty() {
                return Err(Failure::new(
                    2,
                    "invalid_arguments",
                    "该 qpdf 检查选项不接受值",
                ));
            }
            action |= key != "--with-images";
            config[json_key] = json!(value);
        } else {
            if input.is_some() {
                return Err(Failure::new(
                    2,
                    "invalid_arguments",
                    "qpdf 检查只接受一个输入",
                ));
            }
            input = Some(app::input(Path::new(arg))?);
        }
    }
    if !action {
        return Err(Failure::new(
            2,
            "invalid_arguments",
            "须指定 qpdf 检查选项，请查看 mdspdf qpdf --help",
        ));
    }
    let input = input.ok_or_else(|| Failure::new(2, "invalid_arguments", "缺少 qpdf 输入文件"))?;
    config["inputFile"] = json!(input);
    let task =
        tempfile::tempdir().map_err(|e| Failure::new(5, "output_write_failed", e.to_string()))?;
    let file = task.path().join("check.json");
    fs::write(&file, serde_json::to_vec(&Request::Check(config)).unwrap())
        .map_err(|e| Failure::new(5, "output_write_failed", e.to_string()))?;
    let code = mdspdf_core::run_inherited(
        &std::env::current_exe().map_err(|e| Failure::new(1, "internal_error", e.to_string()))?,
        &["__worker".into(), file.into_os_string()],
        deadline,
    )
    .map_err(|e| app::process_error(e.into()))?;
    Ok(code.clamp(0, 255) as u8)
}

fn check_format(value: &str) -> Result<(), Failure> {
    let base = value.split(['+', '-']).next().unwrap_or("");
    if ![
        "gfm",
        "markdown",
        "markdown_strict",
        "markdown_phpextra",
        "markdown_mmd",
        "commonmark",
        "commonmark_x",
        "plain",
        "docx",
        "html",
        "html5",
    ]
    .contains(&base)
    {
        return Err(unsupported(format!(
            "不支持的 Pandoc 读写器：{value}；不支持自定义读写器和 PDF 输出"
        )));
    }
    Ok(())
}

fn local_file(value: &str) -> Result<PathBuf, Failure> {
    if value.contains("://") {
        return Err(unsupported("只支持本地输入和资源"));
    }
    app::input(Path::new(value))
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
        return Err(unsupported("Pandoc 高级入口不支持 PDF 输出"));
    }
    *output = Some(value.into());
    if writer.is_none() {
        *writer = Path::new(value)
            .extension()
            .and_then(|s| s.to_str())
            .map(str::to_owned);
    }
    Ok(())
}

fn pandoc_args(args: &[OsString], task: &Path) -> Result<(Vec<OsString>, bool), Failure> {
    let mut result = Vec::new();
    let mut writer = None;
    let mut output = None;
    let mut print_data = false;
    let mut i = 0;
    let mut positional = false;
    while i < args.len() {
        let text = args[i]
            .to_str()
            .ok_or_else(|| unsupported("Pandoc 参数须为 UTF-8"))?;
        if text == "--" && !positional {
            positional = true;
            result.push(args[i].clone());
            i += 1;
            continue;
        }
        if !text.starts_with('-') || text == "-" || positional {
            if text != "-" {
                local_file(text)?;
            }
            result.push(args[i].clone());
            i += 1;
            continue;
        }
        let (key, inline) = if let Some((k, v)) = text.split_once('=') {
            (k, Some(v))
        } else if text
            .get(..2)
            .is_some_and(|key| ["-o", "-f", "-t", "-d", "-M", "-V"].contains(&key))
            && text.len() > 2
        {
            (&text[..2], Some(&text[2..]))
        } else {
            (text, None)
        };
        if [
            "--standalone",
            "-s",
            "--toc",
            "--table-of-contents",
            "--number-sections",
            "-N",
            "--version",
        ]
        .contains(&key)
        {
            if inline.is_some() {
                return Err(unsupported("该开关不接受值"));
            }
            result.push(args[i].clone());
            i += 1;
            continue;
        }
        if ![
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
        ]
        .contains(&key)
        {
            return Err(unsupported(format!(
                "不支持 Pandoc 选项 {key}；请查看 mdspdf pandoc --help"
            )));
        }
        let value = if let Some(v) = inline {
            v
        } else {
            i += 1;
            args.get(i)
                .and_then(|s| s.to_str())
                .ok_or_else(|| Failure::new(2, "invalid_arguments", format!("{key} 缺少值")))?
        };
        match key {
            "-f" | "--from" => check_format(value)?,
            "-t" | "--to" => {
                check_format(value)?;
                writer = Some(value.into());
            }
            "-o" | "--output" => output_format(value, &mut writer, &mut output)?,
            "--reference-doc" | "--template" => {
                local_file(value)?;
            }
            "--print-default-data-file" => {
                if value != "reference.docx" {
                    return Err(unsupported("仅支持导出 reference.docx"));
                }
                print_data = true;
            }
            "-d" | "--defaults" => {
                let path = local_file(value)?;
                let normalized = defaults(&path, &mut writer, &mut output)?;
                let staged = task.join(format!("defaults-{i}.yaml"));
                fs::write(&staged, normalized)
                    .map_err(|e| Failure::new(5, "output_write_failed", e.to_string()))?;
                result.extend([OsString::from("--defaults"), staged.into_os_string()]);
                i += 1;
                continue;
            }
            _ => {}
        }
        result.extend([OsString::from(key), OsString::from(value)]);
        i += 1;
    }
    let binary = print_data
        || writer.as_deref().is_some_and(|w| {
            !matches!(
                w.split(['+', '-']).next(),
                Some(
                    "gfm"
                        | "markdown"
                        | "plain"
                        | "html"
                        | "html5"
                        | "commonmark"
                        | "commonmark_x"
                        | "md"
                        | "txt"
                )
            )
        });
    Ok((result, binary && output.as_deref().is_none_or(|s| s == "-")))
}

fn defaults(
    path: &Path,
    writer: &mut Option<String>,
    output: &mut Option<String>,
) -> Result<String, Failure> {
    let directory = path.parent().unwrap().to_string_lossy();
    // Windows verbatim 路径不接受 /，而 ${.}/file 是正常的 Pandoc 配置写法。
    #[cfg(windows)]
    let directory = if let Some(unc) = directory.strip_prefix("\\\\?\\UNC\\") {
        format!("\\\\{unc}")
    } else {
        directory
            .strip_prefix("\\\\?\\")
            .unwrap_or(&directory)
            .to_owned()
    };
    let text =
        fs::read_to_string(path).map_err(|e| Failure::new(2, "path_unreachable", e.to_string()))?;
    let yaml: serde_yaml::Value = serde_yaml::from_str(&text)
        .map_err(|e| Failure::new(2, "invalid_arguments", format!("无效 defaults：{e}")))?;
    let mut value = serde_json::to_value(yaml)
        .map_err(|e| Failure::new(2, "invalid_arguments", e.to_string()))?;
    let map = value
        .as_object_mut()
        .ok_or_else(|| Failure::new(2, "invalid_arguments", "defaults 须为键值对象"))?;
    for (key, value) in map {
        if ![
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
        ]
        .contains(&key.as_str())
        {
            return Err(unsupported(format!("不支持 defaults 配置键：{key}")));
        }
        let path_key = [
            "input-files",
            "output-file",
            "reference-doc",
            "template",
            "resource-path",
        ]
        .contains(&key.as_str());
        if path_key {
            let mut expand = |v: &mut Value| -> Result<(), Failure> {
                let text = v
                    .as_str()
                    .ok_or_else(|| Failure::new(2, "invalid_arguments", "配置路径须为字符串"))?;
                let expanded = text.replace("${.}", &directory);
                if ["input-files", "reference-doc", "template"].contains(&key.as_str())
                    && expanded != "-"
                {
                    local_file(&expanded)?;
                }
                if key == "output-file" {
                    output_format(&expanded, writer, output)?;
                }
                *v = json!(expanded);
                Ok(())
            };
            if let Some(values) = value.as_array_mut() {
                for value in values {
                    expand(value)?;
                }
            } else {
                expand(value)?;
            }
        } else if ["from", "to", "reader", "writer"].contains(&key.as_str()) {
            let format = value
                .as_str()
                .ok_or_else(|| Failure::new(2, "invalid_arguments", "配置格式须为字符串"))?;
            check_format(format)?;
            if key == "to" || key == "writer" {
                *writer = Some(format.into());
            }
        }
    }
    serde_json::to_string(&value).map_err(|e| Failure::new(1, "internal_error", e.to_string()))
}
