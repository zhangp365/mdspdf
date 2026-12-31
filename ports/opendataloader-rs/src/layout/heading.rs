use super::caption;
use super::text_utils::{
    BulletLabelKind, are_close, are_close_eps, bullet_label, bullet_label_kind,
    is_bulleted_line_art_paragraph, is_bulleted_paragraph, is_heading_numbering_prefix,
    is_upper_case_string,
};
use crate::model::{
    BBox, Heading, HeadingLevel, LayoutNode, ListBlock, NodeId, NumberingStyle, Paragraph,
    SemanticLevel, StyledSpan, TextLine, is_pdf_whitespace,
};
use std::collections::{BTreeMap, HashMap};

pub const HEADING_PROBABILITY: f32 = 0.75;
const BULLETED_HEADING_PROBABILITY: f32 = 0.1;
const NUMBERED_HEADING_BONUS: f32 = 0.25;
const HEADING_SIZE_FACTOR: f32 = 1.5;
const HEADING_PROBABILITY_PARAMS: [f32; 10] =
    [0.3, 0.0291, 0.15, 0.27, 0.1, 0.25, 0.2, 0.5, 0.05, 0.1];
const SAME_FONT_PARAMS: [f32; 7] = [0.55, 0.15, 0.55, 0.4, 0.5, 0.15, 0.1];
const DIFF_FONT_PARAMS: [f32; 7] = [0.46, 0.1, 0.4, 0.23, 0.35, 0.1, 0.1];
const FAR_FROM_NEIGHBOR_BOOST: f32 = 0.2;
const WEIGHT_EPS: f32 = 0.05;
const DIFF_FONT_EPS: f32 = 0.08;
const LEVEL_X_GAP_MULTIPLIER: f32 = 0.3;

#[derive(Clone, Debug)]
pub struct ModeWeightStatistics {
    score_min: f64,
    score_max: f64,
    mode_min: f64,
    mode_max: f64,
    counts: HashMap<u64, u64>,
    sorted: Vec<(f64, u64)>,
    higher_scores: Vec<f64>,
    initialized: bool,
}

impl ModeWeightStatistics {
    pub fn new(score_min: f64, score_max: f64, mode_min: f64, mode_max: f64) -> Self {
        Self {
            score_min,
            score_max,
            mode_min,
            mode_max,
            counts: HashMap::new(),
            sorted: Vec::new(),
            higher_scores: Vec::new(),
            initialized: false,
        }
    }

    pub fn add_score(&mut self, score: f64) {
        self.add_weighted_score(score, 1);
    }

    pub fn add_weighted_score(&mut self, score: f64, weight: u64) {
        if weight == 0 {
            return;
        }
        let key = normalize_f64(score).to_bits();
        *self.counts.entry(key).or_insert(0) += weight;
        self.initialized = false;
    }

    pub fn merge(&mut self, other: &Self) {
        for (&bits, &count) in &other.counts {
            *self.counts.entry(bits).or_insert(0) += count;
        }
        self.initialized = false;
    }

    pub fn finalize(&mut self) {
        if self.initialized {
            return;
        }
        self.sort_by_frequency();
        let mode = self.mode();
        self.higher_scores = self
            .sorted
            .iter()
            .map(|&(value, _)| value)
            .filter(|&s| s > mode && s >= self.score_min && s <= self.score_max)
            .collect();
        self.higher_scores.sort_by(f64::total_cmp);
        self.initialized = true;
    }

    pub fn sort_by_frequency(&mut self) {
        self.sorted = self
            .counts
            .iter()
            .map(|(&bits, &count)| (f64::from_bits(bits), count))
            .collect();
        self.sorted
            .sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.total_cmp(&b.0)));
    }

    pub fn mode(&self) -> f64 {
        for &(value, _) in &self.sorted {
            if value >= self.mode_min && value <= self.mode_max {
                return value;
            }
        }
        0.0
    }

    pub fn boost(&mut self, score: f64) -> f64 {
        self.finalize();
        self.boost_readonly(score)
    }

    pub fn boost_readonly(&self, score: f64) -> f64 {
        let n = self.higher_scores.len();
        if n == 0 {
            return 0.0;
        }
        let normalized = normalize_f64(score);
        for (i, &val) in self.higher_scores.iter().enumerate() {
            if val.to_bits() == normalized.to_bits() {
                return (i + 1) as f64 / n as f64;
            }
        }
        0.0
    }
}

fn normalize_f64(value: f64) -> f64 {
    if value == 0.0 { 0.0 } else { value }
}

#[derive(Clone, Debug)]
pub struct TextNodeStatisticsConfig {
    pub font_size_dominant_min: f64,
    pub font_size_dominant_max: f64,
    pub font_size_heading_min: f64,
    pub font_size_heading_max: f64,
    pub font_size_rarity_boost: f64,
    pub font_weight_dominant_min: f64,
    pub font_weight_dominant_max: f64,
    pub font_weight_heading_min: f64,
    pub font_weight_heading_max: f64,
    pub font_weight_rarity_boost: f64,
}

impl Default for TextNodeStatisticsConfig {
    fn default() -> Self {
        Self {
            font_size_dominant_min: 6.0,
            font_size_dominant_max: 24.0,
            font_size_heading_min: 6.0,
            font_size_heading_max: 144.0,
            font_size_rarity_boost: 0.5,
            font_weight_dominant_min: 395.0,
            font_weight_dominant_max: 405.0,
            font_weight_heading_min: 400.0,
            font_weight_heading_max: 900.0,
            font_weight_rarity_boost: 0.3,
        }
    }
}

#[derive(Clone, Debug)]
pub struct TextNodeStatistics {
    font_size_stats: ModeWeightStatistics,
    font_weight_stats: ModeWeightStatistics,
    config: TextNodeStatisticsConfig,
}

impl Default for TextNodeStatistics {
    fn default() -> Self {
        Self::new(TextNodeStatisticsConfig::default())
    }
}

impl TextNodeStatistics {
    pub fn new(config: TextNodeStatisticsConfig) -> Self {
        let font_size_stats = ModeWeightStatistics::new(
            config.font_size_heading_min,
            config.font_size_heading_max,
            config.font_size_dominant_min,
            config.font_size_dominant_max,
        );
        let font_weight_stats = ModeWeightStatistics::new(
            config.font_weight_heading_min,
            config.font_weight_heading_max,
            config.font_weight_dominant_min,
            config.font_weight_dominant_max,
        );
        Self {
            font_size_stats,
            font_weight_stats,
            config,
        }
    }

    pub fn add_metrics(&mut self, font_size: f64, font_weight: f64) {
        self.add_weighted_metrics(font_size, font_weight, 1);
    }

    pub fn add_weighted_metrics(&mut self, font_size: f64, font_weight: f64, weight: u64) {
        self.font_size_stats.add_weighted_score(font_size, weight);
        self.font_weight_stats
            .add_weighted_score(font_weight, weight);
    }

