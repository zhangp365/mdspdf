// SPDX-License-Identifier: MPL-2.0
// Derived in part from veraPDF-wcag-algs (https://github.com/veraPDF/veraPDF-wcag-algs),
// licensed under MPL-2.0 (see LICENSE-MPL-2.0).

use crate::model::{
    BBox, HyphenationMode, LayoutNode, Paragraph, Rgba, StyledSpan, TextAlignment, TextFormat,
    TextLine, is_pdf_whitespace,
};

pub const EPSILON: f32 = 1e-4;
pub const FLOATING_POINT_EPS: f32 = 1e-7;
pub const TO_LINE_PROBABILITY_THRESHOLD: f32 = 0.75;

const NORMAL_LINE_PARAMS: [f32; 2] = [2.0, 0.033];
const NORMAL_LINE_PARAMS_2: [f32; 2] = [0.5, 0.033];
const SUPERSCRIPT_PARAMS: [f32; 3] = [0.69438, 1.70575, 1.43819];
const SUBSCRIPT_PARAMS: [f32; 3] = [0.71932, 1.0483, 0.37555];
const SUPERSCRIPT_BASELINE_THRESHOLD: f32 = 0.1;
const SUPERSCRIPT_FONTSIZE_THRESHOLD: f32 = 0.1;
const SUBSCRIPT_BASELINE_THRESHOLD: f32 = 0.08;
const SUBSCRIPT_FONTSIZE_THRESHOLD: f32 = 0.1;
const ALIGNMENT_PARAM: f32 = 0.2;
const FONT_SIZE_DIFF_LIMIT: f32 = 3.97;
const DATA_LOADER_LEADING_INTERVAL: [f32; 2] = [0.7, 2.2];
const FONT_LEADING_INTERVAL_STANDARD: f32 = 1.0;
const DIFFERENT_LINES_PARAM: f32 = 1.3;
const CLOSE_DIFFERENT_LINES_PARAM: f32 = 1.05;
const WITH_TOLERANCE_FACTOR: f32 = 0.33;
const BASELINE_DIFF_EPSILON: f32 = 0.01;

const POSSIBLE_BULLET_CHARS: &str = "∘*+-.=‐‑‒–—―•‣․‧※⁃⁎→↳⇒⇨⇾∙■□▢▣▤▥▦▧▨▩▪▬▭▮▯▰▱▲△▴▵▶▷▸▹►▻▼▽▾▿◀◁◂◃◄◅◆◇◈◉◊○◌◍\
◎●◐◑◒◓◔◕◖◗◘◙◢◣◤◥◦◧◨◩◪◫◬◭◮◯◰◱◲◳◴◵◶◷◸◹◺◻◼◽◾◿★☆☐☑☒☓☛☞♠♡♢♣♤♥♦♧⚪⚫⚬✓✔✕✖✗✘✙✚✛✜✝✞✟✦✧✨❍❏❐❑\
❒❖➔➙➛➜➝➞➟➠➡➢➣➤➥➦➧➨➩➪➭➮➯➱⬛⬜⬝⬞⬟⬠⬡⬢⬣⬤⬥⬦⬧⬨⬩⬪⬫⬬⬭⬮⬯⭐⭑⭒⭓⭔⭕⭖⭗⭘⭙⯀⯁⯂⯃⯄⯅⯆⯇⯈⯌⯍⯎⯏⯐〇\
\u{F046}\u{F06C}\u{F06D}\u{F06E}\u{F06F}\u{F070}\u{F071}\u{F072}\u{F073}\u{F074}\u{F075}\u{F076}\u{F077}\u{F09E}\u{F09F}\u{F0A0}\u{F0A1}\u{F0A2}\u{F0A3}\u{F0A4}\u{F0A5}\u{F0A6}\u{F0A7}\u{F0A8}\u{F0A9}\u{F0AA}\u{F0AB}\u{F0AC}\u{F0AD}\u{F0AE}\u{F0AF}\u{F0B2}\u{F0B6}\u{F0D8}\u{F0DC}\u{F0E0}\u{F0E8}\u{F0FC}\u{F0FE}\
\u{F007E}\u{F02EA}\u{F02EB}\u{F02EC}\u{F02ED}\u{F02EE}\u{F02EF}\u{F02F0}\u{F02F1}\u{F02F2}\u{F02F3}\u{F02F4}\u{F02F5}\u{F02F6}\u{F02F7}\u{F02F8}\u{F02F9}\u{F02FA}\u{F02FB}\u{F02FC}";

const BOUND_LATIN_PREFIXES: &[&str] = &[
    "re", "de", "co", "in", "un", "im", "il", "ir", "en", "em", "dis", "mis", "pre", "pro", "sub",
    "sup", "com", "con", "col", "cor", "per", "par", "inter", "intra", "intro", "trans", "super",
    "hyper", "under", "counter", "extra", "ultra", "circum", "contra",
];

const BOUND_WORD_SUFFIXES: &[&str] = &[
    "tion", "tions", "tioned", "tioning", "sion", "sions", "sioned", "ment", "ments", "ness",
    "ity", "ities", "ous", "ive", "ful", "less", "able", "ible", "ble", "bles", "bly", "ence",
    "ences", "ance", "ances", "ing", "ally", "ation", "ition", "ical", "ology", "ized", "ised",
    "izing", "ising",
];

const COMPOUND_HYPHEN_RIGHT_WORDS: &[&str] = &[
    "based",
    "developed",
    "driven",
    "end",
    "free",
    "level",
    "like",
    "model",
    "models",
    "order",
    "oriented",
    "related",
    "right",
    "scale",
    "side",
    "specific",
    "term",
    "time",
    "tuned",
    "tuning",
    "wide",
    "wise",
];

