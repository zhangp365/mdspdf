// SPDX-License-Identifier: MPL-2.0
// Derived in part from veraPDF-wcag-algs (https://github.com/veraPDF/veraPDF-wcag-algs),
// licensed under MPL-2.0 (see LICENSE-MPL-2.0).

use crate::model::Paragraph;

const CAPTION_CONTENT_STEP: f32 = 0.1;

const CN_FIGURE_PREFIXES: &[&str] = &["附图", "插图", "图"];
const CN_STANDALONE_FIGURE_SUFFIXES: &[&str] = &[
    "功能框图",
    "系统框图",
    "架构框图",
    "原理框图",
    "硬件框图",
    "结构框图",
];
const CN_TABLE_PREFIXES: &[&str] = &["续表", "附表", "表格", "图表", "表"];
const CN_NOTE_PREFIXES: &[&str] = &[
    "资料来源",
    "数据来源",
    "来源：",
    "来源:",
    "注：",
    "注:",
    "备注：",
    "备注:",
    "单位：",
    "单位:",
];
const EN_NOTE_PREFIXES: &[&str] = &["data source:", "source:", "sources:", "note:", "notes:"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum CaptionKind {
    Figure,
    Table,
}

impl CaptionKind {
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Figure => "Figure",
            Self::Table => "Table",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CaptionMatch<'a> {
    pub kind: CaptionKind,
    pub number: &'a str,
    pub has_delimiter: bool,
    pub is_cjk: bool,
}

pub(crate) fn parse_caption_label(text: &str) -> Option<CaptionMatch<'_>> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(matched) = parse_chinese_caption(trimmed) {
        return Some(matched);
    }
    if is_standalone_cn_diagram_caption(trimmed) {
        return Some(CaptionMatch {
            kind: CaptionKind::Figure,
            number: "",
            has_delimiter: true,
            is_cjk: true,
        });
    }
    parse_english_caption(trimmed)
}

fn is_standalone_cn_diagram_caption(trimmed: &str) -> bool {
    let char_len = trimmed.chars().count();
    if !(4..=24).contains(&char_len)
        || trimmed.ends_with(['。', '，', '；', '！', '？', '.', ',', ';'])
    {
        return false;
    }
    CN_STANDALONE_FIGURE_SUFFIXES
        .iter()
        .any(|suffix| trimmed.ends_with(suffix))
}

fn parse_chinese_caption(trimmed: &str) -> Option<CaptionMatch<'_>> {
    let (kind, rest) = if !trimmed.starts_with("图表")
        && let Some(tail) = CN_FIGURE_PREFIXES
            .iter()
            .find_map(|p| trimmed.strip_prefix(p))
    {
        (CaptionKind::Figure, tail)
    } else if let Some(tail) = CN_TABLE_PREFIXES
        .iter()
        .find_map(|p| trimmed.strip_prefix(p))
    {
        (CaptionKind::Table, tail)
    } else {
        return None;
    };
    let after_space = rest.trim_start();
    let num_len = caption_number_len(after_space);
    if num_len == 0 || num_len > 16 {
        return None;
    }
    let number = &after_space[..num_len];
    let after_num = after_space[num_len..].trim_start();
    let has_delimiter = after_num.starts_with(['.', ':', '：', '-', '–', '—', '、']);
    Some(CaptionMatch {
        kind,
        number,
        has_delimiter,
        is_cjk: true,
    })
}

fn parse_english_caption(trimmed: &str) -> Option<CaptionMatch<'_>> {
    let word_end = trimmed.find(char::is_whitespace).unwrap_or(trimmed.len());
    let word = &trimmed[..word_end];
    let prefix = word.trim_end_matches('.');
    let kind = if prefix.eq_ignore_ascii_case("figure")
        || prefix.eq_ignore_ascii_case("fig")
        || prefix.eq_ignore_ascii_case("chart")
        || prefix.eq_ignore_ascii_case("image")
    {
        CaptionKind::Figure
    } else if prefix.eq_ignore_ascii_case("table") || prefix.eq_ignore_ascii_case("tab") {
        CaptionKind::Table
    } else {
        return None;
    };
    let rest = trimmed[word_end..].trim_start();
    let num_len = english_label_number_len(rest);
    if num_len == 0 || num_len > 16 {
        return None;
    }
    let number = &rest[..num_len];
    let tail_raw = &rest[num_len..];
    if is_bare_decimal_metric(prefix, number, tail_raw) {
        return None;
    }
    let has_delimiter = has_english_caption_delimiter(tail_raw);
    Some(CaptionMatch {
        kind,
        number,
        has_delimiter,
        is_cjk: false,
    })
}

