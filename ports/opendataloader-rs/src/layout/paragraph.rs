use super::text_utils::{
    are_close, are_close_eps, are_same_style, caption_are_overlapping, get_alignment,
    is_labeled_line, merge_leading_probability_block_line, merge_leading_probability_blocks,
    merge_leading_probability_line_block, merge_leading_probability_lines,
};
use crate::model::{LayoutNode, Paragraph, TextAlignment, TextLine, is_pdf_whitespace};
use std::collections::HashMap;

pub const DIFFERENT_LINES_PROBABILITY: f32 = 0.75;

const EMPTY_LINE_RATIO: f32 = 1.5;
const LEADING_CLASS_WIDTH: f32 = 0.05;
const MIN_USUAL_LEADING_COUNT: usize = 3;
const MIN_LEADING: f32 = 0.8;
const MAX_LEADING: f32 = 3.0;
const SAME_X_RATIO: f32 = 0.3;
const MAX_SINGLE_LEADING: f32 = 1.6;
const SPACE_WIDTH_RATIO: f32 = 0.25;

#[derive(Clone, Debug)]
struct IndexedBlock {
    first_index: usize,
    paragraph: Paragraph,
}

impl IndexedBlock {
    fn from_line(index: usize, line: TextLine) -> Self {
        Self {
            first_index: index,
            paragraph: Paragraph::from_line(line),
        }
    }

    fn lines_len(&self) -> usize {
        self.paragraph.lines.len()
    }

    fn first_line(&self) -> &TextLine {
        self.paragraph.first_line().unwrap()
    }

    fn last_line(&self) -> &TextLine {
        self.paragraph.last_line().unwrap()
    }
}

#[derive(Clone, Debug)]
pub struct PageLines {
    lines: Vec<TextLine>,
    usual_leadings: HashMap<i64, f32>,
}

impl PageLines {
    pub fn from_nodes(nodes: &[LayoutNode]) -> Self {
        let lines: Vec<TextLine> = nodes
            .iter()
            .filter_map(|node| match node {
                LayoutNode::TextLine(line) => Some(line.clone()),
                _ => None,
            })
            .collect();
        let usual_leadings = compute_usual_leadings(&lines);
        Self {
            lines,
            usual_leadings,
        }
    }

    pub fn is_empty_line_between(&self, above: &TextLine, below: &TextLine) -> bool {
        let Some(&usual) = self.usual_leadings.get(&font_size_class(above.font_size.0)) else {
            return false;
        };
        if !are_at_same_x(above, below) {
            return false;
        }
        let distance = above.baseline.0 - below.baseline.0;
        distance > EMPTY_LINE_RATIO * usual * above.font_size.0 && !self.is_full_line(above, below)
    }

    fn is_full_line(&self, above: &TextLine, below: &TextLine) -> bool {
        self.right_end_for(above) - above.bbox.right.0
            < first_word_width(below) + SPACE_WIDTH_RATIO * above.font_size.0
    }

    fn right_end_for(&self, line: &TextLine) -> f32 {
        let class = font_size_class(line.font_size.0);
        let mut right_end = line.bbox.right.0;
        for other in &self.lines {
            if font_size_class(other.font_size.0) == class && are_at_same_x(line, other) {
                right_end = right_end.max(other.bbox.right.0);
            }
        }
        right_end
    }
}

pub fn process_paragraphs(nodes: Vec<LayoutNode>) -> Vec<LayoutNode> {
    process_with_page_lines(nodes, None)
}

pub fn process_page_paragraphs(mut nodes: Vec<LayoutNode>) -> Vec<LayoutNode> {
    merge_drop_caps(&mut nodes);
    let page_lines = PageLines::from_nodes(&nodes);
    process_with_page_lines(nodes, Some(&page_lines))
}

