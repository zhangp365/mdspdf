use clap::{
    CommandFactory, FromArgMatches, Parser,
    error::{ContextKind, ContextValue},
};
use mdspdf_core::{ErrorCode, Failure, Format, Operation, console};
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

pub const HELP: &str = r#"mdspdf：面向 Agent 的 PDF CLI

示例：
  mdspdf info report.pdf
  mdspdf report.pdf -o report.docx
  mdspdf encrypt report.pdf --password-file password.txt -o locked.pdf
  mdspdf extract-images report.pdf -o images/
  mdspdf report.pdf -o report.md
  mdspdf merge a.pdf b.pdf -o merged.pdf
  mdspdf select -i report.pdf -p 5,1-3,1 -o excerpt.pdf
  mdspdf split report.pdf -o parts/
  mdspdf split report.pdf --every 5 -o parts/
  mdspdf split report.pdf --pages-per-part 5 --out parts/

命令：info、convert、merge、extract-pages（别名 select）、split、validate、rotate、optimize、encrypt、decrypt、extract-text、extract-images、baseline、doctor、skill
帮助：mdspdf help [命令] 或 mdspdf 命令 --help
高级入口：qpdf --help、pandoc --help；版本：--version
M3 规划：licenses

输入：位置参数或 -i/--input FILE；输出：-o/--output/--out FILE
转换可写 mdspdf source.pdf report.md；选页可写 mdspdf select source.pdf selected.pdf --pages 5,1-3,1。
合并末尾输出仅在路径不存在时识别。
通用参数：--json、--force、--timeout-seconds N（默认 60）、--password-file FILE
PDF：-p/--pages N-M,odd,even,last；拆分：--every/--size/--pages-per-part N
改写签名 PDF 须先告知用户影响，再决定 --ignore-signatures。
转换：-f/--from FORMAT、-t/--to FORMAT、--reference-doc FILE、--resource-path DIR、--docx-template auto|default|zh
--json 独占 stdout；文档用 -o FILE；二进制 stdout 须显式 -o - 并重定向。

转换：PDF → GFM / Markdown / HTML / TXT / DOCX；MD、DOCX、HTML 之间转换及纯文本导出。
需要 Pandoc 的路径要求 PATH 中有 Pandoc 3.10+。
Windows 安装：winget install --source winget --exact --id JohnMacFarlane.Pandoc
Linux：安装兼容的发行版包或官方包。安装后运行 pandoc --version，再重试原命令。
https://pandoc.org/installing.html
"#;

const VALUE_OPTIONS: &[&str] = &[
    "-i",
    "--input",
    "-o",
    "--output",
    "--out",
    "-f",
    "--from",
    "-t",
    "--to",
    "--pages",
    "-p",
    "--every",
    "--size",
    "--pages-per-part",
    "--degrees",
    "--password-file",
    "--owner-password-file",
    "--reference-doc",
    "--docx-template",
    "--resource-path",
    "--timeout-seconds",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExplicitCommand {
    Operation(Operation),
    Help,
    Qpdf,
    Pandoc,
}

impl ExplicitCommand {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Operation(op) => op.as_str(),
            Self::Help => "help",
            Self::Qpdf => "qpdf",
            Self::Pandoc => "pandoc",
        }
    }

    pub fn operation(self) -> Option<Operation> {
        match self {
            Self::Operation(op) => Some(op),
            _ => None,
        }
    }
}