fn is_bare_decimal_metric(prefix: &str, number: &str, tail: &str) -> bool {
    (prefix.eq_ignore_ascii_case("image") || prefix.eq_ignore_ascii_case("chart"))
        && tail.trim().is_empty()
        && number
            .split_once('.')
            .is_some_and(|(_, frac)| frac.len() >= 2 && frac.bytes().all(|b| b.is_ascii_digit()))
}

fn has_english_caption_delimiter(tail_raw: &str) -> bool {
    if let Some(after) = tail_raw.strip_prefix([':', '.', '：', '-', '–', '—', '|']) {
        return after.is_empty() || after.starts_with(char::is_whitespace);
    }
    let trimmed = tail_raw.trim_start();
    if let Some(after) = trimmed.strip_prefix([':', '：', '-', '–', '—', '|']) {
        return after.is_empty() || after.starts_with(char::is_whitespace);
    }
    false
}

fn english_label_number_len(rest: &str) -> usize {
    let bytes = rest.as_bytes();
    if bytes.first().is_some_and(u8::is_ascii_digit) {
        let mut idx = 0;
        while idx < bytes.len()
            && (bytes[idx].is_ascii_alphanumeric() || matches!(bytes[idx], b'.' | b'-'))
        {
            idx += 1;
        }
        while idx > 0 && matches!(bytes[idx - 1], b'.' | b'-') {
            idx -= 1;
        }
        return idx;
    }
    let token_end = rest
        .find(|c: char| c.is_whitespace() || matches!(c, '.' | ':' | '：' | '–' | '—'))
        .unwrap_or(rest.len());
    let token = &rest[..token_end];
    if token.is_empty() || token.len() > 16 {
        return 0;
    }
    let (head, suffix) = token
        .split_once('-')
        .map_or((token, None), |(h, s)| (h, Some(s)));
    let is_roman = !head.is_empty()
        && head.len() <= 6
        && head
            .bytes()
            .all(|b| b"IVXLCDM".contains(&b.to_ascii_uppercase()))
        && suffix.is_none_or(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric()));
    let is_appendix = suffix.is_none()
        && token.len() <= 4
        && token.as_bytes()[0].is_ascii_uppercase()
        && token.as_bytes()[1..].iter().all(u8::is_ascii_digit)
        && (token.len() >= 2 || rest[token_end..].starts_with(['.', ':']));
    if is_roman || is_appendix {
        token_end
    } else {
        0
    }
}

pub(crate) fn is_caption_prefix_token(text: &str) -> bool {
    let trimmed = text.trim();
    if is_figure_caption_text(trimmed) || is_table_caption_text(trimmed) {
        return true;
    }
    if CN_FIGURE_PREFIXES.contains(&trimmed) || CN_TABLE_PREFIXES.contains(&trimmed) {
        return true;
    }
    let lower = trimmed.trim_end_matches('.').to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "figure" | "fig" | "chart" | "image" | "table" | "tab"
    )
}

pub(crate) fn is_numbered_caption(text: &str) -> bool {
    let trimmed = text.trim();
    let Some(matched) = parse_caption_label(trimmed) else {
        return false;
    };
    if matched.is_cjk {
        return true;
    }
    let starts_upper = trimmed
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_uppercase());
    starts_upper && matched.has_delimiter
}

