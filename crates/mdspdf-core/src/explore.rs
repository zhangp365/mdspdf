use crate::{ErrorCode, Failure};
use regex_lite::RegexBuilder;
use serde::{Deserialize, Serialize};
use std::num::NonZeroUsize;

pub const DEFAULT_SEARCH_CONTEXT: usize = 1;
pub const MAX_SEARCH_CONTEXT: usize = 20;
pub const DEFAULT_SEARCH_MAX_MATCHES: usize = 50;
pub const MAX_SEARCH_MAX_MATCHES: usize = 10_000;
const TOKENS_TO_CHARS_FACTOR: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "unit", rename_all = "snake_case")]
pub enum CropBox {
    Normalized {
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    },
    Points {
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    },
}

impl CropBox {
    pub fn parse(raw: &str) -> Result<Self, Failure> {
        let parts: Vec<&str> = raw.split(',').map(str::trim).collect();
        if parts.len() != 4 {
            return Err(Failure::from_code(
                ErrorCode::InvalidArguments,
                "--crop expects 4 comma-separated values: x,y,width,height (e.g. 0,0.5,1,0.5 or 72pt,100pt,400pt,300pt)",
            ));
        }
        let has_pt = parts.iter().any(|p| p.to_ascii_lowercase().ends_with("pt"));
        let has_pct = parts.iter().any(|p| p.ends_with('%'));
        if has_pt && has_pct {
            return Err(Failure::from_code(
                ErrorCode::InvalidArguments,
                "--crop cannot mix `pt` and `%` units",
            ));
        }
        let mut vals = [0.0f32; 4];
        for (idx, part) in parts.iter().enumerate() {
            vals[idx] = parse_crop_component(part, has_pt, has_pct)?;
        }
        let [x, y, width, height] = vals;
        if !x.is_finite()
            || !y.is_finite()
            || !width.is_finite()
            || !height.is_finite()
            || x < 0.0
            || y < 0.0
            || width <= 0.0
            || height <= 0.0
        {
            return Err(Failure::from_code(
                ErrorCode::InvalidArguments,
                "--crop requires x >= 0, y >= 0, width > 0, height > 0",
            ));
        }
        if has_pt {
            return Ok(Self::Points {
                x,
                y,
                width,
                height,
            });
        }
        if !has_pct && (x > 1.0 || y > 1.0 || width > 1.0 || height > 1.0) {
            return Ok(Self::Points {
                x,
                y,
                width,
                height,
            });
        }
        if x + width > 1.0001 || y + height > 1.0001 {
            return Err(Failure::from_code(
                ErrorCode::InvalidArguments,
                "normalized --crop box must fit within 0..=1 (or 0%..=100%)",
            ));
        }
        Ok(Self::Normalized {
            x,
            y,
            width,
            height,
        })
    }
}

