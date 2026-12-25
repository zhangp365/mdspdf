use clap::{
    CommandFactory, FromArgMatches, Parser,
    error::{ContextKind, ContextValue},
};
use mdspdf_core::{
    ContextLines, CropBox, ErrorCode, Failure, Format, ImageFormat, MaxChars, MaxMatches,
    Operation, RenderDpi, Rotation, SearchMatcher, SearchQuery, console, versions,
};
use std::{
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
};

pub const HELP: &str = r#"mdspdf: Agent-oriented PDF CLI

Examples:
  mdspdf info report.pdf [--deep] [--outline] [--json]
  mdspdf search "revenue" report.pdf [-i] [-C 2] [--json]
  mdspdf report.pdf -o report.md [--json] [--page-markers] [--max-tokens N]
  mdspdf render report.pdf --pages 16 -o page16.png [--dpi 150] [--crop 0,0.5,1,0.5]
  mdspdf extract-text report.pdf --pages 2-4 -o out.txt --json
  mdspdf extract-images report.pdf -o images/
  mdspdf merge a.pdf b.pdf -o merged.pdf
  mdspdf select report.pdf -p 5,1-3,1 -o excerpt.pdf
  mdspdf split report.pdf --every 5 -o parts/
  mdspdf rotate report.pdf --degrees 90 -o rotated.pdf
  mdspdf encrypt report.pdf --user-password-file user.txt --owner-password-file owner.txt -o locked.pdf

Commands: info, search, convert, render, extract-text, extract-images, extract, select, merge, split, rotate, optimize, encrypt, decrypt, validate, baseline, doctor, licenses
Help: mdspdf help [COMMAND] or mdspdf COMMAND --help (also: qpdf --help, pandoc --help, --version)

Common: -i FILE (or `-` stdin), -o FILE|DIR, -p/--pages N-M,odd,even,last,all, --json, --force, --timeout-seconds N (default: 60), --password-file FILE
Info/Search: --outline, --deep; -i/--ignore-case, -F, -C N, -m N
Convert: -f/-t FORMAT (PDF -> GFM/MD/HTML/TXT/DOCX), --no-images, --keep-watermarks, --max-chars N, --max-tokens N, --allow-partial, --visual-hints
  --page-markers: insert page labels (`<!-- page: N -->` in MD, `=== Page N ===` in text) and label MD image links
  --json: extract-text outputs page/line map; PDF->MD outputs page/heading/table/image index (stdout reserved for JSON)
Render: --dpi 72..600 (default: 150; 250-300 for dense tables/crops), --format png|jpg|jpeg|webp, --crop x,y,w,h (0..1, 0%..100%, or pt), --rotate 90|180|270; single page accepts -o file.png, -o DIR merges non-conflicting pages
PDF ops: split --every N; rotate --degrees 90|180|270; encrypt --user-password-file/--owner-password-file; signed PDFs require --ignore-signatures
Exit codes: 0 ok | 1 internal | 2 invalid args | 3 input/password | 4 OCR required | 5 engine/IO | 6 timeout/limit | 7 partial | 8 missing dep | 130 interrupted
"#;

const AVAILABLE_COMMANDS: &str = "info, search (grep, find), validate (check), convert, merge, extract, extract-pages (select), split, rotate, optimize, encrypt, decrypt, extract-text, extract-images, render (rasterize), baseline, doctor, licenses (license), qpdf, pandoc";

const PASSWORD_FILE_WARNING: &str = "Never read password file contents or pass raw passwords as CLI arguments; always pass file paths.";
const RAW_PASSWORD_OPTIONS: &[&str] = &["--password", "--user-password", "--owner-password"];

pub fn missing_arguments() -> Failure {
    Failure::from_code(
        ErrorCode::InvalidArguments,
        "no arguments supplied. Try one of these commands:\n  mdspdf info in.pdf\n  mdspdf convert in.pdf -o out.md\n  mdspdf extract in.pdf -o baseline.json\n  mdspdf qpdf --show-npages in.pdf\nSee `mdspdf --help` for all commands.",
    )
}

const EXTRACT_AMBIGUOUS_HELP: &str = "extract could not determine the target; specify an output extension or a target option:\n  Baseline JSON:  mdspdf baseline in.pdf -o baseline.json (or `mdspdf extract in.pdf -o baseline.json`)\n  Plain text:     mdspdf extract-text in.pdf --pages 2-4 -o out.txt (or `mdspdf extract in.pdf -t txt`)\n  Extract pages:  mdspdf extract-pages in.pdf --pages 5,1-3,1 -o out.pdf (alias: select)\n  Render pages:   mdspdf extract in.pdf --pages 1-3 --format png -o pages/ (or use `render`)\n  Extract images: mdspdf extract in.pdf --images -o images/ (or use `extract-images`)\n  Convert doc:    mdspdf convert in.pdf -o report.md (supports .md/.html/.docx)";

const KNOWN_COMMANDS: &[&str] = &[
    "info",
    "validate",
    "check",
    "convert",
    "merge",
    "extract",
    "extract-pages",
    "select",
    "split",
    "rotate",
    "optimize",
    "encrypt",
    "decrypt",
    "extract-text",
    "extract-images",
    "render",
    "rasterize",
    "search",
    "grep",
    "find",
    "baseline",
    "doctor",
    "licenses",
    "license",
    "help",
    "qpdf",
    "pandoc",
];

