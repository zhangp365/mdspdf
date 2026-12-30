use super::base_lines::{BaseLine, group_spans_into_column_lines};
use crate::{
    layout::caption::{self, CaptionKind},
    model::{BBox, StyledSpan},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ProvisionalTextRole {
    LikelyPageTitle,
    LikelyProseBlock { block_id: u32, line_count: u16 },
    SingleLineProse,
    CaptionAnchor(CaptionKind),
    TocEntry,
    ShortLabel,
    GraphicLabel,
}

#[derive(Clone, Debug)]
pub(crate) struct CaptionAnchor {
    pub bbox: BBox,
    pub baseline: f32,
    pub font_size: f32,
    pub kind: CaptionKind,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct ProtectedTextSummary {
    pub multi_line_prose: Vec<BBox>,
    pub single_line_prose: Vec<BBox>,
    pub headings: Vec<BBox>,
}

impl ProtectedTextSummary {
    pub(crate) fn all_prose(&self) -> impl Iterator<Item = BBox> + '_ {
        self.multi_line_prose
            .iter()
            .copied()
            .chain(self.single_line_prose.iter().copied())
    }

    pub(crate) fn all(&self) -> impl Iterator<Item = BBox> + '_ {
        self.all_prose().chain(self.headings.iter().copied())
    }

    pub(crate) fn overlaps_hard_protected(&self, bbox: BBox, min_ratio: f32) -> bool {
        self.multi_line_prose
            .iter()
            .copied()
            .chain(self.headings.iter().copied())
            .any(|protected| protected.intersection_percent(bbox) > min_ratio)
    }
}

pub(crate) fn is_cjk_character(c: char) -> bool {
    matches!(
        c,
        '\u{3400}'..='\u{4dbf}'
            | '\u{4e00}'..='\u{9fff}'
            | '\u{f900}'..='\u{faff}'
            | '\u{3040}'..='\u{30ff}'
            | '\u{ac00}'..='\u{d7af}'
    )
}

pub(crate) fn is_body_prose(text: &str) -> bool {
    let text = text.trim();
    if caption::is_figure_caption_text(text) || caption::is_source_or_note_line(text) {
        return false;
    }
    let chars = text.chars().count();
    let cjk = text
        .chars()
        .filter(|&c| matches!(c, '\u{3400}'..='\u{9fff}' | '\u{f900}'..='\u{faff}'))
        .count();
    let alpha = text.chars().filter(|c| c.is_alphabetic()).count();
    let spaces = text.chars().filter(|c| c.is_whitespace()).count();
    (cjk * 2 >= chars
        && (cjk >= 36 || (cjk >= 18 && text.contains(['，', '。', '；', '！', '？']))))
        || (chars >= 48 && alpha * 10 >= chars * 6 && spaces >= 6)
}

pub(crate) fn is_prose_sentence(text: &str) -> bool {
    text.len() >= 55 && (text.ends_with('.') || text.contains(". "))
}

pub(crate) fn estimate_page_body_font_size(lines: &[BaseLine]) -> f32 {
    let mut weighted: Vec<(f32, usize)> = Vec::new();
    for line in lines {
        if line.font_size < 6.0 {
            continue;
        }
        let weight = line.text.chars().filter(|c| !c.is_whitespace()).count();
        if weight > 0 {
            weighted.push((line.font_size, weight));
        }
    }
    if weighted.is_empty() {
        return 10.0;
    }
    weighted.sort_by(|a, b| a.0.total_cmp(&b.0));
    let total: usize = weighted.iter().map(|(_, w)| *w).sum();
    let half = total / 2;
    let mut acc = 0usize;
    for (size, weight) in weighted {
        acc += weight;
        if acc >= half {
            return size;
        }
    }
    10.0
}