fn merge_drop_caps(nodes: &mut Vec<LayoutNode>) {
    if nodes.len() < 2 {
        return;
    }
    let mut removed = vec![false; nodes.len()];
    let mut updates: Vec<(usize, String, f32)> = Vec::new();
    for idx in 0..nodes.len() {
        let LayoutNode::TextLine(drop_line) = &nodes[idx] else {
            continue;
        };
        let raw = drop_line.text();
        let trimmed = raw.trim();
        let mut chars = trimmed.chars();
        let (Some(first_ch), None) = (chars.next(), chars.next()) else {
            continue;
        };
        if !first_ch.is_alphabetic() || !first_ch.is_uppercase() {
            continue;
        }
        let target = find_drop_cap_target(nodes, idx, drop_line, &removed);
        if let Some(target_idx) = target {
            removed[idx] = true;
            let already_has_letter = match &nodes[target_idx] {
                LayoutNode::TextLine(line) => {
                    let t = line.text();
                    let trimmed = t.trim_start();
                    let mut cs = trimmed.chars();
                    matches!(
                        (cs.next(), cs.next()),
                        (Some(c0), Some(c1))
                            if c0.eq_ignore_ascii_case(&first_ch) && c1.is_lowercase()
                    )
                }
                _ => false,
            };
            let prefix = if already_has_letter {
                String::new()
            } else {
                first_ch.to_string()
            };
            updates.push((target_idx, prefix, drop_line.bbox.left.0));
        }
    }
    if updates.is_empty() {
        return;
    }
    for (target_idx, prefix, drop_left) in updates {
        if let Some(LayoutNode::TextLine(line)) = nodes.get_mut(target_idx) {
            if let Some(first_span) = line.spans.first_mut() {
                if !prefix.is_empty() {
                    first_span.text.insert_str(0, &prefix);
                    first_span.symbol_ends.clear();
                    first_span.glyph_boxes.clear();
                }
                first_span.bbox.left.0 = first_span.bbox.left.0.min(drop_left);
            }
            line.bbox.left.0 = line.bbox.left.0.min(drop_left);
        }
    }
    let mut i = 0;
    nodes.retain(|_| {
        let keep = !removed[i];
        i += 1;
        keep
    });
}

fn find_drop_cap_target(
    nodes: &[LayoutNode],
    drop_idx: usize,
    drop_line: &TextLine,
    removed: &[bool],
) -> Option<usize> {
    let mut best: Option<(usize, f32)> = None;
    for (idx, node) in nodes.iter().enumerate() {
        if idx == drop_idx || removed[idx] {
            continue;
        }
        let LayoutNode::TextLine(candidate) = node else {
            continue;
        };
        if candidate.font_size.0 <= 0.0 || drop_line.font_size.0 < candidate.font_size.0 * 1.9 {
            continue;
        }
        let gap_x = candidate.bbox.left.0 - drop_line.bbox.right.0;
        if gap_x < -candidate.font_size.0 * 0.6 || gap_x > candidate.font_size.0 * 2.5 {
            continue;
        }
        let v_overlap = drop_line.bbox.top.0.min(candidate.bbox.top.0)
            - drop_line.bbox.bottom.0.max(candidate.bbox.bottom.0);
        if v_overlap < candidate.bbox.height().0 * 0.4 {
            continue;
        }
        let text = candidate.text();
        let trimmed = text.trim_start();
        let Some(first_c) = trimmed.chars().next() else {
            continue;
        };
        if !first_c.is_alphabetic() && !trimmed.starts_with(['\'', '’']) {
            continue;
        }
        let is_higher = best.is_none_or(|(_, top)| candidate.bbox.top.0 > top);
        if is_higher {
            best = Some((idx, candidate.bbox.top.0));
        }
    }
    best.map(|(idx, _)| idx)
}

pub fn process_with_page_lines(
    nodes: Vec<LayoutNode>,
    page_lines: Option<&PageLines>,
) -> Vec<LayoutNode> {
    let mut blocks: Vec<IndexedBlock> = nodes
        .iter()
        .enumerate()
        .filter_map(|(idx, node)| match node {
            LayoutNode::TextLine(line) => Some(IndexedBlock::from_line(idx, line.clone())),
            _ => None,
        })
        .collect();
    if blocks.is_empty() {
        return nodes;
    }
    blocks = detect_justify_paragraphs(blocks, page_lines);
    blocks = detect_justify_first_and_last(blocks, page_lines);
    blocks = detect_left_paragraphs(blocks, true, page_lines);
    blocks = detect_left_paragraphs(blocks, false, page_lines);
    blocks = detect_left_first_lines(blocks, page_lines);
    blocks = detect_center_paragraphs(blocks, page_lines);
    blocks = detect_right_paragraphs(blocks, page_lines);
    blocks = detect_two_lines_paragraphs(blocks, page_lines);
    blocks = process_other_lines(blocks, page_lines);
    rebuild_nodes_with_paragraphs(nodes, blocks)
}

fn rebuild_nodes_with_paragraphs(
    nodes: Vec<LayoutNode>,
    blocks: Vec<IndexedBlock>,
) -> Vec<LayoutNode> {
    let mut result = Vec::with_capacity(nodes.len());
    let mut iter = blocks.into_iter().peekable();
    for (idx, node) in nodes.into_iter().enumerate() {
        if !matches!(node, LayoutNode::TextLine(_)) {
            result.push(node);
        } else if iter.peek().is_some_and(|block| block.first_index == idx) {
            result.push(LayoutNode::Paragraph(iter.next().unwrap().paragraph));
        }
    }
    result
}

fn fold_blocks<F>(blocks: Vec<IndexedBlock>, mut try_merge: F) -> Vec<IndexedBlock>
where
    F: FnMut(&mut IndexedBlock, &IndexedBlock) -> bool,
{
    let mut out: Vec<IndexedBlock> = Vec::with_capacity(blocks.len());
    for next in blocks {
        if let Some(prev) = out.last_mut()
            && try_merge(prev, &next)
        {
            continue;
        }
        out.push(next);
    }
    out
}