pub fn print_help(command: Option<Operation>) {
    let usage = match command {
        Some(Operation::Info) => {
            "mdspdf info in.pdf [--json]\n默认显示页数、PDF 版本、标题、作者、加密、OCR 页与签名；--json 获取完整元数据。"
        }
        Some(Operation::Convert) => {
            "mdspdf convert in.pdf -o out.md\nmdspdf source.pdf report.md\nmdspdf convert notes.md -o notes.docx [--reference-doc style.docx]\n可用 -f/--from、-t/--to 指定格式；PDF 可用 --pages 选页。"
        }
        Some(Operation::Merge) => {
            "mdspdf merge first.pdf second.pdf -o merged.pdf\nmdspdf first.pdf second.pdf -o merged.pdf\nmdspdf merge first.pdf second.pdf merged.pdf\n保留输入顺序；末尾输出须为不存在的 PDF 路径，已有目标请明确使用 -o。"
        }
        Some(Operation::ExtractPages) => {
            "mdspdf extract-pages in.pdf --pages 5,1-3,1 -o out.pdf\nmdspdf select in.pdf out.pdf --pages 5,1-3,1\nmdspdf select --input in.pdf --pages 5,1-3,1 --output out.pdf\nmdspdf -i in.pdf -p 5,1-3,1 -o out.pdf\n保留指定页序与重复页。"
        }
        Some(Operation::Split) => {
            "mdspdf split in.pdf -o parts/\nmdspdf split in.pdf --every 5 -o parts/\nmdspdf split in.pdf --pages-per-part 5 --out parts/\n--size、--pages-per-part 是 --every 的别名；--out 是 --output 的别名。\n默认每页一份，N 须为正整数；输出须为新目录。"
        }
        Some(Operation::Rotate) => {
            "mdspdf rotate in.pdf --degrees 90 -o out.pdf\n角度为 90、180 或 270；可用 --pages 指定页面，按集合处理。"
        }
        Some(Operation::Validate) => "mdspdf validate in.pdf [--json]\n校验 PDF 结构，不改写文件。",
        Some(Operation::Baseline) => {
            "mdspdf baseline in.pdf -o baseline.json\n采集当前引擎的 PDF 提取基线。"
        }
        Some(Operation::Doctor) => "mdspdf doctor [--json]\n检查内置 PDF 引擎与系统 Pandoc 状态。",
        Some(Operation::Skill) => "mdspdf skill\n输出内嵌的 Agent 使用说明。",
        Some(Operation::ExtractText) => {
            "mdspdf extract-text in.pdf [--pages 1-3] [-o out.txt]\n省略 -o 写 stdout；--json 必须指定输出文件；--allow-partial 允许跳过 OCR 页。"
        }
        Some(Operation::ExtractImages) => {
            "mdspdf extract-images in.pdf [--pages 1-3] -o images/\n导出内嵌图片到新目录；不支持的图片通过 skipped_images 报告。"
        }
        Some(Operation::Optimize) => {
            "mdspdf optimize in.pdf -o out.pdf\n优化 PDF 结构；报告体积变化，未缩小仍提交。"
        }
        Some(Operation::Encrypt) => {
            "mdspdf encrypt in.pdf --password-file user.txt [--owner-password-file owner.txt] -o locked.pdf\nAES-256；至少提供一个密码文件；只给用户密码时兼作所有者密码；已加密输入请先 decrypt。"
        }
        Some(Operation::Decrypt) => {
            "mdspdf decrypt locked.pdf --password-file password.txt -o out.pdf\n接受打开密码或所有者密码；未加密输入仍写出副本并警告。"
        }
        _ => "",
    };
    if !usage.is_empty() {
        let _ = console::write_stdout_text(&format!("{usage}\n\n"));
    }
    let _ = console::write_stdout_text(HELP);
}

#[derive(Parser, Debug)]
#[command(name = "mdspdf", disable_help_flag = true, disable_version_flag = true)]
pub struct Args {
    pub inputs: Vec<PathBuf>,
    #[arg(short = 'i', long = "input")]
    pub named_inputs: Vec<PathBuf>,
    #[arg(skip)]
    trailing_positional: bool,
    #[arg(short, long, visible_alias = "out")]
    pub output: Option<PathBuf>,
    #[arg(short = 'f', long)]
    pub from: Option<String>,
    #[arg(short = 't', long)]
    pub to: Option<String>,
    #[arg(short = 'p', long)]
    pub pages: Option<String>,
    #[arg(long, visible_aliases = ["size", "pages-per-part"])]
    pub every: Option<u32>,
    #[arg(long)]
    pub degrees: Option<u16>,
    #[arg(long)]
    pub reference_doc: Option<PathBuf>,
    #[arg(long, value_parser = ["auto", "default", "zh"])]
    pub docx_template: Option<String>,
    #[arg(long)]
    pub password_file: Option<PathBuf>,
    #[arg(long)]
    pub owner_password_file: Option<PathBuf>,
    #[arg(long)]
    pub resource_path: Option<OsString>,
    #[arg(long)]
    pub json: bool,
    #[arg(long)]
    pub force: bool,
    #[arg(long)]
    pub ignore_signatures: bool,
    #[arg(long)]
    pub allow_partial: bool,
    #[arg(long, default_value="60", value_parser=clap::value_parser!(u64).range(1..=86400))]
    pub timeout_seconds: u64,
    #[arg(long, short = 'h')]
    pub help: bool,
    #[arg(long, short = 'V')]
    pub version: bool,
}

