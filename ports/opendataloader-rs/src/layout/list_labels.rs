// SPDX-License-Identifier: MPL-2.0
// Derived in part from veraPDF-wcag-algs (https://github.com/veraPDF/veraPDF-wcag-algs),
// licensed under MPL-2.0 (see LICENSE-MPL-2.0).

use super::text_utils::{
    are_close_eps, char_slice, char_slice_from, common_end_char_len, common_start_char_len,
    first_whitespace_char_index, is_upper_case_string,
};
use crate::model::{NumberingStyle, PageIndex, TextLine, is_pdf_whitespace};

const UNORDERED_LABELS: &[char] = &[
    '\u{002D}', '\u{2022}', '\u{25CF}', '\u{2714}', '\u{2717}', '\u{2794}', '\u{27A2}', '\u{E00A}',
    '\u{E00C}', '\u{F076}', '\u{2588}', '\u{25A0}', '\u{2013}', '\u{F0B7}', '\u{F0A7}', '\u{25A1}',
    '\u{F0A1}', '\u{25AA}', '\u{25FC}', '\u{25CB}', '\u{203B}', '\u{274D}', '\u{25E6}', '\u{25B8}',
    '\u{3147}', '\u{FF4F}', '\u{002A}', '\u{25C7}', '\u{25EF}',
];

const KOREAN_LETTERS: &[char] = &[
    '가', '나', '다', '라', '마', '바', '사', '아', '자', '차', '카', '타', '파', '하', '거', '너',
    '더', '러', '머', '버', '서', '어', '저', '처', '커', '터', '퍼', '허',
];

const CIRCLED_NUMBERS: &[char] = &[
    '\u{24EA}', '\u{2460}', '\u{2461}', '\u{2462}', '\u{2463}', '\u{2464}', '\u{2465}', '\u{2466}',
    '\u{2467}', '\u{2468}', '\u{2469}', '\u{246A}', '\u{246B}', '\u{246C}', '\u{246D}', '\u{246E}',
    '\u{246F}', '\u{2470}', '\u{2471}', '\u{2472}', '\u{2473}', '\u{3251}', '\u{3252}', '\u{3253}',
    '\u{3254}', '\u{3255}', '\u{3256}', '\u{3257}', '\u{3258}', '\u{3259}', '\u{325A}', '\u{325B}',
    '\u{325C}', '\u{325D}', '\u{325E}', '\u{325F}', '\u{32B1}', '\u{32B2}', '\u{32B3}', '\u{32B4}',
    '\u{32B5}', '\u{32B6}', '\u{32B7}', '\u{32B8}', '\u{32B9}', '\u{32BA}', '\u{32BB}', '\u{32BC}',
    '\u{32BD}', '\u{32BE}', '\u{32BF}',
];

const CHINESE_NUMERALS: &str = "一二三四五六七八九十";
const ONE_COLUMN_EPSILON: f32 = 0.33;

#[derive(Clone, Debug)]
pub struct ListItemTextInfo {
    pub index: usize,
    pub page: PageIndex,
    pub line: TextLine,
    pub list_item: String,
    pub has_one_line: bool,
    pub prefix: Option<String>,
    pub numbered_part: Option<String>,
    pub number: Option<i32>,
    pub suffix: Option<String>,
    pub common_suffix_len: usize,
}

impl ListItemTextInfo {
    pub fn new(index: usize, line: TextLine, list_item: String, has_one_line: bool) -> Self {
        let page = line.page;
        Self {
            index,
            page,
            line,
            list_item,
            has_one_line,
            prefix: None,
            numbered_part: None,
            number: None,
            suffix: None,
            common_suffix_len: 0,
        }
    }

    pub fn label_length(&self) -> usize {
        let prefix_len = self.prefix.as_deref().map_or(0, |s| s.chars().count());
        let num_len = self
            .numbered_part
            .as_deref()
            .map_or(0, |s| s.chars().count());
        prefix_len + num_len + self.common_suffix_len
    }
}

#[derive(Clone, Debug)]
pub struct TextListInterval {
    pub items: Vec<ListItemTextInfo>,
    pub numbering_style: NumberingStyle,
}

impl TextListInterval {
    pub fn new(items: Vec<ListItemTextInfo>, numbering_style: NumberingStyle) -> Self {
        Self {
            items,
            numbering_style,
        }
    }

    pub fn single(item: ListItemTextInfo) -> Self {
        Self {
            items: vec![item],
            numbering_style: NumberingStyle::Unknown,
        }
    }

    pub fn first_item(&self) -> Option<&ListItemTextInfo> {
        self.items.first()
    }

    pub fn last_item(&self) -> Option<&ListItemTextInfo> {
        self.items.last()
    }

    pub fn common_prefix(&self) -> Option<String> {
        self.items.first().and_then(|item| item.prefix.clone())
    }

    pub fn set_common_suffix_length(&mut self) {
        if self.items.is_empty() {
            return;
        }
        let Some(first_suffix) = self.items[0].suffix.clone() else {
            return;
        };
        let mut common = first_suffix;
        for item in self.items.iter().skip(1) {
            let Some(next) = item.suffix.as_deref() else {
                return;
            };
            let len = common_start_char_len(&common, next);
            if len == 0 {
                return;
            }
            common = char_slice(&common, 0, len).to_string();
        }
        let final_len = match first_whitespace_char_index(&common) {
            Some(ws) => ws + 1,
            None => {
                if common.starts_with(['、', '）', ')', '．']) {
                    1
                } else {
                    0
                }
            }
        };
        for item in &mut self.items {
            item.common_suffix_len = final_len;
        }
    }