fn detect_justify_paragraphs(
    blocks: Vec<IndexedBlock>,
    page_lines: Option<&PageLines>,
) -> Vec<IndexedBlock> {
    fold_blocks(blocks, |prev, next| {
        let alignment = get_alignment(prev.last_line(), next.first_line());
        let prob = different_lines_probability(prev, next, false, false, page_lines);
        if alignment == Some(TextAlignment::Justify)
            && prob > DIFFERENT_LINES_PROBABILITY
            && blocks_have_same_text_size(prev, next)
        {
            prev.paragraph.push_lines(next.paragraph.lines.clone());
            prev.paragraph.alignment = Some(TextAlignment::Justify);
            true
        } else {
            false
        }
    })
}

fn detect_justify_first_and_last(
    blocks: Vec<IndexedBlock>,
    page_lines: Option<&PageLines>,
) -> Vec<IndexedBlock> {
    fold_blocks(blocks, |prev, next| {
        let alignment = get_alignment(prev.last_line(), next.first_line());
        let prob = different_lines_probability(prev, next, false, false, page_lines);
        if is_first_line_of_justify(prev, next, alignment, prob) {
            prev.paragraph.push_lines(next.paragraph.lines.clone());
            prev.paragraph.alignment = Some(TextAlignment::Justify);
            prev.paragraph.has_start_line = true;
            prev.paragraph.has_end_line = next.paragraph.has_end_line;
            true
        } else if is_last_line_of_justify(prev, next, alignment, prob) {
            prev.paragraph.push_lines(next.paragraph.lines.clone());
            prev.paragraph.has_end_line = true;
            true
        } else {
            false
        }
    })
}

fn is_cjk_indented_first_line(prev: &TextLine, next: &TextLine) -> bool {
    let prev_text = prev.text();
    let trimmed = prev_text.trim();
    if trimmed.is_empty() || trimmed.ends_with(['。', '！', '？', '!', '?', '：', ':']) {
        return false;
    }
    let has_cjk = trimmed.chars().any(is_cjk_breakable_char);
    if !has_cjk {
        return false;
    }
    let fs = prev.font_size.0.max(next.font_size.0).max(6.0);
    let indent = prev.bbox.left.0 - next.bbox.left.0;
    let right_diff = next.bbox.right.0 - prev.bbox.right.0;
    indent >= fs * 0.75 && indent <= fs * 3.5 && right_diff >= -fs * 0.6 && right_diff <= fs * 1.8
}

fn is_first_line_of_justify(
    prev: &IndexedBlock,
    next: &IndexedBlock,
    alignment: Option<TextAlignment>,
    prob: f32,
) -> bool {
    prev.lines_len() == 1
        && (alignment == Some(TextAlignment::Right)
            || is_cjk_indented_first_line(prev.last_line(), next.first_line()))
        && blocks_have_same_text_size(prev, next)
        && next.paragraph.alignment == Some(TextAlignment::Justify)
        && !next.paragraph.has_start_line
        && prob >= DIFFERENT_LINES_PROBABILITY
}

fn is_last_line_of_justify(
    prev: &IndexedBlock,
    next: &IndexedBlock,
    alignment: Option<TextAlignment>,
    prob: f32,
) -> bool {
    next.lines_len() == 1
        && alignment == Some(TextAlignment::Left)
        && blocks_have_same_text_size(prev, next)
        && prev.paragraph.alignment == Some(TextAlignment::Justify)
        && !prev.paragraph.has_end_line
        && prob >= DIFFERENT_LINES_PROBABILITY
}

fn detect_left_paragraphs(
    blocks: Vec<IndexedBlock>,
    check_style: bool,
    page_lines: Option<&PageLines>,
) -> Vec<IndexedBlock> {
    fold_blocks(blocks, |prev, next| {
        if are_left_aligned_blocks(prev, next, check_style, page_lines) {
            prev.paragraph.push_lines(next.paragraph.lines.clone());
            prev.paragraph.alignment = Some(TextAlignment::Left);
            prev.paragraph.has_end_line = false;
            true
        } else {
            false
        }
    })
}

fn are_left_aligned_blocks(
    prev: &IndexedBlock,
    next: &IndexedBlock,
    check_style: bool,
    page_lines: Option<&PageLines>,
) -> bool {
    if get_alignment(prev.last_line(), next.first_line()) != Some(TextAlignment::Left) {
        return false;
    }
    let same_style = match (
        prev.last_line().first_span(),
        next.first_line().first_span(),
    ) {
        (Some(a), Some(b)) => are_same_style(a, b),
        _ => false,
    };
    if (check_style && !same_style)
        || (!check_style
            && prev.lines_len() == 1
            && is_heading_above(prev.last_line(), next.first_line()))
        || !blocks_have_same_text_size(prev, next)
        || is_labeled_line(next.first_line())
    {
        return false;
    }
    let Some(close_lines) = left_alignment_compatibility(prev, next, same_style) else {
        return false;
    };
    different_lines_probability(prev, next, true, close_lines, page_lines)
        >= DIFFERENT_LINES_PROBABILITY
}