pub(crate) fn has_section_heading_prefix(text: &str) -> bool {
    let trimmed = text.trim_start();
    if trimmed.starts_with([
        '第', '一', '二', '三', '四', '五', '六', '七', '八', '九', '十',
    ]) && (trimmed.contains('章') || trimmed.contains('节') || trimmed.contains('、'))
    {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("chapter ") || lower.starts_with("section ") {
        return true;
    }
    let bytes = trimmed.as_bytes();
    let mut idx = 0;
    while idx < bytes.len() && (bytes[idx].is_ascii_digit() || bytes[idx] == b'.') {
        idx += 1;
    }
    idx >= 2
        && bytes[0].is_ascii_digit()
        && bytes[..idx].contains(&b'.')
        && trimmed[idx..].starts_with(char::is_whitespace)
        && trimmed[idx..]
            .trim_start()
            .chars()
            .next()
            .is_some_and(char::is_alphabetic)
}

pub(crate) fn detect_toc_regions(lines: &[BaseLine], page_box: BBox) -> (Vec<bool>, Vec<BBox>) {
    let mut is_toc = vec![false; lines.len()];
    let mut regions = Vec::new();
    let page_w = page_box.width().0.max(1.0);
    for (idx, line) in lines.iter().enumerate() {
        if has_toc_dot_leader_line(&line.text) {
            is_toc[idx] = true;
        }
    }
    let aligned_flags = detect_aligned_borderless_toc_lines(lines, page_box, page_w);
    for (idx, hit) in aligned_flags.into_iter().enumerate() {
        if hit {
            is_toc[idx] = true;
        }
    }
    let mut run_box: Option<BBox> = None;
    let mut run_count = 0usize;
    for (idx, line) in lines.iter().enumerate() {
        if is_toc[idx] {
            run_box = Some(run_box.map_or(line.bbox, |b| b.union(line.bbox)));
            run_count += 1;
        } else {
            if run_count >= 2
                && let Some(bbox) = run_box.take()
            {
                regions.push(bbox);
            } else {
                run_box = None;
            }
            run_count = 0;
        }
    }
    if run_count >= 2
        && let Some(bbox) = run_box
    {
        regions.push(bbox);
    }
    (is_toc, regions)
}

fn has_toc_dot_leader_line(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.len() < 10 {
        return false;
    }
    let has_dots =
        trimmed.contains(".....") || trimmed.contains(". . . .") || trimmed.contains("……");
    if !has_dots {
        return false;
    }
    trimmed
        .split_whitespace()
        .last()
        .is_some_and(is_toc_page_number_token)
}

fn detect_aligned_borderless_toc_lines(
    lines: &[BaseLine],
    page_box: BBox,
    page_w: f32,
) -> Vec<bool> {
    let mut flags = vec![false; lines.len()];
    let candidates: Vec<(usize, f32)> = lines
        .iter()
        .enumerate()
        .filter_map(|(idx, line)| {
            let trimmed = line.text.trim();
            if line.bbox.right.0 < page_box.left.0 + page_w * 0.55
                || line.bbox.width().0 < page_w * 0.35
                || !looks_like_borderless_toc_text(trimmed)
            {
                return None;
            }
            Some((idx, line.bbox.right.0))
        })
        .collect();
    if candidates.len() < 3 {
        return flags;
    }
    for &(idx, right_x) in &candidates {
        let aligned_peers = candidates
            .iter()
            .filter(|&&(_, rx)| (rx - right_x).abs() <= 16.0)
            .count();
        if aligned_peers >= 3 {
            flags[idx] = true;
        }
    }
    flags
}

fn looks_like_borderless_toc_text(trimmed: &str) -> bool {
    let mut parts = trimmed.split_whitespace();
    let Some(first) = parts.next() else {
        return false;
    };
    let Some(last) = trimmed.split_whitespace().last() else {
        return false;
    };
    if first == last || !is_toc_page_number_token(last) {
        return false;
    }
    let prefix_ok = is_toc_entry_prefix(first) || has_section_heading_prefix(trimmed);
    let middle_len = trimmed.len().saturating_sub(first.len() + last.len());
    prefix_ok && middle_len >= 2
}

fn is_toc_entry_prefix(token: &str) -> bool {
    let clean = token.trim_end_matches('.');
    if clean.is_empty() || clean.len() > 12 {
        return false;
    }
    let bytes = clean.as_bytes();
    bytes[0].is_ascii_digit()
        && bytes
            .iter()
            .all(|&b| b.is_ascii_digit() || matches!(b, b'.' | b'-'))
        && (bytes.contains(&b'.') || bytes.contains(&b'-'))
}

fn is_toc_page_number_token(token: &str) -> bool {
    let clean = token.trim_matches(|c: char| matches!(c, '.' | '·' | '…' | '(' | ')' | '[' | ']'));
    if clean.is_empty() || clean.len() > 6 {
        return false;
    }
    if clean.bytes().all(|b| b.is_ascii_digit()) {
        return clean.parse::<u32>().is_ok_and(|n| (1..=2000).contains(&n));
    }
    clean.len() <= 5
        && clean
            .bytes()
            .all(|b| matches!(b.to_ascii_lowercase(), b'i' | b'v' | b'x' | b'l'))
}

pub(crate) fn is_protected_page_heading(line: &BaseLine, body_font: f32) -> bool {
    let trimmed = line.text.trim();
    if trimmed.is_empty()
        || caption::is_figure_caption_text(trimmed)
        || caption::is_table_caption_text(trimmed)
        || caption::is_source_or_note_line(trimmed)
    {
        return false;
    }
    let non_space = trimmed.chars().filter(|c| !c.is_whitespace()).count();
    let letters = trimmed
        .chars()
        .filter(|&c| c.is_alphabetic() || is_cjk_character(c))
        .count();
    if non_space < 8 || letters * 2 < non_space {
        return false;
    }
    let is_large_title = line.font_size >= (body_font * 1.35).max(14.5);
    let is_numbered_section = has_section_heading_prefix(trimmed)
        && ((line.font_size >= (body_font * 1.12).max(11.0))
            || (line.is_bold && line.font_size >= body_font * 1.05));
    let is_bold_all_caps_section = line.is_bold
        && line.font_size >= body_font * 1.05
        && trimmed.split_whitespace().count() >= 2
        && trimmed
            .chars()
            .filter(|c| c.is_ascii_alphabetic())
            .all(|c| c.is_ascii_uppercase())
        && trimmed.chars().filter(|c| c.is_ascii_uppercase()).count() >= 8;
    is_large_title || is_numbered_section || is_bold_all_caps_section
}

struct ProseRun {
    bbox: BBox,
    baseline: f32,
    font_size: f32,
    is_bold: bool,
    line_indices: Vec<usize>,
    cjk_chars: usize,
    total_chars: usize,
    has_punctuation: bool,
}

pub(crate) fn classify_page_text_roles(
    lines: &[BaseLine],
    body_font: f32,
) -> (Vec<ProvisionalTextRole>, ProtectedTextSummary) {
    classify_page_text_roles_with_images(lines, body_font, &[])
}

pub(crate) fn classify_page_text_roles_with_images(
    lines: &[BaseLine],
    body_font: f32,
    figure_image_boxes: &[BBox],
) -> (Vec<ProvisionalTextRole>, ProtectedTextSummary) {
    let mut roles = vec![ProvisionalTextRole::ShortLabel; lines.len()];
    let prose_runs = collect_confirmed_prose_runs(lines, body_font, figure_image_boxes);
    let mut multi_line_prose = Vec::with_capacity(prose_runs.len());
    for (block_idx, run) in prose_runs.into_iter().enumerate() {
        let count = run.line_indices.len().min(u16::MAX as usize) as u16;
        for &line_idx in &run.line_indices {
            roles[line_idx] = ProvisionalTextRole::LikelyProseBlock {
                block_id: block_idx as u32,
                line_count: count,
            };
        }
        multi_line_prose.push(run.bbox);
    }
    let mut single_line_prose = Vec::new();
    let mut headings = Vec::new();
    let mut note_baseline: Option<f32> = None;
    for (idx, line) in lines.iter().enumerate() {
        let trimmed = line.text.trim();
        if is_small_image_overlay_line(line, body_font, figure_image_boxes) {
            note_baseline = None;
            continue;
        }
        if let Some(matched) = caption::parse_caption_label(trimmed)
            && caption::is_numbered_caption(trimmed)
        {
            roles[idx] = ProvisionalTextRole::CaptionAnchor(matched.kind);
            note_baseline = None;
            continue;
        }
        if is_protected_page_heading(line, body_font) {
            roles[idx] = ProvisionalTextRole::LikelyPageTitle;
            headings.push(line.bbox);
            note_baseline = None;
            continue;
        }
        if caption::is_source_or_note_line(trimmed)
            || note_baseline.is_some_and(|y| (y - line.baseline).abs() <= 16.0)
        {
            note_baseline = Some(line.baseline);
            continue;
        }
        note_baseline = None;
        if (!line.is_bold || is_prose_sentence(trimmed))
            && line.bbox.width().0 >= line.font_size * 12.0
            && is_body_prose(trimmed)
        {
            single_line_prose.push(line.bbox);
            if matches!(roles[idx], ProvisionalTextRole::ShortLabel) {
                roles[idx] = ProvisionalTextRole::SingleLineProse;
            }
        }
    }
    (
        roles,
        ProtectedTextSummary {
            multi_line_prose,
            single_line_prose,
            headings,
        },
    )
}

fn is_small_image_overlay_line(
    line: &BaseLine,
    body_font: f32,
    figure_image_boxes: &[BBox],
) -> bool {
    if figure_image_boxes.is_empty() || line.font_size >= body_font * 0.80 {
        return false;
    }
    figure_image_boxes
        .iter()
        .any(|img| img.contains_center_of(line.bbox) && line.bbox.intersection_percent(*img) > 0.7)
}

fn collect_confirmed_prose_runs(
    lines: &[BaseLine],
    body_font: f32,
    figure_image_boxes: &[BBox],
) -> Vec<ProseRun> {
    let mut runs: Vec<ProseRun> = Vec::new();
    let mut note_baseline: Option<f32> = None;
    for (idx, line) in lines.iter().enumerate() {
        let trimmed = line.text.trim();
        if is_small_image_overlay_line(line, body_font, figure_image_boxes) {
            note_baseline = None;
            continue;
        }
        if caption::is_source_or_note_line(trimmed)
            || note_baseline.is_some_and(|y| (y - line.baseline).abs() <= 16.0)
        {
            note_baseline = Some(line.baseline);
            continue;
        }
        note_baseline = None;
        if !is_prose_run_candidate(line, trimmed) {
            continue;
        }
        append_to_prose_runs(&mut runs, idx, line, trimmed);
    }
    runs.into_iter().filter(is_confirmed_prose_run).collect()
}

fn is_prose_run_candidate(line: &BaseLine, trimmed: &str) -> bool {
    if trimmed.is_empty()
        || caption::is_figure_caption_text(trimmed)
        || caption::is_table_caption_text(trimmed)
        || line.bbox.width().0 < line.font_size * 5.0
    {
        return false;
    }
    let non_space = trimmed.chars().filter(|c| !c.is_whitespace()).count();
    let cjk = trimmed.chars().filter(|&c| is_cjk_character(c)).count();
    let alpha = trimmed.chars().filter(|c| c.is_alphabetic()).count();
    let words = trimmed.split_whitespace().count();
    let cjk_ok = !line.is_bold && cjk >= 6 && cjk * 2 >= non_space;
    let latin_ok = non_space >= 14 && alpha * 10 >= non_space * 6 && words >= 3;
    cjk_ok || latin_ok
}

fn append_to_prose_runs(runs: &mut Vec<ProseRun>, idx: usize, line: &BaseLine, trimmed: &str) {
    let cjk = trimmed.chars().filter(|&c| is_cjk_character(c)).count();
    let non_space = trimmed.chars().filter(|c| !c.is_whitespace()).count();
    let has_punct = trimmed.contains(['.', ',', ';', '?', '!', '，', '。', '；', '！', '？']);
    if let Some(run) = runs.iter_mut().find(|r| {
        let gap = r.baseline - line.baseline;
        gap > 0.0
            && gap <= line.font_size.max(r.font_size) * 2.2
            && (r.bbox.left.0 - line.bbox.left.0).abs() <= line.font_size * 1.5
            && (r.font_size - line.font_size).abs() <= 1.2
            && r.is_bold == line.is_bold
    }) {
        run.baseline = line.baseline;
        run.bbox = run.bbox.union(line.bbox);
        run.line_indices.push(idx);
        run.cjk_chars += cjk;
        run.total_chars += non_space;
        run.has_punctuation |= has_punct;
    } else {
        runs.push(ProseRun {
            bbox: line.bbox,
            baseline: line.baseline,
            font_size: line.font_size,
            is_bold: line.is_bold,
            line_indices: vec![idx],
            cjk_chars: cjk,
            total_chars: non_space,
            has_punctuation: has_punct,
        });
    }
}

fn is_confirmed_prose_run(run: &ProseRun) -> bool {
    if !run.has_punctuation {
        return false;
    }
    let cjk_prose = run.line_indices.len() >= 3 && run.cjk_chars >= 30;
    let multi_line_prose = run.line_indices.len() >= 2 && run.total_chars >= 75;
    cjk_prose || multi_line_prose
}

fn has_inline_text_before(span: &StyledSpan, spans: &[StyledSpan]) -> bool {
    let max_gap = span.font_size.0.max(8.0) * 0.85;
    spans.iter().any(|other| {
        let other_trimmed = other.text.trim();
        !other_trimmed.is_empty()
            && !other_trimmed.ends_with(['.', '。', '!', '！', '?', '？'])
            && other.bbox != span.bbox
            && (other.baseline.0 - span.baseline.0).abs()
                <= span.font_size.0.min(other.font_size.0).max(5.0) * 0.55
            && other.bbox.right.0 <= span.bbox.left.0 + 2.0
            && span.bbox.left.0 - other.bbox.right.0 <= max_gap
    })
}

pub(crate) fn collect_caption_anchors(page_box: BBox, spans: &[StyledSpan]) -> Vec<CaptionAnchor> {
    let mut anchors: Vec<CaptionAnchor> = Vec::new();
    for span in spans {
        if !caption::is_caption_prefix_token(&span.text) || has_inline_text_before(span, spans) {
            continue;
        }
        let right = caption_column_right(page_box, span, spans);
        let row = BBox::new(span.bbox.left.0, span.bbox.bottom.0, right, span.bbox.top.0);
        for line in group_spans_into_column_lines(row, spans) {
            let Some(matched) = caption::parse_caption_label(&line.text) else {
                continue;
            };
            if !caption::is_numbered_caption(&line.text)
                || anchors
                    .iter()
                    .any(|other| other.bbox.is_close_to(line.bbox, 2.0))
            {
                continue;
            }
            let bbox = extend_caption_continuation(page_box, span, right, &line, spans);
            anchors.push(CaptionAnchor {
                bbox,
                baseline: line.baseline,
                font_size: line.font_size,
                kind: matched.kind,
            });
        }
    }
    anchors.sort_by(|a, b| {
        b.bbox
            .top
            .0
            .total_cmp(&a.bbox.top.0)
            .then_with(|| a.bbox.left.0.total_cmp(&b.bbox.left.0))
    });
    anchors
}

fn caption_column_right(page_box: BBox, span: &StyledSpan, spans: &[StyledSpan]) -> f32 {
    spans
        .iter()
        .filter(|peer| {
            caption::is_caption_prefix_token(&peer.text)
                && !has_inline_text_before(peer, spans)
                && peer.bbox.left.0 > span.bbox.right.0
                && (peer.baseline.0 - span.baseline.0).abs() <= span.font_size.0 * 0.55
        })
        .map(|peer| peer.bbox.left.0 - 1.0)
        .fold(page_box.right.0, f32::min)
}

fn extend_caption_continuation(
    page_box: BBox,
    start_span: &StyledSpan,
    right: f32,
    first_line: &BaseLine,
    spans: &[StyledSpan],
) -> BBox {
    let column = BBox::new(
        start_span.bbox.left.0,
        page_box.bottom.0,
        right,
        first_line.bbox.top.0,
    );
    let mut bbox = first_line.bbox;
    let mut baseline = first_line.baseline;
    for continuation in group_spans_into_column_lines(column, spans) {
        if continuation.baseline >= baseline - first_line.font_size * 0.55 {
            continue;
        }
        if (continuation.bbox.left.0 - start_span.bbox.left.0).abs() > first_line.font_size {
            continue;
        }
        if baseline - continuation.baseline > first_line.font_size * 1.65
            || (continuation.font_size - first_line.font_size).abs() > first_line.font_size * 0.2
            || caption::is_numbered_caption(&continuation.text)
        {
            break;
        }
        baseline = continuation.baseline;
        bbox = bbox.union(continuation.bbox);
    }
    bbox
}