    pub fn add_lines(&mut self, lines: &[TextLine]) {
        for line in lines {
            for span in &line.spans {
                let weight = span_non_whitespace_chars(span);
                if weight > 0 {
                    self.add_weighted_metrics(
                        f64::from(span.font_size.0),
                        f64::from(span.font_weight),
                        weight,
                    );
                }
            }
        }
    }

    pub fn add_paragraph(&mut self, para: &Paragraph) {
        self.add_lines(&para.lines);
    }

    pub fn merge(&mut self, other: &Self) {
        self.font_size_stats.merge(&other.font_size_stats);
        self.font_weight_stats.merge(&other.font_weight_stats);
    }

    pub fn finalize(&mut self) {
        self.font_size_stats.finalize();
        self.font_weight_stats.finalize();
    }

    pub fn font_size_rarity_boost(&mut self, font_size: f64) -> f64 {
        self.font_size_stats.boost(font_size) * self.config.font_size_rarity_boost
    }

    pub fn font_weight_rarity_boost(&mut self, font_weight: f64) -> f64 {
        self.font_weight_stats.boost(font_weight) * self.config.font_weight_rarity_boost
    }

    pub fn font_size_rarity_boost_readonly(&self, font_size: f64) -> f64 {
        self.font_size_stats.boost_readonly(font_size) * self.config.font_size_rarity_boost
    }

    pub fn font_weight_rarity_boost_readonly(&self, font_weight: f64) -> f64 {
        self.font_weight_stats.boost_readonly(font_weight) * self.config.font_weight_rarity_boost
    }

    pub fn dominant_font_size(&self) -> f64 {
        self.font_size_stats.mode()
    }
}

fn span_non_whitespace_chars(span: &StyledSpan) -> u64 {
    span.text
        .chars()
        .filter(|&ch| !is_pdf_whitespace(ch))
        .count() as u64
}

pub fn collect_page_statistics(contents: &[LayoutNode]) -> TextNodeStatistics {
    let mut stats = TextNodeStatistics::default();
    let mut non_table_chars = 0u64;
    collect_node_statistics(contents, &mut stats, &mut non_table_chars);
    if non_table_chars < 160 {
        collect_table_statistics(contents, &mut stats);
    }
    stats
}

fn collect_node_statistics(
    nodes: &[LayoutNode],
    stats: &mut TextNodeStatistics,
    non_table_chars: &mut u64,
) {
    for node in nodes {
        match node {
            LayoutNode::TextLine(line) => {
                *non_table_chars += lines_non_ws_chars(std::slice::from_ref(line));
                stats.add_lines(std::slice::from_ref(line));
            }
            LayoutNode::Paragraph(para) if !para.is_code_block => {
                *non_table_chars += lines_non_ws_chars(&para.lines);
                stats.add_lines(&para.lines);
            }
            LayoutNode::Heading(heading) => {
                *non_table_chars += lines_non_ws_chars(&heading.paragraph.lines);
                stats.add_lines(&heading.paragraph.lines);
            }
            // Figure caption typography describes the visual, not the body or
            // section headings. In particular, numbered bold captions must not
            // make an actual section heading appear ordinary.
            LayoutNode::Caption(_) => {}
            LayoutNode::List(list) => {
                for item in &list.items {
                    *non_table_chars += lines_non_ws_chars(&item.lines);
                    stats.add_lines(&item.lines);
                    collect_node_statistics(&item.contents, stats, non_table_chars);
                }
            }
            _ => {}
        }
    }
}

fn collect_table_statistics(nodes: &[LayoutNode], stats: &mut TextNodeStatistics) {
    let mut dummy = 0u64;
    for node in nodes {
        if let LayoutNode::Table(table) = node {
            for cell in &table.cells {
                collect_node_statistics(&cell.contents, stats, &mut dummy);
            }
        }
    }
}