fn left_alignment_compatibility(
    prev: &IndexedBlock,
    next: &IndexedBlock,
    same_style: bool,
) -> Option<bool> {
    let mut should_be_close = false;
    for block in [prev, next] {
        if block.lines_len() != 1 {
            if block.paragraph.alignment == Some(TextAlignment::Justify) {
                if !same_style {
                    return None;
                }
                should_be_close = true;
            } else if block.paragraph.alignment != Some(TextAlignment::Left) {
                return None;
            }
        }
    }
    Some(should_be_close)
}

fn detect_left_first_lines(
    blocks: Vec<IndexedBlock>,
    page_lines: Option<&PageLines>,
) -> Vec<IndexedBlock> {
    fold_blocks(blocks, |prev, next| {
        if is_first_line_of_left_paragraph(prev, next, page_lines) {
            prev.paragraph.push_lines(next.paragraph.lines.clone());
            prev.paragraph.alignment = Some(TextAlignment::Left);
            prev.paragraph.has_start_line = true;
            true
        } else {
            false
        }
    })
}

fn is_first_line_of_left_paragraph(
    prev: &IndexedBlock,
    next: &IndexedBlock,
    page_lines: Option<&PageLines>,
) -> bool {
    prev.lines_len() == 1
        && different_lines_probability(prev, next, false, false, page_lines)
            >= DIFFERENT_LINES_PROBABILITY
        && blocks_have_same_text_size(prev, next)
        && !is_labeled_line(next.first_line())
        && !next.paragraph.has_start_line
        && next.paragraph.alignment == Some(TextAlignment::Left)
        && caption_are_overlapping(prev.last_line(), next.first_line().bbox)
        && !is_heading_above(prev.last_line(), next.first_line())
}

fn is_heading_above(line: &TextLine, other: &TextLine) -> bool {
    if line.bbox.left.0 > other.bbox.left.0 && !are_at_same_x(line, other) {
        return false;
    }
    let lightest = line
        .spans
        .iter()
        .filter(|s| !s.is_empty() && !s.is_whitespace_only())
        .map(|s| s.font_weight)
        .fold(f32::INFINITY, f32::min);
    let heaviest = other
        .spans
        .iter()
        .filter(|s| !s.is_empty() && !s.is_whitespace_only())
        .map(|s| s.font_weight)
        .fold(f32::NEG_INFINITY, f32::max);
    lightest.is_finite()
        && heaviest.is_finite()
        && lightest > heaviest
        && !are_close_eps(lightest, heaviest, 0.1)
}

fn detect_center_paragraphs(
    blocks: Vec<IndexedBlock>,
    page_lines: Option<&PageLines>,
) -> Vec<IndexedBlock> {
    fold_blocks(blocks, |prev, next| {
        if get_alignment(prev.last_line(), next.first_line()) == Some(TextAlignment::Center)
            && different_lines_probability(prev, next, true, false, page_lines)
                >= DIFFERENT_LINES_PROBABILITY
            && blocks_have_same_text_size(prev, next)
        {
            prev.paragraph.push_lines(next.paragraph.lines.clone());
            prev.paragraph.alignment = Some(TextAlignment::Center);
            true
        } else {
            false
        }
    })
}

fn detect_right_paragraphs(
    blocks: Vec<IndexedBlock>,
    page_lines: Option<&PageLines>,
) -> Vec<IndexedBlock> {
    fold_blocks(blocks, |prev, next| {
        if are_right_aligned_blocks(prev, next, page_lines) {
            prev.paragraph.push_lines(next.paragraph.lines.clone());
            prev.paragraph.alignment = Some(TextAlignment::Right);
            true
        } else {
            false
        }
    })
}

fn are_right_aligned_blocks(
    prev: &IndexedBlock,
    next: &IndexedBlock,
    page_lines: Option<&PageLines>,
) -> bool {
    get_alignment(prev.last_line(), next.first_line()) == Some(TextAlignment::Right)
        && different_lines_probability(prev, next, false, false, page_lines)
            >= DIFFERENT_LINES_PROBABILITY
        && (prev.lines_len() == 1 || prev.paragraph.alignment == Some(TextAlignment::Right))
        && blocks_have_same_text_size(prev, next)
        && (next.lines_len() == 1 || next.paragraph.alignment == Some(TextAlignment::Right))
}