impl Args {
    pub fn parse_args(raw: &[OsString]) -> Result<Self, clap::Error> {
        let matches = Self::command().try_get_matches_from(raw)?;
        let mut args = Self::from_arg_matches(&matches)?;
        let last_positional = matches
            .indices_of("inputs")
            .and_then(|mut indices| indices.next_back());
        let last_named = matches
            .indices_of("named_inputs")
            .and_then(|mut indices| indices.next_back());
        args.trailing_positional =
            last_positional.is_some_and(|index| last_named.is_none_or(|named| index > named));
        let mut inputs = matches
            .indices_of("inputs")
            .into_iter()
            .flatten()
            .zip(std::mem::take(&mut args.inputs))
            .chain(
                matches
                    .indices_of("named_inputs")
                    .into_iter()
                    .flatten()
                    .zip(std::mem::take(&mut args.named_inputs)),
            )
            .collect::<Vec<_>>();
        inputs.sort_unstable_by_key(|(index, _)| *index);
        args.inputs = inputs.into_iter().map(|(_, path)| path).collect();
        Ok(args)
    }

    pub fn infer_output(&mut self, command: Option<Operation>) {
        if self.output.is_some() || !self.trailing_positional {
            return;
        }
        let conversion = self.inputs.len() == 2
            && matches!(command, None | Some(Operation::Convert))
            && Format::suffix(&self.inputs[0]).is_some()
            && Format::suffix(&self.inputs[1]).is_some()
            && (Format::suffix(&self.inputs[0]) != Some(Format::Pdf)
                || Format::suffix(&self.inputs[1]) != Some(Format::Pdf));
        let extract_pages = command == Some(Operation::ExtractPages) && self.inputs.len() == 2;
        let merge = self.inputs.len() >= 3
            && matches!(command, None | Some(Operation::Merge))
            && self.from.is_none()
            && self.to.is_none()
            && self
                .inputs
                .iter()
                .all(|p| Format::suffix(p) == Some(Format::Pdf))
            && self
                .inputs
                .last()
                .is_some_and(|p| matches!(p.try_exists(), Ok(false)));
        if conversion || extract_pages || merge {
            self.output = self.inputs.pop();
        }
    }
}

pub fn explicit(raw: &[OsString]) -> Option<(usize, ExplicitCommand)> {
    let mut i = 1;
    while i < raw.len() {
        let text = raw[i].to_string_lossy();
        if text == "--" {
            break;
        }
        if VALUE_OPTIONS.contains(&text.as_ref()) {
            i += 2;
            continue;
        }
        if text.starts_with('-') {
            i += 1;
            continue;
        }
        return parse_explicit_word(&text).map(|cmd| (i, cmd));
    }
    None
}

fn parse_explicit_word(word: &str) -> Option<ExplicitCommand> {
    match word {
        "help" => Some(ExplicitCommand::Help),
        "qpdf" => Some(ExplicitCommand::Qpdf),
        "pandoc" => Some(ExplicitCommand::Pandoc),
        other => Operation::parse(other).map(ExplicitCommand::Operation),
    }
}

pub fn requested_json(raw: &[OsString]) -> bool {
    let mut i = 1;
    while i < raw.len() {
        let text = raw[i].to_string_lossy();
        if text == "--" {
            break;
        }
        if VALUE_OPTIONS.contains(&text.as_ref()) {
            i += 2;
            continue;
        }
        if text == "--json" {
            return true;
        }
        i += 1;
    }
    false
}