pub(crate) fn is_figure_caption_text(trimmed: &str) -> bool {
    let trimmed = trimmed.trim_start();
    if trimmed.is_empty() {
        return false;
    }
    if is_standalone_cn_diagram_caption(trimmed.trim_end()) {
        return true;
    }
    if !trimmed.starts_with("图表")
        && let Some(rest) = CN_FIGURE_PREFIXES
            .iter()
            .find_map(|p| trimmed.strip_prefix(p))
        && caption_number_len(rest.trim_start()) > 0
    {
        return true;
    }
    parse_english_caption(trimmed).is_some_and(|m| m.kind == CaptionKind::Figure)
}

pub(crate) fn is_table_caption_text(text: &str) -> bool {
    let text = text.trim_start();
    if CN_TABLE_PREFIXES.iter().any(|prefix| {
        text.strip_prefix(prefix)
            .is_some_and(|rest| caption_number_len(rest.trim_start()) > 0)
    }) {
        return true;
    }
    parse_english_caption(text).is_some_and(|m| m.kind == CaptionKind::Table)
}

pub(crate) fn is_source_or_note_line(text: &str) -> bool {
    let trimmed = text.trim_start();
    if CN_NOTE_PREFIXES
        .iter()
        .any(|prefix| trimmed.starts_with(prefix))
    {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    EN_NOTE_PREFIXES.iter().any(|p| lower.starts_with(p))
}

pub(crate) fn is_table_footnote_marker_text(trimmed: &str) -> bool {
    let trimmed = trimmed.trim_start();
    let Some(first) = trimmed.chars().next() else {
        return false;
    };
    if matches!(first, '∗' | '†' | '‡' | '§' | '¶') {
        let rest = trimmed[first.len_utf8()..].trim_start();
        return rest.chars().count() >= 12
            && rest.chars().any(char::is_alphabetic)
            && rest.split_whitespace().count() >= 3;
    }
    if first == '*' {
        let rest = trimmed[1..].trim_start();
        return rest.chars().count() >= 16
            && rest.chars().next().is_some_and(char::is_alphabetic)
            && rest.split_whitespace().count() >= 4;
    }
    false
}

pub(crate) fn is_caption_or_note_text(trimmed: &str) -> bool {
    let trimmed = trimmed.trim_start();
    if trimmed.is_empty() {
        return false;
    }
    if is_figure_caption_text(trimmed)
        || is_table_caption_text(trimmed)
        || is_table_footnote_marker_text(trimmed)
        || is_source_or_note_line(trimmed)
    {
        return true;
    }
    if trimmed.starts_with("图表") || trimmed.starts_with("续表") || trimmed.starts_with("附表")
    {
        return true;
    }
    if let Some(rest) = ["表格", "表"].iter().find_map(|p| trimmed.strip_prefix(p))
        && (caption_number_len(rest.trim_start()) > 0 || rest.starts_with([' ', '\t', ':', '：']))
    {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    [
        "table ", "tab. ", "tab ", "figure ", "fig. ", "fig ", "chart ", "exhibit ",
    ]
    .iter()
    .any(|p| lower.starts_with(p))
}

pub fn caption_content_probability(para: &Paragraph, is_table: bool) -> f32 {
    let Some(first_line) = para.first_line() else {
        return 0.0;
    };
    let text = first_line.text();
    caption_content_probability_from_text(&text, is_table)
}

pub(super) fn caption_content_probability_from_text(text: &str, is_table: bool) -> f32 {
    let trimmed = text.trim_start();
    if trimmed.is_empty() {
        return 0.0;
    }
    if let Some(prob) = match_chinese_caption_prob(trimmed, is_table) {
        return prob;
    }
    match_english_caption_prob(trimmed, is_table)
}

fn match_chinese_caption_prob(trimmed: &str, is_table: bool) -> Option<f32> {
    let prefixes: &[&str] = if is_table {
        &["附表", "图表", "表格", "续表", "表"]
    } else {
        &["附图", "插图", "图表", "图"]
    };
    let rest = prefixes.iter().find_map(|p| trimmed.strip_prefix(p))?;
    let after_space = rest.trim_start();
    let num_len = caption_number_len(after_space);
    if num_len == 0 {
        return None;
    }
    let after_num = after_space[num_len..].trim_start();
    let (has_delim, tail) = match after_num.strip_prefix(['.', ':', '：', '、']) {
        Some(t) => (true, t.trim_start()),
        None => (false, after_num),
    };
    let mut prob = CAPTION_CONTENT_STEP * 2.0;
    if has_delim || tail.is_empty() || after_space[num_len..].starts_with(char::is_whitespace) {
        prob += CAPTION_CONTENT_STEP;
    }
    Some(prob)
}

fn match_english_caption_prob(trimmed: &str, is_table: bool) -> f32 {
    let word_end = trimmed.find(char::is_whitespace).unwrap_or(trimmed.len());
    let lower = trimmed[..word_end].to_ascii_lowercase();
    let matched = if is_table {
        matches!(lower.as_str(), "table" | "tab." | "tab")
    } else {
        matches!(lower.as_str(), "figure" | "image" | "fig." | "fig")
    };
    if !matched {
        return 0.0;
    }
    let rest = trimmed[word_end..].trim_start();
    let num_len = english_label_number_len(rest);
    if !rest.is_empty() && num_len == 0 && !rest.starts_with([':', '.']) {
        return 0.0;
    }
    let after_num = rest[num_len..].trim_start();
    let (has_delim, after_delim) = match after_num.strip_prefix(['.', ':']) {
        Some(tail) => (true, tail.trim_start()),
        None => (false, after_num),
    };
    let mut prob = CAPTION_CONTENT_STEP;
    if num_len > 0 {
        prob += CAPTION_CONTENT_STEP;
    }
    if after_delim.is_empty() != has_delim {
        prob += CAPTION_CONTENT_STEP;
    }
    prob
}

fn caption_number_len(text: &str) -> usize {
    let bytes = text.as_bytes();
    if bytes.first().is_some_and(u8::is_ascii_digit) {
        let mut idx = 0;
        while idx < bytes.len()
            && (bytes[idx].is_ascii_digit() || matches!(bytes[idx], b'.' | b'-'))
        {
            idx += 1;
        }
        while idx > 0 && matches!(bytes[idx - 1], b'.' | b'-') {
            idx -= 1;
        }
        return idx;
    }
    const CN_NUMS: &str = "一二三四五六七八九十百零";
    text.chars()
        .take_while(|&c| CN_NUMS.contains(c))
        .map(char::len_utf8)
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_english_and_chinese_caption_labels() {
        let en = parse_caption_label("Figure 1.9b. Deployment of Workers").unwrap();
        assert_eq!(en.kind, CaptionKind::Figure);
        assert_eq!(en.number, "1.9b");
        assert!(en.has_delimiter);
        assert!(is_numbered_caption("Figure 1.9b. Deployment of Workers"));

        let cn_fig = parse_caption_label("图 3-2：系统总体架构").unwrap();
        assert_eq!(cn_fig.kind, CaptionKind::Figure);
        assert_eq!(cn_fig.number, "3-2");
        assert!(cn_fig.is_cjk);
        assert!(is_numbered_caption("图 3-2：系统总体架构"));

        let cn_tbl = parse_caption_label("表一 主要经济指标").unwrap();
        assert_eq!(cn_tbl.kind, CaptionKind::Table);
        assert_eq!(cn_tbl.number, "一");
        assert!(cn_tbl.is_cjk);
    }

    #[test]
    fn rejects_inline_prose_figure_references_as_numbered_captions() {
        assert!(!is_numbered_caption(
            "Figure 3.1.1, the number of MSMEs gradually increased"
        ));
        assert!(!is_numbered_caption(
            "figure 5.1); thus, management of raw wood cost"
        ));
        assert!(!is_numbered_caption("Figure 2 shows the trend over time."));
        assert!(is_numbered_caption("Figure 3.1.1: Status of Operations"));
        assert!(is_numbered_caption("Figure 2. Foulers from Manila Bay"));
    }
}