fn detect_two_lines_paragraphs(
    blocks: Vec<IndexedBlock>,
    page_lines: Option<&PageLines>,
) -> Vec<IndexedBlock> {
    fold_blocks(blocks, |prev, next| {
        if is_two_lines_paragraph(prev, next, page_lines) {
            prev.paragraph.push_lines(next.paragraph.lines.clone());
            prev.paragraph.alignment = Some(TextAlignment::Left);
            prev.paragraph.has_start_line = true;
            prev.paragraph.has_end_line = true;
            true
        } else {
            false
        }
    })
}

fn is_two_lines_paragraph(
    prev: &IndexedBlock,
    next: &IndexedBlock,
    page_lines: Option<&PageLines>,
) -> bool {
    prev.lines_len() == 1
        && next.lines_len() == 1
        && different_lines_probability(prev, next, false, false, page_lines)
            >= DIFFERENT_LINES_PROBABILITY
        && blocks_have_same_text_size(prev, next)
        && !is_labeled_line(next.first_line())
        && prev.last_line().bbox.left.0 >= next.first_line().bbox.left.0
        && prev.last_line().bbox.right.0 >= next.first_line().bbox.right.0
}

fn process_other_lines(
    blocks: Vec<IndexedBlock>,
    page_lines: Option<&PageLines>,
) -> Vec<IndexedBlock> {
    fold_blocks(blocks, |prev, next| {
        if is_one_paragraph(prev, next, page_lines) {
            prev.paragraph.push_lines(next.paragraph.lines.clone());
            true
        } else {
            false
        }
    })
}

fn is_one_paragraph(
    prev: &IndexedBlock,
    next: &IndexedBlock,
    page_lines: Option<&PageLines>,
) -> bool {
    are_close_style(prev, next)
        && different_lines_probability(prev, next, false, false, page_lines)
            >= DIFFERENT_LINES_PROBABILITY
        && blocks_have_same_text_size(prev, next)
        && !is_labeled_line(next.first_line())
        && caption_are_overlapping(prev.last_line(), next.first_line().bbox)
        && (prev.lines_len() == 1 || prev.paragraph.alignment.is_none())
        && (next.lines_len() == 1 || next.paragraph.alignment.is_none())
}

fn different_lines_probability(
    prev: &IndexedBlock,
    next: &IndexedBlock,
    support_multi: bool,
    should_be_close: bool,
    page_lines: Option<&PageLines>,
) -> f32 {
    if prev.paragraph.is_hidden != next.paragraph.is_hidden {
        return 0.0;
    }
    if is_standalone_heading_break(prev, next)
        || is_hanging_indent_entry_break(prev, next)
        || is_bold_leadin_definition_break(prev, next, page_lines)
        || is_new_footnote_entry_break(prev, next)
    {
        return 0.0;
    }
    if is_toc_entry_line(prev.last_line())
        || (is_toc_entry_line(next.first_line())
            && !looks_like_toc_wrap_prefix(prev.last_line(), next.first_line()))
        || (is_short_standalone_page_number(prev.last_line())
            && is_short_standalone_page_number(next.first_line()))
    {
        return 0.0;
    }
    if page_lines.is_some_and(|pl| pl.is_empty_line_between(prev.last_line(), next.first_line()))
        && !is_footnote_superscript_continuation(prev.last_line(), next.first_line())
    {
        return 0.0;
    }
    let prob = match (prev.lines_len(), next.lines_len()) {
        (1, 1) => merge_leading_probability_lines(prev.last_line(), next.first_line()),
        (1, _) => merge_leading_probability_line_block(
            prev.last_line(),
            &next.paragraph.lines,
            should_be_close,
        ),
        (_, 1) => merge_leading_probability_block_line(
            &prev.paragraph.lines,
            next.first_line(),
            should_be_close,
        ),
        _ if support_multi => {
            merge_leading_probability_blocks(&prev.paragraph.lines, &next.paragraph.lines)
        }
        _ => 0.0,
    };
    if prob < DIFFERENT_LINES_PROBABILITY
        && is_footnote_superscript_continuation(prev.last_line(), next.first_line())
    {
        return DIFFERENT_LINES_PROBABILITY;
    }
    prob
}

fn starts_with_superscript_footnote_marker(line: &TextLine) -> bool {
    let mut non_ws = line.spans.iter().filter(|s| !s.is_whitespace_only());
    let Some(first) = non_ws.next() else {
        return false;
    };
    if first.format != crate::model::TextFormat::Superscript {
        return false;
    }
    let marker = first.text.trim();
    let is_marker = !marker.is_empty()
        && marker.len() <= 3
        && (marker.bytes().all(|b| b.is_ascii_digit())
            || marker.chars().all(|c| matches!(c, '*' | '†' | '‡' | '§')));
    is_marker && non_ws.any(|s| s.format != crate::model::TextFormat::Superscript)
}