pub fn parse_error(error: clap::Error, raw: &[OsString], operation: Option<Operation>) -> Failure {
    let mut failure = Failure::from_code(ErrorCode::InvalidArguments, error.to_string());
    let (Some(ContextValue::String(invalid)), Some(suggested)) = (
        error.get(ContextKind::InvalidArg),
        error.get(ContextKind::SuggestedArg),
    ) else {
        return failure;
    };
    let correction = match suggested {
        ContextValue::String(s) => Some(s.as_str()),
        ContextValue::Strings(s) => s.first().map(String::as_str),
        _ => None,
    };
    let Some(correction) = correction else {
        return failure;
    };
    if operation.is_some_and(|op| !op.allows_option(correction)) {
        return failure;
    }
    let mut retry = raw
        .iter()
        .map(|s| s.to_string_lossy().into_owned())
        .collect::<Vec<_>>();
    let replaced = retry.iter_mut().find_map(|word| {
        if word.as_str() == invalid {
            *word = correction.into();
            Some(())
        } else if let Some(rest) = word.strip_prefix(invalid.as_str())
            && rest.starts_with('=')
        {
            *word = format!("{correction}{rest}");
            Some(())
        } else {
            None
        }
    });
    if replaced.is_some() {
        failure = failure.with_details(serde_json::json!({"suggestions": [retry]}));
    }
    failure
}

#[derive(Debug)]
pub struct Route {
    pub operation: Operation,
    pub source: Option<Format>,
    pub target: Option<Format>,
}

pub fn route(args: &Args, explicit: Option<Operation>) -> Result<Route, Failure> {
    let source = if args.inputs.len() == 1 {
        Format::resolve(
            args.inputs.first().map(PathBuf::as_path),
            args.from.as_deref(),
        )?
    } else {
        None
    };
    let target = Format::resolve(args.output.as_deref(), args.to.as_deref())?;
    let operation = select_operation(args, explicit, source, target)?;
    validate_inputs(args, operation)?;
    validate_flags(args, operation)?;
    if operation == Operation::Convert {
        validate_convert(args, source, target)?;
    }
    validate_output_rules(args, operation, target)?;
    Ok(Route {
        operation,
        source,
        target,
    })
}

fn select_operation(
    args: &Args,
    explicit: Option<Operation>,
    source: Option<Format>,
    target: Option<Format>,
) -> Result<Operation, Failure> {
    if let Some(command) = explicit {
        return Ok(command);
    }
    if args.from.is_some() && args.to.is_some() {
        return Ok(Operation::Convert);
    }
    if args.inputs.len() == 1
        && source == Some(Format::Pdf)
        && args.output.is_none()
        && args.from.is_none()
        && args.to.is_none()
        && args.pages.is_none()
    {
        return Ok(Operation::Info);
    }
    if args.inputs.len() == 1
        && source == Some(Format::Pdf)
        && args.pages.is_some()
        && target == Some(Format::Pdf)
        && args.from.is_none()
        && args.to.is_none()
    {
        return Ok(Operation::ExtractPages);
    }
    if args.inputs.len() > 1 {
        let all_pdf = args
            .inputs
            .iter()
            .all(|p| Format::suffix(p) == Some(Format::Pdf));
        if all_pdf && target == Some(Format::Pdf) && args.from.is_none() {
            return Ok(Operation::Merge);
        }
        let message = if all_pdf && args.output.is_none() {
            "多个 PDF 缺少 -o 输出路径；已有的末尾 PDF 仍视为输入，请用 -o 明确输出"
        } else {
            "非 PDF 合并的多输入组合不受支持，请逐个转换"
        };
        return Err(Failure::from_code(ErrorCode::InvalidArguments, message));
    }
    if args.inputs.len() == 1 && source.is_some() && target.is_some() {
        return Ok(Operation::Convert);
    }
    Err(Failure::from_code(
        ErrorCode::InvalidArguments,
        "缺少输入或无法确定格式，请查看 mdspdf --help，必要时指定 -f 和 -t",
    ))
}

fn op_fail(operation: Operation, message: &str) -> Failure {
    Failure::from_code(ErrorCode::InvalidArguments, message)
        .with_details(serde_json::json!({"operation": operation.as_str()}))
}

fn validate_inputs(args: &Args, operation: Operation) -> Result<(), Failure> {
    if operation.expects_no_inputs() {
        if !args.inputs.is_empty() {
            return Err(op_fail(operation, "该命令不接受输入文件"));
        }
        return Ok(());
    }
    if operation == Operation::Merge {
        if args.inputs.len() < 2 {
            return Err(op_fail(operation, "merge 至少需要两个输入"));
        }
    } else if args.inputs.len() != 1 {
        return Err(op_fail(operation, "该命令需要且只接受一个输入"));
    }
    Ok(())
}