fn lines_non_ws_chars(lines: &[TextLine]) -> u64 {
    lines
        .iter()
        .flat_map(|l| l.spans.iter())
        .map(span_non_whitespace_chars)
        .sum()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CandidateSource {
    Paragraph(usize),
    Heading(usize),
    ListFirstItem(usize),
}

struct HeadingCandidate {
    source: CandidateSource,
    paragraph: Paragraph,
    is_heading: bool,
}

pub fn process_headings(contents: &mut Vec<LayoutNode>, is_table_cell: bool) {
    let mut stats = collect_page_statistics(contents);
    stats.finalize();
    process_headings_with_stats(contents, &stats, is_table_cell);
}

pub fn process_headings_with_stats(
    contents: &mut Vec<LayoutNode>,
    stats: &TextNodeStatistics,
    is_table_cell: bool,
) {
    let mut candidates = collect_candidates(contents);
    if is_table_cell && candidates.len() < 2 {
        return;
    }
    let mut promote_paragraphs = Vec::new();
    let mut disassemble_lists = Vec::new();
    for idx in 0..candidates.len() {
        if candidates[idx].is_heading {
            continue;
        }
        let prev = idx
            .checked_sub(1)
            .map(|i| (&candidates[i].paragraph, candidates[i].is_heading));
        let next = (idx + 1 < candidates.len()).then(|| &candidates[idx + 1].paragraph);
        let para = &candidates[idx].paragraph;
        if is_caption_like_paragraph(para)
            || is_non_heading_artifact(para)
            || para.lines.iter().any(|line| {
                line.rotation.0.rem_euclid(180.0) > 10.0
                    && line.rotation.0.rem_euclid(180.0) < 170.0
            })
            || is_cjk_narrative_sentence(para, stats)
            || (!should_add_numbered_heading_bonus(para)
                && is_narrative_prose_not_heading(para, stats))
        {
            continue;
        }
        let explicit_ieee = is_ieee_roman_section_heading(para, stats)
            || is_ieee_letter_subsection_heading(para, next, stats);
        let mut prob = heading_probability(para, prev, next);
        prob += stats.font_size_rarity_boost_readonly(f64::from(para.font_size().0)) as f32;
        prob += stats.font_weight_rarity_boost_readonly(f64::from(para.font_weight())) as f32;
        if is_bulleted_paragraph(para) {
            prob += BULLETED_HEADING_PROBABILITY;
        }
        if should_add_numbered_heading_bonus(para) {
            prob += NUMBERED_HEADING_BONUS;
        }
        if explicit_ieee || prob > HEADING_PROBABILITY {
            candidates[idx].is_heading = true;
            match candidates[idx].source {
                CandidateSource::Paragraph(content_idx) => promote_paragraphs.push(content_idx),
                CandidateSource::ListFirstItem(content_idx) => disassemble_lists.push(content_idx),
                CandidateSource::Heading(_) => {}
            }
        }
    }
    apply_heading_promotions(contents, &promote_paragraphs, &disassemble_lists);
}

fn collect_candidates(contents: &[LayoutNode]) -> Vec<HeadingCandidate> {
    let mut candidates = Vec::new();
    for (idx, node) in contents.iter().enumerate() {
        match node {
            LayoutNode::Paragraph(para) if !para.is_space_only() && !para.is_code_block => {
                candidates.push(HeadingCandidate {
                    source: CandidateSource::Paragraph(idx),
                    paragraph: para.clone(),
                    is_heading: false,
                });
            }
            LayoutNode::Heading(heading) if !heading.paragraph.is_space_only() => {
                candidates.push(HeadingCandidate {
                    source: CandidateSource::Heading(idx),
                    paragraph: heading.paragraph.clone(),
                    is_heading: true,
                });
            }
            LayoutNode::List(list) => {
                if let Some(first) = list.first_item().and_then(|item| item.as_paragraph()) {
                    candidates.push(HeadingCandidate {
                        source: CandidateSource::ListFirstItem(idx),
                        paragraph: first,
                        is_heading: false,
                    });
                }
            }
            _ => {}
        }
    }
    candidates
}

fn is_caption_like_paragraph(para: &Paragraph) -> bool {
    caption::caption_content_probability(para, false) > 0.0
        || caption::caption_content_probability(para, true) > 0.0
}

fn is_non_heading_artifact(para: &Paragraph) -> bool {
    if para.lines.iter().any(super::paragraph::is_toc_entry_line) {
        return true;
    }
    let text = para.text();
    let trimmed = text.trim();
    if trimmed.is_empty() || !trimmed.chars().any(char::is_alphanumeric) {
        return true;
    }
    if trimmed.contains(".....")
        || trimmed.contains(". . . .")
        || trimmed.chars().any(char::is_control)
        || trimmed.contains('\u{FFFD}')
        || caption::is_source_or_note_line(trimmed)
        || is_callout_label(trimmed)
        || is_subfigure_caption_prefix(trimmed)
        || is_single_scripted_symbol(para, trimmed)
        || is_scripted_formula_fragment(para, trimmed)
        || is_condition_note_line(trimmed)
        || is_theorem_statement_prose(trimmed)
        || is_inline_bold_lead_with_prose(para, trimmed)
    {
        return true;
    }
    if trimmed.contains('@')
        && trimmed
            .split_whitespace()
            .any(|w| w.contains('@') && w.contains('.'))
    {
        return true;
    }
    if !is_heading_numbering_prefix(trimmed) && looks_like_formula_fragment(trimmed) {
        return true;
    }
    false
}

fn is_callout_label(trimmed: &str) -> bool {
    let clean = trimmed.trim_end_matches(':').trim();
    matches!(
        clean.to_ascii_uppercase().as_str(),
        "NOTE" | "NOTES" | "CAUTION" | "WARNING" | "IMPORTANT" | "NOTICE" | "TIP" | "LEGEND"
    )
}

fn is_single_scripted_symbol(para: &Paragraph, trimmed: &str) -> bool {
    if para.lines.len() != 1 || trimmed.chars().count() > 5 || trimmed.contains(' ') {
        return false;
    }
    let has_script = para.lines[0].spans.iter().any(|s| {
        matches!(
            s.format,
            crate::model::TextFormat::Subscript | crate::model::TextFormat::Superscript
        )
    });
    has_script && trimmed.chars().all(|c| c.is_alphanumeric() || c == '_')
}

fn is_condition_note_line(trimmed: &str) -> bool {
    let lower = trimmed.to_ascii_lowercase();
    if lower.contains("unless otherwise noted")
        || lower.starts_with("typical values are specified")
        || lower.starts_with("all comments are subject to")
        || lower.starts_with("preprint. under review")
    {
        return true;
    }
    let starts_cond = lower.starts_with("at ")
        || lower.starts_with("atta=")
        || lower.starts_with("for ")
        || lower.starts_with("where ");
    starts_cond && (trimmed.contains('=') || trimmed.contains('±') || trimmed.contains("°C"))
}

fn is_scripted_formula_fragment(para: &Paragraph, trimmed: &str) -> bool {
    if is_heading_numbering_prefix(trimmed) {
        return false;
    }
    let has_script = para.lines.iter().any(|l| {
        l.spans.iter().any(|s| {
            matches!(
                s.format,
                crate::model::TextFormat::Subscript | crate::model::TextFormat::Superscript
            )
        })
    });
    if !has_script {
        return false;
    }
    let starts_with_script = para
        .first_non_space_line()
        .and_then(|l| l.spans.iter().find(|s| !s.is_whitespace_only()))
        .is_some_and(|s| {
            matches!(
                s.format,
                crate::model::TextFormat::Subscript | crate::model::TextFormat::Superscript
            )
        });
    let has_math_sym = trimmed.contains(['=', '+', '−', '⊆', '⊂', '∈', '∑', '∫', '∏', '⋆', '∗']);
    let short_ended = trimmed.ends_with('.') && trimmed.chars().count() <= 45;
    let short_non_word = trimmed.chars().filter(|c| !c.is_whitespace()).count() <= 12
        && !trimmed.split_whitespace().any(|w| {
            let clean = w.trim_matches(|c: char| !c.is_alphabetic());
            clean.chars().count() >= 4 && clean.chars().all(|c| c.is_ascii_lowercase())
        });
    starts_with_script
        || short_ended
        || short_non_word
        || (has_math_sym && trimmed.chars().count() <= 95)
}

fn is_theorem_statement_prose(trimmed: &str) -> bool {
    let lower = trimmed.to_ascii_lowercase();
    let is_thm = [
        "lemma ",
        "theorem ",
        "proposition ",
        "corollary ",
        "remark ",
    ]
    .iter()
    .any(|p| lower.starts_with(p));
    is_thm && trimmed.chars().count() > 45 && trimmed.contains(". ")
}

fn is_inline_bold_lead_with_prose(para: &Paragraph, trimmed: &str) -> bool {
    if trimmed.chars().count() < 55 {
        return false;
    }
    let mut bold_chars = 0usize;
    let mut non_bold_tail = 0usize;
    let mut saw_non_bold_after_bold = false;
    for span in para.lines.iter().flat_map(|l| l.spans.iter()) {
        if span.is_whitespace_only() {
            continue;
        }
        let n = span.text.chars().filter(|c| !c.is_whitespace()).count();
        if !saw_non_bold_after_bold && span.is_bold {
            bold_chars += n;
        } else if bold_chars >= 8 {
            saw_non_bold_after_bold = true;
            non_bold_tail += n;
        } else {
            return false;
        }
    }
    bold_chars >= 8 && non_bold_tail >= 18
}

fn is_subfigure_caption_prefix(trimmed: &str) -> bool {
    let bytes = trimmed.as_bytes();
    bytes.len() >= 4
        && bytes[0] == b'('
        && bytes[1].is_ascii_lowercase()
        && bytes[2] == b')'
        && bytes[3].is_ascii_whitespace()
}

fn looks_like_formula_fragment(trimmed: &str) -> bool {
    let has_rel = trimmed.contains([
        '=', '<', '>', '≤', '≥', '≠', '≈', '≡', '∈', '⊆', '⊂', '⊇', '⊃', '∑', '∫', '∏', '→', '⇒',
        '⇔',
    ]);
    if !has_rel {
        return false;
    }
    let non_ws = trimmed
        .chars()
        .filter(|c| !c.is_whitespace())
        .count()
        .max(1);
    let math_ops = trimmed
        .chars()
        .filter(|c| {
            matches!(
                c,
                '=' | '<'
                    | '>'
                    | '|'
                    | '+'
                    | '-'
                    | '−'
                    | '×'
                    | '÷'
                    | '·'
                    | '⋅'
                    | '/'
                    | '('
                    | ')'
                    | '['
                    | ']'
                    | '≤'
                    | '≥'
                    | '≠'
                    | '≈'
                    | '≡'
                    | '∈'
                    | '∑'
                    | '∫'
                    | '∏'
                    | 'Ω'
                    | 'µ'
                    | 'μ'
                    | '±'
                    | '°'
            )
        })
        .count();
    math_ops * 5 >= non_ws
        || trimmed.chars().count() <= 24
        || (trimmed.contains(" = ") && trimmed.contains(['×', '÷', '≤', '≥', '±']))
}

fn is_cjk_narrative_sentence(para: &Paragraph, stats: &TextNodeStatistics) -> bool {
    let text = para.text();
    let trimmed = text.trim();
    if is_heading_numbering_prefix(trimmed) || detect_heading_number_info(trimmed).is_some() {
        return false;
    }
    let cjk_count = trimmed
        .chars()
        .filter(|&c| matches!(c as u32, 0x4E00..=0x9FFF | 0x3400..=0x4DBF | 0xF900..=0xFAFF))
        .count();
    if trimmed.ends_with(['。', '！', '？', '；']) && cjk_count >= 6 {
        return true;
    }
    let dominant = stats.dominant_font_size() as f32;
    let not_larger = dominant <= 0.0 || para.font_size().0 < dominant * 1.15;
    not_larger && cjk_count >= 22 && trimmed.contains(['，', '、'])
}

fn is_ieee_roman_section_heading(para: &Paragraph, stats: &TextNodeStatistics) -> bool {
    if para.lines.len() != 1 {
        return false;
    }
    let text = para.text();
    let trimmed = text.trim();
    let len = trimmed.chars().count();
    if !(5..=80).contains(&len) || trimmed.ends_with(['.', ',', ';', ':']) {
        return false;
    }
    let dominant = stats.dominant_font_size() as f32;
    if dominant > 0.0 && para.font_size().0 < dominant * 0.72 {
        return false;
    }
    parse_ieee_roman_prefix(trimmed).is_some_and(|rest| {
        let upper = rest.chars().filter(|c| c.is_ascii_uppercase()).count();
        let lower = rest.chars().filter(|c| c.is_ascii_lowercase()).count();
        upper >= 3 && lower == 0
    })
}

fn is_ieee_letter_subsection_heading(
    para: &Paragraph,
    next: Option<&Paragraph>,
    stats: &TextNodeStatistics,
) -> bool {
    if para.lines.len() != 1 {
        return false;
    }
    let text = para.text();
    let trimmed = text.trim();
    let len = trimmed.chars().count();
    if !(5..=90).contains(&len) || trimmed.ends_with(['.', ',', ';', ':']) {
        return false;
    }
    let Some(rest) = parse_ieee_letter_prefix(trimmed) else {
        return false;
    };
    let all_italic = para.lines[0]
        .spans
        .iter()
        .filter(|s| !s.is_whitespace_only())
        .all(|s| s.is_italic);
    let dominant = stats.dominant_font_size() as f32;
    let body_sized = dominant <= 0.0 || para.font_size().0 >= dominant * 0.85;
    let followed_by_body = next.is_some_and(|n| {
        n.lines.first().is_some_and(|l| {
            l.spans
                .iter()
                .any(|s| !s.is_whitespace_only() && !s.is_italic)
        })
    });
    all_italic
        && body_sized
        && followed_by_body
        && rest.chars().next().is_some_and(|c| c.is_ascii_uppercase())
}

fn parse_ieee_roman_prefix(trimmed: &str) -> Option<&str> {
    let (prefix, rest) = trimmed.split_once(char::is_whitespace)?;
    let roman = prefix.strip_suffix('.')?;
    let valid = matches!(
        roman,
        "I" | "II" | "III" | "IV" | "V" | "VI" | "VII" | "VIII" | "IX" | "X" | "XI" | "XII"
    );
    valid.then(|| rest.trim_start())
}

fn parse_ieee_letter_prefix(trimmed: &str) -> Option<&str> {
    let (prefix, rest) = trimmed.split_once(char::is_whitespace)?;
    let bytes = prefix.as_bytes();
    (bytes.len() == 2 && bytes[0].is_ascii_uppercase() && bytes[1] == b'.')
        .then(|| rest.trim_start())
}

fn is_narrative_prose_not_heading(para: &Paragraph, stats: &TextNodeStatistics) -> bool {
    let text = para.text();
    let trimmed = text.trim();
    if !super::features::is_body_prose(trimmed) {
        return false;
    }
    let ends_sentence = trimmed.ends_with(['.', '。', ';', '；', '!', '！']);
    let stripped_numbered = strip_heading_number_prefix(trimmed);
    let dominant = stats.dominant_font_size() as f32;
    let is_larger_title_font = dominant > 0.0 && para.font_size().0 >= dominant * 1.15;
    let is_emphasized =
        para.font_weight() >= 600.0 || (dominant > 0.0 && para.font_size().0 >= dominant * 1.05);
    if para.lines.len() <= 2
        && !ends_sentence
        && (is_heading_numbering_prefix(trimmed)
            || (stripped_numbered.is_some() && is_emphasized && trimmed.chars().count() < 110))
    {
        return false;
    }
    let body_part = stripped_numbered.unwrap_or(trimmed);
    let has_sentence_punct = ends_sentence || body_part.contains(". ") || body_part.contains('。');
    if para.lines.len() >= 3 {
        return !is_larger_title_font || has_sentence_punct;
    }
    if has_sentence_punct {
        return !is_larger_title_font || trimmed.chars().count() >= 110;
    }
    !is_larger_title_font && para.font_weight() < 600.0 && trimmed.chars().count() >= 90
}

fn strip_heading_number_prefix(trimmed: &str) -> Option<&str> {
    if let Some((prefix, rest)) = trimmed.split_once(char::is_whitespace)
        && (is_heading_numbering_prefix(&format!("{prefix} A"))
            || parse_dotted_numeric_heading(trimmed).is_some())
    {
        return Some(rest.trim_start());
    }
    None
}

fn should_add_numbered_heading_bonus(para: &Paragraph) -> bool {
    if para.lines.len() > 2 {
        return false;
    }
    let text = para.text();
    let trimmed = text.trim();
    if trimmed.chars().count() > 45 || trimmed.ends_with(['。', '.', '；', ';']) {
        return false;
    }
    is_heading_numbering_prefix(trimmed)
}

fn apply_heading_promotions(
    contents: &mut Vec<LayoutNode>,
    promote_paragraphs: &[usize],
    disassemble_lists: &[usize],
) {
    let mut promote_mask = vec![false; contents.len()];
    for &idx in promote_paragraphs {
        promote_mask[idx] = true;
    }
    let mut disassemble_mask = vec![false; contents.len()];
    for &idx in disassemble_lists {
        if let LayoutNode::List(list) = &contents[idx]
            && !is_not_headings(list)
        {
            disassemble_mask[idx] = true;
        }
    }
    let old = std::mem::take(contents);
    for (idx, node) in old.into_iter().enumerate() {
        if promote_mask[idx]
            && let LayoutNode::Paragraph(mut para) = node
        {
            normalize_heading_tracking(&mut para);
            contents.push(LayoutNode::Heading(Heading::from_paragraph(
                para,
                HeadingLevel::new(1).unwrap(),
            )));
            continue;
        }
        if disassemble_mask[idx]
            && let LayoutNode::List(list) = node
        {
            disassemble_list_into_headings(list, contents);
            continue;
        }
        contents.push(node);
    }
}

fn normalize_heading_tracking(para: &mut Paragraph) {
    for line in &mut para.lines {
        let letters: Vec<usize> = line
            .spans
            .iter()
            .enumerate()
            .filter_map(|(index, span)| {
                (span.text.len() == 1 && span.text.bytes().all(|b| b.is_ascii_uppercase()))
                    .then_some(index)
            })
            .collect();
        if letters.len() < 4 {
            continue;
        }
        let adjacent = |left: usize, right: usize| {
            line.spans[left + 1..right]
                .iter()
                .all(|span| span.is_whitespace_only())
        };
        let mut gaps: Vec<f32> = letters
            .windows(2)
            .filter(|pair| adjacent(pair[0], pair[1]))
            .map(|pair| line.spans[pair[1]].bbox.left.0 - line.spans[pair[0]].bbox.right.0)
            .filter(|gap| *gap > 0.0)
            .collect();
        if gaps.len() < 3 {
            continue;
        }
        gaps.sort_by(f32::total_cmp);
        let threshold = gaps[gaps.len() / 2] * 1.7;
        let mut remove = vec![false; line.spans.len()];
        for pair in letters.windows(2) {
            let (left, right) = (pair[0], pair[1]);
            let gap = line.spans[right].bbox.left.0 - line.spans[left].bbox.right.0;
            if !adjacent(left, right) || gap > threshold {
                continue;
            }
            remove[left + 1..right].fill(true);
        }
        let mut index = 0;
        line.spans.retain(|_| {
            let keep = !remove[index];
            index += 1;
            keep
        });
    }
    for span in para.lines.iter_mut().flat_map(|line| &mut line.spans) {
        let mut tokens = span.text.split_whitespace();
        let mut count = 0;
        if !tokens.all(|word| {
            count += 1;
            word.len() == 1 && word.bytes().all(|b| b.is_ascii_uppercase())
        }) || count < 3
        {
            continue;
        }
        let keep: Vec<bool> = span.text.chars().map(|ch| !ch.is_whitespace()).collect();
        if span.symbol_ends.len() == keep.len() {
            let mut i = 0;
            span.symbol_ends.retain(|_| {
                let yes = keep[i];
                i += 1;
                yes
            });
        } else {
            span.symbol_ends.clear();
        }
        if span.glyph_boxes.len() == keep.len() {
            let mut i = 0;
            span.glyph_boxes.retain(|_| {
                let yes = keep[i];
                i += 1;
                yes
            });
        } else {
            span.glyph_boxes.clear();
        }
        span.text.retain(|ch| !ch.is_whitespace());
    }
}

fn is_not_headings(list: &ListBlock) -> bool {
    if list.items.is_empty() {
        return true;
    }
    if is_styled_dotted_section_list(list) {
        return false;
    }
    for item in &list.items[..list.items.len() - 1] {
        if item.contents.is_empty() {
            return true;
        }
        if item
            .contents
            .iter()
            .all(|child| matches!(child, LayoutNode::LineArt(_)))
        {
            return true;
        }
    }
    false
}

fn is_styled_dotted_section_list(list: &ListBlock) -> bool {
    list.items.iter().all(|item| {
        let Some(para) = item.as_paragraph() else {
            return false;
        };
        let text = para.text();
        let trimmed = text.trim();
        let char_len = trimmed.chars().count();
        (5..=90).contains(&char_len)
            && !trimmed.ends_with(['.', '。', ';', '；'])
            && !trimmed.contains(".....")
            && para.font_weight() >= 600.0
            && parse_dotted_numeric_heading(trimmed).is_some_and(|info| info.rank >= 2)
    })
}

fn disassemble_list_into_headings(list: ListBlock, out: &mut Vec<LayoutNode>) {
    for item in list.items {
        if let Some(para) = item.as_paragraph() {
            if is_non_heading_artifact(&para) {
                out.push(LayoutNode::Paragraph(para));
            } else {
                out.push(LayoutNode::Heading(Heading::from_paragraph(
                    para,
                    HeadingLevel::new(1).unwrap(),
                )));
            }
        }
        out.extend(item.contents);
    }
}

pub fn heading_probability(
    node: &Paragraph,
    prev: Option<(&Paragraph, bool)>,
    next: Option<&Paragraph>,
) -> f32 {
    let prob = match prev {
        Some((_, true)) => {
            if next.is_none() {
                return 0.0;
            }
            neighbor_heading_probability(node, next, true)
        }
        Some((prev_para, false)) => neighbor_heading_probability(node, Some(prev_para), false)
            .min(neighbor_heading_probability(node, next, true)),
        None => neighbor_heading_probability(node, None, false)
            .min(neighbor_heading_probability(node, next, true)),
    };
    let lines_factor = lines_number_heading_probability(node);
    (prob * lines_factor).clamp(0.0, 1.0)
}

fn neighbor_heading_probability(
    node: &Paragraph,
    neighbor: Option<&Paragraph>,
    is_next: bool,
) -> f32 {
    let Some(other) = neighbor else {
        return 1.0;
    };
    if is_next && node.bbox.top.0 < other.bbox.top.0 {
        return 0.0;
    }
    let same_font = !node.font_name().is_empty() && node.font_name() == other.font_name();
    let (params, font_eps) = if same_font {
        (&SAME_FONT_PARAMS, WEIGHT_EPS)
    } else {
        (&DIFF_FONT_PARAMS, DIFF_FONT_EPS)
    };
    let mut prob = compare_font_metrics(node, other, params, WEIGHT_EPS, font_eps);
    if node.fill_color() != other.fill_color() {
        prob += HEADING_PROBABILITY_PARAMS[4];
    }
    let node_upper = is_upper_case_string(&node.text());
    let other_upper = is_upper_case_string(&other.text());
    if node_upper && !other_upper {
        prob += HEADING_PROBABILITY_PARAMS[5];
    } else if !node_upper && other_upper {
        prob -= HEADING_PROBABILITY_PARAMS[6];
    }
    if node.bbox.vertical_gap(other.bbox) >= node.bbox.height().0 * 0.5 {
        prob += FAR_FROM_NEIGHBOR_BOOST;
    }
    prob
}

fn compare_font_metrics(
    node: &Paragraph,
    other: &Paragraph,
    params: &[f32; 7],
    weight_eps: f32,
    font_eps: f32,
) -> f32 {
    let mut prob = 0.0;
    let w1 = node.font_weight();
    let w2 = other.font_weight();
    if w1 > w2 + weight_eps {
        prob += params[0];
    } else if w2 > w1 + weight_eps {
        prob -= params[1];
    }
    let s1 = node.font_size().0;
    let s2 = other.font_size().0;
    let m1 = node.max_font_size().0;
    let m2 = other.max_font_size().0;
    if s1 > m2 + font_eps {
        prob += params[2];
    } else if s2 > m1 + font_eps {
        prob -= params[3];
    } else if s1 > s2 + font_eps {
        prob += params[4];
    } else if s2 > s1 + font_eps {
        prob -= params[5];
    }
    if s1 > HEADING_SIZE_FACTOR * s2 + font_eps {
        prob += params[6];
    }
    prob
}

fn lines_number_heading_probability(node: &Paragraph) -> f32 {
    let extra = node.lines.len().saturating_sub(1) as f32;
    (1.0 - HEADING_PROBABILITY_PARAMS[1] * extra * extra).max(0.0)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct VisualStyleKey {
    neg_max_font_size: i64,
    neg_font_weight: i64,
}

impl VisualStyleKey {
    fn from_heading(heading: &Heading) -> Self {
        let max_size = (f64::from(heading.paragraph.max_font_size().0) * 100.0).round() as i64;
        let weight = (f64::from(heading.paragraph.font_weight()) * 100.0).round() as i64;
        Self {
            neg_max_font_size: -max_size,
            neg_font_weight: -weight,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum NumberingFamily {
    DottedNumeric,
    ChineseHierarchy,
    EnglishNamed,
    RomanSection,
}

#[derive(Clone, Debug)]
struct HeadingNumberInfo {
    family: NumberingFamily,
    rank: u8,
    numeric_prefix: Vec<u32>,
}

fn detect_heading_number_info(text: &str) -> Option<HeadingNumberInfo> {
    let trimmed = text.trim();
    if let Some(info) = parse_dotted_numeric_heading(trimmed) {
        return Some(info);
    }
    if let Some(rank) = parse_chinese_heading_depth(trimmed) {
        return Some(HeadingNumberInfo {
            family: NumberingFamily::ChineseHierarchy,
            rank,
            numeric_prefix: Vec::new(),
        });
    }
    if parse_ieee_roman_prefix(trimmed).is_some() {
        return Some(HeadingNumberInfo {
            family: NumberingFamily::RomanSection,
            rank: 1,
            numeric_prefix: Vec::new(),
        });
    }
    if parse_ieee_letter_prefix(trimmed).is_some() {
        return Some(HeadingNumberInfo {
            family: NumberingFamily::RomanSection,
            rank: 2,
            numeric_prefix: Vec::new(),
        });
    }
    parse_named_english_heading_depth(trimmed).map(|rank| HeadingNumberInfo {
        family: NumberingFamily::EnglishNamed,
        rank,
        numeric_prefix: Vec::new(),
    })
}

fn parse_dotted_numeric_heading(trimmed: &str) -> Option<HeadingNumberInfo> {
    let first_byte = trimmed.as_bytes().first().copied()?;
    if !first_byte.is_ascii_digit() {
        return None;
    }
    let mut parts = Vec::new();
    let mut rest = trimmed;
    loop {
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 || digits > 3 {
            return None;
        }
        let val = rest[..digits].parse::<u32>().ok()?;
        parts.push(val);
        rest = &rest[digits..];
        if let Some(after_dot) = rest.strip_prefix('.') {
            if after_dot.as_bytes().first().is_some_and(u8::is_ascii_digit) {
                rest = after_dot;
                continue;
            }
            rest = after_dot;
            break;
        }
        break;
    }
    let separated = rest.starts_with(char::is_whitespace) || rest.starts_with('、');
    if !separated {
        return None;
    }
    let rank = parts.len().clamp(1, 6) as u8;
    Some(HeadingNumberInfo {
        family: NumberingFamily::DottedNumeric,
        rank,
        numeric_prefix: parts,
    })
}

fn parse_chinese_heading_depth(trimmed: &str) -> Option<u8> {
    const CN_NUMS: &str = "一二三四五六七八九十百千万零〇0123456789";
    if let Some(rest) = trimmed.strip_prefix("附录") {
        let rest = rest.trim_start();
        let num_bytes: usize = rest
            .chars()
            .take_while(|&c| CN_NUMS.contains(c))
            .map(char::len_utf8)
            .sum();
        if num_bytes > 0 {
            return Some(1);
        }
    }
    if let Some(rest) = trimmed.strip_prefix('第') {
        let num_bytes: usize = rest
            .chars()
            .take_while(|&c| CN_NUMS.contains(c))
            .map(char::len_utf8)
            .sum();
        if num_bytes > 0 {
            let tail = &rest[num_bytes..];
            if tail.starts_with(['编', '篇', '章', '部']) {
                return Some(1);
            }
            if tail.starts_with(['节', '条', '款']) {
                return Some(2);
            }
        }
    }
    if let Some(rest) = trimmed
        .strip_prefix('（')
        .or_else(|| trimmed.strip_prefix('('))
    {
        let num_bytes: usize = rest
            .chars()
            .take_while(|&c| "一二三四五六七八九十百千万零〇".contains(c))
            .map(char::len_utf8)
            .sum();
        if num_bytes > 0 && rest[num_bytes..].starts_with(['）', ')']) {
            return Some(3);
        }
    }
    let num_bytes: usize = trimmed
        .chars()
        .take_while(|&c| "一二三四五六七八九十百千万零〇".contains(c))
        .map(char::len_utf8)
        .sum();
    if num_bytes > 0 && trimmed[num_bytes..].starts_with('、') {
        return Some(2);
    }
    None
}

fn parse_named_english_heading_depth(trimmed: &str) -> Option<u8> {
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("chapter ") || lower.starts_with("part ") || lower.starts_with("appendix ")
    {
        return Some(1);
    }
    if lower.starts_with("section ") {
        return Some(2);
    }
    None
}

#[derive(Default)]
struct HeadingLevelPlan {
    visual_ranks: BTreeMap<VisualStyleKey, u8>,
    family_ranks: HashMap<(VisualStyleKey, NumberingFamily), Vec<u8>>,
}

impl HeadingLevelPlan {
    fn observe(&mut self, heading: &Heading) {
        let style = VisualStyleKey::from_heading(heading);
        self.visual_ranks.entry(style).or_insert(1);
        let text = heading.paragraph.text();
        if let Some(info) = detect_heading_number_info(&text) {
            self.family_ranks
                .entry((style, info.family))
                .or_default()
                .push(info.rank);
        }
    }

    fn finalize(&mut self) {
        let mut rank = 1u8;
        for value in self.visual_ranks.values_mut() {
            *value = rank.min(6);
            rank = rank.saturating_add(1);
        }
        for ranks in self.family_ranks.values_mut() {
            ranks.sort_unstable();
            ranks.dedup();
        }
    }

    fn relative_offset(&self, style: VisualStyleKey, family: NumberingFamily, rank: u8) -> u8 {
        self.family_ranks
            .get(&(style, family))
            .and_then(|ranks| ranks.iter().position(|&r| r == rank))
            .unwrap_or(0) as u8
    }
}

#[derive(Default)]
struct HeadingLevelState {
    prefix_levels: HashMap<Vec<u32>, u8>,
    family_stacks: HashMap<NumberingFamily, Vec<(u8, u8)>>,
}

pub fn detect_headings_levels(pages: &mut [Vec<LayoutNode>]) {
    let mut plan = HeadingLevelPlan::default();
    for page in pages.iter() {
        collect_heading_styles(page, &mut plan);
    }
    plan.finalize();
    let mut state = HeadingLevelState::default();
    for page in pages.iter_mut() {
        apply_heading_levels(page, &plan, &mut state);
    }
    compact_heading_levels(pages);
}

fn compact_heading_levels(pages: &mut [Vec<LayoutNode>]) {
    let mut used = [false; 7];
    for page in pages.iter() {
        mark_used_heading_levels(page, &mut used);
    }
    let mut remap = [1u8; 7];
    let mut next_lvl = 1u8;
    for lvl in 1..=6usize {
        if used[lvl] {
            remap[lvl] = next_lvl;
            next_lvl = (next_lvl + 1).min(6);
        }
    }
    if (1..=6usize).all(|lvl| !used[lvl] || remap[lvl] == lvl as u8) {
        return;
    }
    for page in pages.iter_mut() {
        remap_heading_levels(page, &remap);
    }
}

fn mark_used_heading_levels(nodes: &[LayoutNode], used: &mut [bool; 7]) {
    for node in nodes {
        match node {
            LayoutNode::Heading(h) => {
                let lvl = h.level.value() as usize;
                if (1..=6).contains(&lvl) {
                    used[lvl] = true;
                }
            }
            LayoutNode::List(list) => {
                for item in &list.items {
                    mark_used_heading_levels(&item.contents, used);
                }
            }
            LayoutNode::Table(table) => {
                for cell in &table.cells {
                    mark_used_heading_levels(&cell.contents, used);
                }
            }
            _ => {}
        }
    }
}

fn remap_heading_levels(nodes: &mut [LayoutNode], remap: &[u8; 7]) {
    for node in nodes {
        match node {
            LayoutNode::Heading(h) => {
                let lvl = h.level.value() as usize;
                if (1..=6).contains(&lvl) {
                    h.level = HeadingLevel::new(remap[lvl]).unwrap();
                }
            }
            LayoutNode::List(list) => {
                for item in &mut list.items {
                    remap_heading_levels(&mut item.contents, remap);
                }
            }
            LayoutNode::Table(table) => {
                for cell in &mut table.cells {
                    remap_heading_levels(&mut cell.contents, remap);
                }
            }
            _ => {}
        }
    }
}

pub fn detect_headings_levels_slice(headings: &mut [Heading]) {
    let mut plan = HeadingLevelPlan::default();
    for heading in headings.iter() {
        plan.observe(heading);
    }
    plan.finalize();
    let mut state = HeadingLevelState::default();
    for heading in headings.iter_mut() {
        apply_single_heading_level(heading, &plan, &mut state);
    }
}

fn apply_single_heading_level(
    heading: &mut Heading,
    plan: &HeadingLevelPlan,
    state: &mut HeadingLevelState,
) {
    let style = VisualStyleKey::from_heading(heading);
    let mut level = plan.visual_ranks.get(&style).copied().unwrap_or(1);
    let text = heading.paragraph.text();
    if let Some(info) = detect_heading_number_info(&text) {
        let offset = plan.relative_offset(style, info.family, info.rank);
        level = level.saturating_add(offset).min(6);
        level = apply_numbering_parent_constraint(level, info, state);
    }
    heading.level = HeadingLevel::new(level).unwrap();
}

fn apply_numbering_parent_constraint(
    mut level: u8,
    info: HeadingNumberInfo,
    state: &mut HeadingLevelState,
) -> u8 {
    if !info.numeric_prefix.is_empty() {
        for parent_len in (1..info.numeric_prefix.len()).rev() {
            let parent = &info.numeric_prefix[..parent_len];
            if let Some(&parent_lvl) = state.prefix_levels.get(parent) {
                level = level.max(parent_lvl.saturating_add(1)).min(6);
                break;
            }
        }
        state.prefix_levels.insert(info.numeric_prefix, level);
        return level;
    }
    let stack = state.family_stacks.entry(info.family).or_default();
    while stack.last().is_some_and(|&(r, _)| r >= info.rank) {
        stack.pop();
    }
    if let Some(&(_, parent_lvl)) = stack.last() {
        level = level.max(parent_lvl.saturating_add(1)).min(6);
    }
    stack.push((info.rank, level));
    level
}

fn collect_heading_styles(nodes: &[LayoutNode], plan: &mut HeadingLevelPlan) {
    for node in nodes {
        match node {
            LayoutNode::Heading(heading) => plan.observe(heading),
            LayoutNode::List(list) => {
                for item in &list.items {
                    collect_heading_styles(&item.contents, plan);
                }
            }
            LayoutNode::Table(table) => {
                for cell in &table.cells {
                    collect_heading_styles(&cell.contents, plan);
                }
            }
            _ => {}
        }
    }
}

fn apply_heading_levels(
    nodes: &mut [LayoutNode],
    plan: &HeadingLevelPlan,
    state: &mut HeadingLevelState,
) {
    for node in nodes {
        match node {
            LayoutNode::Heading(heading) => {
                apply_single_heading_level(heading, plan, state);
            }
            LayoutNode::List(list) => {
                for item in &mut list.items {
                    apply_heading_levels(&mut item.contents, plan, state);
                }
            }
            LayoutNode::Table(table) => {
                for cell in &mut table.cells {
                    apply_heading_levels(&mut cell.contents, plan, state);
                }
            }
            _ => {}
        }
    }
}

#[derive(Clone, Debug)]
enum LevelInfo {
    List {
        left: f32,
        right: f32,
        max_font_size: f32,
        numbering_style: NumberingStyle,
        common_prefix: Option<String>,
    },
    Table,
    TextBullet {
        left: f32,
        right: f32,
        max_font_size: f32,
        label: Option<String>,
        label_kind: Option<BulletLabelKind>,
    },
    LineArtBullet {
        max_font_size: f32,
        bullet: BBox,
    },
}

impl LevelInfo {
    fn from_list(list: &ListBlock) -> Option<Self> {
        let first_item = list.first_item()?;
        let first_line = first_item.first_line()?;
        Some(Self::List {
            left: first_line.bbox.left.0,
            right: list.bbox.right.0,
            max_font_size: first_item.font_size().0,
            numbering_style: list.numbering_style,
            common_prefix: list.common_prefix.clone(),
        })
    }

    fn from_paragraph(para: &Paragraph) -> Option<Self> {
        if !is_bulleted_paragraph(para) {
            return None;
        }
        let first_line = para.first_line()?;
        if is_bulleted_line_art_paragraph(para) {
            return Some(Self::LineArtBullet {
                max_font_size: para.max_font_size().0,
                bullet: first_line.connected_bullet?,
            });
        }
        Some(Self::TextBullet {
            left: first_line.bbox.left.0,
            right: para.bbox.right.0,
            max_font_size: para.max_font_size().0,
            label: bullet_label(para),
            label_kind: bullet_label_kind(para),
        })
    }

    fn bounds(&self) -> (f32, f32, f32) {
        match self {
            Self::List {
                left,
                right,
                max_font_size,
                ..
            }
            | Self::TextBullet {
                left,
                right,
                max_font_size,
                ..
            } => (*left, *right, *max_font_size * LEVEL_X_GAP_MULTIPLIER),
            Self::LineArtBullet { max_font_size, .. } => {
                (0.0, 0.0, *max_font_size * LEVEL_X_GAP_MULTIPLIER)
            }
            Self::Table => (0.0, 0.0, 0.0),
        }
    }

    fn matches(&self, other: &Self) -> bool {
        if matches!((self, other), (Self::Table, Self::Table)) {
            return true;
        }
        let check_bbox = match (self, other) {
            (
                Self::List {
                    numbering_style: s1,
                    common_prefix: p1,
                    ..
                },
                Self::List {
                    numbering_style: s2,
                    common_prefix: p2,
                    ..
                },
            ) => s1 == s2 && p1 == p2,
            (
                Self::TextBullet {
                    label: l1,
                    label_kind: k1,
                    ..
                },
                Self::TextBullet {
                    label: l2,
                    label_kind: k2,
                    ..
                },
            ) => {
                if k1.is_some() && k1 == k2 {
                    if *k1 == Some(BulletLabelKind::KoreanChapter) {
                        return true;
                    }
                    true
                } else {
                    l1.is_some() && l1 == l2
                }
            }
            (Self::LineArtBullet { bullet: b1, .. }, Self::LineArtBullet { bullet: b2, .. }) => {
                are_close(b1.width().0, b2.width().0) && are_close(b1.height().0, b2.height().0)
            }
            _ => false,
        };
        if !check_bbox {
            return false;
        }
        let (l1, r1, g1) = self.bounds();
        let (l2, r2, g2) = other.bounds();
        if r1 < l2 || r2 < l1 {
            return true;
        }
        let gap = g1.max(g2);
        are_close_eps(l1, l2, gap) || are_close_eps(r1, r2, gap)
    }
}

struct LevelTracker {
    doc_title_set: bool,
    list_levels: HashMap<NodeId, usize>,
    table_levels: HashMap<NodeId, usize>,
}

pub fn detect_levels(pages: &mut [Vec<LayoutNode>]) {
    let mut tracker = LevelTracker {
        doc_title_set: false,
        list_levels: HashMap::new(),
        table_levels: HashMap::new(),
    };
    let mut stack = Vec::new();
    for page in pages.iter_mut() {
        assign_levels_in_slice(page, &mut stack, &mut tracker);
    }
}

fn assign_levels_in_slice(
    nodes: &mut [LayoutNode],
    stack: &mut Vec<LevelInfo>,
    tracker: &mut LevelTracker,
) {
    let base_depth = stack.len();
    for node in nodes.iter_mut() {
        if let LayoutNode::Heading(heading) = node {
            if heading.level.value() == 1 && !tracker.doc_title_set {
                heading.semantic_level = Some(SemanticLevel::DocTitle);
                tracker.doc_title_set = true;
            } else {
                heading.semantic_level = Some(SemanticLevel::Subtitle);
            }
            continue;
        }
        if let LayoutNode::Table(table) = node {
            for cell in &mut table.cells {
                let mut cell_stack = Vec::new();
                assign_levels_in_slice(&mut cell.contents, &mut cell_stack, tracker);
            }
        }
        let (preset_index, level_info) = match node {
            LayoutNode::List(list) => {
                let prev = list
                    .previous_list_id
                    .and_then(|id| tracker.list_levels.get(&id).copied())
                    .and_then(|depth| depth.checked_sub(1));
                let info = prev.is_none().then(|| LevelInfo::from_list(list)).flatten();
                (prev, info)
            }
            LayoutNode::Table(table) => {
                let prev = table
                    .previous_table_id
                    .and_then(|id| tracker.table_levels.get(&id).copied())
                    .and_then(|depth| depth.checked_sub(1));
                let info = (prev.is_none() && !table.is_text_block()).then_some(LevelInfo::Table);
                (prev, info)
            }
            LayoutNode::Paragraph(para) => (None, LevelInfo::from_paragraph(para)),
            _ => (None, None),
        };
        let Some(depth) = resolve_level_depth(stack, base_depth, preset_index, level_info) else {
            continue;
        };
        match node {
            LayoutNode::List(list) => {
                list.level = Some(SemanticLevel::Depth(depth));
                if let Some(id) = list.id {
                    tracker.list_levels.insert(id, depth);
                }
                for item in &mut list.items {
                    assign_levels_in_slice(&mut item.contents, stack, tracker);
                }
            }
            LayoutNode::Table(table) => {
                table.level = Some(SemanticLevel::Depth(depth));
                if let Some(id) = table.id {
                    tracker.table_levels.insert(id, depth);
                }
            }
            LayoutNode::Paragraph(para) => {
                para.level = Some(SemanticLevel::Depth(depth));
            }
            _ => {}
        }
    }
}

fn resolve_level_depth(
    stack: &mut Vec<LevelInfo>,
    base_depth: usize,
    preset_index: Option<usize>,
    level_info: Option<LevelInfo>,
) -> Option<usize> {
    if preset_index.is_none() && level_info.is_none() {
        return None;
    }
    let found = preset_index.or_else(|| {
        let info = level_info.as_ref()?;
        stack.iter().position(|existing| existing.matches(info))
    });
    match found {
        None => {
            stack.push(level_info?);
            Some(stack.len())
        }
        Some(idx) => {
            let keep = (idx + 1).max(base_depth);
            if stack.len() > keep {
                stack.truncate(keep);
            }
            Some(idx + 1)
        }
    }
}