fn is_new_footnote_entry_break(prev: &IndexedBlock, next: &IndexedBlock) -> bool {
    if !starts_with_superscript_footnote_marker(next.first_line()) {
        return false;
    }
    if starts_with_superscript_footnote_marker(prev.first_line()) {
        return true;
    }
    let prev_text = prev.last_line().text();
    let trimmed = prev_text.trim_end();
    trimmed.ends_with(['.', '!', '?', '。', '！', '？'])
}

fn is_footnote_superscript_continuation(prev: &TextLine, next: &TextLine) -> bool {
    let Some(last_span) = prev.spans.iter().rev().find(|s| !s.is_whitespace_only()) else {
        return false;
    };
    let trimmed_sup = last_span.text.trim();
    if last_span.format != crate::model::TextFormat::Superscript
        || trimmed_sup.is_empty()
        || trimmed_sup.len() > 3
        || !trimmed_sup.bytes().all(|b| b.is_ascii_digit())
    {
        return false;
    }
    let next_text = next.text();
    let starts_continuation = next_text
        .trim_start()
        .chars()
        .next()
        .is_some_and(char::is_lowercase);
    let dy = prev.baseline.0 - next.baseline.0;
    let fs = prev.font_size.0.max(next.font_size.0).max(6.0);
    starts_continuation
        && dy > 0.0
        && dy <= fs * 2.4
        && (prev.bbox.left.0 - next.bbox.left.0).abs() <= fs * 1.5
}

fn is_hanging_indent_entry_break(prev: &IndexedBlock, next: &IndexedBlock) -> bool {
    if prev.lines_len() < 2 {
        return false;
    }
    let fs = prev.first_line().font_size.0.max(6.0);
    let first_left = prev.first_line().bbox.left.0;
    let last_left = prev.last_line().bbox.left.0;
    let next_left = next.first_line().bbox.left.0;
    last_left > first_left + fs * 0.45 && (next_left - first_left).abs() <= fs * 0.40
}

fn starts_with_bold_leadin(line: &TextLine) -> bool {
    let mut non_ws = line.spans.iter().filter(|s| !s.is_whitespace_only());
    let Some(first) = non_ws.next() else {
        return false;
    };
    if !first.is_bold || first.text.trim().chars().count() > 28 {
        return false;
    }
    non_ws.any(|s| !s.is_bold)
}

fn is_bold_leadin_definition_break(
    prev: &IndexedBlock,
    next: &IndexedBlock,
    page_lines: Option<&PageLines>,
) -> bool {
    if !starts_with_bold_leadin(prev.first_line()) || !starts_with_bold_leadin(next.first_line()) {
        return false;
    }
    let fs = prev.first_line().font_size.0.max(6.0);
    if (prev.first_line().bbox.left.0 - next.first_line().bbox.left.0).abs() > fs * 0.5 {
        return false;
    }
    page_lines.is_none_or(|pl| !pl.is_full_line(prev.last_line(), next.first_line()))
}

fn is_standalone_heading_break(prev: &IndexedBlock, next: &IndexedBlock) -> bool {
    let prev_line = prev.last_line();
    let next_line = next.first_line();
    let prev_bold = is_uniform_bold_line(prev_line);
    let next_bold = is_uniform_bold_line(next_line);
    if next.lines_len() == 1
        && next_bold
        && !prev_bold
        && next_line.font_size.0 >= prev_line.font_size.0 * 0.95
        && is_short_heading_candidate_line(next_line)
    {
        return true;
    }
    if prev.lines_len() != 1 || !is_short_heading_candidate_line(prev_line) {
        return false;
    }
    let next_text = next_line.text();
    let next_trimmed = next_text.trim_start();
    if next_trimmed.chars().next().is_some_and(char::is_lowercase) {
        return false;
    }
    if prev_bold && !next_bold && prev_line.font_size.0 >= next_line.font_size.0 * 0.95 {
        return true;
    }
    // Standards often use regular-weight, larger numbered section titles.
    // Keep the following body line out of the title before heading inference.
    if is_numbered_heading_body_boundary(prev_line, next_line) {
        return true;
    }
    let prev_caps = is_all_caps_heading_line(prev_line);
    let next_caps = is_all_caps_heading_line(next_line);
    let prev_max_fs = prev_line
        .spans
        .iter()
        .map(|s| s.font_size.0)
        .fold(prev_line.font_size.0, f32::max);
    prev_caps
        && !next_caps
        && (prev_max_fs >= next_line.font_size.0 * 1.15
            || (prev_line.bbox.left.0 - next_line.bbox.left.0).abs() >= next_line.font_size.0 * 1.5)
}

pub(crate) fn is_numbered_heading_body_boundary(title: &TextLine, body: &TextLine) -> bool {
    title.font_size.0 >= body.font_size.0 * 1.15
        && is_short_heading_candidate_line(title)
        && super::text_utils::is_heading_numbering_prefix(&title.text())
}

fn is_uniform_bold_line(line: &TextLine) -> bool {
    let mut has_non_ws = false;
    for span in &line.spans {
        if !span.is_whitespace_only() {
            has_non_ws = true;
            if !span.is_bold {
                return false;
            }
        }
    }
    has_non_ws
}