fn validate_flags(args: &Args, operation: Operation) -> Result<(), Failure> {
    if args.owner_password_file.is_some() && operation != Operation::Encrypt
        || args.password_file.is_some() && operation.expects_no_inputs()
    {
        return Err(op_fail(operation, "密码参数不适用于所选命令"));
    }
    if operation == Operation::Encrypt
        && args.password_file.is_none()
        && args.owner_password_file.is_none()
    {
        return Err(op_fail(
            operation,
            "encrypt 至少需要 --password-file 或 --owner-password-file",
        ));
    }
    if args.json && args.output.as_deref() == Some(Path::new("-")) {
        return Err(op_fail(
            operation,
            "--json 与 -o - 冲突，请给产物指定文件路径",
        ));
    }
    if args.allow_partial
        && (!matches!(operation, Operation::Convert | Operation::ExtractText)
            || args.output.is_none()
            || args.output.as_deref() == Some(Path::new("-")))
    {
        return Err(op_fail(
            operation,
            "--allow-partial 仅用于转换并须指定输出文件",
        ));
    }
    if args.every.is_some() && operation != Operation::Split
        || args.degrees.is_some() && operation != Operation::Rotate
        || args.pages.is_some() && !operation.allows_pages()
    {
        return Err(op_fail(operation, "参数不适用于所选命令"));
    }
    if args.ignore_signatures && !operation.is_pdf_rewrite()
        || args.force && !operation.allows_force()
    {
        return Err(op_fail(operation, "覆盖或签名参数不适用于所选命令"));
    }
    if (args.docx_template.is_some()
        || args.reference_doc.is_some()
        || args.resource_path.is_some()
        || args.from.is_some()
        || args.to.is_some())
        && operation != Operation::Convert
    {
        return Err(op_fail(operation, "格式、模板和资源参数仅用于 convert"));
    }
    Ok(())
}

fn validate_convert(
    args: &Args,
    source: Option<Format>,
    target: Option<Format>,
) -> Result<(), Failure> {
    let op = Operation::Convert;
    let (Some(source), Some(target)) = (source, target) else {
        return Err(op_fail(op, "convert 需要通过后缀或 -f/-t 指定源和目标格式"));
    };
    if target == Format::Pdf || source == Format::Txt || source == target {
        return Err(Failure::from_code(
            ErrorCode::UnsupportedFormat,
            format!("首版不支持 {} → {}", source.name(), target.name()),
        )
        .with_details(serde_json::json!({"operation": op.as_str()})));
    }
    if args.password_file.is_some() && source != Format::Pdf {
        return Err(op_fail(op, "--password-file 仅用于 PDF 输入"));
    }
    if args.pages.is_some() && source != Format::Pdf {
        return Err(op_fail(op, "--pages 仅支持 PDF 输入"));
    }
    if args.allow_partial && source != Format::Pdf {
        return Err(op_fail(op, "--allow-partial 仅支持 PDF 输入"));
    }
    if args.json && args.output.is_none() {
        return Err(op_fail(op, "--json 独占 stdout，转换须指定 -o 文件路径"));
    }
    if args.output.is_none()
        && !matches!(
            target,
            Format::Gfm | Format::Markdown | Format::Txt | Format::Html
        )
    {
        return Err(op_fail(op, "二进制转换须指定 -o FILE 或 -o -"));
    }
    Ok(())
}