const VALUE_OPTIONS: &[&str] = &[
    "-i",
    "--input",
    "--in",
    "-o",
    "--output",
    "--out",
    "--output-dir",
    "--outdir",
    "-f",
    "--from",
    "-t",
    "--to",
    "--pages",
    "--page",
    "-p",
    "--every",
    "--size",
    "--pages-per-part",
    "--pages-per-file",
    "--chunk-size",
    "--parts-size",
    "--degrees",
    "--rotate",
    "--dpi",
    "--crop",
    "--format",
    "--angle",
    "--max-chars",
    "--max-tokens",
    "-C",
    "--context",
    "-m",
    "--max-matches",
    "--password-file",
    "--user-password-file",
    "--owner-password-file",
    "--reference-doc",
    "--docx-template",
    "--resource-path",
    "--timeout-seconds",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExplicitCommand {
    Operation(Operation),
    Extract,
    Help,
    Qpdf,
    Pandoc,
}

impl ExplicitCommand {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Operation(op) => op.as_str(),
            Self::Extract => "extract",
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

pub fn print_help_command(command: Option<ExplicitCommand>) {
    let password_help = matches!(
        command,
        Some(ExplicitCommand::Operation(
            Operation::Encrypt | Operation::Decrypt
        ))
    );
    if password_help || command.is_none() {
        let _ = console::write_stdout_text(&format!("{PASSWORD_FILE_WARNING}\n\n"));
    }
    let usage = match command {
        Some(ExplicitCommand::Extract) => {
            "mdspdf extract in.pdf --pages 5,1-3,1 -o out.pdf\nmdspdf extract in.pdf --pages 2-4 -o out.txt\nmdspdf extract in.pdf -t txt\nmdspdf extract in.pdf -o baseline.json\nmdspdf extract in.pdf -o report.md\nmdspdf extract in.pdf --page 16 -o page16.jpeg --dpi 300\nmdspdf extract in.pdf --pages 16,19-20 --format png -o pages/\nmdspdf extract in.pdf --images -o images/\nAuto-routes by output extension or -t. Image formats png/jpg/jpeg/webp specified with -t or --format render whole pages. --images (alias: --embedded) and -t images extract embedded images."
        }
        Some(ExplicitCommand::Operation(Operation::Render)) => {
            "mdspdf render in.pdf --pages 2 -o page2.png [--dpi 150] [--crop 0,0.5,1,0.5] [--rotate 90|180|270] [--json]\nmdspdf render in.pdf --pages 1-3 -o pages/ [--format png|jpg|jpeg|webp] [--force]\nAlias: rasterize. Renders all pages if --pages is omitted. Use -o file.png for a single page/crop, or -o DIR/ for multiple pages (merges non-conflicting files). --crop accepts x,y,w,h as 0..1 fractions, 0%..100%, or pt coordinates; --rotate rotates clockwise by 90, 180, or 270 degrees. Each page is limited to 8192 pixels per side and 40 megapixels."
        }
        Some(ExplicitCommand::Operation(Operation::Search)) => {
            "mdspdf search <PATTERN> in.pdf [more.pdf | dir/] [--pages 1-20] [-i/--ignore-case] [-F/--fixed-strings] [-C 2] [-m 50] [--json]\nAliases: grep, find. Searches PDF text streams using regex or fixed strings, returning page numbers, outline sections, and context lines."
        }
        Some(ExplicitCommand::Operation(Operation::Info)) => {
            "mdspdf info in.pdf [--pages 1-20] [--outline] [--deep] [--json]\nShows page count, PDF version, title, author, estimated tokens, outline, page profile, encryption, OCR pages, and signatures; pass --json for full structured output."
        }
        Some(ExplicitCommand::Operation(Operation::Convert)) => {
            "mdspdf convert in.pdf -o out.md [--pages 1-3] [--no-images] [--keep-watermarks] [--allow-partial] [--max-chars N | --max-tokens N] [--visual-hints] [--json] [--page-markers]\nmdspdf source.pdf report.md\nmdspdf convert notes.md -o notes.docx [--reference-doc style.docx]\nFor PDF to Markdown, --json reports page, heading, table, and image locations. --page-markers labels Markdown pages and images. --visual-hints adds HTML comments pointing to `mdspdf render` for scanned, dense-math, or problematic pages."
        }
        Some(ExplicitCommand::Operation(Operation::Merge)) => {
            "mdspdf merge first.pdf second.pdf -o merged.pdf\nmdspdf first.pdf second.pdf -o merged.pdf\nmdspdf merge first.pdf second.pdf merged.pdf\nPreserves input order; trailing positional output must be a non-existent PDF path (use -o explicitly for existing targets)."
        }
        Some(ExplicitCommand::Operation(Operation::ExtractPages)) => {
            "mdspdf extract-pages in.pdf --pages 5,1-3,1 -o out.pdf\nmdspdf select in.pdf out.pdf --pages 5,1-3,1\nmdspdf select --input in.pdf --pages 5,1-3,1 --output out.pdf\nmdspdf -i in.pdf -p 5,1-3,1 -o out.pdf\nPreserves requested page order and duplicate pages."
        }
        Some(ExplicitCommand::Operation(Operation::Split)) => {
            "mdspdf split in.pdf -o parts/\nmdspdf split in.pdf --output-dir parts/\nmdspdf split in.pdf --every 5 -o parts/\nmdspdf split in.pdf --pages-per-file 5 --output-dir parts/\n--size, --pages-per-part, --pages-per-file, --chunk-size, and --parts-size are aliases for --every; --per-page/--single-page equals --every 1; --out and --output-dir are aliases for --output.\nDefaults to 1 page per file; N must be a positive integer; output must be a new directory."
        }
        Some(ExplicitCommand::Operation(Operation::Rotate)) => {
            "mdspdf rotate in.pdf --degrees 90 -o out.pdf\nmdspdf rotate in.pdf out.pdf --angle 90 [--pages 2,4]\n--angle is an alias for --degrees; rotates clockwise by 90, 180, or 270 degrees; optional --pages is treated as a page set."
        }
        Some(ExplicitCommand::Operation(Operation::Validate)) => {
            "mdspdf validate in.pdf [--json]\nAlias: check. Validates PDF structure without modifying the file."
        }
        Some(ExplicitCommand::Operation(Operation::Baseline)) => {
            "mdspdf baseline in.pdf -o baseline.json\nmdspdf in.pdf baseline.json\nGenerates a PDF extraction baseline report using the current engine."
        }
        Some(ExplicitCommand::Operation(Operation::Doctor)) => {
            "mdspdf doctor [--json]\nChecks built-in PDF engines and system Pandoc availability."
        }
        Some(ExplicitCommand::Operation(Operation::Licenses)) => {
            "mdspdf licenses [--summary] [--json]\nAlias: license. Lists project and bundled third-party copyrights, licenses, and NOTICE texts; pass --summary for a compact overview."
        }
        Some(ExplicitCommand::Operation(Operation::ExtractText)) => {
            "mdspdf extract-text in.pdf [--pages 1-3] [-o out.txt] [--json] [--page-markers]\nmdspdf extract-text in.pdf out.txt [--pages 1-3]\nWrites to stdout if output is omitted. With an output file, --json reports page locations; --page-markers adds readable labels. With --allow-partial, skipped OCR pages produce a warning and exit 0 if readable output was written. OCR required with no output returns exit 4."
        }
        Some(ExplicitCommand::Operation(Operation::ExtractImages)) => {
            "mdspdf extract-images in.pdf [--pages 1-3] -o images/\nmdspdf extract-images in.pdf --output-dir images/ [--pages 1-3]\nmdspdf extract-images in.pdf images/ [--pages 1-3]\nExports embedded images to a new directory; unsupported images are reported in skipped_images."
        }
        Some(ExplicitCommand::Operation(Operation::Optimize)) => {
            "mdspdf optimize in.pdf -o out.pdf\nmdspdf optimize in.pdf out.pdf\nOptimizes PDF structure; reports size change and commits even if size does not decrease."
        }
        Some(ExplicitCommand::Operation(Operation::Encrypt)) => {
            "mdspdf encrypt in.pdf --user-password-file user.txt --owner-password-file owner.txt -o locked.pdf\nmdspdf encrypt in.pdf locked.pdf --password-file user.txt\nAES-256; --user-password-file and --password-file are equivalent (mutually exclusive); at least one password file is required; user password is also used as owner password if owner is omitted; decrypt already-encrypted inputs first."
        }
        Some(ExplicitCommand::Operation(Operation::Decrypt)) => {
            "mdspdf decrypt locked.pdf --password-file password.txt -o out.pdf\nmdspdf decrypt locked.pdf out.pdf --password-file password.txt\nAccepts user or owner password; unencrypted inputs still write a copy with a warning."
        }
        _ => "",
    };
    if !usage.is_empty() {
        let _ = console::write_stdout_text(&format!("{usage}\n\n"));
    }
    let _ = console::write_stdout_text(&format!(
        "{HELP}{}. After installation, run `pandoc --version` and retry the command.\n{}\n",
        versions::PANDOC_PLATFORM_INSTALL,
        versions::PANDOC_INSTALL_URL
    ));
}

#[derive(Parser, Debug)]
#[command(name = "mdspdf", disable_help_flag = true, disable_version_flag = true)]
pub struct Args {
    pub inputs: Vec<PathBuf>,
    #[arg(short = 'i', long = "input", alias = "in")]
    pub named_inputs: Vec<PathBuf>,
    #[arg(skip)]
    trailing_positional: bool,
    #[arg(skip)]
    pub output_dir_used: bool,
    #[arg(short, long, visible_aliases = ["out", "output-dir"], alias = "outdir")]
    pub output: Option<PathBuf>,
    #[arg(short = 'f', long)]
    pub from: Option<String>,
    #[arg(short = 't', long)]
    pub to: Option<String>,
    #[arg(short = 'p', long, visible_alias = "page")]
    pub pages: Option<String>,
    #[arg(long, value_parser = clap::value_parser!(u16).range(72..=600))]
    pub dpi: Option<u16>,
    #[arg(long)]
    pub crop: Option<String>,
    #[arg(long)]
    pub format: Option<String>,
    #[arg(long, visible_alias = "embedded")]
    images: bool,
    #[arg(long)]
    pub page_markers: bool,
    #[arg(long)]
    pub visual_hints: bool,
    #[arg(long)]
    pub outline: bool,
    #[arg(long)]
    pub deep: bool,
    #[arg(long)]
    pub max_chars: Option<usize>,
    #[arg(long)]
    pub max_tokens: Option<usize>,
    #[arg(long, visible_alias = "case-insensitive")]
    pub ignore_case: bool,
    #[arg(short = 'F', long)]
    pub fixed_strings: bool,
    #[arg(short = 'C', long)]
    pub context: Option<usize>,
    #[arg(short = 'm', long)]
    pub max_matches: Option<usize>,
    #[arg(long, visible_aliases = ["size", "pages-per-part", "pages-per-file", "chunk-size", "parts-size"])]
    pub every: Option<u32>,
    #[arg(long, visible_alias = "single-page")]
    pub per_page: bool,
    #[arg(long, visible_aliases = ["angle", "rotate"])]
    pub degrees: Option<u16>,
    #[arg(long)]
    pub reference_doc: Option<PathBuf>,
    #[arg(long, value_parser = ["auto", "default", "zh"])]
    pub docx_template: Option<String>,
    #[arg(long)]
    pub password_file: Option<PathBuf>,
    #[arg(long)]
    pub user_password_file: Option<PathBuf>,
    #[arg(long)]
    pub owner_password_file: Option<PathBuf>,
    #[arg(long)]
    pub resource_path: Option<OsString>,
    #[arg(long)]
    pub json: bool,
    #[arg(long)]
    pub summary: bool,
    #[arg(long)]
    pub force: bool,
    #[arg(long)]
    pub ignore_signatures: bool,
    #[arg(long)]
    pub allow_partial: bool,
    #[arg(long)]
    pub no_images: bool,
    #[arg(long)]
    pub keep_watermarks: bool,
    #[arg(long, default_value="60", value_parser=clap::value_parser!(u64).range(1..=86400))]
    pub timeout_seconds: u64,
    #[arg(long, short = 'h')]
    pub help: bool,
    #[arg(long, short = 'V')]
    pub version: bool,
}

fn option_name(arg: &OsStr) -> &[u8] {
    arg.as_encoded_bytes()
        .split(|&b| b == b'=')
        .next()
        .unwrap_or_default()
}

// Yield arguments before `--`, skipping separate values of recognized options.
fn argument_indices_inner(raw: &[OsString], short_i_is_flag: bool) -> impl Iterator<Item = usize> {
    let mut next = 1;
    std::iter::from_fn(move || {
        let index = next;
        let arg = raw.get(index)?;
        if arg == "--" {
            return None;
        }
        next += 1;
        if arg.to_str().is_some_and(|text| {
            !(short_i_is_flag && text == "-i")
                && (VALUE_OPTIONS.contains(&text) || RAW_PASSWORD_OPTIONS.contains(&text))
        }) && raw.get(next).is_some_and(|value| value != "--")
        {
            next += 1;
        }
        Some(index)
    })
}

fn argument_indices(raw: &[OsString]) -> impl Iterator<Item = usize> {
    argument_indices_inner(raw, false)
}

fn rewrite_search_short_i(arg: &OsStr) -> Option<Vec<OsString>> {
    if arg == "-i" {
        return Some(vec![OsString::from("--ignore-case")]);
    }
    let text = arg.to_str()?;
    let short = text.strip_prefix('-')?;
    if short.is_empty() || short.starts_with('-') {
        return None;
    }
    let bytes = short.as_bytes();
    let mut found_i = false;
    let mut rest = String::with_capacity(short.len());
    let mut idx = 0;
    while idx < bytes.len() {
        match bytes[idx] {
            b'i' => {
                found_i = true;
                idx += 1;
            }
            b'F' | b'h' | b'V' => {
                rest.push(bytes[idx] as char);
                idx += 1;
            }
            b'o' | b'f' | b't' | b'p' | b'C' | b'm' => {
                rest.push_str(&short[idx..]);
                break;
            }
            _ => return None,
        }
    }
    if !found_i {
        return None;
    }
    let mut out = vec![OsString::from("--ignore-case")];
    if !rest.is_empty() {
        out.push(OsString::from(format!("-{rest}")));
    }
    Some(out)
}

pub fn normalize_for_parse(
    raw: &[OsString],
    explicit: Option<(usize, ExplicitCommand)>,
) -> Vec<OsString> {
    let mut normalized = raw.to_vec();
    let is_search = matches!(
        explicit,
        Some((_, ExplicitCommand::Operation(Operation::Search)))
    );
    if let Some((index, _)) = explicit {
        normalized.remove(index);
    }
    if !is_search {
        return normalized;
    }
    let mut out = Vec::with_capacity(normalized.len());
    if let Some(first) = normalized.first() {
        out.push(first.clone());
    }
    let mut idx = 1;
    let mut after_double_dash = false;
    while idx < normalized.len() {
        let arg = &normalized[idx];
        if after_double_dash {
            out.push(arg.clone());
            idx += 1;
            continue;
        }
        if arg == "--" {
            after_double_dash = true;
            out.push(arg.clone());
            idx += 1;
            continue;
        }
        if let Some(rewritten) = rewrite_search_short_i(arg) {
            let last_takes_value = rewritten
                .last()
                .and_then(|flag| flag.to_str())
                .is_some_and(|text| VALUE_OPTIONS.contains(&text));
            out.extend(rewritten);
            idx += 1;
            if last_takes_value && normalized.get(idx).is_some_and(|value| value != "--") {
                out.push(normalized[idx].clone());
                idx += 1;
            }
            continue;
        }
        out.push(arg.clone());
        idx += 1;
        if arg.to_str().is_some_and(|text| {
            text != "-i" && (VALUE_OPTIONS.contains(&text) || RAW_PASSWORD_OPTIONS.contains(&text))
        }) && normalized.get(idx).is_some_and(|value| value != "--")
        {
            out.push(normalized[idx].clone());
            idx += 1;
        }
    }
    out
}

impl Args {
    pub fn parse_args(raw: &[OsString]) -> Result<Self, clap::Error> {
        let matches = Self::command().try_get_matches_from(raw)?;
        let mut args = Self::from_arg_matches(&matches)?;
        args.output_dir_used = argument_indices(raw)
            .any(|i| matches!(option_name(&raw[i]), b"--output-dir" | b"--outdir"));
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

    pub fn encrypt_user_password_file(&self) -> Option<&PathBuf> {
        self.user_password_file
            .as_ref()
            .or(self.password_file.as_ref())
    }

    pub fn resolve_max_chars(&self) -> Result<Option<MaxChars>, Failure> {
        match (self.max_chars, self.max_tokens) {
            (Some(_), Some(_)) => Err(Failure::from_code(
                ErrorCode::InvalidArguments,
                "--max-chars and --max-tokens cannot be used together",
            )),
            (Some(chars), None) => MaxChars::from_chars(chars).map(Some),
            (None, Some(tokens)) => MaxChars::from_tokens(tokens).map(Some),
            (None, None) => Ok(None),
        }
    }

    pub fn resolve_search_query(&self) -> Result<SearchQuery, Failure> {
        let pattern = self
            .inputs
            .first()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        let context_lines = match self.context {
            Some(value) => ContextLines::new(value)?,
            None => ContextLines::default(),
        };
        let max_matches = match self.max_matches {
            Some(value) => MaxMatches::new(value)?,
            None => MaxMatches::default(),
        };
        let query = SearchQuery {
            pattern,
            fixed_strings: self.fixed_strings,
            ignore_case: self.ignore_case,
            context_lines,
            max_matches,
        };
        let _ = SearchMatcher::compile(&query)?;
        Ok(query)
    }

    pub fn infer_output(&mut self, command: Option<ExplicitCommand>) {
        if self.output.is_some() || !self.trailing_positional {
            return;
        }
        let explicit_op = command.and_then(ExplicitCommand::operation);
        let is_extract = command == Some(ExplicitCommand::Extract);
        let conversion = self.inputs.len() == 2
            && matches!(explicit_op, None | Some(Operation::Convert))
            && !is_extract
            && Format::suffix(&self.inputs[0]).is_some()
            && Format::suffix(&self.inputs[1]).is_some()
            && (Format::suffix(&self.inputs[0]) != Some(Format::Pdf)
                || Format::suffix(&self.inputs[1]) != Some(Format::Pdf));
        let single_input_output = (is_extract
            || explicit_op.is_some_and(Operation::allows_positional_output))
            && self.inputs.len() == 2;
        let baseline = command.is_none()
            && self.from.is_none()
            && self.to.is_none()
            && matches!(self.inputs.as_slice(), [input, output]
                if Format::suffix(input) == Some(Format::Pdf) && has_json_extension(output));
        let merge = self.inputs.len() >= 3
            && matches!(explicit_op, None | Some(Operation::Merge))
            && !is_extract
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
        if conversion || single_input_output || baseline || merge {
            self.output = self.inputs.pop();
        }
    }
}

fn first_positional(raw: &[OsString]) -> Option<(usize, &OsString)> {
    argument_indices(raw)
        .find(|&i| !raw[i].as_encoded_bytes().starts_with(b"-"))
        .map(|i| (i, &raw[i]))
}

pub fn explicit(raw: &[OsString]) -> Option<(usize, ExplicitCommand)> {
    let (index, word) = first_positional(raw)?;
    parse_explicit_word(&word.to_string_lossy()).map(|cmd| (index, cmd))
}

fn parse_explicit_word(word: &str) -> Option<ExplicitCommand> {
    match word {
        "extract" => Some(ExplicitCommand::Extract),
        "help" => Some(ExplicitCommand::Help),
        "qpdf" => Some(ExplicitCommand::Qpdf),
        "pandoc" => Some(ExplicitCommand::Pandoc),
        other => Operation::parse(other).map(ExplicitCommand::Operation),
    }
}

pub fn requested_json(raw: &[OsString]) -> bool {
    let short_i_is_flag = matches!(
        explicit(raw),
        Some((_, ExplicitCommand::Operation(Operation::Search)))
    );
    argument_indices_inner(raw, short_i_is_flag).any(|i| raw[i] == "--json")
}

fn operation_example(operation: Operation) -> &'static str {
    match operation {
        Operation::Info => "Example: mdspdf info in.pdf [--json]",
        Operation::Validate => "Example: mdspdf validate in.pdf",
        Operation::Convert => "Example: mdspdf convert in.pdf -o report.md",
        Operation::Merge => "Example: mdspdf merge a.pdf b.pdf -o merged.pdf",
        Operation::ExtractPages => "Example: mdspdf select in.pdf --pages 5,1-3,1 -o out.pdf",
        Operation::Split => {
            "Example: mdspdf split in.pdf -o parts/ or mdspdf split in.pdf --every 5 -o parts/"
        }
        Operation::Rotate => "Example: mdspdf rotate in.pdf --degrees 90 -o out.pdf",
        Operation::Optimize => "Example: mdspdf optimize in.pdf -o out.pdf",
        Operation::Encrypt => {
            "Example: mdspdf encrypt in.pdf --user-password-file user.txt --owner-password-file owner.txt -o locked.pdf"
        }
        Operation::Decrypt => {
            "Example: mdspdf decrypt locked.pdf --password-file user.txt -o out.pdf"
        }
        Operation::ExtractText => "Example: mdspdf extract-text in.pdf --pages 2-4 -o out.txt",
        Operation::ExtractImages => "Example: mdspdf extract-images in.pdf -o images/",
        Operation::Baseline => "Example: mdspdf baseline in.pdf -o baseline.json",
        Operation::Doctor => "Example: mdspdf doctor --json",
        Operation::Licenses => "Example: mdspdf licenses [--summary] [--json]",
        Operation::Render => "Example: mdspdf render report.pdf --pages 1-3 -o pages/ --dpi 150",
        Operation::Search => "Example: mdspdf search \"revenue\" report.pdf -i -C 2",
    }
}

pub fn reject_raw_password_args(
    raw: &[OsString],
    command: Option<ExplicitCommand>,
) -> Result<(), Failure> {
    let password_operation = command
        .and_then(ExplicitCommand::operation)
        .filter(|op| matches!(op, Operation::Encrypt | Operation::Decrypt));
    let found = raw
        .iter()
        .skip(1)
        .take_while(|arg| *arg != "--")
        .any(|arg| {
            let raw_long = RAW_PASSWORD_OPTIONS
                .iter()
                .any(|name| option_name(arg) == name.as_bytes());
            let raw_short = password_operation.is_some()
                && arg
                    .as_encoded_bytes()
                    .strip_prefix(b"-")
                    .is_some_and(|short| {
                        short.iter().find(|&&b| !matches!(b, b'h' | b'V')) == Some(&b'p')
                    });
            raw_long || raw_short
        });
    if !found {
        return Ok(());
    }
    // Build the entire diagnostic from static text. Clap errors and retries can contain argv values.
    let examples = password_operation.map_or_else(
        || {
            format!(
                "{}\n{}",
                operation_example(Operation::Encrypt),
                operation_example(Operation::Decrypt)
            )
        },
        |op| operation_example(op).to_owned(),
    );
    Err(Failure::from_code(
        ErrorCode::InvalidArguments,
        format!(
            "{PASSWORD_FILE_WARNING} Use --password-file for decryption, or --user-password-file and --owner-password-file for encryption.\n{examples}"
        ),
    ))
}

fn sanitize_clap_error(text: &str, suppress_correction: bool) -> String {
    if !suppress_correction {
        return text.trim_end().to_owned();
    }
    // Clap can also include its correction as a required option in the Usage line.
    text.lines()
        .take_while(|line| !line.trim_start().starts_with("Usage:"))
        .filter(|line| {
            !line
                .trim_start()
                .starts_with("tip: a similar argument exists:")
        })
        .collect::<Vec<_>>()
        .join("\n")
        .trim_end()
        .to_owned()
}

fn raw_to_strings(raw: &[OsString]) -> Vec<String> {
    raw.iter()
        .map(|s| s.to_string_lossy().into_owned())
        .collect()
}

fn verified_suggestion(retry: Vec<OsString>) -> Option<Vec<String>> {
    verify_retry_command(&retry).then(|| raw_to_strings(&retry))
}

fn remove_flag_occurrence(
    raw: &[OsString],
    flag: &str,
    takes_value: bool,
) -> Option<(Vec<OsString>, Option<String>)> {
    let index = argument_indices(raw).find(|&i| option_name(&raw[i]) == flag.as_bytes())?;
    let mut end = index + 1;
    let option = raw[index].to_string_lossy();
    let value = if let Some((_, value)) = option.split_once('=') {
        Some(value.to_owned())
    } else if takes_value && let Some(value) = raw.get(end).filter(|value| *value != "--") {
        end += 1;
        Some(value.to_string_lossy().into_owned())
    } else {
        None
    };
    let retry = raw[..index].iter().chain(&raw[end..]).cloned().collect();
    Some((retry, value))
}

fn replace_flag_occurrence(
    raw: &[OsString],
    invalid: &str,
    replacement: &str,
) -> Option<Vec<OsString>> {
    let (index, tail) = argument_indices(raw).find_map(|i| {
        let tail = raw[i].to_str()?.strip_prefix(invalid)?;
        (tail.is_empty() || tail.starts_with('=') || invalid == "-p").then_some((i, tail))
    })?;
    let mut retry = raw.to_vec();
    retry[index] = if tail.is_empty() {
        OsString::from(replacement)
    } else {
        OsString::from(format!(
            "{replacement}={}",
            tail.strip_prefix('=').unwrap_or(tail)
        ))
    };
    Some(retry)
}

fn with_retry(mut failure: Failure, retry: Option<Vec<OsString>>) -> Failure {
    if let Some(suggestion) = retry.and_then(verified_suggestion) {
        failure.details["suggestions"] = serde_json::json!([suggestion]);
    }
    failure
}

fn diagnose_option(
    invalid: &str,
    raw: &[OsString],
    explicit_cmd: Option<ExplicitCommand>,
) -> Option<Failure> {
    let operation = explicit_cmd.and_then(ExplicitCommand::operation);
    let (message, retry) = match (explicit_cmd, invalid) {
        (None | Some(ExplicitCommand::Operation(Operation::Baseline)), "--baseline") => {
            let retry = replace_flag_occurrence(raw, invalid, "-o").map(|mut retry| {
                if explicit_cmd.is_none() {
                    retry.insert(1, OsString::from("baseline"));
                }
                retry
            });
            (
                "use `mdspdf baseline in.pdf -o baseline.json` to write a baseline JSON file",
                retry,
            )
        }
        (None | Some(ExplicitCommand::Operation(Operation::Convert)), "--format") => (
            "use -t/--to to specify the output format, e.g. `mdspdf convert in.pdf -t md -o out.md`",
            replace_flag_occurrence(raw, invalid, "-t"),
        ),
        (None, "--info") => {
            let retry = remove_flag_occurrence(raw, invalid, false).map(|(mut retry, _)| {
                retry.insert(1, OsString::from("info"));
                retry
            });
            ("use `mdspdf info in.pdf` to inspect PDF metadata", retry)
        }
        (Some(ExplicitCommand::Operation(Operation::ExtractImages)), "--all") => (
            "extract-images exports embedded images from all pages by default; remove --all. Example: mdspdf extract-images in.pdf -o images/",
            remove_flag_occurrence(raw, invalid, false).map(|(retry, _)| retry),
        ),
        _ => ("", None),
    };
    if !message.is_empty() {
        let failure = match operation {
            Some(op) => op_fail(op, message),
            None => Failure::from_code(ErrorCode::InvalidArguments, message),
        };
        return Some(with_retry(failure, retry));
    }
    if explicit_cmd.is_none() && invalid == "--license" {
        let mut failure = Failure::from_code(
            ErrorCode::InvalidArguments,
            "use the `mdspdf licenses` subcommand (or `mdspdf licenses --summary` for a summary, `mdspdf licenses --json` for JSON)",
        );
        if let Some(retry) = replace_flag_occurrence(raw, "--license", "licenses")
            && let Some(suggestion) = verified_suggestion(retry)
        {
            failure = failure.with_details(serde_json::json!({"suggestions": [suggestion]}));
        }
        return Some(failure);
    }
    if explicit_cmd == Some(ExplicitCommand::Operation(Operation::Split)) && invalid == "-n" {
        let mut failure = Failure::from_code(
            ErrorCode::InvalidArguments,
            format!(
                "split does not support -n; use --every N instead. {}",
                operation_example(Operation::Split)
            ),
        );
        if let Some(retry) = replace_flag_occurrence(raw, "-n", "--every")
            && let Some(suggestion) = verified_suggestion(retry)
        {
            failure = failure.with_details(serde_json::json!({"suggestions": [suggestion]}));
        }
        return Some(failure);
    }
    if let Some(ExplicitCommand::Operation(op @ (Operation::Split | Operation::ExtractImages))) =
        explicit_cmd
        && invalid == "--pages-dir"
    {
        let mut failure = Failure::from_code(
            ErrorCode::InvalidArguments,
            format!(
                "{} does not support --pages-dir; use --output-dir or -o instead. {}",
                op.as_str(),
                operation_example(op)
            ),
        );
        if let Some(retry) = replace_flag_occurrence(raw, "--pages-dir", "--output-dir")
            && let Some(suggestion) = verified_suggestion(retry)
        {
            failure = failure.with_details(serde_json::json!({"suggestions": [suggestion]}));
        }
        return Some(failure);
    }
    if matches!(
        explicit_cmd,
        Some(ExplicitCommand::Operation(Operation::ExtractText) | ExplicitCommand::Extract)
    ) {
        if invalid == "--plain" {
            let mut failure = Failure::from_code(
                ErrorCode::InvalidArguments,
                format!(
                    "extract-text outputs plain text by default; --plain is not needed. {}",
                    operation_example(Operation::ExtractText)
                ),
            );
            if let Some((retry, _)) = remove_flag_occurrence(raw, "--plain", false) {
                if let Some(suggestion) = verified_suggestion(retry.clone()) {
                    failure =
                        failure.with_details(serde_json::json!({"suggestions": [suggestion]}));
                } else if explicit_cmd == Some(ExplicitCommand::Extract)
                    && let Some((idx, ExplicitCommand::Extract)) = explicit(&retry)
                {
                    let mut alt = retry;
                    alt[idx] = OsString::from("extract-text");
                    if let Some(suggestion) = verified_suggestion(alt) {
                        failure =
                            failure.with_details(serde_json::json!({"suggestions": [suggestion]}));
                    }
                }
            }
            return Some(failure);
        }
        if invalid == "--format"
            && let Some((retry, value)) = remove_flag_occurrence(raw, "--format", true)
        {
            let is_plain = value
                .as_deref()
                .is_some_and(|v| v.eq_ignore_ascii_case("plain") || v.eq_ignore_ascii_case("text"));
            if is_plain || explicit_cmd == Some(ExplicitCommand::Operation(Operation::ExtractText))
            {
                let mut failure = Failure::from_code(
                    ErrorCode::InvalidArguments,
                    format!(
                        "extract-text outputs plain text by default; --format is not needed. {}",
                        operation_example(Operation::ExtractText)
                    ),
                );
                if is_plain {
                    if let Some(suggestion) = verified_suggestion(retry.clone()) {
                        failure =
                            failure.with_details(serde_json::json!({"suggestions": [suggestion]}));
                    } else if explicit_cmd == Some(ExplicitCommand::Extract)
                        && let Some((idx, ExplicitCommand::Extract)) = explicit(&retry)
                    {
                        let mut alt = retry;
                        alt[idx] = OsString::from("extract-text");
                        if let Some(suggestion) = verified_suggestion(alt) {
                            failure = failure
                                .with_details(serde_json::json!({"suggestions": [suggestion]}));
                        }
                    }
                    return Some(failure);
                }
                return Some(failure);
            }
        }
    }
    if explicit_cmd == Some(ExplicitCommand::Operation(Operation::Rotate)) {
        if invalid == "--clockwise" {
            let mut failure = Failure::from_code(
                ErrorCode::InvalidArguments,
                format!(
                    "rotate rotates clockwise by default; --clockwise is not needed. {}",
                    operation_example(Operation::Rotate)
                ),
            );
            if let Some((retry, _)) = remove_flag_occurrence(raw, "--clockwise", false)
                && let Some(suggestion) = verified_suggestion(retry)
            {
                failure = failure.with_details(serde_json::json!({"suggestions": [suggestion]}));
            }
            return Some(failure);
        }
        if invalid == "--direction"
            && let Some((retry, value)) = remove_flag_occurrence(raw, "--direction", true)
        {
            let is_cw = value.as_deref().is_some_and(|v| {
                v.eq_ignore_ascii_case("clockwise") || v.eq_ignore_ascii_case("cw")
            });
            if is_cw {
                let mut failure = Failure::from_code(
                    ErrorCode::InvalidArguments,
                    format!(
                        "rotate only supports clockwise rotation (--degrees 90|180|270); --direction is not needed (use --degrees 270 for 90 degrees counterclockwise). {}",
                        operation_example(Operation::Rotate)
                    ),
                );
                if let Some(suggestion) = verified_suggestion(retry) {
                    failure =
                        failure.with_details(serde_json::json!({"suggestions": [suggestion]}));
                }
                return Some(failure);
            }
            return Some(Failure::from_code(
                ErrorCode::InvalidArguments,
                format!(
                    "rotate only supports clockwise rotation (--degrees 90|180|270); --direction is not needed (use --degrees 270 for 90 degrees counterclockwise). {}",
                    operation_example(Operation::Rotate)
                ),
            ));
        }
    }
    None
}

pub fn parse_error(
    error: clap::Error,
    raw: &[OsString],
    explicit_cmd: Option<ExplicitCommand>,
) -> Failure {
    let invalid = match error.get(ContextKind::InvalidArg) {
        Some(ContextValue::String(s)) => Some(s.as_str()),
        _ => None,
    };
    if let Some(inv) = invalid
        && let Some(targeted) = diagnose_option(inv, raw, explicit_cmd)
    {
        return targeted;
    }
    let operation = explicit_cmd.and_then(ExplicitCommand::operation);
    let correction = match error.get(ContextKind::SuggestedArg) {
        Some(ContextValue::String(s)) => Some(s.as_str()),
        Some(ContextValue::Strings(s)) => s.first().map(String::as_str),
        _ => None,
    };
    let disallowed_tip = operation.is_some_and(|op| {
        correction.is_some_and(|c| {
            !op.allows_option(c)
                || (op == Operation::Split
                    && c == "--password-file"
                    && !invalid.is_some_and(|flag| flag.starts_with("--pass")))
        })
    });
    let mut message = sanitize_clap_error(&error.to_string(), disallowed_tip);
    if let Some(op) = operation {
        message.push('\n');
        message.push_str(operation_example(op));
    } else if explicit_cmd == Some(ExplicitCommand::Extract) {
        message.push('\n');
        message.push_str(EXTRACT_AMBIGUOUS_HELP);
    }
    let failure = Failure::from_code(ErrorCode::InvalidArguments, message);
    let (Some(invalid), Some(correction)) = (invalid, correction) else {
        return failure;
    };
    if disallowed_tip {
        return failure;
    }
    with_retry(failure, replace_flag_occurrence(raw, invalid, correction))
}

#[derive(Debug)]
pub struct Route {
    pub operation: Operation,
    pub source: Option<Format>,
    pub target: Option<Format>,
    pub render: Option<RenderOutput>,
}

#[derive(Clone, Copy, Debug)]
pub struct RenderOutput {
    pub format: ImageFormat,
    pub dpi: RenderDpi,
    pub directory: bool,
    pub crop: Option<CropBox>,
    pub rotation: Option<Rotation>,
}

pub fn route(
    args: &Args,
    explicit: Option<ExplicitCommand>,
    raw: &[OsString],
) -> Result<Route, Failure> {
    if raw.len() == 1 {
        return Err(missing_arguments());
    }
    let stdin_input = args.inputs.len() == 1 && args.inputs[0] == Path::new("-");
    let source = if args.inputs.len() == 1 {
        let resolved = Format::resolve(
            args.inputs.first().map(PathBuf::as_path),
            args.from.as_deref(),
        )?;
        if resolved.is_none() && stdin_input {
            Some(Format::Pdf)
        } else {
            resolved
        }
    } else {
        None
    };
    let from_extract = explicit == Some(ExplicitCommand::Extract);
    let image_operation = image_operation(args, explicit)?;
    if args.format.is_some()
        && image_operation != Some(Operation::Render)
        && let Some(failure) = diagnose_option("--format", raw, explicit)
    {
        return Err(failure);
    }
    let (operation, target) = if let Some(operation) = image_operation {
        (operation, None)
    } else {
        let target = Format::resolve(args.output.as_deref(), args.to.as_deref())?;
        (
            select_operation(args, explicit, source, target, raw)?,
            target,
        )
    };
    validate_inputs(args, operation)?;
    validate_flags(args, operation, from_extract, raw)?;
    if operation == Operation::Convert {
        validate_convert(args, source, target)?;
    }
    validate_output_rules(args, operation, target)?;
    let render = if operation == Operation::Render {
        if source.is_some_and(|format| format != Format::Pdf) {
            return Err(op_fail(operation, "render requires a PDF input"));
        }
        Some(resolve_render_output(args)?)
    } else {
        None
    };
    Ok(Route {
        operation,
        source,
        target,
        render,
    })
}

fn directory_requested(args: &Args, path: &Path) -> bool {
    args.output_dir_used
        || path.is_dir()
        || path
            .as_os_str()
            .as_encoded_bytes()
            .last()
            .is_some_and(|b| *b == b'/' || (cfg!(windows) && *b == b'\\'))
}

fn output_extension(args: &Args) -> Option<&OsStr> {
    let path = args.output.as_deref()?;
    (!directory_requested(args, path))
        .then(|| path.extension())
        .flatten()
}

fn embedded_images_target(target: &str) -> bool {
    target.eq_ignore_ascii_case("images") || target.eq_ignore_ascii_case("image")
}

fn image_operation(
    args: &Args,
    explicit: Option<ExplicitCommand>,
) -> Result<Option<Operation>, Failure> {
    if args.images && explicit != Some(ExplicitCommand::Extract) {
        return Err(Failure::from_code(
            ErrorCode::InvalidArguments,
            "--images/--embedded requires the extract command",
        ));
    }
    if explicit == Some(ExplicitCommand::Operation(Operation::Render)) {
        return Ok(Some(Operation::Render));
    }
    if explicit != Some(ExplicitCommand::Extract) {
        return Ok(None);
    }
    let extension = output_extension(args).and_then(OsStr::to_str);
    let embedded_target = args.to.as_deref().is_some_and(embedded_images_target);
    if args.images || embedded_target {
        if args.images && args.to.is_some() && !embedded_target {
            return Err(op_fail(
                Operation::ExtractImages,
                "--images/--embedded conflicts with -t unless the target is images",
            ));
        }
        if extension.is_some() {
            return Err(op_fail(
                Operation::ExtractImages,
                "embedded image extraction requires an output directory; use -o images/",
            ));
        }
        return Ok(Some(Operation::ExtractImages));
    }
    if extension.and_then(ImageFormat::parse).is_some()
        || args.to.as_deref().and_then(ImageFormat::parse).is_some()
        || args
            .format
            .as_deref()
            .and_then(ImageFormat::parse)
            .is_some()
    {
        return Ok(Some(Operation::Render));
    }
    Ok(None)
}

fn resolve_render_output(args: &Args) -> Result<RenderOutput, Failure> {
    let invalid = |message| op_fail(Operation::Render, message);
    let path = args.output.as_deref().expect("output is required");
    if path == Path::new("-") {
        return Err(invalid("render requires an output directory or image file"));
    }
    let parse = |value| {
        ImageFormat::parse(value)
            .ok_or_else(|| invalid("render format must be png, jpg, jpeg, or webp"))
    };
    let extension = output_extension(args);
    let suffix = extension
        .map(|ext| {
            ext.to_str()
                .ok_or_else(|| invalid("invalid output extension"))
                .and_then(parse)
        })
        .transpose()?;
    let mut format = suffix;
    for value in [args.to.as_deref(), args.format.as_deref()]
        .into_iter()
        .flatten()
    {
        let chosen = parse(value)?;
        if format.is_some_and(|previous| previous != chosen) {
            return Err(invalid(
                "output file extension and requested image formats must agree",
            ));
        }
        format = Some(chosen);
    }
    Ok(RenderOutput {
        format: format.unwrap_or_default(),
        dpi: args
            .dpi
            .map(RenderDpi::try_from)
            .transpose()
            .map_err(invalid)?
            .unwrap_or_default(),
        directory: suffix.is_none(),
        crop: args
            .crop
            .as_deref()
            .map(CropBox::parse)
            .transpose()
            .map_err(|err| op_fail(Operation::Render, &err.message))?,
        rotation: args
            .degrees
            .map(Rotation::new)
            .transpose()
            .map_err(|err| op_fail(Operation::Render, &err.message))?,
    })
}

fn has_json_extension(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
}

fn ambiguous_extract(args: &Args) -> Failure {
    let mut failure = Failure::from_code(ErrorCode::InvalidArguments, EXTRACT_AMBIGUOUS_HELP);
    if let [input] = args.inputs.as_slice() {
        let suggestions = [
            (Operation::Baseline, "baseline.json"),
            (Operation::ExtractText, "out.txt"),
        ]
        .into_iter()
        .filter_map(|(operation, output)| {
            let mut retry = vec![OsString::from("mdspdf"), operation.as_str().into()];
            let input_after_separator = input.as_os_str().as_encoded_bytes().starts_with(b"-");
            if !input_after_separator {
                retry.push(input.as_os_str().to_owned());
            }
            retry.extend([OsString::from("-o"), output.into()]);
            if let Some(file) = &args.password_file {
                retry.extend([
                    OsString::from("--password-file"),
                    file.as_os_str().to_owned(),
                ]);
            }
            if operation == Operation::ExtractText
                && let Some(pages) = &args.pages
            {
                retry.extend([OsString::from("--pages"), pages.into()]);
            }
            if input_after_separator {
                retry.extend([OsString::from("--"), input.as_os_str().to_owned()]);
            }
            verified_suggestion(retry)
        })
        .collect::<Vec<_>>();
        failure.details["suggestions"] = serde_json::json!(suggestions);
    }
    failure
}

fn resolve_extract_operation(args: &Args) -> Result<Operation, Failure> {
    let explicit_to = args.to.as_deref().map(Format::parse).transpose()?;
    let output_ext = args
        .output
        .as_deref()
        .and_then(|p| p.extension())
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase());
    if output_ext.as_deref() == Some("pdf") {
        return Ok(Operation::ExtractPages);
    }
    if output_ext.as_deref() == Some("txt") || explicit_to == Some(Format::Txt) {
        return Ok(Operation::ExtractText);
    }
    if output_ext.as_deref() == Some("json") {
        return Ok(Operation::Baseline);
    }
    if matches!(
        output_ext.as_deref(),
        Some("md" | "gfm" | "markdown" | "html" | "htm" | "docx")
    ) || matches!(
        explicit_to,
        Some(Format::Gfm | Format::Markdown | Format::Html | Format::Docx)
    ) {
        return Ok(Operation::Convert);
    }
    Err(ambiguous_extract(args))
}

fn select_operation(
    args: &Args,
    explicit: Option<ExplicitCommand>,
    source: Option<Format>,
    target: Option<Format>,
    raw: &[OsString],
) -> Result<Operation, Failure> {
    match explicit {
        Some(ExplicitCommand::Operation(command)) => return Ok(command),
        Some(ExplicitCommand::Extract) => return resolve_extract_operation(args),
        _ => {}
    }
    if args.from.is_some() && args.to.is_some() {
        return Ok(Operation::Convert);
    }
    if source == Some(Format::Pdf)
        && args.output.as_deref().is_some_and(has_json_extension)
        && args.from.is_none()
        && args.to.is_none()
    {
        return Ok(Operation::Baseline);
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
        if let Some(failure) = diagnose_unknown_subcommand(args, raw) {
            return Err(failure);
        }
        let message = if all_pdf && args.output.is_none() {
            "multiple PDF inputs require -o output path; an existing trailing PDF is treated as an input, use -o explicitly"
        } else {
            "multiple inputs are only supported for PDF merge; convert other files one by one"
        };
        return Err(Failure::from_code(ErrorCode::InvalidArguments, message));
    }
    if args.inputs.len() == 1 && source.is_some() && target.is_some() {
        return Ok(Operation::Convert);
    }
    if let Some(failure) = diagnose_unknown_subcommand(args, raw) {
        return Err(failure);
    }
    Err(Failure::from_code(
        ErrorCode::InvalidArguments,
        "missing input or unable to determine format; see `mdspdf --help` and specify -f/-t if needed",
    ))
}

fn diagnose_unknown_subcommand(args: &Args, raw: &[OsString]) -> Option<Failure> {
    let (index, candidate) = first_positional(raw)?;
    let word = candidate.to_str()?;
    if !looks_like_subcommand(word) {
        return None;
    }
    if args.inputs.len() == 1 && (args.from.is_some() || args.to.is_some()) {
        return None;
    }
    if word == "version" {
        return Some(
            Failure::from_code(
                ErrorCode::InvalidArguments,
                "use `mdspdf --version` to print version information",
            )
            .with_details(serde_json::json!({"suggestions": [["mdspdf", "--version"]]})),
        );
    }
    if let Some(suggested) = suggest_subcommand(word) {
        let mut retry = raw.to_vec();
        retry[index] = OsString::from(suggested);
        if verify_retry_command(&retry) {
            let suggestion = retry
                .iter()
                .map(|s| s.to_string_lossy().into_owned())
                .collect::<Vec<_>>();
            return Some(
                Failure::from_code(
                    ErrorCode::InvalidArguments,
                    format!("unknown subcommand \"{word}\", use {suggested} instead; see `mdspdf --help` for all commands"),
                )
                .with_details(serde_json::json!({"suggestions": [suggestion]})),
            );
        }
        return Some(Failure::from_code(
            ErrorCode::InvalidArguments,
            format!(
                "unknown subcommand \"{word}\", use {suggested} instead; see `mdspdf help {suggested}` for usage"
            ),
        ));
    }
    Some(Failure::from_code(
        ErrorCode::InvalidArguments,
        format!(
            "unknown subcommand \"{word}\"; see `mdspdf --help`. Available commands: {AVAILABLE_COMMANDS}"
        ),
    ))
}

fn looks_like_subcommand(word: &str) -> bool {
    if word.is_empty()
        || word.len() > 32
        || word.contains(['/', '\\', ':', '.'])
        || Path::new(word).exists()
    {
        return false;
    }
    let mut chars = word.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
}

fn suggest_subcommand(word: &str) -> Option<&'static str> {
    let lower = word.to_ascii_lowercase();
    match lower.as_str() {
        "inspect" | "toc" | "outline" => return Some("info"),
        "unlock" => return Some("decrypt"),
        _ => {}
    }
    let limit = if lower.len() <= 3 { 1 } else { 2 };
    let mut best: Option<(&'static str, usize)> = None;
    let mut tied = false;
    for &candidate in KNOWN_COMMANDS {
        let distance = edit_distance(&lower, candidate);
        if distance == 0 || distance > limit {
            continue;
        }
        match best {
            None => {
                best = Some((candidate, distance));
                tied = false;
            }
            Some((_, d)) if distance < d => {
                best = Some((candidate, distance));
                tied = false;
            }
            Some((_, d)) if distance == d => tied = true,
            _ => {}
        }
    }
    if tied { None } else { best.map(|(cmd, _)| cmd) }
}

fn edit_distance(a: &str, b: &str) -> usize {
    let b_bytes = b.as_bytes();
    let mut prev = (0..=b_bytes.len()).collect::<Vec<_>>();
    let mut curr = vec![0; b_bytes.len() + 1];
    for (i, &ca) in a.as_bytes().iter().enumerate() {
        curr[0] = i + 1;
        for (j, &cb) in b_bytes.iter().enumerate() {
            let cost = usize::from(ca != cb);
            curr[j + 1] = (prev[j + 1] + 1).min(curr[j] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    prev[b_bytes.len()]
}

fn verify_retry_command(retry_raw: &[OsString]) -> bool {
    let command = explicit(retry_raw);
    if let Some((_, cmd)) = command
        && !matches!(
            cmd,
            ExplicitCommand::Operation(_) | ExplicitCommand::Extract
        )
    {
        return false;
    }
    let normalized = normalize_for_parse(retry_raw, command);
    let cmd = command.map(|(_, cmd)| cmd);
    if reject_raw_password_args(retry_raw, cmd).is_err() {
        return false;
    }
    let Ok(mut args) = Args::parse_args(&normalized) else {
        return false;
    };
    args.infer_output(cmd);
    route(&args, cmd, retry_raw).is_ok()
}

fn op_fail(operation: Operation, message: &str) -> Failure {
    Failure::from_code(ErrorCode::InvalidArguments, message)
        .with_details(serde_json::json!({"operation": operation.as_str()}))
}

fn validate_inputs(args: &Args, operation: Operation) -> Result<(), Failure> {
    if operation.expects_no_inputs() {
        if !args.inputs.is_empty() {
            return Err(op_fail(
                operation,
                "this command does not accept input files",
            ));
        }
        return Ok(());
    }
    if operation == Operation::Merge {
        if args.inputs.len() < 2 {
            return Err(op_fail(
                operation,
                "merge requires at least two input files",
            ));
        }
        if args.inputs.iter().any(|p| p == Path::new("-")) {
            return Err(op_fail(operation, "merge does not support `-` stdin input"));
        }
    } else if operation == Operation::Search {
        if args.inputs.len() < 2 {
            return Err(op_fail(
                operation,
                "search requires a pattern and at least one PDF file or directory; Example: mdspdf search \"revenue\" report.pdf",
            ));
        }
        let stdin_count = args.inputs[1..]
            .iter()
            .filter(|p| *p == Path::new("-"))
            .count();
        if stdin_count > 1 || (stdin_count == 1 && args.inputs.len() > 2) {
            return Err(op_fail(
                operation,
                "search stdin input `-` cannot be combined with other paths",
            ));
        }
    } else if args.inputs.len() != 1 {
        return Err(op_fail(
            operation,
            "this command requires exactly one input file",
        ));
    }
    Ok(())
}

fn validate_password_flags(args: &Args, operation: Operation) -> Result<(), Failure> {
    if (args.owner_password_file.is_some() || args.user_password_file.is_some())
        && operation != Operation::Encrypt
        || args.password_file.is_some() && operation.expects_no_inputs()
    {
        return Err(op_fail(
            operation,
            "password options are not applicable to this command",
        ));
    }
    if args.password_file.is_some() && args.user_password_file.is_some() {
        return Err(op_fail(
            operation,
            "--password-file and --user-password-file cannot be used together",
        ));
    }
    if operation == Operation::Encrypt
        && args.encrypt_user_password_file().is_none()
        && args.owner_password_file.is_none()
    {
        return Err(op_fail(
            operation,
            "encrypt requires at least --password-file/--user-password-file or --owner-password-file",
        ));
    }
    Ok(())
}

fn validate_flags(
    args: &Args,
    operation: Operation,
    from_extract: bool,
    raw: &[OsString],
) -> Result<(), Failure> {
    validate_password_flags(args, operation)?;
    if args.output_dir_used && !operation.allows_option("--output-dir") {
        return Err(op_fail(
            operation,
            "--output-dir is only for directory-output commands (split, extract-images, render); use -o/--output for single files",
        ));
    }
    if args.summary && operation != Operation::Licenses {
        return Err(op_fail(
            operation,
            "--summary is only supported for licenses",
        ));
    }
    if (args.dpi.is_some() || args.format.is_some()) && operation != Operation::Render {
        return Err(op_fail(
            operation,
            "--dpi and --format are only supported for page rendering",
        ));
    }
    if args.crop.is_some() && operation != Operation::Render {
        return Err(op_fail(
            operation,
            "--crop is only supported for page rendering",
        ));
    }
    validate_explore_flags(args, operation)?;
    if args.page_markers && !operation.allows_option("--page-markers") {
        return Err(op_fail(
            operation,
            "--page-markers requires extract-text or PDF to Markdown conversion",
        ));
    }
    if args.json && args.output.as_deref() == Some(Path::new("-")) {
        return Err(op_fail(
            operation,
            "--json conflicts with `-o -`; specify an output file path",
        ));
    }
    if args.allow_partial
        && (!matches!(operation, Operation::Convert | Operation::ExtractText)
            || args.output.is_none()
            || args.output.as_deref() == Some(Path::new("-")))
    {
        return Err(op_fail(
            operation,
            "--allow-partial is only supported for conversion/extract-text with an output file",
        ));
    }
    if args.keep_watermarks && !matches!(operation, Operation::Convert | Operation::ExtractText) {
        return Err(op_fail(
            operation,
            "--keep-watermarks is only supported for conversion/extract-text",
        ));
    }
    if args.per_page && operation != Operation::Split {
        return Err(op_fail(
            operation,
            "option is not applicable to this command",
        ));
    }
    if args.per_page && args.every.is_some_and(|n| n != 1) {
        return Err(op_fail(
            operation,
            "--per-page/--single-page conflicts with --every; do not specify --every other than 1 when splitting per page",
        ));
    }
    if operation == Operation::Split
        && args.pages.as_deref().is_some_and(|pages| {
            pages.bytes().all(|b| b.is_ascii_digit()) && pages.parse::<u32>().is_ok_and(|n| n > 0)
        })
    {
        let retry = replace_flag_occurrence(raw, "--pages", "--every")
            .or_else(|| replace_flag_occurrence(raw, "--page", "--every"))
            .or_else(|| replace_flag_occurrence(raw, "-p", "--every"));
        return Err(with_retry(
            op_fail(
                operation,
                "split does not support --pages for chunk size; --pages selects page ranges, while --every sets pages per part",
            ),
            retry,
        ));
    }
    if args.every.is_some() && operation != Operation::Split
        || args.degrees.is_some() && !matches!(operation, Operation::Rotate | Operation::Render)
        || args.pages.is_some() && !operation.allows_pages()
    {
        return Err(op_fail(
            operation,
            "option is not applicable to this command",
        ));
    }
    if args.ignore_signatures && !operation.is_pdf_rewrite()
        || args.force && !operation.allows_force()
    {
        return Err(op_fail(
            operation,
            "overwrite or signature options are not applicable to this command",
        ));
    }
    let extract_text_to_allowed = from_extract
        && operation == Operation::ExtractText
        && args
            .to
            .as_deref()
            .is_some_and(|t| t.eq_ignore_ascii_case("txt") || t.eq_ignore_ascii_case("plain"));
    let image_to_allowed =
        operation == Operation::Render || (from_extract && operation == Operation::ExtractImages);
    if (args.docx_template.is_some()
        || args.reference_doc.is_some()
        || args.resource_path.is_some()
        || args.from.is_some()
        || (args.to.is_some() && !extract_text_to_allowed && !image_to_allowed)
        || args.no_images)
        && operation != Operation::Convert
    {
        return Err(op_fail(
            operation,
            "format, template, image, and resource options are only supported for convert",
        ));
    }
    Ok(())
}

fn validate_explore_flags(args: &Args, operation: Operation) -> Result<(), Failure> {
    if (args.outline || args.deep) && operation != Operation::Info {
        return Err(op_fail(
            operation,
            "--outline and --deep are only supported for info",
        ));
    }
    if (args.max_chars.is_some() || args.max_tokens.is_some())
        && !matches!(operation, Operation::Convert | Operation::ExtractText)
    {
        return Err(op_fail(
            operation,
            "--max-chars and --max-tokens are only supported for convert and extract-text",
        ));
    }
    if args.max_chars.is_some() || args.max_tokens.is_some() {
        args.resolve_max_chars()
            .map_err(|err| op_fail(operation, &err.message))?;
    }
    if args.visual_hints && operation != Operation::Convert {
        return Err(op_fail(
            operation,
            "--visual-hints is only supported for PDF to Markdown conversion",
        ));
    }
    let has_search_opt = args.ignore_case
        || args.fixed_strings
        || args.context.is_some()
        || args.max_matches.is_some();
    if has_search_opt && operation != Operation::Search {
        return Err(op_fail(
            operation,
            "--ignore-case, --fixed-strings, --context, and --max-matches are only supported for search",
        ));
    }
    if operation == Operation::Search {
        args.resolve_search_query()
            .map_err(|err| op_fail(operation, &err.message))?;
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
        return Err(op_fail(
            op,
            "convert requires source and target formats via file extensions or -f/-t",
        ));
    };
    if target == Format::Pdf || source == Format::Txt || source == target {
        return Err(Failure::from_code(
            ErrorCode::UnsupportedFormat,
            format!(
                "unsupported conversion: {} -> {}",
                source.name(),
                target.name()
            ),
        )
        .with_details(serde_json::json!({"operation": op.as_str()})));
    }
    if args.password_file.is_some() && source != Format::Pdf {
        return Err(op_fail(
            op,
            "--password-file is only supported for PDF inputs",
        ));
    }
    if args.pages.is_some() && source != Format::Pdf {
        return Err(op_fail(op, "--pages is only supported for PDF inputs"));
    }
    if args.allow_partial && source != Format::Pdf {
        return Err(op_fail(
            op,
            "--allow-partial is only supported for PDF inputs",
        ));
    }
    if args.no_images && source != Format::Pdf {
        return Err(op_fail(op, "--no-images is only supported for PDF inputs"));
    }
    if args.keep_watermarks && source != Format::Pdf {
        return Err(op_fail(
            op,
            "--keep-watermarks is only supported for PDF inputs",
        ));
    }
    if args.page_markers
        && (source != Format::Pdf || !matches!(target, Format::Gfm | Format::Markdown))
    {
        return Err(op_fail(
            op,
            "--page-markers requires PDF to Markdown conversion",
        ));
    }
    if args.visual_hints
        && (source != Format::Pdf || !matches!(target, Format::Gfm | Format::Markdown))
    {
        return Err(op_fail(
            op,
            "--visual-hints requires PDF to Markdown conversion",
        ));
    }
    if (args.max_chars.is_some() || args.max_tokens.is_some())
        && (source != Format::Pdf
            || !matches!(target, Format::Gfm | Format::Markdown | Format::Txt))
    {
        return Err(op_fail(
            op,
            "--max-chars and --max-tokens require PDF to Markdown or plain text conversion",
        ));
    }
    if args.json && args.output.is_none() {
        return Err(op_fail(
            op,
            "--json exclusively owns stdout; specify an output file path with -o",
        ));
    }
    if args.output.is_none()
        && !matches!(
            target,
            Format::Gfm | Format::Markdown | Format::Txt | Format::Html
        )
    {
        return Err(op_fail(op, "binary conversion requires -o FILE or -o -"));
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
            return Err(op_fail(
                operation,
                "--json exclusively owns stdout; specify an output file path with -o",
            ));
        }
        if target.is_some_and(|f| f != Format::Txt) {
            return Err(op_fail(
                operation,
                "extract-text output must be a .txt or extensionless file",
            ));
        }
    }
    if operation.requires_output() && args.output.is_none() {
        let message = if operation == Operation::Merge {
            "merge requires -o output path; an existing trailing PDF is treated as an input, use -o explicitly"
        } else {
            "missing -o output path"
        };
        return Err(op_fail(operation, message));
    }
    if operation.is_pdf_file_output() && target.is_some_and(|f| f != Format::Pdf) {
        return Err(op_fail(
            operation,
            "PDF rewrite commands require a .pdf output extension or an unknown/extensionless file name",
        ));
    }
    if operation.rejects_output() && args.output.is_some() {
        return Err(op_fail(operation, "this command does not accept -o"));
    }
    if matches!(operation, Operation::Split | Operation::ExtractImages)
        && (args.every == Some(0) || args.output.as_deref() == Some(Path::new("-")))
    {
        return Err(op_fail(
            operation,
            "split --every must be a positive integer and output must be a new directory",
        ));
    }
    if operation == Operation::Rotate && !matches!(args.degrees, Some(90 | 180 | 270)) {
        return Err(op_fail(
            operation,
            "rotate requires --degrees/--angle 90, 180, or 270",
        ));
    }
    if operation == Operation::ExtractPages && args.pages.is_none() {
        return Err(op_fail(operation, "extract-pages requires --pages"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn selected(words: &[&str]) -> Result<Operation, Failure> {
        let raw = std::iter::once("mdspdf")
            .chain(words.iter().copied())
            .map(OsString::from)
            .collect::<Vec<_>>();
        let command = explicit(&raw);
        let normalized = normalize_for_parse(&raw, command);
        let cmd = command.map(|(_, cmd)| cmd);
        reject_raw_password_args(&raw, cmd)?;
        let mut args =
            Args::parse_args(&normalized).map_err(|error| parse_error(error, &raw, cmd))?;
        args.infer_output(cmd);
        route(&args, cmd, &raw).map(|r| r.operation)
    }

    #[test]
    fn raw_passwords_are_rejected_before_other_parse_errors() {
        let secret = "synthetic-password-for-regression";
        for command in ["encrypt", "decrypt"] {
            for flag in ["--password", "--user-password", "--owner-password", "-p"] {
                for words in [
                    vec![command, "in.pdf", flag, secret, "--json"],
                    vec![
                        command,
                        "in.pdf",
                        "--unknown",
                        &format!("{flag}={secret}"),
                        "--json",
                    ],
                ] {
                    let failure = selected(&words).unwrap_err();
                    assert_eq!(failure.code, "invalid_arguments");
                    assert!(failure.message.contains(PASSWORD_FILE_WARNING));
                    assert!(!failure.report(Some(command)).to_string().contains(secret));
                }
            }
        }
        for words in [
            vec!["--password", secret, "in.pdf"],
            vec!["--owner-password", secret, "encrypt", "in.pdf"],
            vec!["decrypt", "in.pdf", &format!("-hp{secret}")],
        ] {
            let failure = selected(&words).unwrap_err();
            assert!(failure.message.contains(PASSWORD_FILE_WARNING));
            assert!(!failure.report(None).to_string().contains(secret));
        }
        assert!(selected(&["info", "--", "--password=literal.pdf"]).is_ok());
        assert!(selected(&["-p", "5", "source.pdf", "-o", "out.pdf"]).is_ok());
    }

    #[test]
    fn blind_retest_discovery_and_retry_commands() {
        for (words, expected) in [
            (&["source.pdf", "baseline.json"][..], Operation::Baseline),
            (
                &["--in", "source.PDF", "BASELINE.JSON"],
                Operation::Baseline,
            ),
            (&["source.pdf", "-o", "baseline.json"], Operation::Baseline),
            (
                &[
                    "split",
                    "--input",
                    "source.pdf",
                    "--parts-size",
                    "5",
                    "--output-dir",
                    "parts",
                ],
                Operation::Split,
            ),
            (
                &["--in", "source.pdf", "split", "--outdir=parts"],
                Operation::Split,
            ),
            (
                &["extract_images", "source.pdf", "--outdir", "images"],
                Operation::ExtractImages,
            ),
            (
                &["extract_text", "source.pdf", "-o", "out.txt"],
                Operation::ExtractText,
            ),
            (
                &["extract_pages", "source.pdf", "-p", "1", "-o", "out.pdf"],
                Operation::ExtractPages,
            ),
        ] {
            assert_eq!(selected(words).unwrap(), expected);
        }
        assert!(selected(&["split", "source.pdf", "--parts-size", "0", "-o", "parts"]).is_err());
        assert!(
            selected(&[
                "rotate",
                "source.pdf",
                "--degrees",
                "90",
                "--outdir",
                "out.pdf"
            ])
            .is_err()
        );
        assert!(selected(&["info", "source.pdf", "--parts-size", "5"]).is_err());
        assert!(selected(&["source.pdf", "-i", "another.json"]).is_err());

        for (words, diagnostic, retry) in [
            (
                &["source.pdf", "--baseline", "capture.json"][..],
                "mdspdf baseline",
                &["baseline", "source.pdf", "-o", "capture.json"][..],
            ),
            (
                &["source.pdf", "--info"],
                "mdspdf info",
                &["info", "source.pdf"],
            ),
            (
                &["source.pdf", "--format=txt", "-o", "out.txt"],
                "-t/--to",
                &["source.pdf", "-t=txt", "-o", "out.txt"],
            ),
            (
                &["convert", "source.pdf", "--format", "md"],
                "-t/--to",
                &["convert", "source.pdf", "-t", "md"],
            ),
            (
                &["extract-images", "source.pdf", "--all", "-o", "images"],
                "all pages by default",
                &["extract-images", "source.pdf", "-o", "images"],
            ),
            (
                &[
                    "split",
                    "source.pdf",
                    "--pages",
                    "5",
                    "--output-dir",
                    "parts",
                ],
                "--pages selects page ranges",
                &[
                    "split",
                    "source.pdf",
                    "--every",
                    "5",
                    "--output-dir",
                    "parts",
                ],
            ),
            (
                &["split", "source.pdf", "-p5", "-o", "parts"],
                "--every sets pages per part",
                &["split", "source.pdf", "--every=5", "-o", "parts"],
            ),
            (&["version"], "mdspdf --version", &["--version"]),
        ] {
            let failure = selected(words).unwrap_err();
            assert_eq!(failure.code, "invalid_arguments");
            assert!(failure.message.contains(diagnostic), "{words:?}: {failure}");
            let retry = std::iter::once("mdspdf")
                .chain(retry.iter().copied())
                .collect::<Vec<_>>();
            assert_eq!(failure.details["suggestions"], serde_json::json!([retry]));
        }
        let failure = selected(&["source.pdf", "--format", "unknown"]).unwrap_err();
        assert!(failure.message.contains("-t/--to"));
        assert!(failure.details["suggestions"].is_null());
        let failure =
            selected(&["split", "source.pdf", "--pages", "1-5", "-o", "parts"]).unwrap_err();
        assert!(failure.details["suggestions"].is_null());
        let typo = selected(&[
            "split",
            "source.pdf",
            "--assword-file",
            "pw.txt",
            "-o",
            "parts",
        ])
        .unwrap_err();
        assert!(!typo.message.contains("--password-file"));
        assert!(typo.details["suggestions"].is_null());
        let password_typo = selected(&[
            "split",
            "source.pdf",
            "--passwor-file",
            "pw.txt",
            "-o",
            "parts",
        ])
        .unwrap_err();
        assert_eq!(
            password_typo.details["suggestions"],
            serde_json::json!([[
                "mdspdf",
                "split",
                "source.pdf",
                "--password-file",
                "pw.txt",
                "-o",
                "parts"
            ],])
        );

        for args in [
            &["extract", "my source.pdf"][..],
            &["extract", "my source.pdf", "--json"],
        ] {
            assert_eq!(
                selected(args).unwrap_err().details["suggestions"],
                serde_json::json!([
                    ["mdspdf", "baseline", "my source.pdf", "-o", "baseline.json"],
                    ["mdspdf", "extract-text", "my source.pdf", "-o", "out.txt"],
                ])
            );
        }
        let bare = selected(&[]).unwrap_err();
        assert_eq!(bare.exit, 2);
        for example in [
            "mdspdf info",
            "mdspdf convert",
            "mdspdf extract",
            "mdspdf qpdf",
            "mdspdf --help",
        ] {
            assert!(bare.message.contains(example));
        }
    }

    #[test]
    fn routing_table() {
        let cases: &[(&[&str], Operation)] = &[
            (&["a.PDF"], Operation::Info),
            (&["check", "a.pdf"], Operation::Validate),
            (&["licenses"], Operation::Licenses),
            (&["license"], Operation::Licenses),
            (
                &["a.pdf", "--pages", "5,1-3,1", "-o", "b.pdf"],
                Operation::ExtractPages,
            ),
            (&["a.pdf", "b.pdf", "-o", "c.pdf"], Operation::Merge),
            (&["a.pdf", "-o", "b.md"], Operation::Convert),
            (&["a.pdf", "b.md"], Operation::Convert),
            (&["convert", "a.pdf", "b.md"], Operation::Convert),
            (
                &["-i", "a.pdf", "-p", "5,1-3,1", "-o", "b.pdf"],
                Operation::ExtractPages,
            ),
            (
                &[
                    "select", "--input", "a.pdf", "--pages", "5,1-3,1", "-o", "b.pdf",
                ],
                Operation::ExtractPages,
            ),
            (
                &["select", "a.pdf", "b.pdf", "--pages", "5,1-3,1"],
                Operation::ExtractPages,
            ),
            (
                &["rotate", "a.pdf", "b.pdf", "--angle", "90"],
                Operation::Rotate,
            ),
            (&["optimize", "a.pdf", "b.pdf"], Operation::Optimize),
            (
                &[
                    "encrypt",
                    "a.pdf",
                    "b.pdf",
                    "--user-password-file",
                    "u.txt",
                    "--owner-password-file",
                    "o.txt",
                ],
                Operation::Encrypt,
            ),
            (
                &["decrypt", "a.pdf", "b.pdf", "--password-file", "u.txt"],
                Operation::Decrypt,
            ),
            (
                &["extract-text", "--pages", "2-4", "a.pdf", "out.txt"],
                Operation::ExtractText,
            ),
            (&["baseline", "a.pdf", "b.json"], Operation::Baseline),
            (
                &["split", "a.pdf", "parts", "--every", "5"],
                Operation::Split,
            ),
            (
                &["extract-images", "a.pdf", "images"],
                Operation::ExtractImages,
            ),
            (
                &["--out", "parts", "split", "a.pdf", "--pages-per-part", "5"],
                Operation::Split,
            ),
            (
                &["--pages-per-part", "5", "split", "a.pdf", "--out", "parts"],
                Operation::Split,
            ),
            (
                &["a.unknown", "-f", "pdf", "-t", "gfm", "-o", "b.md"],
                Operation::Convert,
            ),
        ];
        for &(words, wanted) in cases {
            assert_eq!(selected(words).unwrap(), wanted, "{words:?}");
        }
    }

    #[test]
    fn routing_rejections_and_option_boundaries() {
        for words in [
            vec!["a.docx", "-o", "b.pdf"],
            vec!["a.pdf", "b.md", "-o", "c.pdf"],
            vec!["a.pdf", "-f", "docx", "-t", "gfm"],
            vec!["a.pdf", "-o", "-"],
            vec!["split", "a.pdf", "--every", "0", "-o", "parts"],
            vec!["split", "a.pdf", "--pages-per-part", "0", "--out", "parts"],
            vec!["select", "a.pdf", "b.pdf", "--pages", "1", "-o", "c.pdf"],
            vec!["optimize", "-i", "a.pdf", "-i", "b.pdf"],
            vec!["rotate", "a.pdf", "b.md", "--angle", "90"],
            vec!["info", "a.pdf", "--angle", "90"],
            vec![
                "encrypt",
                "a.pdf",
                "-o",
                "b.pdf",
                "--password-file",
                "u.txt",
                "--user-password-file",
                "u2.txt",
            ],
            vec![
                "decrypt",
                "a.pdf",
                "-o",
                "b.pdf",
                "--user-password-file",
                "u.txt",
            ],
            vec!["licenses", "a.pdf"],
            vec!["licenses", "-o", "out.txt"],
            vec!["skill"],
            vec!["a.pdf", "-o", "-", "-t", "gfm", "--json"],
        ] {
            assert!(selected(&words).is_err(), "{words:?}");
        }
        assert!(explicit(&["mdspdf".into(), "--".into(), "info".into()]).is_none());
        assert!(explicit(&["mdspdf".into(), "--input".into(), "select".into()]).is_none());
        assert!(explicit(&["mdspdf".into(), "--out".into(), "split".into()]).is_none());
        assert!(explicit(&["mdspdf".into(), "--angle".into(), "info".into()]).is_none());
        assert!(
            explicit(&[
                "mdspdf".into(),
                "--user-password-file".into(),
                "info".into()
            ])
            .is_none()
        );
        assert!(!requested_json(&[
            "mdspdf".into(),
            "convert".into(),
            "a.pdf".into(),
            "-o".into(),
            "--json".into(),
        ]));
        assert!(requested_json(&[
            "mdspdf".into(),
            "search".into(),
            "revenue".into(),
            "a.pdf".into(),
            "-i".into(),
            "--json".into(),
        ]));
        assert_eq!(
            selected(&["search", "REVENUE", "a.pdf", "-i", "-C", "2"]).unwrap(),
            Operation::Search
        );
        assert_eq!(
            selected(&["search", "-iF", "REVENUE", "a.pdf"]).unwrap(),
            Operation::Search
        );
    }

    #[test]
    fn unknown_subcommand_diagnostics_and_boundaries() {
        let extract_ambiguous = selected(&["extract", "source.pdf"]).unwrap_err();
        assert_eq!(extract_ambiguous.exit, 2);
        for expected in [
            "baseline",
            "extract-text",
            "extract-pages",
            "extract-images",
            "convert",
        ] {
            assert!(
                extract_ambiguous.message.contains(expected),
                "missing {expected} in: {}",
                extract_ambiguous.message
            );
        }

        let extract_no_ext = selected(&["extract", "in.pdf", "-o", "out"]).unwrap_err();
        assert_eq!(extract_no_ext.exit, 2);
        assert!(extract_no_ext.message.contains("extract-images"));

        let inspect = selected(&["inspect", "a.pdf"]).unwrap_err();
        assert!(inspect.message.contains("info"));
        assert_eq!(
            inspect.details["suggestions"],
            serde_json::json!([["mdspdf", "info", "a.pdf"]])
        );

        let unlock_ok = selected(&[
            "unlock",
            "locked.pdf",
            "--password-file",
            "user.txt",
            "-o",
            "unlocked.pdf",
        ])
        .unwrap_err();
        assert!(unlock_ok.message.contains("decrypt"));
        assert_eq!(
            unlock_ok.details["suggestions"],
            serde_json::json!([[
                "mdspdf",
                "decrypt",
                "locked.pdf",
                "--password-file",
                "user.txt",
                "-o",
                "unlocked.pdf"
            ]])
        );

        let unlock_incomplete = selected(&["unlock", "locked.pdf"]).unwrap_err();
        assert!(unlock_incomplete.message.contains("decrypt"));
        assert!(unlock_incomplete.details.is_null());

        let typo = selected(&["rotte", "a.pdf", "-o", "b.pdf", "--degrees", "90"]).unwrap_err();
        assert!(typo.message.contains("rotate"));
        assert_eq!(
            typo.details["suggestions"],
            serde_json::json!([[
                "mdspdf",
                "rotate",
                "a.pdf",
                "-o",
                "b.pdf",
                "--degrees",
                "90"
            ]])
        );

        let removed = selected(&["skill"]).unwrap_err();
        assert!(removed.message.contains("unknown subcommand \"skill\""));

        let escaped = selected(&["--", "inspect", "a.pdf"]).unwrap_err();
        assert!(
            escaped
                .message
                .contains("multiple inputs are only supported")
        );

        let mixed = selected(&["a.pdf", "b.md", "-o", "c.pdf"]).unwrap_err();
        assert!(mixed.message.contains("multiple inputs are only supported"));
    }

    #[test]
    fn extract_routing_and_blind_test_regressions() {
        let routed_cases: &[(&[&str], Operation)] = &[
            // 盲测真实 extract 案例
            (&["extract", "source.pdf", "report.md"], Operation::Convert),
            (
                &[
                    "extract",
                    "source.pdf",
                    "--pages",
                    "2-4",
                    "--output",
                    "out.txt",
                ],
                Operation::ExtractText,
            ),
            (
                &[
                    "extract",
                    "source.pdf",
                    "--pages",
                    "5,1-3,1",
                    "-o",
                    "selected.pdf",
                ],
                Operation::ExtractPages,
            ),
            (
                &["extract", "source.pdf", "-o", "baseline.json"],
                Operation::Baseline,
            ),
            (
                &[
                    "extract",
                    "source.pdf",
                    "--pages",
                    "5,1-3,1",
                    "--output",
                    "selected.pdf",
                ],
                Operation::ExtractPages,
            ),
            (
                &[
                    "extract",
                    "source.pdf",
                    "selected.pdf",
                    "--pages",
                    "5,1-3,1",
                ],
                Operation::ExtractPages,
            ),
            (
                &["extract", "source.pdf", "--output", "extraction.json"],
                Operation::Baseline,
            ),
            (
                &["extract", "source.pdf", "--output", "baseline.json"],
                Operation::Baseline,
            ),
            (
                &[
                    "extract",
                    "-p",
                    "5,1-3,1",
                    "source.pdf",
                    "-o",
                    "selected.pdf",
                ],
                Operation::ExtractPages,
            ),
            // 显式 -t 与各格式后缀
            (
                &["extract", "source.pdf", "-t", "txt"],
                Operation::ExtractText,
            ),
            (
                &["extract", "source.pdf", "-t", "plain"],
                Operation::ExtractText,
            ),
            (
                &["extract", "source.pdf", "-o", "report.htm"],
                Operation::Convert,
            ),
            (
                &["extract", "source.pdf", "-o", "report.html"],
                Operation::Convert,
            ),
            (
                &["extract", "source.pdf", "-o", "report.docx"],
                Operation::Convert,
            ),
            (&["extract", "source.pdf", "-t", "gfm"], Operation::Convert),
        ];
        for &(words, wanted) in routed_cases {
            assert_eq!(selected(words).unwrap(), wanted, "{words:?}");
        }

        // extract 输出 .pdf 缺少 --pages 时报 extract-pages 校验错误
        let missing_pages = selected(&["extract", "source.pdf", "-o", "selected.pdf"]).unwrap_err();
        assert_eq!(missing_pages.exit, 2);
        assert!(missing_pages.message.contains("--pages"));
        assert_eq!(missing_pages.details["operation"], "extract-pages");

        // 盲测真实 extract 带无效标志案例
        let extract_plain = selected(&[
            "extract",
            "--pages",
            "2-4",
            "--plain",
            "source.pdf",
            "out.txt",
        ])
        .unwrap_err();
        assert_eq!(extract_plain.exit, 2);
        assert!(extract_plain.message.contains("plain text"));
        assert_eq!(
            extract_plain.details["suggestions"],
            serde_json::json!([[
                "mdspdf",
                "extract",
                "--pages",
                "2-4",
                "source.pdf",
                "out.txt"
            ]])
        );

        let extract_format_text = selected(&[
            "extract",
            "source.pdf",
            "--pages",
            "2-4",
            "--format",
            "text",
            "--output",
            "out.txt",
        ])
        .unwrap_err();
        assert_eq!(extract_format_text.exit, 2);
        assert!(extract_format_text.message.contains("plain text"));
        assert!(!extract_format_text.message.contains("--from"));
        assert_eq!(
            extract_format_text.details["suggestions"],
            serde_json::json!([[
                "mdspdf",
                "extract",
                "source.pdf",
                "--pages",
                "2-4",
                "--output",
                "out.txt"
            ]])
        );
    }

    #[test]
    fn image_export_aliases_route_and_reject_conflicts() {
        for (words, operation) in [
            (
                &["--page", "2", "render", "in.pdf", "page.png"][..],
                Operation::Render,
            ),
            (
                &["extract", "in.pdf", "--format", "webp", "pages"],
                Operation::Render,
            ),
            (
                &[
                    "extract",
                    "in.pdf",
                    "-t",
                    "jpg",
                    "--format",
                    "jpeg",
                    "--output-dir",
                    "pages.v1",
                ],
                Operation::Render,
            ),
            (
                &["extract", "in.pdf", "--images", "embedded"],
                Operation::ExtractImages,
            ),
            (
                &[
                    "extract",
                    "--embedded",
                    "in.pdf",
                    "-t",
                    "image",
                    "-o",
                    "embedded",
                ],
                Operation::ExtractImages,
            ),
        ] {
            assert_eq!(selected(words).unwrap(), operation, "{words:?}");
        }

        for (words, message) in [
            (
                &["extract", "in.pdf", "--format", "png", "page.jpg"][..],
                "requested image formats must agree",
            ),
            (
                &[
                    "extract", "in.pdf", "-t", "webp", "--format", "png", "pages",
                ],
                "requested image formats must agree",
            ),
            (
                &["extract", "in.pdf", "--images", "-t", "png", "images"],
                "--images/--embedded conflicts with -t",
            ),
            (
                &["extract", "in.pdf", "--embedded", "page.png"],
                "requires an output directory",
            ),
            (
                &["extract", "in.pdf", "--images", "--format", "png", "images"],
                "--format are only supported for page rendering",
            ),
            (
                &["render", "in.pdf", "--embedded", "images"],
                "--images/--embedded requires the extract command",
            ),
        ] {
            let failure = selected(words).unwrap_err();
            assert_eq!(failure.exit, 2, "{words:?}");
            assert!(failure.message.contains(message), "{words:?}: {failure:?}");
        }
    }

    #[test]
    fn split_extract_images_and_targeted_diagnostics() {
        // P0-2: 目录与粒度参数
        for words in [
            vec![
                "split",
                "small.pdf",
                "--out",
                "pages",
                "--pages-per-file",
                "1",
            ],
            vec!["split", "small.pdf", "--output-dir", "pages"],
            vec![
                "split",
                "source.pdf",
                "--chunk-size",
                "5",
                "--output-dir",
                "parts",
            ],
            vec!["split", "small.pdf", "--output", "pages", "--per-page"],
            vec!["split", "small.pdf", "--output", "pages", "--single-page"],
            vec![
                "split",
                "small.pdf",
                "--output",
                "pages",
                "--per-page",
                "--every",
                "1",
            ],
            vec!["extract-images", "with_image.pdf", "--output-dir", "images"],
            vec!["licenses", "--summary"],
        ] {
            assert!(selected(&words).is_ok(), "{words:?}");
        }

        // --per-page 与非 1 的 --every 冲突
        let conflict = selected(&[
            "split",
            "a.pdf",
            "--per-page",
            "--every",
            "5",
            "-o",
            "parts",
        ])
        .unwrap_err();
        assert_eq!(conflict.exit, 2);
        assert!(conflict.message.contains("conflicts"));

        // 单文件命令拒绝 --output-dir
        let bad_dir = selected(&[
            "rotate",
            "a.pdf",
            "--degrees",
            "90",
            "--output-dir",
            "out.pdf",
        ])
        .unwrap_err();
        assert_eq!(bad_dir.exit, 2);
        assert!(bad_dir.message.contains("--output-dir"));
        assert!(bad_dir.message.contains("-o"));

        // 非 licenses 命令拒绝 --summary
        assert!(selected(&["info", "a.pdf", "--summary"]).is_err());

        // split -n 5 定向纠错
        let split_n = selected(&["split", "source.pdf", "-o", "parts", "-n", "5"]).unwrap_err();
        assert_eq!(split_n.exit, 2);
        assert!(split_n.message.contains("--every"));
        assert_eq!(
            split_n.details["suggestions"],
            serde_json::json!([[
                "mdspdf",
                "split",
                "source.pdf",
                "-o",
                "parts",
                "--every",
                "5"
            ]])
        );

        // split --pages-dir pages 定向纠错（不误提示 --pages）
        let pages_dir = selected(&["split", "small.pdf", "--pages-dir", "pages"]).unwrap_err();
        assert_eq!(pages_dir.exit, 2);
        assert!(pages_dir.message.contains("--output-dir"));
        assert!(!pages_dir.message.contains("a similar argument exists"));
        assert_eq!(
            pages_dir.details["suggestions"],
            serde_json::json!([["mdspdf", "split", "small.pdf", "--output-dir", "pages"]])
        );

        // P1-1: 跨子命令 clap tip 清洗 + 附带示例
        let bad_split =
            selected(&["split", "small.pdf", "--from", "pdf", "-o", "parts"]).unwrap_err();
        assert_eq!(bad_split.exit, 2);
        let bad_split_tip =
            selected(&["split", "small.pdf", "--angl", "90", "-o", "parts"]).unwrap_err();
        assert!(!bad_split_tip.message.contains("a similar argument exists"));
        assert!(bad_split_tip.message.contains("mdspdf split"));
        assert!(bad_split_tip.details.is_null());

        // P1-2: extract-text --format plain
        let et_format = selected(&[
            "extract-text",
            "--pages",
            "2-4",
            "--format",
            "plain",
            "--input",
            "source.pdf",
            "--output",
            "out.txt",
        ])
        .unwrap_err();
        assert_eq!(et_format.exit, 2);
        assert!(et_format.message.contains("plain text"));
        assert!(!et_format.message.contains("--from"));
        assert_eq!(
            et_format.details["suggestions"],
            serde_json::json!([[
                "mdspdf",
                "extract-text",
                "--pages",
                "2-4",
                "--input",
                "source.pdf",
                "--output",
                "out.txt"
            ]])
        );

        // P1-2: rotate --direction clockwise / --clockwise
        let rot_dir = selected(&[
            "rotate",
            "source.pdf",
            "--output",
            "rotated.pdf",
            "--pages",
            "2,4",
            "--angle",
            "90",
            "--direction",
            "clockwise",
        ])
        .unwrap_err();
        assert_eq!(rot_dir.exit, 2);
        assert!(rot_dir.message.contains("clockwise"));
        assert_eq!(
            rot_dir.details["suggestions"],
            serde_json::json!([[
                "mdspdf",
                "rotate",
                "source.pdf",
                "--output",
                "rotated.pdf",
                "--pages",
                "2,4",
                "--angle",
                "90"
            ]])
        );

        let rot_cw = selected(&[
            "rotate",
            "--pages",
            "2,4",
            "--angle",
            "90",
            "--clockwise",
            "source.pdf",
            "rotated.pdf",
        ])
        .unwrap_err();
        assert_eq!(rot_cw.exit, 2);
        assert!(rot_cw.message.contains("clockwise"));
        assert_eq!(
            rot_cw.details["suggestions"],
            serde_json::json!([[
                "mdspdf",
                "rotate",
                "--pages",
                "2,4",
                "--angle",
                "90",
                "source.pdf",
                "rotated.pdf"
            ]])
        );

        // P1-2: 顶层 --license
        let top_license = selected(&["--license"]).unwrap_err();
        assert_eq!(top_license.exit, 2);
        assert!(top_license.message.contains("mdspdf licenses"));
        assert_eq!(
            top_license.details["suggestions"],
            serde_json::json!([["mdspdf", "licenses"]])
        );
    }
}