const COMPOUND_HYPHEN_LEFT_WORDS: &[&str] = &[
    "cross",
    "double",
    "fine",
    "full",
    "half",
    "high",
    "large",
    "left",
    "long",
    "low",
    "multi",
    "non",
    "open",
    "organization",
    "post",
    "real",
    "right",
    "self",
    "short",
    "single",
    "small",
    "state",
    "task",
    "two",
    "user",
    "well",
    "zero",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HyphenAction {
    RemoveHyphen,
    KeepHyphen,
    SpaceAfter,
}

pub trait HyphenationPolicy {
    fn decide(
        &self,
        left_stem: &str,
        right_word: &str,
        first_char: char,
        has_explicit_soft_hyphen: bool,
    ) -> HyphenAction;
}

impl HyphenationPolicy for HyphenationMode {
    fn decide(
        &self,
        left_stem: &str,
        right_word: &str,
        first_char: char,
        has_explicit_soft_hyphen: bool,
    ) -> HyphenAction {
        match self {
            Self::Smart => DefaultHyphenationPolicy.decide(
                left_stem,
                right_word,
                first_char,
                has_explicit_soft_hyphen,
            ),
            Self::KeepHyphen => {
                if !first_char.is_alphanumeric() || left_stem.is_empty() {
                    HyphenAction::SpaceAfter
                } else {
                    HyphenAction::KeepHyphen
                }
            }
            Self::RemoveHyphen => {
                if !first_char.is_alphanumeric() || left_stem.is_empty() {
                    HyphenAction::SpaceAfter
                } else {
                    HyphenAction::RemoveHyphen
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct DefaultHyphenationPolicy;

impl HyphenationPolicy for DefaultHyphenationPolicy {
    fn decide(
        &self,
        left_stem: &str,
        right_word: &str,
        first_char: char,
        has_explicit_soft_hyphen: bool,
    ) -> HyphenAction {
        if !first_char.is_alphanumeric() || left_stem.is_empty() {
            return HyphenAction::SpaceAfter;
        }
        let lower_left = left_stem.to_ascii_lowercase();
        let lower_right = right_word.to_ascii_lowercase();
        let is_url = lower_left.starts_with("http://")
            || lower_left.starts_with("https://")
            || lower_left.starts_with("www.");
        if is_url || first_char.is_ascii_uppercase() || first_char.is_ascii_digit() {
            return HyphenAction::KeepHyphen;
        }
        if matches!(lower_right.as_str(), "and" | "or") {
            return HyphenAction::SpaceAfter;
        }
        if left_stem.contains('-') || right_word.contains('-') {
            let left_piece = left_stem.rsplit('-').next().unwrap_or(left_stem);
            let right_piece = right_word.split('-').next().unwrap_or(right_word);
            let lower_lp = left_piece.to_ascii_lowercase();
            let lower_rp = right_piece.to_ascii_lowercase();
            if matches!(lower_lp.as_str(), "to" | "of" | "the" | "and" | "in" | "on")
                || is_likely_compound_pair(&lower_lp, &lower_rp)
            {
                return HyphenAction::KeepHyphen;
            }
            if has_explicit_soft_hyphen
                || (left_piece.len() >= 2
                    && left_piece.chars().all(|c| c.is_ascii_alphabetic())
                    && right_piece.chars().all(|c| c.is_ascii_alphabetic())
                    && !is_likely_compound_pair(&lower_lp, &lower_rp)
                    && is_strong_line_break_fragment(&lower_lp, &lower_rp))
            {
                return HyphenAction::RemoveHyphen;
            }
            return HyphenAction::KeepHyphen;
        }
        if is_likely_compound_pair(&lower_left, &lower_right) {
            return HyphenAction::KeepHyphen;
        }
        if has_explicit_soft_hyphen {
            return HyphenAction::RemoveHyphen;
        }
        if !first_char.is_ascii_lowercase() || !left_stem.chars().all(|c| c.is_ascii_alphabetic()) {
            return HyphenAction::SpaceAfter;
        }
        if left_stem.len() == 1 {
            return HyphenAction::KeepHyphen;
        }
        if is_strong_line_break_fragment(&lower_left, &lower_right) {
            HyphenAction::RemoveHyphen
        } else {
            HyphenAction::KeepHyphen
        }
    }
}

fn is_likely_compound_pair(left: &str, right: &str) -> bool {
    if left.len() < 3 || right.len() < 3 {
        return false;
    }
    if COMPOUND_HYPHEN_RIGHT_WORDS.contains(&right) && !BOUND_LATIN_PREFIXES.contains(&left) {
        return true;
    }
    COMPOUND_HYPHEN_LEFT_WORDS.contains(&left)
        && !BOUND_WORD_SUFFIXES.contains(&right)
        && right.len() >= 4
        && !lacks_ascii_vowel(right)
}

fn is_strong_line_break_fragment(left: &str, right: &str) -> bool {
    if BOUND_LATIN_PREFIXES.contains(&left) {
        let same_vowel_collision = matches!(left, "re" | "co" | "de" | "pre")
            && left.chars().last().is_some_and(|ch| right.starts_with(ch));
        return !same_vowel_collision;
    }
    if BOUND_WORD_SUFFIXES.contains(&right) {
        return true;
    }
    (left.len() >= 2 && lacks_ascii_vowel(left)) || (right.len() >= 2 && lacks_ascii_vowel(right))
}

fn lacks_ascii_vowel(word: &str) -> bool {
    !word
        .bytes()
        .any(|b| matches!(b, b'a' | b'e' | b'i' | b'o' | b'u' | b'y'))
}

const CHINESE_NUMERAL_CHARS: &str = "一二三四五六七八九十百千万零〇";

pub fn are_close(a: f32, b: f32) -> bool {
    (a - b).abs() <= EPSILON
}

pub fn are_close_eps(a: f32, b: f32, eps: f32) -> bool {
    (a - b).abs() <= eps
}

pub fn is_cjk_ideograph(ch: char) -> bool {
    let code = ch as u32;
    (0x4E00..=0x9FFF).contains(&code)
        || (0x3400..=0x4DBF).contains(&code)
        || (0x20000..=0x2A6DF).contains(&code)
        || (0xF900..=0xFAFF).contains(&code)
        || (0x3040..=0x30FF).contains(&code)
        || (0xAC00..=0xD7AF).contains(&code)
}

pub fn is_cjk_punctuation(ch: char) -> bool {
    let code = ch as u32;
    (0x3000..=0x303F).contains(&code)
        || matches!(
            ch,
            '，' | '。'
                | '！'
                | '？'
                | '；'
                | '：'
                | '（'
                | '）'
                | '【'
                | '】'
                | '《'
                | '》'
                | '“'
                | '”'
                | '‘'
                | '’'
                | '、'
                | '—'
                | '…'
                | '·'
                | '～'
        )
}

pub fn is_typographic_quote(ch: char) -> bool {
    matches!(ch, '“' | '”' | '‘' | '’')
}

pub fn is_cjk_only_punctuation(ch: char) -> bool {
    is_cjk_punctuation(ch) && !is_typographic_quote(ch)
}

pub fn is_cjk_like(ch: char) -> bool {
    is_cjk_ideograph(ch) || is_cjk_punctuation(ch)
}

pub fn is_fullwidth_digit(ch: char) -> bool {
    ('\u{FF10}'..='\u{FF19}').contains(&ch)
}

pub fn is_digit_like(ch: char) -> bool {
    ch.is_ascii_digit() || is_fullwidth_digit(ch)
}

fn is_cjk_unit_char(ch: char) -> bool {
    matches!(
        ch,
        '年' | '月'
            | '日'
            | '时'
            | '分'
            | '秒'
            | '章'
            | '节'
            | '条'
            | '款'
            | '项'
            | '页'
            | '个'
            | '次'
            | '元'
            | '万'
            | '亿'
            | '倍'
            | '层'
            | '号'
            | '名'
            | '种'
            | '类'
            | '人'
            | '天'
    )
}

pub fn should_insert_space_between_spans(
    prev: &StyledSpan,
    next: &StyledSpan,
    gap: f32,
    font_size: f32,
    space_ratio: f32,
    had_explicit_space: bool,
) -> bool {
    let prev_char = prev.text.chars().rev().find(|&c| !is_pdf_whitespace(c));
    let next_char = next.text.chars().find(|&c| !is_pdf_whitespace(c));
    let (Some(left), Some(right)) = (prev_char, next_char) else {
        return had_explicit_space || gap > font_size * space_ratio;
    };
    if !had_explicit_space
        && (is_tightly_adjacent_by_advance(prev, next, left, right, gap, font_size)
            || is_numeric_glue(prev, next, left, right, gap, font_size))
    {
        return false;
    }
    let left_quote = is_typographic_quote(left);
    let right_quote = is_typographic_quote(right);
    let left_cjk = is_cjk_ideograph(left) || is_cjk_only_punctuation(left);
    let right_cjk = is_cjk_ideograph(right) || is_cjk_only_punctuation(right);
    if (left_quote || right_quote) && !left_cjk && !right_cjk {
        return had_explicit_space || gap > font_size * space_ratio;
    }
    let left_cjk_any = left_cjk || (left_quote && right_cjk);
    let right_cjk_any = right_cjk || (right_quote && left_cjk);
    if left_cjk_any && right_cjk_any {
        if had_explicit_space && gap >= font_size * 0.15 {
            return true;
        }
        return gap > font_size * 0.85;
    }
    if left_cjk_any != right_cjk_any {
        if is_cjk_only_punctuation(left) || is_cjk_only_punctuation(right) {
            return gap > font_size * 0.85;
        }
        return had_explicit_space || gap > font_size * 0.22;
    }
    if had_explicit_space || gap > font_size * space_ratio {
        return true;
    }
    has_typographic_word_advance_gap(prev, next, left, right, gap, font_size, space_ratio)
}

fn has_typographic_word_advance_gap(
    prev: &StyledSpan,
    next: &StyledSpan,
    left: char,
    right: char,
    tight_gap: f32,
    font_size: f32,
    space_ratio: f32,
) -> bool {
    if space_ratio > 0.25
        || font_size <= 0.0
        || prev.render_mode.is_invisible()
        || next.render_mode.is_invisible()
        || !has_similar_font_size(prev, next, font_size)
        || matches!(right, ',' | '.' | ';' | ':' | '!' | '?' | ')' | ']' | '}')
        || matches!(left, '(' | '[' | '{')
    {
        return false;
    }
    let prev_len = prev.text.trim().chars().count();
    let next_len = next.text.trim().chars().count();
    let is_single_nonword_frag =
        |len: usize, ch: char| len == 1 && !matches!(ch, 'a' | 'A' | 'I') && !ch.is_ascii_digit();
    if is_single_nonword_frag(prev_len, left) || is_single_nonword_frag(next_len, right) {
        return false;
    }
    let has_distinct_loose =
        prev.loose_bbox.inner() != prev.bbox || next.loose_bbox.inner() != next.bbox;
    if !has_distinct_loose {
        return false;
    }
    let loose_gap = prev.loose_bbox.horizontal_gap_to(next.loose_bbox);
    if left == 'f' && right.is_alphabetic() {
        loose_gap >= font_size * 0.030 && tight_gap >= font_size * 0.030
    } else {
        loose_gap >= font_size * 0.095 && tight_gap >= font_size * 0.07
    }
}

fn is_tightly_adjacent_by_advance(
    prev: &StyledSpan,
    next: &StyledSpan,
    left: char,
    right: char,
    tight_gap: f32,
    font_size: f32,
) -> bool {
    if !has_similar_font_size(prev, next, font_size) || tight_gap > font_size * 0.55 {
        return false;
    }
    let has_distinct_loose =
        prev.loose_bbox.inner() != prev.bbox || next.loose_bbox.inner() != next.bbox;
    if !has_distinct_loose {
        return false;
    }
    let loose_gap = prev.loose_bbox.horizontal_gap_to(next.loose_bbox);
    if is_numeric_pair(prev, left, right) {
        return loose_gap <= font_size * 0.08;
    }
    if left == 'f' {
        is_narrow_word_pair(left, right) && loose_gap <= font_size * 0.025
    } else {
        is_narrow_word_pair(left, right) && loose_gap <= font_size * 0.08
    }
}

fn is_numeric_glue(
    prev: &StyledSpan,
    next: &StyledSpan,
    left: char,
    right: char,
    gap: f32,
    font_size: f32,
) -> bool {
    if !has_similar_font_size(prev, next, font_size) {
        return false;
    }
    if (is_digit_like(left) && right == '.') || (left == '.' && is_digit_like(right)) {
        return gap <= font_size * 0.42;
    }
    if (is_digit_like(left) && right == ',') || (left == ',' && is_digit_like(right)) {
        return gap <= font_size * 0.32;
    }
    if is_digit_like(left) && matches!(right, '%' | '‰') {
        return gap <= font_size * 0.30;
    }
    if is_digit_like(left) && is_digit_like(right) {
        let limit = if matches!(left, '1' | '１') || matches!(right, '1' | '１') {
            0.28
        } else {
            0.22
        };
        return gap <= font_size * limit;
    }
    if is_unary_minus_digit(prev, left, right) {
        return gap <= font_size * 0.30;
    }
    false
}

fn has_similar_font_size(prev: &StyledSpan, next: &StyledSpan, font_size: f32) -> bool {
    (prev.font_size.0 - next.font_size.0).abs() <= font_size.max(1.0) * 0.18
}

fn is_numeric_pair(prev: &StyledSpan, left: char, right: char) -> bool {
    (is_digit_like(left) && (is_digit_like(right) || matches!(right, '.' | ',' | '%' | '‰')))
        || (matches!(left, '.' | ',') && is_digit_like(right))
        || is_unary_minus_digit(prev, left, right)
}

fn is_unary_minus_digit(prev: &StyledSpan, left: char, right: char) -> bool {
    if !matches!(left, '-' | '\u{2212}') || !is_digit_like(right) {
        return false;
    }
    let trimmed = prev.text.trim();
    trimmed.chars().count() == 1
        || trimmed
            .chars()
            .rev()
            .nth(1)
            .is_some_and(|ch| !ch.is_alphanumeric())
}

fn is_narrow_word_pair(left: char, right: char) -> bool {
    let is_word = |ch: char| ch.is_ascii_alphanumeric();
    let is_inline_sep = |ch: char| matches!(ch, '.' | '/' | ':');
    let is_narrow = |ch: char| matches!(ch, '1' | 'i' | 'l' | 'I' | 'j' | 'f' | 't' | 'r');
    (is_word(left) && is_word(right) && (is_narrow(left) || is_narrow(right)))
        || (is_word(left) && is_inline_sep(right))
        || (is_inline_sep(left) && is_word(right))
}

pub fn join_lines_text(lines: &[TextLine]) -> String {
    join_lines_text_with_policy(lines, &DefaultHyphenationPolicy)
}

pub fn join_lines_text_with_policy(lines: &[TextLine], policy: &dyn HyphenationPolicy) -> String {
    if lines.is_empty() {
        return String::new();
    }
    if is_monospace_code_lines(lines) {
        return join_code_lines(lines);
    }
    let mut out = String::new();
    let mut prev_has_pdf_hyphen = false;
    for line in lines {
        let text = line.text();
        let trimmed = text.trim();
        if trimmed.is_empty() {
            continue;
        }
        if !out.is_empty() {
            append_joined_line(&mut out, trimmed, prev_has_pdf_hyphen, policy);
        } else {
            out.push_str(trimmed);
        }
        prev_has_pdf_hyphen = line.ends_with_pdf_hyphen();
    }
    out
}

pub(crate) fn is_monospace_code_lines(lines: &[TextLine]) -> bool {
    let mut non_empty = Vec::new();
    let mut total_chars = 0usize;
    let mut cjk_chars = 0usize;
    for line in lines {
        if line.is_whitespace_only() {
            continue;
        }
        if !line.is_monospace() {
            return false;
        }
        non_empty.push(line);
        for span in &line.spans {
            for ch in span.text.chars() {
                if !is_pdf_whitespace(ch) {
                    total_chars += 1;
                    if is_cjk_ideograph(ch) {
                        cjk_chars += 1;
                    }
                }
            }
        }
    }
    if non_empty.len() < 2 || total_chars == 0 || cjk_chars * 2 >= total_chars {
        return false;
    }
    if looks_like_monospace_prose(&non_empty) {
        return false;
    }
    let toc_lines = non_empty
        .iter()
        .filter(|line| super::paragraph::is_toc_entry_line(line))
        .count();
    if toc_lines >= 2 && toc_lines * 2 >= non_empty.len() {
        return false;
    }
    has_positive_code_evidence(&non_empty)
}

fn has_positive_code_evidence(lines: &[&TextLine]) -> bool {
    let min_left = lines
        .iter()
        .map(|l| l.bbox.left.0)
        .fold(f32::INFINITY, f32::min);
    let mut code_signal_lines = 0usize;
    let mut indented_lines = 0usize;
    let mut non_code_meta_lines = 0usize;
    for line in lines {
        let text = line.text();
        let trimmed = text.trim();
        let fs = line.font_size.0.max(8.0);
        if line.bbox.left.0 - min_left >= fs * 1.2 {
            indented_lines += 1;
        }
        if line_has_code_syntax(trimmed) {
            code_signal_lines += 1;
        }
        if looks_like_non_code_metadata_line(trimmed) {
            non_code_meta_lines += 1;
        }
    }
    if code_signal_lines >= 1 {
        return true;
    }
    // Reject short or metadata/caption/address/tabular blocks that lack any code syntax.
    if lines.len() <= 4 || non_code_meta_lines * 2 >= lines.len() {
        return false;
    }
    // For longer monospace blocks without explicit syntax tokens, require genuine code indentation
    // (not flush-left tabular/address/spec columns).
    indented_lines >= 2 && indented_lines < lines.len()
}

fn looks_like_non_code_metadata_line(trimmed: &str) -> bool {
    let lower = trimmed.to_ascii_lowercase();
    lower.contains("iban")
        || lower.contains("bic ")
        || lower.contains("gmbh")
        || lower.contains("tel.")
        || lower.contains("fax")
        || lower.contains("www.")
        || trimmed.contains('@')
        || trimmed.contains('±')
        || trimmed.contains("°c")
        || trimmed.contains("°C")
        || trimmed.contains("µa")
        || trimmed.contains("µA")
        || (trimmed.starts_with('#')
            && trimmed.len() >= 7
            && trimmed[1..7].chars().all(|c| c.is_ascii_hexdigit()))
}

fn looks_like_monospace_prose(lines: &[&TextLine]) -> bool {
    if lines.len() < 3 {
        return false;
    }
    let min_left = lines
        .iter()
        .map(|l| l.bbox.left.0)
        .fold(f32::INFINITY, f32::min);
    let mut total_words = 0usize;
    let mut prose_words = 0usize;
    let mut code_signal_lines = 0usize;
    let mut indented_lines = 0usize;
    let mut continuation_lines = 0usize;
    let mut has_sentence_punct = false;
    for line in lines {
        let text = line.text();
        let trimmed = text.trim();
        let fs = line.font_size.0.max(8.0);
        if line.bbox.left.0 - min_left >= fs * 1.4 {
            indented_lines += 1;
        }
        if line_has_code_syntax(trimmed) {
            code_signal_lines += 1;
        }
        if trimmed.chars().next().is_some_and(char::is_lowercase)
            || trimmed.ends_with('-')
            || line.ends_with_pdf_hyphen()
        {
            continuation_lines += 1;
        }
        if trimmed.contains(", ") || trimmed.contains(". ") || trimmed.ends_with('.') {
            has_sentence_punct = true;
        }
        for word in trimmed.split_whitespace() {
            total_words += 1;
            let core = word.trim_matches(|c: char| !c.is_alphanumeric() && c != '-' && c != '\'');
            let alpha_count = core.chars().filter(|c| c.is_alphabetic()).count();
            let has_lower = core.chars().any(char::is_lowercase);
            if alpha_count >= 2
                && has_lower
                && core
                    .chars()
                    .all(|c| c.is_alphabetic() || c == '-' || c == '\'')
            {
                prose_words += 1;
            }
        }
    }
    let standard_prose = total_words >= 18
        && total_words * 2 >= lines.len() * 9
        && prose_words * 10 >= total_words * 7
        && code_signal_lines * 10 <= lines.len()
        && indented_lines * 4 < lines.len()
        && (continuation_lines >= 2 || has_sentence_punct);
    let narrow_column_prose = total_words >= 12
        && total_words >= lines.len() * 4
        && prose_words * 10 >= total_words * 8
        && code_signal_lines == 0
        && indented_lines == 0
        && continuation_lines >= 2
        && has_sentence_punct;
    standard_prose || narrow_column_prose
}

fn line_has_code_syntax(trimmed: &str) -> bool {
    let has_code_semicolon = trimmed.ends_with(';')
        || (trimmed.contains(';') && trimmed.contains(['=', '(', ')', '[', ']', '<', '>']));
    if has_code_semicolon
        || trimmed.contains(['{', '}', '`', '\\'])
        || trimmed.contains("->")
        || trimmed.contains("=>")
        || trimmed.contains("::")
        || trimmed.contains("==")
        || trimmed.contains("!=")
        || trimmed.contains("//")
        || trimmed.contains("/*")
        || trimmed.contains("#include")
        || trimmed.contains("http://")
        || trimmed.contains("https://")
    {
        return true;
    }
    let prefixes = [
        "def ", "fn ", "let ", "const ", "var ", "class ", "struct ", "enum ", "impl ", "pub ",
        "import ", "from ", "return ", "if (", "for (", "while (", "switch ", "elif ", "#!",
        ">>> ", "$ ", "SELECT ", "INSERT ", "UPDATE ", "CREATE ",
    ];
    if prefixes.iter().any(|p| trimmed.starts_with(p)) {
        return true;
    }
    trimmed.split_whitespace().any(|w| {
        let clean = w.trim_matches(|c: char| matches!(c, ',' | '.' | '(' | ')' | ':' | '"'));
        clean.contains('_') && clean.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

fn join_code_lines(lines: &[TextLine]) -> String {
    let mut out = String::new();
    for line in lines {
        let text = line.text();
        let trimmed = text.trim();
        if trimmed.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(trimmed);
    }
    out
}

fn append_joined_line(
    out: &mut String,
    next: &str,
    prev_has_pdf_hyphen: bool,
    policy: &dyn HyphenationPolicy,
) {
    let Some(last_char) = out.chars().last() else {
        out.push_str(next);
        return;
    };
    let Some(first_char) = next.chars().next() else {
        return;
    };
    if last_char == '\u{00AD}' {
        out.pop();
        out.push_str(next);
        return;
    }
    if last_char == '-' {
        let token = last_word_token(out);
        let stem = token.strip_suffix('-').unwrap_or("");
        let right_word = leading_word_token(next);
        match policy.decide(stem, right_word, first_char, prev_has_pdf_hyphen) {
            HyphenAction::RemoveHyphen => {
                out.pop();
                out.push_str(next);
                return;
            }
            HyphenAction::KeepHyphen => {
                out.push_str(next);
                return;
            }
            HyphenAction::SpaceAfter => {}
        }
    }
    if should_join_without_space(last_char, first_char) {
        out.push_str(next);
    } else {
        out.push(' ');
        out.push_str(next);
    }
}

pub(crate) fn leading_word_token(text: &str) -> &str {
    let end = text
        .char_indices()
        .find(|&(_, ch)| !ch.is_ascii_alphabetic() && ch != '-')
        .map_or(text.len(), |(idx, _)| idx);
    text[..end].trim_end_matches('-')
}

pub(crate) fn last_word_token(text: &str) -> &str {
    text.rsplit(|c: char| c.is_whitespace())
        .next()
        .unwrap_or("")
}

pub(crate) fn should_join_without_space(last_char: char, first_char: char) -> bool {
    let last_cjk = is_cjk_ideograph(last_char) || is_cjk_only_punctuation(last_char);
    let first_cjk = is_cjk_ideograph(first_char) || is_cjk_only_punctuation(first_char);
    if last_cjk && first_cjk {
        return true;
    }
    if is_cjk_only_punctuation(last_char) || is_cjk_only_punctuation(first_char) {
        return true;
    }
    if (is_typographic_quote(last_char) && first_cjk)
        || (is_typographic_quote(first_char) && last_cjk)
    {
        return true;
    }
    if is_digit_like(last_char) && is_cjk_unit_char(first_char) {
        return true;
    }
    false
}

pub fn are_same_style(a: &StyledSpan, b: &StyledSpan) -> bool {
    a.font_name == b.font_name
        && are_close(a.font_weight, b.font_weight)
        && a.is_italic == b.is_italic
        && a.fill_color == b.fill_color
        && are_close(a.font_size.0, b.font_size.0)
        && are_close(a.rotation.0, b.rotation.0)
}

pub fn are_same_baseline(a: &StyledSpan, b: &StyledSpan) -> bool {
    are_close_eps(
        a.baseline.0,
        b.baseline.0,
        BASELINE_DIFF_EPSILON * a.bbox.height().0,
    )
}

pub fn count_one_line_probability(prev_line: &mut TextLine, next_span: &mut StyledSpan) -> f32 {
    let Some(last) = prev_line.last_span() else {
        return 0.0;
    };
    if !are_close(last.rotation.0, next_span.rotation.0) {
        return 0.0;
    }
    let reference = if last.format != TextFormat::Normal {
        prev_line.last_normal_span().unwrap_or(last)
    } else {
        last
    };
    let max_size = reference.font_size.0.max(next_span.font_size.0);
    if max_size <= 0.0 {
        return 0.0;
    }
    let baseline_diff = (reference.baseline.0 - next_span.baseline.0) / max_size;
    let centers_diff = (reference.bbox.center().1.0 - next_span.bbox.center().1.0).abs() / max_size;
    let font_size_diff = (reference.font_size.0 - next_span.font_size.0) / max_size;
    let normal_base = baseline_diff.abs().min(centers_diff);
    let normal_prob = normal_text_probability(normal_base, font_size_diff.abs());

    if let Some((prob, format)) =
        best_script_match(baseline_diff, font_size_diff, true, normal_prob)
        && can_be_inline_script_span(next_span)
        && (can_anchor_inline_script(reference, next_span)
            || prev_line
                .spans
                .iter()
                .any(|host| can_anchor_inline_script(host, next_span)))
    {
        next_span.format = format;
        return prob;
    }
    if let Some((prob, format)) =
        best_script_match(baseline_diff, font_size_diff, false, normal_prob)
        && prev_line
            .spans
            .last()
            .is_some_and(can_be_inline_script_span)
        && (can_anchor_inline_script(next_span, last)
            || prev_line.spans.iter().any(|script| {
                can_be_inline_script_span(script) && can_anchor_inline_script(next_span, script)
            }))
    {
        if let Some(last_mut) = prev_line.spans.last_mut() {
            last_mut.format = format;
        }
        return prob;
    }
    next_span.format = TextFormat::Normal;
    normal_prob
}

fn can_anchor_inline_script(host: &StyledSpan, script: &StyledSpan) -> bool {
    let text = host.text.trim();
    if text.is_empty()
        || text.chars().all(|ch| POSSIBLE_BULLET_CHARS.contains(ch))
        || host
            .font_name
            .as_bytes()
            .windows(4)
            .any(|name| name.eq_ignore_ascii_case(b"ding"))
    {
        return false;
    }
    let gap = if script.bbox.left.0 >= host.bbox.left.0 {
        script.bbox.left.0 - host.bbox.right.0
    } else {
        host.bbox.left.0 - script.bbox.right.0
    };
    let size = host.font_size.0.max(script.font_size.0);
    gap >= -size * 0.5 && gap <= size * 0.8
}

fn can_be_inline_script_span(span: &StyledSpan) -> bool {
    let trimmed = span.text.trim();
    if trimmed.is_empty() || trimmed.chars().count() >= 24 {
        return false;
    }
    let cjk_count = trimmed
        .chars()
        .filter(|&c| {
            matches!(
                c,
                '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{f900}'..='\u{faff}'
            )
        })
        .count();
    cjk_count < 3 && trimmed.split_whitespace().count() < 4
}

fn best_script_match(
    baseline_diff: f32,
    font_size_diff: f32,
    for_second: bool,
    normal_prob: f32,
) -> Option<(f32, TextFormat)> {
    let (sup_cond, sub_cond) = if for_second {
        (
            font_size_diff > SUPERSCRIPT_FONTSIZE_THRESHOLD
                && baseline_diff < -SUPERSCRIPT_BASELINE_THRESHOLD,
            font_size_diff > SUBSCRIPT_FONTSIZE_THRESHOLD
                && baseline_diff > SUBSCRIPT_BASELINE_THRESHOLD,
        )
    } else {
        (
            font_size_diff < -SUPERSCRIPT_FONTSIZE_THRESHOLD
                && baseline_diff > SUPERSCRIPT_BASELINE_THRESHOLD,
            font_size_diff < -SUBSCRIPT_FONTSIZE_THRESHOLD
                && baseline_diff < -SUBSCRIPT_BASELINE_THRESHOLD,
        )
    };
    let sup = script_probability(
        sup_cond,
        baseline_diff.abs(),
        font_size_diff.abs(),
        SUPERSCRIPT_PARAMS,
    );
    let sub = script_probability(
        sub_cond,
        baseline_diff.abs(),
        font_size_diff.abs(),
        SUBSCRIPT_PARAMS,
    );
    let best = sup.max(sub);
    if best > TO_LINE_PROBABILITY_THRESHOLD.max(normal_prob) {
        let format = if sup > sub {
            TextFormat::Superscript
        } else {
            TextFormat::Subscript
        };
        Some((best, format))
    } else {
        None
    }
}

fn normal_text_probability(base_diff: f32, size_diff: f32) -> f32 {
    let params = if size_diff < SUPERSCRIPT_FONTSIZE_THRESHOLD.min(SUBSCRIPT_FONTSIZE_THRESHOLD) {
        NORMAL_LINE_PARAMS_2
    } else {
        NORMAL_LINE_PARAMS
    };
    1.0 - params[0] * base_diff - params[1] * size_diff
}

fn script_probability(cond: bool, x: f32, y: f32, params: [f32; 3]) -> f32 {
    if !cond {
        return 0.0;
    }
    1.0 - params[0] * x * x - (params[1] * y - params[2] * x) * y
}

pub fn get_alignment(prev: &TextLine, next: &TextLine) -> Option<TextAlignment> {
    let max_font = prev.font_size.0.max(next.font_size.0);
    let delta = max_font * ALIGNMENT_PARAM;
    let is_left = are_close_eps(prev.bbox.left.0, next.bbox.left.0, delta);
    let is_right = are_close_eps(prev.bbox.right.0, next.bbox.right.0, delta);
    if is_left && is_right {
        return Some(TextAlignment::Justify);
    }
    if is_left {
        return Some(TextAlignment::Left);
    }
    if is_right {
        return Some(TextAlignment::Right);
    }
    if are_close_eps(prev.bbox.center().0.0, next.bbox.center().0.0, delta) {
        return Some(TextAlignment::Center);
    }
    None
}

pub fn merge_leading_probability_lines(prev: &TextLine, next: &TextLine) -> f32 {
    if (prev.font_size.0 - next.font_size.0).abs() > FONT_SIZE_DIFF_LIMIT {
        return 0.0;
    }
    if prev.page < next.page {
        return 1.0;
    }
    if prev.page != next.page || next.font_size.0 <= 0.0 {
        return 0.0;
    }
    let baseline_diff = prev.baseline.0 - next.baseline.0;
    uniform_probability(
        DATA_LOADER_LEADING_INTERVAL,
        baseline_diff / next.font_size.0,
        FONT_LEADING_INTERVAL_STANDARD,
    )
}

pub fn merge_leading_probability_block_line(
    block_lines: &[TextLine],
    next: &TextLine,
    should_be_close: bool,
) -> f32 {
    let max_diff = max_baseline_diff(block_lines);
    let factor = if should_be_close {
        CLOSE_DIFFERENT_LINES_PARAM
    } else {
        DIFFERENT_LINES_PARAM
    };
    let Some(last) = block_lines.last() else {
        return 0.0;
    };
    if (last.baseline.0 - next.baseline.0).abs() > max_diff * factor {
        0.0
    } else {
        1.0
    }
}

pub fn merge_leading_probability_line_block(
    prev: &TextLine,
    block_lines: &[TextLine],
    should_be_close: bool,
) -> f32 {
    let max_diff = max_baseline_diff(block_lines);
    let factor = if should_be_close {
        CLOSE_DIFFERENT_LINES_PARAM
    } else {
        DIFFERENT_LINES_PARAM
    };
    let Some(first) = block_lines.first() else {
        return 0.0;
    };
    if (prev.baseline.0 - first.baseline.0).abs() > max_diff * factor {
        0.0
    } else {
        1.0
    }
}

pub fn merge_leading_probability_blocks(prev: &[TextLine], next: &[TextLine]) -> f32 {
    let (Some(prev_last), Some(next_first)) = (prev.last(), next.first()) else {
        return 0.0;
    };
    merge_leading_probability_line_block(prev_last, next, true)
        .min(merge_leading_probability_block_line(prev, next_first, true))
}

fn max_baseline_diff(lines: &[TextLine]) -> f32 {
    lines
        .windows(2)
        .map(|pair| (pair[0].baseline.0 - pair[1].baseline.0).abs())
        .fold(0.0_f32, f32::max)
}

pub fn uniform_probability(interval: [f32; 2], point: f32, init_length: f32) -> f32 {
    if point + FLOATING_POINT_EPS > interval[0] && point < interval[1] + FLOATING_POINT_EPS {
        return 1.0;
    }
    if point < interval[0] - init_length - FLOATING_POINT_EPS
        || point > interval[1] + init_length + FLOATING_POINT_EPS
    {
        return 0.0;
    }
    let deviation = if point < interval[0] + FLOATING_POINT_EPS {
        interval[0] - point
    } else {
        point - interval[1]
    };
    ((init_length - deviation) / init_length).clamp(0.0, 1.0)
}

pub fn caption_are_overlapping(line: &TextLine, bbox: BBox) -> bool {
    let tol = WITH_TOLERANCE_FACTOR * line.font_size.0;
    line.bbox.left.0 + tol < bbox.right.0 && bbox.left.0 + tol < line.bbox.right.0
}

pub fn starts_with_bullet(line: &TextLine) -> bool {
    if line.connected_bullet.is_some() {
        return true;
    }
    let text = line.text();
    let Some(first) = text.chars().next() else {
        return false;
    };
    POSSIBLE_BULLET_CHARS.contains(first)
}

pub fn is_labeled_line(line: &TextLine) -> bool {
    if starts_with_bullet(line) {
        return true;
    }
    let text = line.text();
    if text.is_empty() {
        return false;
    }
    matches_labeled_pattern(&text)
}

pub fn matches_labeled_pattern(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.is_empty() {
        return false;
    }
    if is_parenthesized_digits(text) || is_arabic_dot_or_paren_space(text) {
        return true;
    }
    if is_chinese_list_label(text) || is_korean_list_label(text) {
        return true;
    }
    if let Some(first) = text.chars().next() {
        let code = first as u32;
        if (0x2160..=0x216B).contains(&code)
            || (0x2170..=0x217B).contains(&code)
            || (0x2460..=0x24E9).contains(&code)
            || (0x24F5..=0x24FE).contains(&code)
            || (0x2776..=0x2793).contains(&code)
            || (0x326E..=0x327B).contains(&code)
            || (0xF081..=0xF08A).contains(&code)
            || (0xF08C..=0xF095).contains(&code)
        {
            return true;
        }
        if first == 'I' && text.starts_with("I.") {
            return true;
        }
    }
    false
}

fn is_parenthesized_digits(text: &str) -> bool {
    let Some(rest) = text.strip_prefix('(').or_else(|| text.strip_prefix('（')) else {
        return false;
    };
    let digits_len = rest.bytes().take_while(u8::is_ascii_digit).count();
    if digits_len == 0 || digits_len > 3 {
        return false;
    }
    let tail = &rest[digits_len..];
    tail.starts_with(')') || tail.starts_with('）')
}

fn is_arabic_dot_or_paren_space(text: &str) -> bool {
    let digits_len = text.bytes().take_while(u8::is_ascii_digit).count();
    if digits_len == 0 || digits_len > 3 {
        return false;
    }
    let rest = &text[digits_len..];
    if let Some(after) = rest.strip_prefix('.').or_else(|| rest.strip_prefix(')')) {
        return after.starts_with(char::is_whitespace);
    }
    rest.starts_with('、')
}

fn is_chinese_list_label(text: &str) -> bool {
    if let Some(rest) = text.strip_prefix('（').or_else(|| text.strip_prefix('(')) {
        let cn_bytes: usize = rest
            .chars()
            .take_while(|&c| CHINESE_NUMERAL_CHARS.contains(c))
            .map(char::len_utf8)
            .sum();
        if cn_bytes > 0 {
            let tail = &rest[cn_bytes..];
            if tail.starts_with('）') || tail.starts_with(')') {
                return true;
            }
        }
    }
    let cn_bytes: usize = text
        .chars()
        .take_while(|&c| CHINESE_NUMERAL_CHARS.contains(c))
        .map(char::len_utf8)
        .sum();
    if cn_bytes > 0 && text[cn_bytes..].starts_with('、') {
        return true;
    }
    false
}

fn is_korean_list_label(text: &str) -> bool {
    if let Some(rest) = text.strip_prefix('제') {
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        if digits > 0 {
            let tail = &rest[digits..];
            if tail.starts_with('장') || tail.starts_with('조') || tail.starts_with('절') {
                return true;
            }
        }
    }
    if let Some(rest) = text.strip_prefix("법.제") {
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        if digits > 0 && rest[digits..].starts_with('조') {
            return true;
        }
    }
    let mut chars = text.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    let second = chars.next();
    if matches!(
        first,
        'ㄱ' | 'ㄴ'
            | 'ㄷ'
            | 'ㄹ'
            | 'ㅁ'
            | 'ㅂ'
            | 'ㅅ'
            | 'ㅇ'
            | 'ㅈ'
            | 'ㅊ'
            | 'ㅋ'
            | 'ㅌ'
            | 'ㅍ'
            | 'ㅎ'
    ) && matches!(second, Some('.' | ')' | ']' | '>'))
    {
        return true;
    }
    if is_korean_syllable_marker(first) {
        if matches!(second, Some(')' | ']' | '>')) {
            return true;
        }
        if second == Some('.') && chars.next().is_some() {
            return true;
        }
        if second == Some('-') && chars.next().is_some_and(|c| c.is_ascii_digit()) {
            return true;
        }
    }
    if matches!(first, '(' | '<' | '[' | '{')
        && second.is_some_and(is_korean_syllable_marker)
        && matches!(chars.next(), Some(')' | '>' | ']' | '}'))
    {
        return true;
    }
    false
}

fn is_korean_syllable_marker(ch: char) -> bool {
    const SYLLABLES: &str = "가나다라마바사아자차카타파하거너더러머버서어저처커터퍼허\
고노도로모보소오조초코토포호구누두루무부수우주추쿠투푸후\
그느드르므브스으즈츠크트프흐기니디리미비시이지치키티피히";
    SYLLABLES.contains(ch)
}

pub fn is_page_label(text: &str) -> bool {
    if is_page_reference(text) {
        return true;
    }
    if text.chars().any(char::is_whitespace) {
        return false;
    }
    let mut has_part = false;
    for part in text.split(['-', '.', '\u{2013}']) {
        if part.is_empty() {
            continue;
        }
        if !is_page_label_part(part) {
            return false;
        }
        has_part = true;
    }
    has_part
}

fn is_page_reference(text: &str) -> bool {
    let mut parts = text.split_whitespace();
    let (Some(first), Some(second), None) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    let prefix = first.strip_suffix('.').unwrap_or(first);
    let prefix_len = prefix.chars().count();
    if prefix_len == 0 || prefix_len > 4 || !prefix.chars().all(char::is_alphabetic) {
        return false;
    }
    let mut second_chars = second.chars();
    let Some(first_digit) = second_chars.next() else {
        return false;
    };
    first_digit.is_ascii_digit()
        && second_chars.all(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | '\u{2013}'))
}

fn is_page_label_part(part: &str) -> bool {
    if part.chars().count() == 1 || part.chars().any(|c| c.is_ascii_digit()) {
        return true;
    }
    let single_case = part == part.to_ascii_lowercase() || part == part.to_ascii_uppercase();
    single_case && is_roman_numeral(part)
}

pub fn is_roman_numeral(text: &str) -> bool {
    if text.is_empty() {
        return false;
    }
    let lower = text.to_ascii_lowercase();
    let mut rest = lower.as_str();
    for prefix in ["mmm", "mm", "m"] {
        if let Some(next) = rest.strip_prefix(prefix) {
            rest = next;
            break;
        }
    }
    for prefix in ["cm", "cd", "dccc", "dcc", "dc", "d", "ccc", "cc", "c"] {
        if let Some(next) = rest.strip_prefix(prefix) {
            rest = next;
            break;
        }
    }
    for prefix in ["xc", "xl", "lxxx", "lxx", "lx", "l", "xxx", "xx", "x"] {
        if let Some(next) = rest.strip_prefix(prefix) {
            rest = next;
            break;
        }
    }
    for prefix in ["ix", "iv", "viii", "vii", "vi", "v", "iii", "ii", "i"] {
        if let Some(next) = rest.strip_prefix(prefix) {
            rest = next;
            break;
        }
    }
    rest.is_empty()
}

pub fn is_upper_case_string(text: &str) -> bool {
    let mut has_letter = false;
    for ch in text.chars() {
        if ch.is_alphabetic() {
            has_letter = true;
            if !ch.is_uppercase() {
                return false;
            }
        }
    }
    has_letter
}

pub fn node_is_text_like(node: &LayoutNode) -> bool {
    matches!(
        node,
        LayoutNode::TextLine(_)
            | LayoutNode::Paragraph(_)
            | LayoutNode::Heading(_)
            | LayoutNode::Caption(_)
    )
}

pub fn char_to_byte(text: &str, char_idx: usize) -> usize {
    text.char_indices()
        .nth(char_idx)
        .map_or(text.len(), |(byte_idx, _)| byte_idx)
}

pub fn char_slice(text: &str, start: usize, end: usize) -> &str {
    let b0 = char_to_byte(text, start);
    let b1 = char_to_byte(text, end.max(start));
    &text[b0..b1]
}

pub fn char_slice_from(text: &str, start: usize) -> &str {
    &text[char_to_byte(text, start)..]
}

pub fn common_start_char_len(a: &str, b: &str) -> usize {
    a.chars()
        .zip(b.chars())
        .take_while(|(ca, cb)| ca == cb)
        .count()
}

pub fn common_end_char_len(a: &str, b: &str) -> usize {
    a.chars()
        .rev()
        .zip(b.chars().rev())
        .take_while(|(ca, cb)| ca == cb)
        .count()
}

pub fn first_whitespace_char_index(text: &str) -> Option<usize> {
    text.chars().position(is_pdf_whitespace)
}

pub fn is_bulleted_line_art_paragraph(para: &Paragraph) -> bool {
    para.first_line()
        .is_some_and(|line| line.connected_bullet.is_some())
}

pub fn is_bulleted_paragraph(para: &Paragraph) -> bool {
    let Some(first) = para.first_line() else {
        return false;
    };
    is_labeled_line(first)
}

pub fn bullet_label(para: &Paragraph) -> Option<String> {
    let first = para.first_line()?;
    let text = first.text();
    text.chars().next().map(|ch| ch.to_string())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BulletLabelKind {
    KoreanChapter,
    KoreanArticle,
    KoreanSection,
    KoreanLawArticle,
    KoreanJamo,
    KoreanSyllable,
    KoreanParenSyllable,
    ParenDigits,
    ArabicDot,
    ArabicParen,
    ArabicDunhao,
    ChineseNumeralDunhao,
    ChineseParenNumeral,
    CircledOrSpecial,
    RomanUpperDot,
}

pub fn bullet_label_kind(para: &Paragraph) -> Option<BulletLabelKind> {
    let first = para.first_line()?;
    let text = first.text();
    classify_bullet_label_kind(&text)
}

fn classify_bullet_label_kind(text: &str) -> Option<BulletLabelKind> {
    if let Some(rest) = text.strip_prefix('제') {
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        if digits > 0 {
            let tail = &rest[digits..];
            if tail.starts_with('장') {
                return Some(BulletLabelKind::KoreanChapter);
            }
            if tail.starts_with('조') {
                return Some(BulletLabelKind::KoreanArticle);
            }
            if tail.starts_with('절') {
                return Some(BulletLabelKind::KoreanSection);
            }
        }
    }
    if let Some(rest) = text.strip_prefix("법.제") {
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        if digits > 0 && rest[digits..].starts_with('조') {
            return Some(BulletLabelKind::KoreanLawArticle);
        }
    }
    if is_parenthesized_digits(text) {
        return Some(BulletLabelKind::ParenDigits);
    }
    if let Some(kind) = classify_arabic_or_chinese_label(text) {
        return Some(kind);
    }
    classify_korean_or_symbol_label(text)
}

fn classify_arabic_or_chinese_label(text: &str) -> Option<BulletLabelKind> {
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    if digits > 0 && digits <= 3 {
        let rest = &text[digits..];
        if rest.starts_with(". ") || rest.starts_with(".\t") {
            return Some(BulletLabelKind::ArabicDot);
        }
        if rest.starts_with(") ") || rest.starts_with(")\t") {
            return Some(BulletLabelKind::ArabicParen);
        }
        if rest.starts_with('、') {
            return Some(BulletLabelKind::ArabicDunhao);
        }
    }
    if let Some(rest) = text.strip_prefix('（').or_else(|| text.strip_prefix('(')) {
        let cn_bytes: usize = rest
            .chars()
            .take_while(|&c| CHINESE_NUMERAL_CHARS.contains(c))
            .map(char::len_utf8)
            .sum();
        if cn_bytes > 0 && (rest[cn_bytes..].starts_with('）') || rest[cn_bytes..].starts_with(')'))
        {
            return Some(BulletLabelKind::ChineseParenNumeral);
        }
    }
    let cn_bytes: usize = text
        .chars()
        .take_while(|&c| CHINESE_NUMERAL_CHARS.contains(c))
        .map(char::len_utf8)
        .sum();
    if cn_bytes > 0 && text[cn_bytes..].starts_with('、') {
        return Some(BulletLabelKind::ChineseNumeralDunhao);
    }
    None
}

fn classify_korean_or_symbol_label(text: &str) -> Option<BulletLabelKind> {
    let mut chars = text.chars();
    let first = chars.next()?;
    let second = chars.next();
    if matches!(
        first,
        'ㄱ' | 'ㄴ'
            | 'ㄷ'
            | 'ㄹ'
            | 'ㅁ'
            | 'ㅂ'
            | 'ㅅ'
            | 'ㅇ'
            | 'ㅈ'
            | 'ㅊ'
            | 'ㅋ'
            | 'ㅌ'
            | 'ㅍ'
            | 'ㅎ'
    ) && matches!(second, Some('.' | ')' | ']' | '>'))
    {
        return Some(BulletLabelKind::KoreanJamo);
    }
    if is_korean_syllable_marker(first)
        && (matches!(second, Some(')' | ']' | '>'))
            || (second == Some('.') && chars.next().is_some())
            || (second == Some('-') && chars.next().is_some_and(|c| c.is_ascii_digit())))
    {
        return Some(BulletLabelKind::KoreanSyllable);
    }
    if matches!(first, '(' | '<' | '[' | '{')
        && second.is_some_and(is_korean_syllable_marker)
        && matches!(chars.next(), Some(')' | '>' | ']' | '}'))
    {
        return Some(BulletLabelKind::KoreanParenSyllable);
    }
    let code = first as u32;
    if (0x2160..=0x216B).contains(&code)
        || (0x2170..=0x217B).contains(&code)
        || (0x2460..=0x24E9).contains(&code)
        || (0x24F5..=0x24FE).contains(&code)
        || (0x2776..=0x2793).contains(&code)
        || (0x326E..=0x327B).contains(&code)
        || (0xF081..=0xF08A).contains(&code)
        || (0xF08C..=0xF095).contains(&code)
    {
        return Some(BulletLabelKind::CircledOrSpecial);
    }
    if text.starts_with("I.") {
        return Some(BulletLabelKind::RomanUpperDot);
    }
    None
}

pub fn is_heading_numbering_prefix(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return false;
    }
    if let Some(rest) = trimmed.strip_prefix('第') {
        let num_bytes: usize = rest
            .chars()
            .take_while(|&c| c.is_ascii_digit() || CHINESE_NUMERAL_CHARS.contains(c))
            .map(char::len_utf8)
            .sum();
        if num_bytes > 0 {
            let tail = &rest[num_bytes..];
            if tail.starts_with(['章', '节', '篇', '部', '条', '讲', '编']) {
                return true;
            }
        }
    }
    if is_chinese_list_label(trimmed) {
        return true;
    }
    if has_multilevel_numeric_prefix(trimmed) {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    for kw in ["chapter ", "section ", "appendix ", "part "] {
        if let Some(rest) = lower.strip_prefix(kw)
            && rest
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphanumeric())
        {
            return true;
        }
    }
    false
}

fn has_multilevel_numeric_prefix(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut idx = 0;
    let mut segments = 0usize;
    while idx < bytes.len() {
        let start = idx;
        while idx < bytes.len() && bytes[idx].is_ascii_digit() {
            idx += 1;
        }
        if idx == start || idx - start > 3 {
            return false;
        }
        segments += 1;
        if idx < bytes.len() && bytes[idx] == b'.' {
            idx += 1;
            if idx == bytes.len() || bytes[idx].is_ascii_whitespace() {
                break;
            }
        } else {
            break;
        }
    }
    segments >= 2 && idx < bytes.len() && bytes[idx].is_ascii_whitespace()
}

pub fn escape_markdown_list_item_prefix(text: &str, is_unordered: bool) -> String {
    if !is_unordered {
        return text.to_string();
    }
    let trimmed_start = text.trim_start();
    let leading_len = text.len() - trimmed_start.len();
    let prefix = &text[..leading_len];
    if let Some(escaped) = escape_commonmark_block_marker(trimmed_start) {
        format!("{prefix}{escaped}")
    } else {
        text.to_string()
    }
}

fn escape_commonmark_block_marker(text: &str) -> Option<String> {
    if text.is_empty() {
        return None;
    }
    let hashes = text.bytes().take_while(|&b| b == b'#').count();
    if (1..=6).contains(&hashes) {
        let rest = &text[hashes..];
        if rest.is_empty() || rest.starts_with([' ', '\t']) {
            return Some(format!("\\{text}"));
        }
    }
    let first = text.as_bytes()[0];
    if matches!(first, b'-' | b'+' | b'*') {
        let rest = &text[1..];
        if rest.is_empty() || rest.starts_with([' ', '\t']) {
            return Some(format!("\\{text}"));
        }
    }
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    if (1..=9).contains(&digits) && digits < text.len() {
        let delim = text.as_bytes()[digits];
        if matches!(delim, b'.' | b')') {
            let rest = &text[digits + 1..];
            if rest.is_empty() || rest.starts_with([' ', '\t']) {
                return Some(format!("{}\\{}", &text[..digits], &text[digits..]));
            }
        }
    }
    None
}

pub(crate) fn is_tall_math_delimiter(ch: char) -> bool {
    matches!(
        ch,
        '⎛' | '⎜'
            | '⎝'
            | '⎞'
            | '⎟'
            | '⎠'
            | '⎡'
            | '⎢'
            | '⎣'
            | '⎤'
            | '⎥'
            | '⎦'
            | '⎧'
            | '⎨'
            | '⎩'
            | '⎫'
            | '⎬'
            | '⎭'
    )
}

pub fn alpha_blend_over(fg: Rgba, bg: Rgba) -> Rgba {
    if fg.a == 255 {
        return fg;
    }
    let a = f32::from(fg.a) / 255.0;
    let inv = 1.0 - a;
    let blend = |f: u8, b: u8| (f32::from(f) * a + f32::from(b) * inv).round() as u8;
    Rgba {
        r: blend(fg.r, bg.r),
        g: blend(fg.g, bg.g),
        b: blend(fg.b, bg.b),
        a: 255,
    }
}

pub fn contrast_ratio_over(fg: Rgba, bg: Rgba) -> f32 {
    contrast_ratio(alpha_blend_over(fg, bg), bg)
}

pub fn contrast_ratio(a: Rgba, b: Rgba) -> f32 {
    let l1 = relative_luminance(a);
    let l2 = relative_luminance(b);
    let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
    (hi + 0.05) / (lo + 0.05)
}

fn relative_luminance(color: Rgba) -> f32 {
    let linear = |channel: u8| {
        let s = f32::from(channel) / 255.0;
        if s <= 0.03928 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
}