fn validate_output_rules(
    args: &Args,
    operation: Operation,
    target: Option<Format>,
) -> Result<(), Failure> {
    if operation == Operation::ExtractText {
        if args.json && args.output.is_none() {
            return Err(op_fail(operation, "--json 独占 stdout，请指定 -o 文件路径"));
        }
        if target.is_some_and(|f| f != Format::Txt) {
            return Err(op_fail(
                operation,
                "extract-text 输出须为 .txt 或无后缀文件",
            ));
        }
    }
    if operation.requires_output() && args.output.is_none() {
        let message = if operation == Operation::Merge {
            "merge 缺少 -o 输出路径；已有的末尾 PDF 仍视为输入，请用 -o 明确输出"
        } else {
            "缺少 -o 输出路径"
        };
        return Err(op_fail(operation, message));
    }
    if operation.is_pdf_file_output() && target.is_some_and(|f| f != Format::Pdf) {
        return Err(op_fail(
            operation,
            "PDF 改写命令的输出后缀须为 .pdf，或使用无已知后缀的文件名",
        ));
    }
    if operation.rejects_output() && args.output.is_some() {
        return Err(op_fail(operation, "该命令不接受 -o"));
    }
    if matches!(operation, Operation::Split | Operation::ExtractImages)
        && (args.every == Some(0) || args.output.as_deref() == Some(Path::new("-")))
    {
        return Err(op_fail(
            operation,
            "split --every 须为正整数，输出须为新目录",
        ));
    }
    if operation == Operation::Rotate && !matches!(args.degrees, Some(90 | 180 | 270)) {
        return Err(op_fail(operation, "rotate 须指定 --degrees 90、180 或 270"));
    }
    if operation == Operation::ExtractPages && args.pages.is_none() {
        return Err(op_fail(operation, "extract-pages 须指定 --pages"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn selected(words: &[&str]) -> Result<Operation, Failure> {
        let mut raw = std::iter::once("mdspdf")
            .chain(words.iter().copied())
            .map(OsString::from)
            .collect::<Vec<_>>();
        let command = explicit(&raw);
        if let Some((i, _)) = &command {
            raw.remove(*i);
        }
        let op = command.and_then(|(_, cmd)| cmd.operation());
        let mut args = Args::parse_args(&raw).unwrap();
        args.infer_output(op);
        route(&args, op).map(|r| r.operation)
    }

    #[test]
    fn routing_table() {
        for (words, wanted) in [
            (vec!["a.PDF"], Operation::Info),
            (
                vec!["a.pdf", "--pages", "5,1-3,1", "-o", "b.pdf"],
                Operation::ExtractPages,
            ),
            (vec!["a.pdf", "b.pdf", "-o", "c.pdf"], Operation::Merge),
            (vec!["a.pdf", "-o", "b.md"], Operation::Convert),
            (vec!["a.pdf", "b.md"], Operation::Convert),
            (vec!["convert", "a.pdf", "b.md"], Operation::Convert),
            (
                vec!["-i", "a.pdf", "-p", "5,1-3,1", "-o", "b.pdf"],
                Operation::ExtractPages,
            ),
            (
                vec![
                    "select", "--input", "a.pdf", "--pages", "5,1-3,1", "-o", "b.pdf",
                ],
                Operation::ExtractPages,
            ),
            (
                vec!["select", "a.pdf", "b.pdf", "--pages", "5,1-3,1"],
                Operation::ExtractPages,
            ),
            (
                vec!["--out", "parts", "split", "a.pdf", "--pages-per-part", "5"],
                Operation::Split,
            ),
            (
                vec!["--pages-per-part", "5", "split", "a.pdf", "--out", "parts"],
                Operation::Split,
            ),
            (
                vec!["a.unknown", "-f", "pdf", "-t", "gfm", "-o", "b.md"],
                Operation::Convert,
            ),
        ] {
            assert_eq!(selected(&words).unwrap(), wanted);
        }
        for words in [
            vec!["a.docx", "-o", "b.pdf"],
            vec!["a.pdf", "b.md", "-o", "c.pdf"],
            vec!["a.pdf", "-f", "docx", "-t", "gfm"],
            vec!["a.pdf", "-o", "-"],
            vec!["split", "a.pdf", "--every", "0", "-o", "parts"],
            vec!["split", "a.pdf", "--pages-per-part", "0", "--out", "parts"],
            vec!["select", "a.pdf", "b.pdf", "--pages", "1", "-o", "c.pdf"],
            vec!["a.pdf", "-o", "-", "-t", "gfm", "--json"],
        ] {
            assert!(selected(&words).is_err(), "{words:?}");
        }
        assert!(explicit(&["mdspdf".into(), "--".into(), "info".into()]).is_none());
        assert!(explicit(&["mdspdf".into(), "--input".into(), "select".into()]).is_none());
        assert!(explicit(&["mdspdf".into(), "--out".into(), "split".into()]).is_none());
        assert!(!requested_json(&[
            "mdspdf".into(),
            "convert".into(),
            "a.pdf".into(),
            "-o".into(),
            "--json".into(),
        ]));
    }
}