fn is_short_heading_candidate_line(line: &TextLine) -> bool {
    let text = line.text();
    let trimmed = text.trim();
    !trimmed.is_empty()
        && trimmed.split_whitespace().count() <= 12
        && !trimmed.ends_with(['.', '。', ',', '，', ';', '；', ':'])
}

fn is_all_caps_heading_line(line: &TextLine) -> bool {
    let text = line.text();
    let mut alpha = 0usize;
    let mut upper = 0usize;
    for ch in text.chars() {
        if ch.is_alphabetic() {
            alpha += 1;
            if ch.is_uppercase() {
                upper += 1;
            }
        }
    }
    alpha >= 4 && upper == alpha
}

fn are_close_style(prev: &IndexedBlock, next: &IndexedBlock) -> bool {
    let (Some(a), Some(b)) = (
        prev.first_line().first_span(),
        next.first_line().first_span(),
    ) else {
        return false;
    };
    are_close_eps(
        prev.paragraph.font_size().0,
        next.paragraph.font_size().0,
        0.1,
    ) && are_close_eps(a.font_weight, b.font_weight, 0.1)
}

fn blocks_have_same_text_size(first: &IndexedBlock, second: &IndexedBlock) -> bool {
    let sizes_a = first.paragraph.distinct_font_sizes();
    let sizes_b = second.paragraph.distinct_font_sizes();
    sizes_a
        .iter()
        .any(|&a| sizes_b.iter().any(|&b| are_close(a, b)))
}

fn compute_usual_leadings(lines: &[TextLine]) -> HashMap<i64, f32> {
    let mut counts: HashMap<i64, HashMap<i64, usize>> = HashMap::new();
    for pair in lines.windows(2) {
        let (above, below) = (&pair[0], &pair[1]);
        let font_size = above.font_size.0;
        let distance = above.baseline.0 - below.baseline.0;
        if font_size > 0.0
            && are_close_eps(font_size, below.font_size.0, 0.1)
            && distance > MIN_LEADING * font_size
            && distance < MAX_LEADING * font_size
            && above.bbox.are_horizontally_overlapping(below.bbox)
        {
            let size_bucket = font_size_class(font_size);
            let leading_bucket = (distance / font_size / LEADING_CLASS_WIDTH).round() as i64;
            *counts
                .entry(size_bucket)
                .or_default()
                .entry(leading_bucket)
                .or_insert(0) += 1;
        }
    }
    let mut leadings = HashMap::new();
    for (size_bucket, map) in counts {
        let usual = most_common_leading(&map, MAX_SINGLE_LEADING)
            .or_else(|| most_common_leading(&map, MAX_LEADING));
        if let Some(bucket) = usual {
            leadings.insert(size_bucket, bucket as f32 * LEADING_CLASS_WIDTH);
        }
    }
    leadings
}

fn most_common_leading(counts: &HashMap<i64, usize>, max_leading: f32) -> Option<i64> {
    let mut best: Option<(i64, usize)> = None;
    for (&bucket, &count) in counts {
        if count < MIN_USUAL_LEADING_COUNT || (bucket as f32 * LEADING_CLASS_WIDTH) > max_leading {
            continue;
        }
        let better = match best {
            None => true,
            Some((best_bucket, best_count)) => {
                count > best_count || (count == best_count && bucket < best_bucket)
            }
        };
        if better {
            best = Some((bucket, count));
        }
    }
    best.map(|(bucket, _)| bucket)
}

fn font_size_class(font_size: f32) -> i64 {
    (font_size * 2.0).round() as i64
}

fn are_at_same_x(line: &TextLine, other: &TextLine) -> bool {
    (line.bbox.left.0 - other.bbox.left.0).abs() <= SAME_X_RATIO * line.font_size.0
}

fn is_cjk_breakable_char(ch: char) -> bool {
    super::text_utils::is_cjk_ideograph(ch)
        || ('\u{3040}'..='\u{30FF}').contains(&ch)
        || ('\u{AC00}'..='\u{D7AF}').contains(&ch)
}

fn first_word_width(line: &TextLine) -> f32 {
    for span in &line.spans {
        let chars: Vec<char> = span.text.chars().collect();
        let start = chars.iter().take_while(|&&c| is_pdf_whitespace(c)).count();
        if start == chars.len() {
            continue;
        }
        let mut end = start;
        if is_cjk_breakable_char(chars[start]) {
            end = start + 1;
        } else {
            while end < chars.len()
                && !is_pdf_whitespace(chars[end])
                && !is_cjk_breakable_char(chars[end])
            {
                end += 1;
            }
        }
        if let (Some(left), Some(right)) = (span.symbol_start_x(start), span.symbol_end_x(end - 1))
            && right >= left
        {
            return right - left;
        }
        return span.bbox.width().0 * (end - start) as f32 / chars.len() as f32;
    }
    0.0
}