fn parse_crop_component(raw: &str, has_pt: bool, has_pct: bool) -> Result<f32, Failure> {
    let trimmed = raw.trim();
    let (num_str, divisor) = if has_pt {
        let stripped = trimmed
            .strip_suffix("pt")
            .or_else(|| trimmed.strip_suffix("PT"))
            .unwrap_or(trimmed);
        (stripped.trim(), 1.0f32)
    } else if has_pct {
        let stripped = trimmed.strip_suffix('%').unwrap_or(trimmed);
        (stripped.trim(), 100.0f32)
    } else {
        (trimmed, 1.0f32)
    };
    let parsed = num_str.parse::<f32>().map_err(|_| {
        Failure::from_code(
            ErrorCode::InvalidArguments,
            format!("invalid --crop value: {raw}"),
        )
    })?;
    Ok(parsed / divisor)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct MaxChars(NonZeroUsize);

impl MaxChars {
    pub fn from_chars(value: usize) -> Result<Self, Failure> {
        NonZeroUsize::new(value).map(Self).ok_or_else(|| {
            Failure::from_code(
                ErrorCode::InvalidArguments,
                "--max-chars must be at least 1",
            )
        })
    }

    pub fn from_tokens(tokens: usize) -> Result<Self, Failure> {
        let chars = tokens.saturating_mul(TOKENS_TO_CHARS_FACTOR);
        NonZeroUsize::new(chars).map(Self).ok_or_else(|| {
            Failure::from_code(
                ErrorCode::InvalidArguments,
                "--max-tokens must be at least 1",
            )
        })
    }

    pub const fn get(self) -> usize {
        self.0.get()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ContextLines(usize);

impl Default for ContextLines {
    fn default() -> Self {
        Self(DEFAULT_SEARCH_CONTEXT)
    }
}

impl ContextLines {
    pub fn new(value: usize) -> Result<Self, Failure> {
        if value > MAX_SEARCH_CONTEXT {
            return Err(Failure::from_code(
                ErrorCode::InvalidArguments,
                format!("--context must be between 0 and {MAX_SEARCH_CONTEXT}"),
            ));
        }
        Ok(Self(value))
    }

    pub const fn get(self) -> usize {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct MaxMatches(NonZeroUsize);

impl Default for MaxMatches {
    fn default() -> Self {
        Self(NonZeroUsize::new(DEFAULT_SEARCH_MAX_MATCHES).expect("non-zero default"))
    }
}

impl MaxMatches {
    pub fn new(value: usize) -> Result<Self, Failure> {
        if value == 0 || value > MAX_SEARCH_MAX_MATCHES {
            return Err(Failure::from_code(
                ErrorCode::InvalidArguments,
                format!("--max-matches must be between 1 and {MAX_SEARCH_MAX_MATCHES}"),
            ));
        }
        Ok(Self(NonZeroUsize::new(value).expect("checked non-zero")))
    }

    pub const fn get(self) -> usize {
        self.0.get()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HiddenTextSummary {
    pub tiny_chars: u32,
    pub out_of_page_chars: u32,
    pub invisible_mode_chars: u32,
    pub low_contrast_chars: u32,
    pub dropped_spans: u32,
}

impl HiddenTextSummary {
    pub const SUSPICIOUS_CHAR_THRESHOLD: u32 = 20;

    pub const fn total_chars(self) -> u32 {
        self.tiny_chars
            .saturating_add(self.out_of_page_chars)
            .saturating_add(self.invisible_mode_chars)
            .saturating_add(self.low_contrast_chars)
    }

    pub const fn is_suspicious(self) -> bool {
        self.total_chars() >= Self::SUSPICIOUS_CHAR_THRESHOLD
    }

    pub fn merge(&mut self, other: Self) {
        self.tiny_chars = self.tiny_chars.saturating_add(other.tiny_chars);
        self.out_of_page_chars = self
            .out_of_page_chars
            .saturating_add(other.out_of_page_chars);
        self.invisible_mode_chars = self
            .invisible_mode_chars
            .saturating_add(other.invisible_mode_chars);
        self.low_contrast_chars = self
            .low_contrast_chars
            .saturating_add(other.low_contrast_chars);
        self.dropped_spans = self.dropped_spans.saturating_add(other.dropped_spans);
    }

    pub fn reasons(self) -> Vec<&'static str> {
        let mut out = Vec::new();
        if self.tiny_chars > 0 {
            out.push("tiny_font");
        }
        if self.out_of_page_chars > 0 {
            out.push("out_of_page");
        }
        if self.invisible_mode_chars > 0 {
            out.push("invisible_render_mode");
        }
        if self.low_contrast_chars > 0 {
            out.push("low_contrast");
        }
        out
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutlineNode {
    pub title: String,
    pub level: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageProfileEntry {
    pub page: u32,
    pub char_count: u32,
    pub estimated_tokens: u32,
    pub needs_ocr: bool,
    pub is_visual_only: bool,
    pub has_encoding_issues: bool,
    pub has_ocr_text_layer: bool,
    pub has_vector_outlined_text: bool,
    pub has_dense_math: bool,
    pub has_dense_table: bool,
    pub hidden_text: HiddenTextSummary,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentProbeReport {
    pub page_count: u32,
    pub scanned_pages: u32,
    pub scan_mode: String,
    pub estimated_tokens: u64,
    pub outline: Vec<OutlineNode>,
    pub pages: Vec<PageProfileEntry>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageProfileCompact {
    pub text_pages: String,
    pub dense_table_pages: Vec<u32>,
    pub dense_math_pages: Vec<u32>,
    pub scanned_pages: Vec<u32>,
    pub outlined_text_pages: Vec<u32>,
    pub visual_only_pages: Vec<u32>,
}

impl DocumentProbeReport {
    pub fn compact_profile(&self) -> PageProfileCompact {
        let mut text = Vec::new();
        let mut dense_table = Vec::new();
        let mut dense_math = Vec::new();
        let mut scanned = Vec::new();
        let mut outlined = Vec::new();
        let mut visual_only = Vec::new();
        for page in &self.pages {
            if page.has_vector_outlined_text {
                outlined.push(page.page);
            }
            if page.is_visual_only && !page.needs_ocr {
                visual_only.push(page.page);
            } else if page.needs_ocr {
                scanned.push(page.page);
            } else if page.char_count > 0 {
                text.push(page.page);
            }
            if page.has_dense_table {
                dense_table.push(page.page);
            }
            if page.has_dense_math {
                dense_math.push(page.page);
            }
        }
        PageProfileCompact {
            text_pages: compact_page_ranges(&text),
            dense_table_pages: dense_table,
            dense_math_pages: dense_math,
            scanned_pages: scanned,
            outlined_text_pages: outlined,
            visual_only_pages: visual_only,
        }
    }
}

pub fn compact_page_ranges(pages: &[u32]) -> String {
    if pages.is_empty() {
        return String::new();
    }
    let mut out = String::new();
    let mut start = pages[0];
    let mut end = pages[0];
    for &page in &pages[1..] {
        if page == end.saturating_add(1) {
            end = page;
        } else {
            append_range(&mut out, start, end);
            start = page;
            end = page;
        }
    }
    append_range(&mut out, start, end);
    out
}

fn append_range(out: &mut String, start: u32, end: u32) {
    if !out.is_empty() {
        out.push(',');
    }
    if start == end {
        out.push_str(&start.to_string());
    } else {
        out.push_str(&format!("{start}-{end}"));
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VisualFallback {
    pub page: u32,
    pub reasons: Vec<String>,
    pub command: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchQuery {
    pub pattern: String,
    pub fixed_strings: bool,
    pub ignore_case: bool,
    pub context_lines: ContextLines,
    pub max_matches: MaxMatches,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchHit {
    pub file: String,
    pub page: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
    pub line: usize,
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub context_before: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub context_after: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchFileOutcome {
    pub file: String,
    pub pages: u32,
    pub matches: Vec<SearchHit>,
    pub truncated: bool,
}

pub enum SearchMatcher {
    Regex(regex_lite::Regex),
    Fixed { needle: String, ignore_case: bool },
}

impl SearchMatcher {
    pub fn compile(query: &SearchQuery) -> Result<Self, Failure> {
        if query.pattern.is_empty() {
            return Err(Failure::from_code(
                ErrorCode::InvalidArguments,
                "search pattern must not be empty",
            ));
        }
        if query.fixed_strings {
            let needle = if query.ignore_case {
                query.pattern.to_lowercase()
            } else {
                query.pattern.clone()
            };
            return Ok(Self::Fixed {
                needle,
                ignore_case: query.ignore_case,
            });
        }
        let regex = RegexBuilder::new(&query.pattern)
            .case_insensitive(query.ignore_case)
            .size_limit(2 * 1024 * 1024)
            .build()
            .map_err(|err| {
                Failure::from_code(
                    ErrorCode::InvalidArguments,
                    format!("invalid search regex: {err}"),
                )
            })?;
        Ok(Self::Regex(regex))
    }

    pub fn is_match(&self, line: &str) -> bool {
        match self {
            Self::Regex(re) => re.is_match(line),
            Self::Fixed {
                needle,
                ignore_case,
            } => {
                if *ignore_case {
                    line.to_lowercase().contains(needle)
                } else {
                    line.contains(needle)
                }
            }
        }
    }
}

pub fn section_for_page(outline: &[OutlineNode], page: u32) -> Option<String> {
    let mut best: Option<&OutlineNode> = None;
    for item in outline {
        if let Some(target) = item.page
            && target <= page
        {
            best = Some(item);
        }
    }
    best.map(|item| item.title.clone())
}

pub struct PageSearchInput<'a> {
    pub file: &'a str,
    pub page: u32,
    pub section: Option<&'a str>,
    pub text: &'a str,
}

pub fn collect_page_search_hits(
    matcher: &SearchMatcher,
    input: PageSearchInput<'_>,
    context: usize,
    remaining: usize,
    out: &mut Vec<SearchHit>,
) -> bool {
    if remaining == 0 {
        return true;
    }
    let lines: Vec<String> = input
        .text
        .lines()
        .map(clean_search_line)
        .filter(|line| !line.is_empty())
        .collect();
    let single_matched: Vec<bool> = lines.iter().map(|line| matcher.is_match(line)).collect();
    let mut consumed = vec![false; lines.len()];
    let mut added = 0usize;
    for idx in 0..lines.len() {
        if consumed[idx] {
            continue;
        }
        if single_matched[idx] {
            if added >= remaining {
                return true;
            }
            let start = idx.saturating_sub(context);
            let end = (idx + 1 + context).min(lines.len());
            out.push(SearchHit {
                file: input.file.to_owned(),
                page: input.page,
                section: input.section.map(str::to_owned),
                line: idx + 1,
                text: lines[idx].clone(),
                context_before: lines[start..idx].to_vec(),
                context_after: lines[idx + 1..end].to_vec(),
            });
            consumed[idx] = true;
            added += 1;
            continue;
        }
        // Fallback for multi-word phrases wrapped across 2–3 adjacent lines (e.g. narrow PDF table headers).
        for span in 2..=3 {
            let end_idx = idx + span;
            if end_idx > lines.len() {
                break;
            }
            if (idx..end_idx).any(|k| single_matched[k] || consumed[k]) {
                break;
            }
            let joined = lines[idx..end_idx].join(" ");
            if !matcher.is_match(&joined) {
                continue;
            }
            // Ensure the match is minimal (requires both first and last line in the span).
            let without_last = lines[idx..end_idx - 1].join(" ");
            let without_first = lines[idx + 1..end_idx].join(" ");
            if matcher.is_match(&without_last) || matcher.is_match(&without_first) {
                continue;
            }
            if added >= remaining {
                return true;
            }
            let start = idx.saturating_sub(context);
            let after_end = (end_idx + context).min(lines.len());
            out.push(SearchHit {
                file: input.file.to_owned(),
                page: input.page,
                section: input.section.map(str::to_owned),
                line: idx + 1,
                text: joined,
                context_before: lines[start..idx].to_vec(),
                context_after: lines[end_idx..after_end].to_vec(),
            });
            for slot in &mut consumed[idx..end_idx] {
                *slot = true;
            }
            added += 1;
            break;
        }
    }
    false
}

fn clean_search_line(line: &str) -> String {
    line.chars()
        .filter(|&c| !matches!(c, '\u{FFFE}' | '\u{FFFF}' | '\u{00AD}' | '\u{FEFF}' | '\0'))
        .collect::<String>()
        .trim()
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_strips_soft_hyphens_and_noncharacters() {
        let query = SearchQuery {
            pattern: "approximately".into(),
            fixed_strings: true,
            ignore_case: true,
            context_lines: ContextLines::new(1).unwrap(),
            max_matches: MaxMatches::new(5).unwrap(),
        };
        let matcher = SearchMatcher::compile(&query).unwrap();
        let mut hits = Vec::new();
        collect_page_search_hits(
            &matcher,
            PageSearchInput {
                file: "paper.pdf",
                page: 8,
                section: None,
                text: "before\napproxi\u{FFFE}mately near-field\u{00AD} region\nafter",
            },
            1,
            5,
            &mut hits,
        );
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].text, "approximately near-field region");
    }

    #[test]
    fn search_matches_phrases_wrapped_across_adjacent_lines() {
        let query = SearchQuery {
            pattern: "San Francisco".into(),
            fixed_strings: false,
            ignore_case: true,
            context_lines: ContextLines::new(1).unwrap(),
            max_matches: MaxMatches::new(5).unwrap(),
        };
        let matcher = SearchMatcher::compile(&query).unwrap();
        let mut hits = Vec::new();
        collect_page_search_hits(
            &matcher,
            PageSearchInput {
                file: "qbp.pdf",
                page: 11,
                section: Some("INSURED INSTITUTION PERFORMANCE"),
                text: "Dallas\nSan\nFrancisco\n337",
            },
            1,
            5,
            &mut hits,
        );
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].line, 2);
        assert_eq!(hits[0].text, "San Francisco");
        assert_eq!(hits[0].context_before, vec!["Dallas"]);
        assert_eq!(hits[0].context_after, vec!["337"]);
    }

    #[test]
    fn parses_normalized_percent_and_point_crop_boxes() {
        assert_eq!(
            CropBox::parse("0,0.5,1,0.5").unwrap(),
            CropBox::Normalized {
                x: 0.0,
                y: 0.5,
                width: 1.0,
                height: 0.5
            }
        );
        assert_eq!(
            CropBox::parse("10%,20%,50%,40%").unwrap(),
            CropBox::Normalized {
                x: 0.1,
                y: 0.2,
                width: 0.5,
                height: 0.4
            }
        );
        assert_eq!(
            CropBox::parse("72pt,100pt,400pt,300pt").unwrap(),
            CropBox::Points {
                x: 72.0,
                y: 100.0,
                width: 400.0,
                height: 300.0
            }
        );
        assert!(CropBox::parse("0.8,0,0.5,1").is_err());
        assert!(CropBox::parse("10pt,20%,30,40").is_err());
    }

    #[test]
    fn compacts_page_numbers_into_ranges() {
        assert_eq!(compact_page_ranges(&[]), "");
        assert_eq!(compact_page_ranges(&[1, 2, 3, 5, 7, 8, 12]), "1-3,5,7-8,12");
    }

    #[test]
    fn searches_lines_with_context_and_respects_limit() {
        let query = SearchQuery {
            pattern: "revenue".into(),
            fixed_strings: false,
            ignore_case: true,
            context_lines: ContextLines::new(1).unwrap(),
            max_matches: MaxMatches::new(1).unwrap(),
        };
        let matcher = SearchMatcher::compile(&query).unwrap();
        let mut hits = Vec::new();
        let truncated = collect_page_search_hits(
            &matcher,
            PageSearchInput {
                file: "report.pdf",
                page: 3,
                section: Some("Financials"),
                text: "Intro line\nTotal Revenue grew 20%\nOperating margin improved\nNet revenue rose",
            },
            1,
            1,
            &mut hits,
        );
        assert!(truncated);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].page, 3);
        assert_eq!(hits[0].section.as_deref(), Some("Financials"));
        assert_eq!(hits[0].context_before, vec!["Intro line"]);
        assert_eq!(hits[0].context_after, vec!["Operating margin improved"]);
    }
}