    pub fn contains(&self, other: &Self) -> bool {
        let (Some(a0), Some(a1)) = (self.items.first(), self.items.last()) else {
            return false;
        };
        let (Some(b0), Some(b1)) = (other.items.first(), other.items.last()) else {
            return false;
        };
        a0.index <= b0.index && a1.index >= b1.index
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AlgoKind {
    Arabic,
    CircledArabic,
    Chinese,
    Alpha1,
    Alpha2,
    Korean,
    RomanUpper,
    RomanLower,
    Roman,
}

const PAIR_ALGOS: &[AlgoKind] = &[
    AlgoKind::Arabic,
    AlgoKind::CircledArabic,
    AlgoKind::Chinese,
    AlgoKind::Alpha1,
    AlgoKind::Korean,
    AlgoKind::RomanUpper,
    AlgoKind::RomanLower,
    AlgoKind::Roman,
];

const INTERVAL_ALGOS: &[AlgoKind] = &[
    AlgoKind::Alpha1,
    AlgoKind::Alpha2,
    AlgoKind::Korean,
    AlgoKind::CircledArabic,
    AlgoKind::Chinese,
    AlgoKind::Roman,
    AlgoKind::Arabic,
    AlgoKind::RomanLower,
    AlgoKind::RomanUpper,
];

pub fn is_double_literal(text: &str) -> bool {
    let trimmed = text.trim().trim_end_matches(|c: char| {
        matches!(c, '%' | '‰' | ',' | ';' | ':' | ')' | ']' | 'x' | '×')
    });
    let Some((left, right)) = trimmed.split_once('.') else {
        return false;
    };
    !left.is_empty()
        && !right.is_empty()
        && left.bytes().all(|b| b.is_ascii_digit())
        && right.bytes().all(|b| b.is_ascii_digit())
}

fn is_decimal_quantity_token(token: &str) -> bool {
    let trimmed = token.trim();
    if trimmed.ends_with(['%', '‰']) {
        return is_double_literal(trimmed);
    }
    false
}

pub fn is_suitable_unordered_char(first: char, second: char) -> bool {
    UNORDERED_LABELS.contains(&first) || (first == 'o' && !second.is_alphabetic())
}

pub fn is_two_list_items_of_one_list(
    interval: &mut TextListInterval,
    list_item: &ListItemTextInfo,
    mut is_sequential: bool,
    is_unordered: bool,
) -> bool {
    let Some(previous) = interval.last_item().cloned() else {
        return false;
    };
    let style = interval.numbering_style;
    if style == NumberingStyle::Unknown && is_unordered {
        if try_match_unordered(interval, list_item, &previous) {
            return true;
        }
    } else if style == NumberingStyle::Unordered {
        return is_unordered && try_match_unordered(interval, list_item, &previous);
    }
    let common_start = common_start_char_len(&previous.list_item, &list_item.list_item);
    let matched = if style == NumberingStyle::Unknown {
        match_pair_unknown(&previous, list_item, common_start)
    } else {
        match_pair_known(style, &previous, list_item, common_start)
    };
    let Some((algo, matched_style, prev_item, curr_item)) = matched else {
        return false;
    };
    if matched_style != NumberingStyle::Korean {
        is_sequential = true;
    }
    if !validate_pair(algo, &previous, &prev_item, &curr_item, is_sequential) {
        return false;
    }
    if let Some(last) = interval.items.last_mut() {
        *last = prev_item;
    }
    interval.numbering_style = matched_style;
    interval.items.push(curr_item);
    true
}

fn match_pair_unknown(
    previous: &ListItemTextInfo,
    current: &ListItemTextInfo,
    common_start: usize,
) -> Option<(AlgoKind, NumberingStyle, ListItemTextInfo, ListItemTextInfo)> {
    for &algo in PAIR_ALGOS {
        let Some(prev_item) = extract_item_info(algo, previous, common_start) else {
            continue;
        };
        let Some(curr_item) = extract_item_info(algo, current, common_start) else {
            continue;
        };
        let is_upper = prev_item
            .numbered_part
            .as_deref()
            .is_some_and(is_upper_case_string);
        let style = algo_pair_style(algo, is_upper);
        return Some((algo, style, prev_item, curr_item));
    }
    None
}

fn match_pair_known(
    style: NumberingStyle,
    previous: &ListItemTextInfo,
    current: &ListItemTextInfo,
    common_start: usize,
) -> Option<(AlgoKind, NumberingStyle, ListItemTextInfo, ListItemTextInfo)> {
    let algo = algo_for_style(style)?;
    let curr_item = extract_item_info(algo, current, common_start)?;
    Some((algo, style, previous.clone(), curr_item))
}

fn validate_pair(
    algo: AlgoKind,
    original_prev: &ListItemTextInfo,
    prev: &ListItemTextInfo,
    curr: &ListItemTextInfo,
    is_sequential: bool,
) -> bool {
    if original_prev.prefix.is_some() && original_prev.prefix != prev.prefix {
        return false;
    }
    let prev_part = prev.numbered_part.as_deref().unwrap_or("");
    let curr_part = curr.numbered_part.as_deref().unwrap_or("");
    if is_upper_case_string(prev_part) != is_upper_case_string(curr_part) {
        return false;
    }
    let (Some(p_num), Some(c_num)) = (prev.number, curr.number) else {
        return false;
    };
    if c_num <= p_num || (is_sequential && p_num + 1 != c_num) {
        return false;
    }
    if have_different_suffix_chars(prev.suffix.as_deref(), curr.suffix.as_deref()) {
        return false;
    }
    let p_pre = prev.prefix.as_deref().unwrap_or("");
    let p_suf = prev.suffix.as_deref().unwrap_or("");
    let c_pre = curr.prefix.as_deref().unwrap_or("");
    let c_suf = curr.suffix.as_deref().unwrap_or("");
    if !check_prefix_and_suffix(algo, p_pre, p_suf, p_num, false)
        || !check_prefix_and_suffix(algo, c_pre, c_suf, c_num, false)
    {
        return false;
    }
    true
}

fn try_match_unordered(
    interval: &mut TextListInterval,
    list_item: &ListItemTextInfo,
    previous: &ListItemTextInfo,
) -> bool {
    let pair = vec![previous.clone(), list_item.clone()];
    if get_items_with_equals_labels(&pair).is_empty() {
        return false;
    }
    if interval.items.len() == 1 && interval.items[0].prefix.is_none() {
        set_unordered_item_data(&mut interval.items[0]);
    }
    let mut item = list_item.clone();
    set_unordered_item_data(&mut item);
    interval.numbering_style = NumberingStyle::Unordered;
    interval.items.push(item);
    true
}

fn set_unordered_item_data(info: &mut ListItemTextInfo) {
    if info.prefix.is_none() {
        info.prefix = Some(String::new());
        info.numbered_part = Some(char_slice(&info.list_item, 0, 1).to_string());
        info.suffix = Some(char_slice_from(&info.list_item, 1).to_string());
    }
}

fn have_different_suffix_chars(prev: Option<&str>, curr: Option<&str>) -> bool {
    let (Some(prev), Some(curr)) = (prev, curr) else {
        return false;
    };
    let mut p_chars = prev.chars();
    let mut c_chars = curr.chars();
    let (Some(p0), Some(c0)) = (p_chars.next(), c_chars.next()) else {
        return false;
    };
    if p0 == c0 {
        return false;
    }
    let p1_matches = is_pdf_whitespace(p0) && p_chars.next().is_some_and(|p1| p1 == c0);
    let c1_matches = is_pdf_whitespace(c0) && c_chars.next().is_some_and(|c1| c1 == p0);
    !(p1_matches || c1_matches)
}

pub fn is_list_labels(raw_labels: &[String], increment: i32) -> bool {
    if raw_labels.len() < 2 || raw_labels[0].trim().is_empty() {
        return false;
    }
    let labels: Vec<&str> = raw_labels
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect();
    if labels.len() < 2 {
        return false;
    }
    if labels.iter().all(|&l| l == labels[0]) {
        return labels[0].chars().count() == 1;
    }
    let (common_start, common_end) = common_affix_lengths(&labels);
    let algos = [
        AlgoKind::Roman,
        AlgoKind::Arabic,
        AlgoKind::Korean,
        AlgoKind::CircledArabic,
        AlgoKind::Chinese,
        AlgoKind::Alpha1,
        AlgoKind::Alpha2,
        AlgoKind::RomanLower,
        AlgoKind::RomanUpper,
    ];
    algos
        .iter()
        .any(|&algo| is_labels_for_algo(algo, &labels, common_start, common_end, increment))
}

fn common_affix_lengths(labels: &[&str]) -> (usize, usize) {
    let mut common_start = common_start_char_len(labels[0], labels[1]);
    let mut common_end = common_end_char_len(labels[0], labels[1]);
    let mut min_len = labels[0].chars().count().min(labels[1].chars().count());
    for &label in &labels[2..] {
        min_len = min_len.min(label.chars().count());
        common_start = common_start_char_len(labels[0], label)
            .min(min_len)
            .min(common_start);
        common_end = common_end_char_len(labels[0], label)
            .min(min_len)
            .min(common_end);
    }
    if common_start + common_end > min_len {
        let prev_end = common_end;
        common_end = min_len - common_start;
        common_start = min_len - prev_end;
    }
    (common_start, common_end)
}

fn is_labels_for_algo(
    algo: AlgoKind,
    labels: &[&str],
    common_start: usize,
    common_end: usize,
    increment: i32,
) -> bool {
    let len0 = labels[0].chars().count();
    if common_start + common_end > len0 {
        return false;
    }
    let mid0 = char_slice(labels[0], common_start, len0 - common_end);
    if mid0.is_empty() || !matches_full_token(algo, mid0) {
        return false;
    }
    let start_len = not_regex_start_len(algo, labels[0], common_start);
    let end_len = not_regex_end_len(algo, labels[0], common_end);
    match algo {
        AlgoKind::Arabic => check_arabic_labels(labels, start_len, end_len, increment),
        _ => check_letter_labels(algo, labels, start_len, end_len, increment),
    }
}

fn check_arabic_labels(labels: &[&str], start_len: usize, end_len: usize, increment: i32) -> bool {
    let len0 = labels[0].chars().count();
    if start_len + end_len >= len0 {
        return false;
    }
    let mut sub = char_slice(labels[0], start_len, len0 - end_len);
    let Some(mut number) = parse_arabic(sub) else {
        return false;
    };
    let mut start_zeros = leading_zeros(sub);
    let mut same_start_zeros = false;
    for &label in &labels[1..] {
        let len = label.chars().count();
        if start_len + end_len >= len {
            return false;
        }
        let next_sub = char_slice(label, start_len, len - end_len);
        let next_zeros = leading_zeros(next_sub);
        if start_zeros != next_zeros
            && (start_zeros != next_zeros + 1
                || sub.len() == next_sub.len() + 1
                || same_start_zeros)
        {
            return false;
        }
        if sub.len() + 1 == next_sub.len() {
            same_start_zeros = true;
        }
        let Some(next_num) = parse_arabic(next_sub) else {
            return false;
        };
        if next_num != number + increment {
            return false;
        }
        number = next_num;
        start_zeros = next_zeros;
        sub = next_sub;
    }
    true
}

fn check_letter_labels(
    algo: AlgoKind,
    labels: &[&str],
    start_len: usize,
    end_len: usize,
    increment: i32,
) -> bool {
    let len0 = labels[0].chars().count();
    if start_len + end_len >= len0 {
        return false;
    }
    let sub0 = char_slice(labels[0], start_len, len0 - end_len);
    let Some(is_upper) = check_case(algo, sub0) else {
        return false;
    };
    let Some(mut number) = parse_number(algo, sub0) else {
        return false;
    };
    if format_number(algo, number).is_none_or(|s| !s.eq_ignore_ascii_case(sub0)) {
        return false;
    }
    for &label in &labels[1..] {
        let len = label.chars().count();
        if start_len + end_len >= len {
            return false;
        }
        let sub = char_slice(label, start_len, len - end_len);
        if check_case(algo, sub) != Some(is_upper) {
            return false;
        }
        let Some(next_num) = parse_number(algo, sub) else {
            return false;
        };
        if format_number(algo, next_num).is_none_or(|s| !s.eq_ignore_ascii_case(sub))
            || next_num != number + increment
        {
            return false;
        }
        number = next_num;
    }
    true
}

pub fn is_list_marker_token(text: &str) -> bool {
    let trimmed = text.trim();
    let count = trimmed.chars().count();
    if count == 0 || count > 6 {
        return false;
    }
    if count == 1 {
        let ch = trimmed.chars().next().unwrap();
        return UNORDERED_LABELS.contains(&ch) || CIRCLED_NUMBERS.contains(&ch);
    }
    let stripped = trimmed
        .strip_prefix(['(', '（'])
        .and_then(|s| s.strip_suffix([')', '）']))
        .or_else(|| trimmed.strip_suffix(['.', ')', '）', '、']));
    let Some(core) = stripped else {
        return false;
    };
    !core.is_empty()
        && (core.bytes().all(|b| b.is_ascii_digit())
            || (core.len() == 1 && core.bytes().all(|b| b.is_ascii_alphabetic()))
            || core.chars().all(|c| CHINESE_NUMERALS.contains(c)))
}

pub fn get_list_items_intervals(items: &[ListItemTextInfo]) -> Vec<TextListInterval> {
    let mut collection = Vec::new();
    for interval in get_items_with_equals_labels(items) {
        insert_interval(&mut collection, interval);
    }
    for &algo in INTERVAL_ALGOS {
        for interval in get_algo_intervals(algo, items, 1, false) {
            insert_interval(&mut collection, interval);
        }
    }
    collection
}

pub fn get_header_footer_intervals(
    items: &[ListItemTextInfo],
    increment: i32,
) -> Vec<TextListInterval> {
    let mut candidates = Vec::new();
    for &algo in &[
        AlgoKind::Alpha1,
        AlgoKind::Alpha2,
        AlgoKind::Korean,
        AlgoKind::Roman,
        AlgoKind::Chinese,
        AlgoKind::Arabic,
    ] {
        for interval in get_algo_intervals(algo, items, increment, true) {
            insert_interval(&mut candidates, interval);
        }
    }
    let mut accepted = get_exact_equal_intervals(items);
    for interval in candidates {
        let labels: Vec<String> = interval.items.iter().map(|i| i.list_item.clone()).collect();
        if is_list_labels(&labels, increment) {
            insert_interval(&mut accepted, interval);
        }
    }
    accepted
}

fn get_exact_equal_intervals(items: &[ListItemTextInfo]) -> Vec<TextListInterval> {
    let mut out = Vec::new();
    let mut current_val: Option<&str> = None;
    let mut buf: Vec<ListItemTextInfo> = Vec::new();
    for info in items {
        if current_val != Some(info.list_item.as_str()) {
            if buf.len() > 1 {
                out.push(TextListInterval::new(buf, NumberingStyle::Unknown));
            }
            current_val = Some(info.list_item.as_str());
            buf = Vec::new();
        }
        buf.push(info.clone());
    }
    if buf.len() > 1 {
        out.push(TextListInterval::new(buf, NumberingStyle::Unknown));
    }
    out
}

pub fn get_children_list_intervals(intervals: Vec<TextListInterval>) -> Vec<TextListInterval> {
    let mut collection = Vec::new();
    for interval in intervals {
        split_children_interval(&mut collection, &interval);
    }
    collection
}

fn split_children_interval(collection: &mut Vec<TextListInterval>, interval: &TextListInterval) {
    if interval.items.len() < 2 {
        return;
    }
    let mut buf = vec![interval.items[0].clone()];
    let mut prev = &interval.items[0];
    for info in &interval.items[1..] {
        let same_page = prev.page == info.page;
        let same_col = is_one_column(&prev.line, &info.line);
        let split = !same_page || !same_col || info.line.bbox.top.0 > prev.line.bbox.top.0;
        if split {
            if buf.len() > 1 {
                insert_interval(
                    collection,
                    TextListInterval::new(buf, interval.numbering_style),
                );
            }
            buf = vec![info.clone()];
        } else {
            buf.push(info.clone());
        }
        prev = info;
    }
    if buf.len() > 1 {
        insert_interval(
            collection,
            TextListInterval::new(buf, interval.numbering_style),
        );
    }
}

fn is_one_column(a: &TextLine, b: &TextLine) -> bool {
    are_close_eps(
        a.bbox.left.0,
        b.bbox.left.0,
        ONE_COLUMN_EPSILON * a.bbox.height().0,
    )
}

fn insert_interval(collection: &mut Vec<TextListInterval>, candidate: TextListInterval) {
    if collection
        .iter()
        .any(|existing| existing.contains(&candidate))
    {
        return;
    }
    collection.retain(|existing| !candidate.contains(existing));
    collection.push(candidate);
}

pub fn get_items_with_equals_labels(items: &[ListItemTextInfo]) -> Vec<TextListInterval> {
    let mut out = Vec::new();
    let mut first_char: Option<char> = None;
    let mut second_char: Option<char> = None;
    let mut buf: Vec<ListItemTextInfo> = Vec::new();
    for info in items {
        let mut chars = info.list_item.chars();
        let Some(c0) = chars.next() else {
            continue;
        };
        let c1 = chars.next().unwrap_or(' ');
        let char_count = info.list_item.chars().count();
        let bad_item = (char_count == 1 && info.has_one_line)
            || (first_char.is_some() && first_char == second_char);
        if first_char != Some(c0) || bad_item {
            if buf.len() > 1
                && first_char
                    .zip(second_char)
                    .is_some_and(|(a, b)| is_suitable_unordered_char(a, b))
            {
                out.push(TextListInterval::new(buf, NumberingStyle::Unordered));
            }
            if bad_item {
                first_char = None;
                second_char = None;
            } else {
                first_char = Some(c0);
                second_char = Some(c1);
            }
            buf = Vec::new();
        }
        let mut item = info.clone();
        set_unordered_item_data(&mut item);
        buf.push(item);
    }
    if buf.len() > 1
        && first_char
            .zip(second_char)
            .is_some_and(|(a, b)| is_suitable_unordered_char(a, b))
    {
        out.push(TextListInterval::new(buf, NumberingStyle::Unordered));
    }
    out
}

fn get_algo_intervals(
    algo: AlgoKind,
    items: &[ListItemTextInfo],
    increment: i32,
    is_header_footer: bool,
) -> Vec<TextListInterval> {
    match algo {
        AlgoKind::Arabic => get_arabic_intervals(items, increment, is_header_footer),
        _ => get_letter_intervals(algo, items, increment, is_header_footer),
    }
}

struct ArabicRun {
    number: i32,
    prefix: String,
    start: usize,
    start_zeros: usize,
    token_len: usize,
    same_start_zeros: bool,
}

impl ArabicRun {
    fn start_from(item: &str, next_item: &str) -> Option<Self> {
        let common = common_start_char_len(item, next_item);
        let start = not_regex_start_len(AlgoKind::Arabic, item, common);
        let tail = char_slice_from(item, start);
        let token_len = regex_start_len(AlgoKind::Arabic, tail);
        if token_len == 0 {
            return None;
        }
        let num_str = char_slice(tail, 0, token_len);
        let number = parse_arabic(num_str)?;
        Some(Self {
            number,
            prefix: char_slice(item, 0, start).to_string(),
            start,
            start_zeros: leading_zeros(num_str),
            token_len,
            same_start_zeros: false,
        })
    }

    fn is_bad_item(&self, info: &ListItemTextInfo, is_header_footer: bool) -> bool {
        if is_double_literal(&info.list_item) && info.has_one_line {
            return true;
        }
        if !is_header_footer {
            if info
                .list_item
                .split_whitespace()
                .next()
                .is_some_and(is_decimal_quantity_token)
            {
                return true;
            }
            let tail = char_slice_from(&info.list_item, self.start);
            let token_len = regex_start_len(AlgoKind::Arabic, tail);
            let suffix = char_slice_from(tail, token_len);
            if is_prose_list_prefix(&self.prefix, suffix)
                || is_year_like_narrative(&self.prefix, self.number, suffix)
            {
                return true;
            }
        }
        false
    }

    fn check_next(&mut self, info: &ListItemTextInfo) -> Option<usize> {
        if !info.list_item.starts_with(&self.prefix) {
            return None;
        }
        let tail = char_slice_from(&info.list_item, self.start);
        let next_zeros = leading_zeros(tail);
        let next_len = regex_start_len(AlgoKind::Arabic, tail);
        if self.start_zeros != next_zeros
            && (self.start_zeros != next_zeros + 1
                || self.token_len == next_len + 1
                || self.same_start_zeros)
        {
            return None;
        }
        let expected = self.number.to_string();
        let after_zeros = char_slice_from(tail, next_zeros);
        if !after_zeros.starts_with(&expected) || expected.len() + next_zeros != next_len {
            return None;
        }
        if self.token_len + 1 == next_len {
            self.same_start_zeros = true;
            self.token_len = next_len;
        }
        self.start_zeros = next_zeros;
        Some(next_len)
    }
}

fn get_arabic_intervals(
    items: &[ListItemTextInfo],
    increment: i32,
    is_header_footer: bool,
) -> Vec<TextListInterval> {
    let mut out = Vec::new();
    let mut buf: Vec<ListItemTextInfo> = Vec::new();
    let mut run: Option<ArabicRun> = None;
    let mut i = 0;
    while i < items.len() {
        if let Some(active) = run.as_mut() {
            active.number += increment;
            let matched = active
                .check_next(&items[i])
                .filter(|_| !active.is_bad_item(&items[i], is_header_footer));
            if let Some(len) = matched {
                buf.push(build_item_with_parts(
                    &items[i],
                    &active.prefix,
                    active.start,
                    len,
                    active.number,
                ));
                i += 1;
                continue;
            }
            if buf.len() > 1 {
                out.push(TextListInterval::new(buf, NumberingStyle::Arabic));
                buf = Vec::new();
                run = None;
                continue;
            }
            buf.clear();
            run = None;
        }
        if i + 1 < items.len()
            && let Some(started) =
                ArabicRun::start_from(&items[i].list_item, &items[i + 1].list_item)
            && !started.is_bad_item(&items[i], is_header_footer)
        {
            buf = vec![build_item_with_parts(
                &items[i],
                &started.prefix,
                started.start,
                started.token_len,
                started.number,
            )];
            run = Some(started);
        }
        i += 1;
    }
    if run.is_some() && buf.len() > 1 {
        out.push(TextListInterval::new(buf, NumberingStyle::Arabic));
    }
    out
}

struct LetterRun {
    number: i32,
    start: usize,
    prefix: String,
    is_upper: bool,
}

fn get_letter_intervals(
    algo: AlgoKind,
    items: &[ListItemTextInfo],
    increment: i32,
    is_header_footer: bool,
) -> Vec<TextListInterval> {
    let mut out = Vec::new();
    let mut buf: Vec<ListItemTextInfo> = Vec::new();
    let mut run: Option<LetterRun> = None;
    for i in 0..items.len() {
        if let Some(active) = run.as_mut() {
            active.number += increment;
            if let Some(token_len) =
                match_next_letter_item(algo, active, &items[i], is_header_footer)
            {
                buf.push(build_item_with_parts(
                    &items[i],
                    &active.prefix,
                    active.start,
                    token_len,
                    active.number,
                ));
                continue;
            }
            if buf.len() > 1 {
                out.push(TextListInterval::new(
                    buf,
                    algo_style(algo, active.is_upper),
                ));
            }
            buf = Vec::new();
            run = None;
        }
        if i + 1 < items.len()
            && let Some((started, token_len)) =
                start_letter_run(algo, &items[i], &items[i + 1], is_header_footer)
        {
            buf = vec![build_item_with_parts(
                &items[i],
                &started.prefix,
                started.start,
                token_len,
                started.number,
            )];
            run = Some(started);
        }
    }
    if let Some(active) = run
        && buf.len() > 1
    {
        out.push(TextListInterval::new(
            buf,
            algo_style(algo, active.is_upper),
        ));
    }
    out
}

fn match_next_letter_item(
    algo: AlgoKind,
    active: &LetterRun,
    info: &ListItemTextInfo,
    is_header_footer: bool,
) -> Option<usize> {
    let expected = format_number(algo, active.number)?;
    let expected_len = expected.chars().count();
    if !info.list_item.starts_with(&active.prefix) {
        return None;
    }
    let tail = char_slice_from(&info.list_item, active.start);
    let tail_len = tail.chars().count();
    if tail_len < expected_len {
        return None;
    }
    let candidate = char_slice(tail, 0, expected_len);
    if !candidate.eq_ignore_ascii_case(&expected)
        || check_case(algo, candidate) != Some(active.is_upper)
    {
        return None;
    }
    if tail_len > expected_len && char_matches(algo, tail.chars().nth(expected_len).unwrap()) {
        return None;
    }
    let suffix = char_slice_from(tail, expected_len);
    if tail_len == expected_len && info.has_one_line {
        return None;
    }
    if !check_prefix_and_suffix(
        algo,
        &active.prefix,
        suffix,
        active.number,
        is_header_footer,
    ) {
        return None;
    }
    Some(expected_len)
}

fn start_letter_run(
    algo: AlgoKind,
    first: &ListItemTextInfo,
    second: &ListItemTextInfo,
    is_header_footer: bool,
) -> Option<(LetterRun, usize)> {
    let common = common_start_char_len(&first.list_item, &second.list_item);
    let start = not_regex_start_len(algo, &first.list_item, common);
    let prefix = char_slice(&first.list_item, 0, start).to_string();
    let tail = char_slice_from(&first.list_item, start);
    let token_len = regex_start_len(algo, tail);
    if token_len == 0 {
        return None;
    }
    let token = char_slice(tail, 0, token_len);
    let suffix = char_slice_from(tail, token_len);
    let is_upper = check_case(algo, token)?;
    let number = parse_number(algo, token)?;
    if !check_prefix_and_suffix(algo, &prefix, suffix, number, is_header_footer) {
        return None;
    }
    if tail.chars().count() == token_len && first.has_one_line {
        return None;
    }
    let expected = format_number(algo, number)?;
    if !token.to_uppercase().starts_with(&expected) {
        return None;
    }
    Some((
        LetterRun {
            number,
            start,
            prefix,
            is_upper,
        },
        token_len,
    ))
}

fn build_item_with_parts(
    base: &ListItemTextInfo,
    prefix: &str,
    start: usize,
    token_len: usize,
    number: i32,
) -> ListItemTextInfo {
    let mut item = base.clone();
    item.prefix = Some(prefix.to_string());
    item.numbered_part = Some(char_slice(&base.list_item, start, start + token_len).to_string());
    item.suffix = Some(char_slice_from(&base.list_item, start + token_len).to_string());
    item.number = Some(number);
    item
}

fn extract_item_info(
    algo: AlgoKind,
    info: &ListItemTextInfo,
    prefix_len: usize,
) -> Option<ListItemTextInfo> {
    let new_prefix_len = recalculate_prefix_len(algo, &info.list_item, prefix_len);
    let tail = char_slice_from(&info.list_item, new_prefix_len);
    let token_len = regex_start_len(algo, tail);
    if token_len == 0 {
        return None;
    }
    let token = char_slice(tail, 0, token_len);
    if matches!(algo, AlgoKind::RomanUpper | AlgoKind::RomanLower)
        && check_case(algo, token).is_none()
    {
        return None;
    }
    let number = parse_number(algo, token)?;
    if matches!(
        algo,
        AlgoKind::Roman | AlgoKind::RomanUpper | AlgoKind::RomanLower
    ) && format_number(algo, number).is_none_or(|s| !s.eq_ignore_ascii_case(token))
    {
        return None;
    }
    let mut out = info.clone();
    out.prefix = Some(char_slice(&info.list_item, 0, new_prefix_len).to_string());
    out.numbered_part = Some(token.to_string());
    out.suffix = Some(char_slice_from(tail, token_len).to_string());
    out.number = Some(number);
    Some(out)
}

fn recalculate_prefix_len(algo: AlgoKind, text: &str, prefix_len: usize) -> usize {
    match algo {
        AlgoKind::Arabic
        | AlgoKind::Roman
        | AlgoKind::RomanUpper
        | AlgoKind::RomanLower
        | AlgoKind::Chinese => not_regex_start_len(algo, text, prefix_len),
        _ => prefix_len,
    }
}

fn check_prefix_and_suffix(
    algo: AlgoKind,
    prefix: &str,
    suffix: &str,
    number: i32,
    is_header_footer: bool,
) -> bool {
    if !is_header_footer && is_prose_list_prefix(prefix, suffix) {
        return false;
    }
    match algo {
        AlgoKind::Alpha1 | AlgoKind::Alpha2 => {
            prefix.chars().last().is_none_or(|c| !c.is_alphabetic())
                && suffix.chars().next().is_none_or(|c| !c.is_alphabetic())
        }
        AlgoKind::Roman | AlgoKind::RomanUpper | AlgoKind::RomanLower => {
            let prev_ok = prefix.chars().last().is_none_or(|c| !c.is_alphabetic());
            let next_ok = suffix.chars().next().is_none_or(|c| !c.is_alphabetic());
            prev_ok && next_ok
        }
        AlgoKind::Chinese => {
            let open_paren = prefix.ends_with(['（', '(']) && suffix.starts_with(['）', ')']);
            let chapter =
                prefix.ends_with('第') && suffix.starts_with(['章', '节', '篇', '条', '款']);
            let punct = suffix.starts_with(['、', '．', '.', '）', ')']);
            open_paren || chapter || punct
        }
        AlgoKind::Arabic => {
            is_header_footer
                || (!is_year_like_narrative(prefix, number, suffix)
                    && !is_decimal_quantity_suffix(suffix))
        }
        _ => true,
    }
}

fn is_decimal_quantity_suffix(suffix: &str) -> bool {
    let Some(rest) = suffix.strip_prefix('.') else {
        return false;
    };
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    digits > 0 && rest[digits..].starts_with(['%', '‰'])
}

fn is_prose_list_prefix(prefix: &str, suffix: &str) -> bool {
    let trimmed = prefix.trim();
    if trimmed.is_empty() {
        return false;
    }
    let mut alpha_words = 0usize;
    let mut first_alpha_word = None;
    for token in trimmed.split_whitespace() {
        if token.chars().any(char::is_alphabetic) {
            alpha_words += 1;
            if first_alpha_word.is_none() {
                first_alpha_word = Some(token);
            }
            if alpha_words >= 2 {
                return true;
            }
        }
    }
    alpha_words == 1
        && prefix.chars().last().is_some_and(is_pdf_whitespace)
        && first_alpha_word
            .is_some_and(|w| w.chars().next().is_some_and(|c| c.is_ascii_lowercase()))
        && !starts_with_list_delimiter(suffix)
}

fn starts_with_list_delimiter(suffix: &str) -> bool {
    suffix
        .chars()
        .next()
        .is_some_and(|ch| matches!(ch, '.' | ')' | '）' | ']' | '】' | ':' | '：' | '、' | '．'))
}

fn is_year_like_narrative(prefix: &str, number: i32, suffix: &str) -> bool {
    if !(1900..=2100).contains(&number) {
        return false;
    }
    let trimmed_prefix = prefix.trim();
    if matches!(trimmed_prefix, "#" | "§" | "No." | "NO." | "no.") {
        return false;
    }
    let Some(first) = suffix.chars().next() else {
        return false;
    };
    matches!(first, '年' | '-' | '–' | '—' | ',' | '，' | ';' | '；')
        || (first.is_whitespace() && !suffix.trim_start().is_empty())
}

fn algo_pair_style(algo: AlgoKind, is_upper: bool) -> NumberingStyle {
    match algo {
        AlgoKind::Arabic => NumberingStyle::Arabic,
        AlgoKind::CircledArabic => NumberingStyle::CircledArabic,
        AlgoKind::Chinese => NumberingStyle::Chinese,
        AlgoKind::Alpha1 | AlgoKind::Alpha2 => NumberingStyle::Alpha,
        AlgoKind::Korean => NumberingStyle::Korean,
        AlgoKind::RomanUpper => NumberingStyle::RomanUpper,
        AlgoKind::RomanLower => NumberingStyle::RomanLower,
        AlgoKind::Roman => {
            if is_upper {
                NumberingStyle::RomanUpper
            } else {
                NumberingStyle::RomanLower
            }
        }
    }
}

fn algo_style(algo: AlgoKind, is_upper: bool) -> NumberingStyle {
    match algo {
        AlgoKind::Arabic => NumberingStyle::Arabic,
        AlgoKind::CircledArabic => NumberingStyle::CircledArabic,
        AlgoKind::Chinese => NumberingStyle::Chinese,
        AlgoKind::Alpha1 | AlgoKind::Alpha2 => {
            if is_upper {
                NumberingStyle::AlphaUpper
            } else {
                NumberingStyle::AlphaLower
            }
        }
        AlgoKind::Korean => NumberingStyle::Korean,
        AlgoKind::RomanUpper => NumberingStyle::RomanUpper,
        AlgoKind::RomanLower => NumberingStyle::RomanLower,
        AlgoKind::Roman => {
            if is_upper {
                NumberingStyle::RomanUpper
            } else {
                NumberingStyle::RomanLower
            }
        }
    }
}

fn algo_for_style(style: NumberingStyle) -> Option<AlgoKind> {
    match style {
        NumberingStyle::Arabic => Some(AlgoKind::Arabic),
        NumberingStyle::CircledArabic => Some(AlgoKind::CircledArabic),
        NumberingStyle::Chinese => Some(AlgoKind::Chinese),
        NumberingStyle::Alpha | NumberingStyle::AlphaUpper | NumberingStyle::AlphaLower => {
            Some(AlgoKind::Alpha1)
        }
        NumberingStyle::Korean => Some(AlgoKind::Korean),
        NumberingStyle::RomanUpper => Some(AlgoKind::RomanUpper),
        NumberingStyle::RomanLower => Some(AlgoKind::RomanLower),
        NumberingStyle::Roman => Some(AlgoKind::Roman),
        _ => None,
    }
}

fn char_matches(algo: AlgoKind, ch: char) -> bool {
    match algo {
        AlgoKind::Arabic => ch.is_ascii_digit(),
        AlgoKind::Alpha1 | AlgoKind::Alpha2 => ch.is_ascii_alphabetic(),
        AlgoKind::Korean => KOREAN_LETTERS.contains(&ch),
        AlgoKind::CircledArabic => CIRCLED_NUMBERS.contains(&ch),
        AlgoKind::Chinese => CHINESE_NUMERALS.contains(ch),
        AlgoKind::Roman => matches!(
            ch,
            'M' | 'D' | 'C' | 'L' | 'X' | 'V' | 'I' | 'm' | 'd' | 'c' | 'l' | 'x' | 'v' | 'i'
        ),
        AlgoKind::RomanUpper => matches!(ch, 'M' | 'D' | 'C' | 'L' | 'X' | 'V' | 'I'),
        AlgoKind::RomanLower => matches!(ch, 'm' | 'd' | 'c' | 'l' | 'x' | 'v' | 'i'),
    }
}

fn matches_full_token(algo: AlgoKind, text: &str) -> bool {
    !text.is_empty() && text.chars().all(|c| char_matches(algo, c))
}

fn regex_start_len(algo: AlgoKind, text: &str) -> usize {
    text.chars().take_while(|&c| char_matches(algo, c)).count()
}

fn not_regex_start_len(algo: AlgoKind, text: &str, common_start: usize) -> usize {
    if common_start == 0 {
        return 0;
    }
    let chars: Vec<char> = text.chars().take(common_start).collect();
    for i in (1..=chars.len()).rev() {
        if !char_matches(algo, chars[i - 1]) {
            return i;
        }
    }
    0
}

fn not_regex_end_len(algo: AlgoKind, text: &str, common_end: usize) -> usize {
    if common_end == 0 {
        return 0;
    }
    let chars: Vec<char> = text.chars().collect();
    for i in (1..=common_end.min(chars.len())).rev() {
        if !char_matches(algo, chars[chars.len() - i]) {
            return i;
        }
    }
    0
}

fn check_case(algo: AlgoKind, token: &str) -> Option<bool> {
    if token.is_empty() {
        return None;
    }
    match algo {
        AlgoKind::Alpha1 | AlgoKind::Alpha2 => {
            if token.bytes().all(|b| b.is_ascii_lowercase()) {
                Some(false)
            } else if token.bytes().all(|b| b.is_ascii_uppercase()) {
                Some(true)
            } else {
                None
            }
        }
        AlgoKind::Roman => {
            if token.chars().all(|c| char_matches(AlgoKind::RomanLower, c)) {
                Some(false)
            } else if token.chars().all(|c| char_matches(AlgoKind::RomanUpper, c)) {
                Some(true)
            } else {
                None
            }
        }
        AlgoKind::RomanUpper => token
            .chars()
            .all(|c| char_matches(AlgoKind::RomanUpper, c))
            .then_some(true),
        AlgoKind::RomanLower => token
            .chars()
            .all(|c| char_matches(AlgoKind::RomanLower, c))
            .then_some(false),
        AlgoKind::Korean | AlgoKind::CircledArabic | AlgoKind::Chinese => {
            matches_full_token(algo, token).then_some(false)
        }
        AlgoKind::Arabic => Some(false),
    }
}

fn parse_number(algo: AlgoKind, token: &str) -> Option<i32> {
    match algo {
        AlgoKind::Arabic => parse_arabic(token),
        AlgoKind::Alpha1 => parse_alpha1(token),
        AlgoKind::Alpha2 => parse_alpha2(token),
        AlgoKind::Korean => parse_single_from_table(token, KOREAN_LETTERS),
        AlgoKind::CircledArabic => parse_single_from_table(token, CIRCLED_NUMBERS),
        AlgoKind::Roman | AlgoKind::RomanUpper | AlgoKind::RomanLower => parse_roman(token),
        AlgoKind::Chinese => parse_chinese_numeral(token),
    }
}

fn format_number(algo: AlgoKind, number: i32) -> Option<String> {
    if number < 1 {
        return None;
    }
    match algo {
        AlgoKind::Arabic => Some(number.to_string()),
        AlgoKind::Alpha1 => format_alpha1(number),
        AlgoKind::Alpha2 => format_alpha2(number),
        AlgoKind::Korean => KOREAN_LETTERS
            .get((number - 1) as usize)
            .map(char::to_string),
        AlgoKind::CircledArabic => CIRCLED_NUMBERS
            .get((number - 1) as usize)
            .map(char::to_string),
        AlgoKind::Roman | AlgoKind::RomanUpper | AlgoKind::RomanLower => format_roman(number),
        AlgoKind::Chinese => format_chinese_numeral(number),
    }
}

fn parse_arabic(token: &str) -> Option<i32> {
    if token.is_empty() || !token.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    token
        .parse::<u32>()
        .ok()
        .and_then(|v| i32::try_from(v).ok())
}

fn leading_zeros(text: &str) -> usize {
    text.bytes().take_while(|&b| b == b'0').count()
}

fn parse_single_from_table(token: &str, table: &[char]) -> Option<i32> {
    let mut chars = token.chars();
    let ch = chars.next()?;
    if chars.next().is_some() {
        return None;
    }
    table
        .iter()
        .position(|&c| c == ch)
        .map(|idx| idx as i32 + 1)
}

fn parse_alpha1(token: &str) -> Option<i32> {
    let first = token.as_bytes().first()?.to_ascii_uppercase();
    if !first.is_ascii_uppercase() || !token.bytes().all(|b| b.to_ascii_uppercase() == first) {
        return None;
    }
    let idx = (first - b'A') as i32;
    Some(26 * (token.len() as i32 - 1) + idx + 1)
}

fn format_alpha1(number: i32) -> Option<String> {
    let zero_based = number - 1;
    let repeat = (zero_based / 26 + 1) as usize;
    let ch = (b'A' + (zero_based % 26) as u8) as char;
    Some(std::iter::repeat_n(ch, repeat).collect())
}

fn parse_alpha2(token: &str) -> Option<i32> {
    if token.is_empty() {
        return None;
    }
    let mut value = 0i32;
    for byte in token.bytes() {
        let up = byte.to_ascii_uppercase();
        if !up.is_ascii_uppercase() {
            return None;
        }
        value = value.checked_mul(26)?.checked_add((up - b'A') as i32 + 1)?;
    }
    Some(value)
}

fn format_alpha2(mut number: i32) -> Option<String> {
    let mut chars = Vec::new();
    while number > 0 {
        number -= 1;
        chars.push((b'A' + (number % 26) as u8) as char);
        number /= 26;
    }
    chars.reverse();
    Some(chars.into_iter().collect())
}

fn roman_char_value(ch: char) -> Option<i32> {
    match ch.to_ascii_uppercase() {
        'I' => Some(1),
        'V' => Some(5),
        'X' => Some(10),
        'L' => Some(50),
        'C' => Some(100),
        'D' => Some(500),
        'M' => Some(1000),
        _ => None,
    }
}

fn parse_roman(token: &str) -> Option<i32> {
    if token.is_empty() {
        return None;
    }
    let vals: Vec<i32> = token.chars().map(roman_char_value).collect::<Option<_>>()?;
    let mut total = 0i32;
    let mut idx = 0;
    while idx < vals.len() {
        if idx + 1 < vals.len() && vals[idx] < vals[idx + 1] {
            total += vals[idx + 1] - vals[idx];
            idx += 2;
        } else {
            total += vals[idx];
            idx += 1;
        }
    }
    (total > 0).then_some(total)
}

fn format_roman(mut number: i32) -> Option<String> {
    if !(1..=3999).contains(&number) {
        return None;
    }
    const PAIRS: &[(i32, &str)] = &[
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ];
    let mut out = String::new();
    for &(val, sym) in PAIRS {
        while number >= val {
            out.push_str(sym);
            number -= val;
        }
    }
    Some(out)
}

fn chinese_digit(ch: char) -> Option<i32> {
    match ch {
        '一' => Some(1),
        '二' => Some(2),
        '三' => Some(3),
        '四' => Some(4),
        '五' => Some(5),
        '六' => Some(6),
        '七' => Some(7),
        '八' => Some(8),
        '九' => Some(9),
        _ => None,
    }
}

fn parse_chinese_numeral(token: &str) -> Option<i32> {
    let chars: Vec<char> = token.chars().collect();
    match chars.as_slice() {
        [c] if *c == '十' => Some(10),
        [c] => chinese_digit(*c),
        ['十', b] => Some(10 + chinese_digit(*b)?),
        [a, '十'] => Some(chinese_digit(*a)? * 10),
        [a, '十', b] => Some(chinese_digit(*a)? * 10 + chinese_digit(*b)?),
        _ => None,
    }
}

fn format_chinese_numeral(number: i32) -> Option<String> {
    const DIGITS: &[char] = &['零', '一', '二', '三', '四', '五', '六', '七', '八', '九'];
    if !(1..=99).contains(&number) {
        return None;
    }
    if number < 10 {
        return Some(DIGITS[number as usize].to_string());
    }
    let tens = (number / 10) as usize;
    let ones = (number % 10) as usize;
    let mut out = String::new();
    if tens > 1 {
        out.push(DIGITS[tens]);
    }
    out.push('十');
    if ones > 0 {
        out.push(DIGITS[ones]);
    }
    Some(out)
}