fn is_short_standalone_page_number(line: &TextLine) -> bool {
    let text = line.text();
    let t = text.trim();
    (1..=3).contains(&t.len()) && t.bytes().all(|b| b.is_ascii_digit())
}

pub(crate) fn is_toc_entry_line(line: &TextLine) -> bool {
    let raw = line.text();
    let trimmed = raw.trim();
    let Some(before_page) = strip_toc_page_number(trimmed) else {
        return false;
    };
    has_toc_dot_leader(before_page)
}

fn strip_toc_page_number(trimmed: &str) -> Option<&str> {
    let end_ws = trimmed.trim_end_matches(|c: char| is_pdf_whitespace(c));
    let mut split_at = end_ws.len();
    for (idx, ch) in end_ws.char_indices().rev() {
        if ch.is_ascii_alphanumeric() || ch == '-' {
            split_at = idx;
        } else {
            break;
        }
    }
    let tail = &end_ws[split_at..];
    if tail.is_empty() || tail.len() > 7 {
        return None;
    }
    let is_digits = tail.chars().all(|c| c.is_ascii_digit());
    let is_roman = tail.len() <= 5
        && tail
            .chars()
            .all(|c| matches!(c, 'i' | 'v' | 'x' | 'I' | 'V' | 'X'));
    let is_section_page = tail.split_once('-').is_some_and(|(sec, num)| {
        (1..=2).contains(&sec.len())
            && sec.chars().all(|c| c.is_ascii_alphabetic())
            && (1..=4).contains(&num.len())
            && num.chars().all(|c| c.is_ascii_digit())
    });
    if !is_digits && !is_roman && !is_section_page {
        return None;
    }
    Some(&end_ws[..split_at])
}

fn has_toc_dot_leader(prefix: &str) -> bool {
    let mut dots = 0usize;
    for ch in prefix.chars().rev() {
        if is_pdf_whitespace(ch) {
            continue;
        }
        if matches!(ch, '.' | '·' | '•' | '…' | '．' | '⋯') {
            dots += if ch == '…' || ch == '⋯' { 3 } else { 1 };
            if dots >= 3 {
                return true;
            }
        } else {
            break;
        }
    }
    false
}

pub(crate) fn looks_like_toc_wrap_prefix(prev: &TextLine, next: &TextLine) -> bool {
    let next_raw = next.text();
    let Some(prefix) = strip_toc_page_number(next_raw.trim()) else {
        return false;
    };
    let title_part = prefix
        .trim_end_matches(|c: char| {
            is_pdf_whitespace(c) || matches!(c, '.' | '·' | '•' | '…' | '．' | '⋯')
        })
        .trim();
    if title_part.is_empty() {
        return true;
    }
    let starts_lower = title_part
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_lowercase());
    let prev_raw = prev.text();
    let prev_trimmed = prev_raw.trim();
    starts_lower && !prev_trimmed.ends_with(['.', '?', '!', '。', ':']) && are_at_same_x(prev, next)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        BBox, FontSize, LooseBBox, PageIndex, PaintOrder, Pt, Rgba, RotationDeg, StyledSpan,
        TextFormat, TextRenderMode,
    };

    fn make_line(y: f32, text: &str) -> LayoutNode {
        let bbox = BBox::new(60.0, y, 360.0, y + 12.0);
        let span = StyledSpan {
            text: text.to_string(),
            bbox,
            loose_bbox: LooseBBox::new(bbox),
            origin_x: Pt(60.0),
            baseline: Pt(y + 2.0),
            font_name: "Arial".to_string(),
            font_size: FontSize(11.0),
            font_weight: 400.0,
            is_bold: false,
            is_italic: false,
            is_monospace: false,
            rotation: RotationDeg(0.0),
            fill_color: Rgba::new(0, 0, 0, 255),
            stroke_color: None,
            render_mode: TextRenderMode::Fill,
            paint_order: PaintOrder::new(0),
            format: TextFormat::Normal,
            is_strikethrough: false,
            is_underlined: false,
            is_hidden: false,
            uri: None,
            symbol_ends: Vec::new(),
            glyph_boxes: Vec::new(),
            preceded_by_space: false,
            followed_by_space: false,
            ends_with_pdf_hyphen: false,
        };
        LayoutNode::TextLine(TextLine::from_span(PageIndex::from_zero_based(0), span))
    }

    #[test]
    fn toc_dot_leader_entries_stay_on_separate_paragraphs() {
        let nodes = vec![
            make_line(700.0, "Overview .................................... 17"),
            make_line(684.0, "Generation .................................. 22"),
            make_line(668.0, "Grids and storage ........................... 38"),
        ];
        let out = process_page_paragraphs(nodes);
        assert_eq!(out.len(), 3);
    }
}
