use super::{
    caption,
    color::is_near_white_fill,
    filter::FilteredPage,
    text_utils::{
        TO_LINE_PROBABILITY_THRESHOLD, count_one_line_probability, is_labeled_line, is_page_label,
        should_insert_space_between_spans,
    },
};
use crate::model::{
    BBox, Bounded, FigureNode, FigureOrigin, FilledRect, ImageBox, ImageNode, ImageOrigin,
    ImageSlot, LayoutConfig, LayoutNode, LineArtNode, LineOrientation, LinkAnnot, PageIndex,
    Paragraph, StyledSpan, TextLine, VectorLine, is_pdf_whitespace, sanitize_uri,
};

const VERTICAL_CENTER_TOLERANCE: f32 = 0.2;
const MIN_HORIZONTAL_OVERLAP_RATIO: f32 = 0.8;
const MAX_LINE_TO_TEXT_WIDTH_RATIO: f32 = 1.5;
const MAX_RULE_THICKNESS: f32 = 2.0;
const MAX_RULE_TO_TEXT_HEIGHT_RATIO: f32 = 0.25;
const UNDERLINED_TEXT_EPSILONS: [f32; 3] = [0.08, 0.35, 0.3];

const MIN_COLUMN_GAP: f32 = 6.0;
const MIN_COLUMN_ROW_DISTANCE: f32 = 1.8;
const MAX_COLUMN_ROW_DISTANCE: f32 = 4.0;
const MAX_COLUMN_BLOCK_LINES: usize = 3;
const MAX_LEADER_HEIGHT: f32 = 0.3;
const MAX_LEADER_END_GAP: f32 = 3.0;
const MIN_UNDERLINED_WIDTH: f32 = 0.5;
const MAX_ROW_BASELINE_DIFF: f32 = 0.25;
const MAX_LABEL_ALIGNMENT_DIFF: f32 = 0.25;
const MIN_NUMBERED_ROWS: usize = 3;
const MAX_CELL_BASELINE_DIFF: f32 = 0.5;
const MAX_CELL_LINE_DISTANCE: f32 = 2.0;
const LIST_LABEL_HEIGHT_EPSILON: f32 = 2.5;
const LINK_EDGE_TOLERANCE: f32 = 0.5;

#[derive(Clone, Copy)]
struct HorizontalRule {
    left: f32,
    right: f32,
    center_y: f32,
    width: f32,
    thickness: f32,
}

impl HorizontalRule {
    fn from_vector_line(line: &VectorLine) -> Option<Self> {
        if line.orientation != LineOrientation::Horizontal {
            return None;
        }
        let bbox = line.bbox();
        Some(Self {
            left: bbox.left.0,
            right: bbox.right.0,
            center_y: bbox.center().1.0,
            width: bbox.width().0,
            thickness: line.thickness.0,
        })
    }
}

pub fn apply_text_decorations(
    spans: &mut [StyledSpan],
    lines: &[VectorLine],
    detect_strikethrough: bool,
) -> Vec<bool> {
    apply_text_decorations_with_protected_lines(spans, lines, detect_strikethrough, &[])
}

pub(crate) fn apply_text_decorations_with_protected_lines(
    spans: &mut [StyledSpan],
    lines: &[VectorLine],
    detect_strikethrough: bool,
    protected: &[bool],
) -> Vec<bool> {
    let mut used = vec![false; lines.len()];
    if lines.is_empty() || spans.is_empty() {
        return used;
    }
    let rules: Vec<Option<HorizontalRule>> =
        lines.iter().map(HorizontalRule::from_vector_line).collect();
    let vertical_lines: Vec<(f32, f32, f32)> = if detect_strikethrough {
        lines
            .iter()
            .filter_map(|line| {
                let dx = (line.end.0.0 - line.start.0.0).abs();
                let dy = (line.end.1.0 - line.start.1.0).abs();
                if dx <= 1.5 && dy >= 6.0 {
                    let x = (line.start.0.0 + line.end.0.0) * 0.5;
                    let bottom = line.start.1.0.min(line.end.1.0);
                    let top = line.start.1.0.max(line.end.1.0);
                    Some((x, bottom, top))
                } else {
                    None
                }
            })
            .collect()
    } else {
        Vec::new()
    };
    let mut underline_candidates: Vec<Vec<usize>> = vec![Vec::new(); lines.len()];
    let mut strike_matches = Vec::new();
    for (line_idx, rule_opt) in rules.iter().enumerate() {
        let Some(rule) = *rule_opt else {
            continue;
        };
        if protected.get(line_idx).copied().unwrap_or(false) {
            continue;
        }
        strike_matches.clear();
        for (idx, span) in spans.iter().enumerate() {
            if span.is_empty() || span.is_whitespace_only() {
                continue;
            }
            if detect_strikethrough && is_strikethrough_rule(rule, span) {
                strike_matches.push(idx);
            }
            if is_underline_rule(rule, span) {
                underline_candidates[line_idx].push(idx);
            }
        }
        if detect_strikethrough
            && is_valid_decoration_match(rule, spans, &strike_matches)
            && has_contiguous_decoration_text(spans, &strike_matches)
            && !is_math_fraction_bar(rule, spans, &strike_matches)
            && !is_crossed_by_vertical_grid_line(rule, &vertical_lines)
        {
            used[line_idx] = true;
            for &idx in &strike_matches {
                spans[idx].is_strikethrough = true;
            }
        }
    }
    let underline_valid: Vec<bool> = rules
        .iter()
        .enumerate()
        .map(|(i, r)| {
            r.is_some_and(|rule| is_valid_decoration_match(rule, spans, &underline_candidates[i]))
        })
        .collect();
    let table_rule_protected = find_collinear_table_rule_segments(&rules, &underline_valid);
    for (line_idx, is_valid) in underline_valid.into_iter().enumerate() {
        if is_valid && !table_rule_protected[line_idx] {
            used[line_idx] = true;
            for &idx in &underline_candidates[line_idx] {
                spans[idx].is_underlined = true;
            }
        }
    }
    used
}

fn has_contiguous_decoration_text(spans: &[StyledSpan], indices: &[usize]) -> bool {
    let Some(&first) = indices.first() else {
        return false;
    };
    let baseline = spans[first].baseline.0;
    let font = spans[first].font_size.0.max(1.0);
    if indices
        .iter()
        .any(|&idx| (spans[idx].baseline.0 - baseline).abs() > font * 0.4)
    {
        return false;
    }
    let mut boxes: Vec<_> = indices.iter().map(|&idx| spans[idx].bbox).collect();
    boxes.sort_by(|a, b| a.left.0.total_cmp(&b.left.0));
    boxes
        .windows(2)
        .all(|w| w[1].left.0 - w[0].right.0 <= font * 1.2)
}

fn find_collinear_table_rule_segments(
    rules: &[Option<HorizontalRule>],
    underline_valid: &[bool],
) -> Vec<bool> {
    let mut indexed: Vec<(usize, HorizontalRule)> = rules
        .iter()
        .enumerate()
        .filter_map(|(idx, r)| {
            (*r).filter(|rule| rule.thickness <= MAX_RULE_THICKNESS)
                .map(|rule| (idx, rule))
        })
        .collect();
    let mut protected = vec![false; rules.len()];
    if indexed.len() < 2 {
        return protected;
    }
    indexed.sort_by(|a, b| {
        b.1.center_y
            .total_cmp(&a.1.center_y)
            .then_with(|| a.1.left.total_cmp(&b.1.left))
    });
    let mut pos = 0;
    while pos < indexed.len() {
        let mut end = pos + 1;
        let base_y = indexed[pos].1.center_y;
        while end < indexed.len() && (indexed[end].1.center_y - base_y).abs() <= 1.2 {
            end += 1;
        }
        mark_collinear_row_chains(&mut indexed[pos..end], underline_valid, &mut protected);
        pos = end;
    }
    protected
}

fn mark_collinear_row_chains(
    row: &mut [(usize, HorizontalRule)],
    underline_valid: &[bool],
    protected: &mut [bool],
) {
    if row.len() < 2 {
        return;
    }
    row.sort_by(|a, b| a.1.left.total_cmp(&b.1.left));
    let mut start = 0;
    while start < row.len() {
        let mut end = start + 1;
        let mut max_right = row[start].1.right;
        let mut distinct_advance = 1usize;
        while end < row.len() && row[end].1.left <= max_right + 4.0 {
            if row[end].1.right > max_right + 1.0 {
                distinct_advance += 1;
            }
            max_right = max_right.max(row[end].1.right);
            end += 1;
        }
        let chain = &row[start..end];
        if distinct_advance >= 2 && chain.iter().any(|&(idx, _)| !underline_valid[idx]) {
            for &(idx, _) in chain {
                protected[idx] = true;
            }
        }
        start = end;
    }
}

pub fn is_strikethrough_line(line: &VectorLine, span: &StyledSpan) -> bool {
    let Some(rule) = HorizontalRule::from_vector_line(line) else {
        return false;
    };
    is_strikethrough_rule(rule, span)
        && span.bbox.width().0 > 0.0
        && rule.width / span.bbox.width().0 <= MAX_LINE_TO_TEXT_WIDTH_RATIO
}

pub fn is_underline_line(line: &VectorLine, span: &StyledSpan) -> bool {
    let Some(rule) = HorizontalRule::from_vector_line(line) else {
        return false;
    };
    is_underline_rule(rule, span)
        && span.bbox.width().0 > 0.0
        && rule.width / span.bbox.width().0 <= MAX_LINE_TO_TEXT_WIDTH_RATIO
}

fn is_crossed_by_vertical_grid_line(
    rule: HorizontalRule,
    vertical_lines: &[(f32, f32, f32)],
) -> bool {
    vertical_lines.iter().any(|&(vx, v_bottom, v_top)| {
        vx > rule.left + 2.0
            && vx < rule.right - 2.0
            && rule.center_y > v_bottom + 2.0
            && rule.center_y < v_top - 2.0
    })
}

fn is_strikethrough_rule(rule: HorizontalRule, span: &StyledSpan) -> bool {
    let height = span.bbox.height().0;
    if height <= 0.0 {
        return false;
    }
    let max_thickness = MAX_RULE_THICKNESS.min(height * MAX_RULE_TO_TEXT_HEIGHT_RATIO);
    if rule.thickness > max_thickness {
        return false;
    }
    let fs = span.font_size.0;
    if fs > 0.0 {
        let ink_low = span.baseline.0 - fs * 0.10;
        let ink_high = span.baseline.0 + fs * 0.85;
        if rule.center_y < ink_low || rule.center_y > ink_high {
            return false;
        }
    }
    let center_y = span.bbox.center().1.0;
    if (rule.center_y - center_y).abs() > height * VERTICAL_CENTER_TOLERANCE {
        return false;
    }
    let overlap = rule.right.min(span.bbox.right.0) - rule.left.max(span.bbox.left.0);
    let width = span.bbox.width().0;
    overlap > 0.0 && width > 0.0 && (overlap / width) >= MIN_HORIZONTAL_OVERLAP_RATIO
}

fn is_underline_rule(rule: HorizontalRule, span: &StyledSpan) -> bool {
    let height = span.bbox.height().0;
    if height <= 0.0 {
        return false;
    }
    if rule.thickness >= UNDERLINED_TEXT_EPSILONS[2] * height {
        return false;
    }
    let baseline = span.baseline.0;
    let lower_bound = baseline - UNDERLINED_TEXT_EPSILONS[1] * height;
    if rule.center_y > baseline || rule.center_y < lower_bound {
        return false;
    }
    let overlap = (rule.right - span.bbox.left.0).min(span.bbox.right.0 - rule.left);
    overlap > UNDERLINED_TEXT_EPSILONS[0] * span.bbox.width().0
}

const MATH_FONT_TOKENS: [&[u8]; 6] = [b"math", b"cmmi", b"cmsy", b"cmex", b"stix", b"mtex"];

fn contains_ascii_ignore_case(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window.eq_ignore_ascii_case(needle))
}

pub(crate) fn is_math_font_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    MATH_FONT_TOKENS
        .iter()
        .any(|token| contains_ascii_ignore_case(bytes, token))
}

fn is_math_fraction_bar(rule: HorizontalRule, spans: &[StyledSpan], indices: &[usize]) -> bool {
    if !indices
        .iter()
        .any(|&i| is_math_font_name(&spans[i].font_name))
    {
        return false;
    }
    spans.iter().enumerate().any(|(i, s)| {
        !indices.contains(&i)
            && !s.is_empty()
            && !s.is_whitespace_only()
            && rule.right.min(s.bbox.right.0) - rule.left.max(s.bbox.left.0) > 0.0
            && s.baseline.0 >= rule.center_y
            && s.baseline.0 <= rule.center_y + (s.font_size.0.max(8.0) * 2.0)
    })
}

fn is_valid_decoration_match(
    rule: HorizontalRule,
    spans: &[StyledSpan],
    indices: &[usize],
) -> bool {
    if indices.is_empty() {
        return false;
    }
    let total_width: f32 = indices.iter().map(|&i| spans[i].bbox.width().0).sum();
    total_width > 0.0 && rule.width / total_width <= MAX_LINE_TO_TEXT_WIDTH_RATIO
}

pub fn build_page_lines(mut filtered: FilteredPage, config: &LayoutConfig) -> Vec<LayoutNode> {
    let used_lines = apply_text_decorations(
        &mut filtered.spans,
        &filtered.lines,
        config.detect_strikethrough,
    );
    build_page_lines_with_used(filtered, &used_lines, config)
}

pub(crate) fn build_page_lines_with_used(
    filtered: FilteredPage,
    used_lines: &[bool],
    config: &LayoutConfig,
) -> Vec<LayoutNode> {
    build_page_lines_with_context(filtered, used_lines, &[], config, false)
}

pub(crate) fn build_page_lines_with_context(
    filtered: FilteredPage,
    used_lines: &[bool],
    table_boxes: &[BBox],
    config: &LayoutConfig,
    has_ocr_text_layer: bool,
) -> Vec<LayoutNode> {
    let (mut lines, used_arts) = process_text_lines_with_usage(
        filtered.page,
        filtered.spans,
        &filtered.line_arts,
        &filtered.lines,
        config,
        has_ocr_text_layer,
    );
    if config.include_links && !filtered.links.is_empty() {
        bind_uri_links(&mut lines, &filtered.links);
    }
    let line_art_nodes = build_line_art_nodes(
        filtered.page,
        filtered.page_box,
        &lines,
        &filtered.lines,
        used_lines,
        &filtered.line_arts,
        &used_arts,
        &filtered.rects,
        table_boxes,
        config,
    );
    let nodes = interleave_images(filtered.page, lines, filtered.images);
    let nodes = split_wide_two_column_page_lines(nodes, filtered.page_box, table_boxes);
    let nodes = split_two_column_blocks(nodes);
    interleave_line_arts(nodes, line_art_nodes)
}

pub fn process_text_lines(
    page: PageIndex,
    spans: Vec<StyledSpan>,
    line_arts: &[BBox],
    vector_lines: &[VectorLine],
    config: &LayoutConfig,
) -> Vec<TextLine> {
    process_text_lines_with_usage(page, spans, line_arts, vector_lines, config, false).0
}

fn process_text_lines_with_usage(
    page: PageIndex,
    spans: Vec<StyledSpan>,
    line_arts: &[BBox],
    vector_lines: &[VectorLine],
    config: &LayoutConfig,
    has_ocr_text_layer: bool,
) -> (Vec<TextLine>, Vec<bool>) {
    let mut lines = group_spans_into_lines(page, spans, has_ocr_text_layer);
    if !has_ocr_text_layer {
        super::math_scripts::attach(&mut lines);
    }
    keep_labels_with_their_text(&mut lines);
    merge_interleaved_same_baseline_lines(&mut lines);
    for line in &mut lines {
        sort_and_insert_spaces(line, config.space_ratio, has_ocr_text_layer);
    }
    lines = keep_lines_of_wrapped_cells_together(lines);
    lines = join_rows_with_leaders(lines, line_arts, vector_lines);
    lines = join_rows_of_numbered_tables(lines);
    let used_arts = link_connected_line_art_bullets(&mut lines, line_arts);
    (lines, used_arts)
}

fn group_spans_into_lines(
    page: PageIndex,
    spans: Vec<StyledSpan>,
    has_ocr_text_layer: bool,
) -> Vec<TextLine> {
    let mut lines: Vec<TextLine> = Vec::new();
    let mut pending_whitespace = false;
    let mut prev_followed_by_space = false;
    for mut span in spans {
        if span.is_empty() || span.is_whitespace_only() {
            if span.is_whitespace_only() && !span.is_empty() {
                pending_whitespace = true;
            }
            continue;
        }
        if pending_whitespace || prev_followed_by_space {
            span.preceded_by_space = true;
            pending_whitespace = false;
        }
        prev_followed_by_space = span.followed_by_space;
        let starts_new = match lines.last_mut() {
            None => true,
            Some(prev_line) => {
                if prev_line.is_hidden != span.is_hidden
                    || has_stacked_horizontal_overlap(prev_line, &span)
                {
                    true
                } else {
                    let prob = count_one_line_probability(prev_line, &mut span);
                    if has_ocr_text_layer {
                        if span.render_mode.is_invisible()
                            && matches!(
                                span.format,
                                crate::model::TextFormat::Superscript
                                    | crate::model::TextFormat::Subscript
                            )
                        {
                            span.format = crate::model::TextFormat::Normal;
                        }
                        for existing in &mut prev_line.spans {
                            if existing.render_mode.is_invisible()
                                && matches!(
                                    existing.format,
                                    crate::model::TextFormat::Superscript
                                        | crate::model::TextFormat::Subscript
                                )
                            {
                                existing.format = crate::model::TextFormat::Normal;
                            }
                        }
                    }
                    prob < TO_LINE_PROBABILITY_THRESHOLD
                }
            }
        };
        if starts_new {
            lines.push(TextLine::from_span(page, span));
        } else {
            lines.last_mut().unwrap().push_span(span);
        }
    }
    lines
}

fn has_stacked_horizontal_overlap(line: &TextLine, span: &StyledSpan) -> bool {
    if span.is_whitespace_only() {
        return false;
    }
    let span_w = span.bbox.width().0;
    if span_w <= 0.0 {
        return false;
    }
    for existing in &line.spans {
        if existing.is_whitespace_only() {
            continue;
        }
        let min_fs = existing.font_size.0.min(span.font_size.0).max(4.0);
        let max_fs = existing.font_size.0.max(span.font_size.0);
        if max_fs > min_fs * 1.35 {
            continue;
        }
        if (existing.baseline.0 - span.baseline.0).abs() <= min_fs * 0.45 {
            continue;
        }
        let overlap = existing.bbox.horizontal_overlap(span.bbox);
        let min_w = existing.bbox.width().0.min(span_w);
        if overlap > 2.0 && min_w > 0.0 && overlap >= min_w * 0.25 {
            return true;
        }
    }
    false
}

fn merge_interleaved_same_baseline_lines(lines: &mut Vec<TextLine>) {
    if lines.len() < 2 {
        return;
    }
    let mut i = 0;
    while i < lines.len() {
        let mut j = i + 1;
        while j < lines.len() {
            if can_merge_interleaved_line(&lines[i], &lines[j]) {
                let donor = lines.remove(j);
                for span in donor.spans {
                    if !span.is_empty() && !span.is_whitespace_only() {
                        lines[i].push_span(span);
                    }
                }
            } else {
                j += 1;
            }
        }
        i += 1;
    }
}

fn can_merge_interleaved_line(host: &TextLine, donor: &TextLine) -> bool {
    if host.is_hidden != donor.is_hidden
        || host.rotation.0.to_radians().sin().abs() > 0.1
        || donor.rotation.0.to_radians().sin().abs() > 0.1
    {
        return false;
    }
    let min_fs = host.font_size.0.min(donor.font_size.0).max(4.0);
    let max_fs = host.font_size.0.max(donor.font_size.0);
    if max_fs > min_fs * 1.65 || (host.baseline.0 - donor.baseline.0).abs() > min_fs * 0.28 {
        return false;
    }
    let v_overlap = (host.bbox.top.0.min(donor.bbox.top.0)
        - host.bbox.bottom.0.max(donor.bbox.bottom.0))
    .max(0.0);
    let min_h = host.bbox.height().0.min(donor.bbox.height().0).max(1.0);
    if v_overlap / min_h < 0.55 {
        return false;
    }
    let interleaved = host.bbox.horizontal_overlap(donor.bbox) > 0.0;
    let gap = (donor.bbox.left.0 - host.bbox.right.0).max(host.bbox.left.0 - donor.bbox.right.0);
    if !interleaved && gap > max_fs * 0.75 {
        return false;
    }
    !spans_horizontally_collide(&host.spans, &donor.spans)
}

fn spans_horizontally_collide(a: &[StyledSpan], b: &[StyledSpan]) -> bool {
    for sa in a.iter().filter(|s| !s.is_whitespace_only()) {
        for sb in b.iter().filter(|s| !s.is_whitespace_only()) {
            let overlap = sa.bbox.horizontal_overlap(sb.bbox);
            let min_w = sa.bbox.width().0.min(sb.bbox.width().0);
            if overlap > 1.0 && min_w > 0.0 && overlap >= min_w * 0.25 {
                return true;
            }
        }
    }
    false
}

fn keep_labels_with_their_text(lines: &mut Vec<TextLine>) {
    let mut i = 0;
    while i < lines.len() {
        if lines[i].spans.len() < 2 {
            i += 1;
            continue;
        }
        let mut sorted = lines[i].spans.clone();
        sorted.sort_by(|a, b| a.bbox.left.0.total_cmp(&b.bbox.left.0));
        let min_gap = MIN_COLUMN_GAP * sorted[0].font_size.0;
        let mut far = 1;
        while far < sorted.len() && sorted[far].bbox.left.0 - sorted[far - 1].bbox.right.0 < min_gap
        {
            far += 1;
        }
        if far == sorted.len() {
            i += 1;
            continue;
        }
        let page = lines[i].page;
        let hidden = lines[i].is_hidden;
        let Some(label) = TextLine::from_spans(page, sorted[..far].to_vec()) else {
            i += 1;
            continue;
        };
        if !is_list_number_label(label.text().trim()) {
            i += 1;
            continue;
        }
        let Some(text_idx) =
            find_text_of_label(lines, &label, sorted[far].bbox.left.0, min_gap, hidden)
        else {
            i += 1;
            continue;
        };
        let mut label_and_text = sorted[..far].to_vec();
        let target_line = lines.remove(text_idx);
        label_and_text.extend(target_line.spans);
        if text_idx < i {
            i -= 1;
        }
        lines[i] = TextLine::from_spans(page, label_and_text).unwrap();
        lines.insert(
            i + 1,
            TextLine::from_spans(page, sorted[far..].to_vec()).unwrap(),
        );
        i += 1;
    }
}

fn is_list_number_label(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.len() < 2 || bytes.len() > 4 {
        return false;
    }
    let last = *bytes.last().unwrap();
    (last == b'.' || last == b')') && bytes[..bytes.len() - 1].iter().all(u8::is_ascii_digit)
}

fn find_text_of_label(
    lines: &[TextLine],
    label: &TextLine,
    far_x: f32,
    max_gap: f32,
    hidden: bool,
) -> Option<usize> {
    let mut best: Option<usize> = None;
    for (idx, other) in lines.iter().enumerate() {
        let gap = other.bbox.left.0 - label.bbox.right.0;
        if gap >= 0.0
            && gap < max_gap
            && other.bbox.right.0 <= far_x
            && other.is_hidden == hidden
            && are_on_one_row(label, other)
            && best.is_none_or(|b| other.bbox.left.0 < lines[b].bbox.left.0)
        {
            best = Some(idx);
        }
    }
    best
}

const TRACKED_LETTER_GAP_RATIO: f32 = 0.44;

fn is_all_caps_or_digits_span(span: &StyledSpan) -> bool {
    let mut has_alpha = false;
    for ch in span.text.chars() {
        if ch.is_alphabetic() {
            has_alpha = true;
            if !ch.is_uppercase() {
                return false;
            }
        }
    }
    has_alpha
}

fn tracked_letter_gap_ratio_for_run(spans: &[StyledSpan], font_size: f32) -> Option<f32> {
    if font_size <= 0.0 || spans.len() < 2 {
        return None;
    }
    let mut total_non_space_pairs = 0usize;
    let mut tracked_gaps: Vec<f32> = Vec::new();
    for pair in spans.windows(2) {
        let (left, right) = (&pair[0], &pair[1]);
        if left.followed_by_space || right.preceded_by_space {
            continue;
        }
        let l_ch = left.text.chars().rev().find(|c| !c.is_whitespace());
        let r_ch = right.text.chars().find(|c| !c.is_whitespace());
        let (Some(lc), Some(rc)) = (l_ch, r_ch) else {
            continue;
        };
        if !(lc.is_alphanumeric() && rc.is_alphanumeric()) {
            continue;
        }
        total_non_space_pairs += 1;
        let gap = right.bbox.left.0 - left.bbox.right.0;
        if gap > font_size * 0.08 && gap <= font_size * TRACKED_LETTER_GAP_RATIO {
            tracked_gaps.push(gap);
        }
    }
    let has_single_char_span = spans.iter().any(|s| {
        s.text.trim().chars().count() == 1 && s.text.trim().chars().all(char::is_alphabetic)
    });
    if (tracked_gaps.len() < 2 && !has_single_char_span)
        || tracked_gaps.is_empty()
        || tracked_gaps.len() * 2 < total_non_space_pairs
    {
        return None;
    }
    tracked_gaps.sort_by(f32::total_cmp);
    // Use the lower-quartile intra-word letter gap so a wider inter-word space on a
    // tracked all-caps line (e.g., "OF COMPLETION") is not collapsed into one word.
    let base_gap = tracked_gaps[tracked_gaps.len() / 4];
    let adaptive = (base_gap * 1.65 / font_size).clamp(0.22, TRACKED_LETTER_GAP_RATIO);
    Some(adaptive)
}

fn tracked_letter_run_params(
    spans: &[StyledSpan],
    line_font_size: f32,
) -> Vec<Option<(usize, f32, f32)>> {
    let mut params = vec![None; spans.len()];
    let mut i = 0usize;
    let mut run_id = 0usize;
    while i < spans.len() {
        if !is_all_caps_or_digits_span(&spans[i]) {
            i += 1;
            continue;
        }
        let run_fs = spans[i].font_size.0.max(0.0);
        let effective_fs = if run_fs > 0.0 { run_fs } else { line_font_size };
        let start = i;
        i += 1;
        while i < spans.len() && is_all_caps_or_digits_span(&spans[i]) {
            let s_fs = spans[i].font_size.0.max(0.0);
            let max_fs = effective_fs.max(s_fs).max(1.0);
            if s_fs > 0.0 && (s_fs - effective_fs).abs() > max_fs * 0.15 {
                break;
            }
            i += 1;
        }
        let run = &spans[start..i];
        let is_whole_line = start == 0 && i == spans.len();
        if (is_whole_line || run.len() >= 4)
            && let Some(ratio) = tracked_letter_gap_ratio_for_run(run, effective_fs)
        {
            for slot in &mut params[start..i] {
                *slot = Some((run_id, ratio, effective_fs));
            }
            run_id += 1;
        }
    }
    params
}

const OCR_FRAGMENT_GAP_RATIO: f32 = 0.45;

fn is_fragmented_ocr_line(spans: &[StyledSpan], font_size: f32) -> bool {
    let mut alphabetic_pairs = 0;
    let mut fragmented_pairs = 0;
    for pair in spans.windows(2) {
        let (left, right) = (&pair[0], &pair[1]);
        if !left.render_mode.is_invisible()
            || !right.render_mode.is_invisible()
            || !left.text.ends_with(|ch: char| ch.is_ascii_alphabetic())
            || !right.text.starts_with(|ch: char| ch.is_ascii_alphabetic())
        {
            continue;
        }
        alphabetic_pairs += 1;
        let gap = right.bbox.left.0 - left.bbox.right.0;
        if !left.followed_by_space
            && !right.preceded_by_space
            && (left.text.len() == 1 || right.text.len() == 1)
            && (0.0..=font_size * OCR_FRAGMENT_GAP_RATIO).contains(&gap)
        {
            fragmented_pairs += 1;
        }
    }
    fragmented_pairs >= 5 && fragmented_pairs * 2 >= alphabetic_pairs
}

fn sort_and_insert_spaces(line: &mut TextLine, space_ratio: f32, has_ocr_text_layer: bool) {
    if line.spans.len() <= 1 {
        return;
    }
    line.spans
        .sort_by(|a, b| a.bbox.left.0.total_cmp(&b.bbox.left.0));
    let font_size = line.font_size.0;
    let fragmented = has_ocr_text_layer && is_fragmented_ocr_line(&line.spans, font_size);
    let tracked_runs = tracked_letter_run_params(&line.spans, font_size);
    let mut old = std::mem::take(&mut line.spans).into_iter().enumerate();
    let mut spaced = Vec::with_capacity(tracked_runs.len() * 2);
    let (mut prev_idx, first) = old.next().unwrap();
    let mut prev_end = first.bbox.right.0;
    let mut prev_followed = first.followed_by_space;
    spaced.push(first);
    for (idx, span) in old {
        let gap = span.bbox.left.0 - prev_end;
        let had_space = span.preceded_by_space || prev_followed;
        let prev_ref = spaced.last().unwrap();
        let (effective_font_size, ratio, effective_had_space) =
            if fragmented && prev_ref.render_mode.is_invisible() && span.render_mode.is_invisible()
            {
                (
                    font_size,
                    space_ratio.max(OCR_FRAGMENT_GAP_RATIO),
                    had_space,
                )
            } else if let (Some((prev_run, tr, run_fs)), Some((cur_run, _, _))) =
                (tracked_runs[prev_idx], tracked_runs[idx])
                && prev_run == cur_run
            {
                let eff_ratio = space_ratio.max(tr);
                // Ignore noisy synthetic space flags on intra-word tracked letter gaps;
                // real inter-word spaces exceed `run_fs * eff_ratio`.
                let keep_space = had_space && gap > run_fs * eff_ratio;
                (run_fs, eff_ratio, keep_space)
            } else {
                (font_size, space_ratio, had_space)
            };
        if should_insert_space_between_spans(
            prev_ref,
            &span,
            gap,
            effective_font_size,
            ratio,
            effective_had_space,
        ) {
            spaced.push(StyledSpan::space(prev_end, span.bbox.left.0, &span));
        }
        prev_idx = idx;
        prev_end = span.bbox.right.0;
        prev_followed = span.followed_by_space;
        spaced.push(span);
    }
    line.spans = spaced;
}

fn keep_lines_of_wrapped_cells_together(mut lines: Vec<TextLine>) -> Vec<TextLine> {
    let snapshot = lines.clone();
    let mut bottoms_of_rests: Vec<Option<f32>> = vec![None; lines.len()];
    let mut i = 0;
    while i < lines.len() {
        let parts = get_line_parts(&lines[i]);
        if parts.len() < 2 {
            i += 1;
            continue;
        }
        let mut part: Option<usize> = None;
        let mut end = i + 1;
        let mut last_baseline = lines[i].baseline.0;
        while end < lines.len() {
            let Some(other_part) =
                get_part_of_other_line(&lines[i], &parts, last_baseline, &lines[end])
            else {
                break;
            };
            if part.is_some_and(|p| p != other_part) {
                break;
            }
            part = Some(other_part);
            last_baseline = lines[end].baseline.0;
            end += 1;
        }
        let Some(part_idx) = part else {
            i += 1;
            continue;
        };
        let bottom = last_baseline.min(bottoms_of_rests[i].unwrap_or(f32::INFINITY));
        if !is_row_of_table(
            &lines[i],
            bottom,
            parts[part_idx],
            parts[part_idx + 1],
            &snapshot,
        ) {
            i += 1;
            continue;
        }
        let Some((mut row, rest)) = split_line_at(&lines[i], parts[part_idx + 1].0) else {
            i += 1;
            continue;
        };
        if end < lines.len() && is_part_before_row(&lines[end], &lines[i], parts[0]) {
            let before = lines.remove(end);
            bottoms_of_rests.remove(end);
            row = concat_lines_with_space(before, row);
        }
        lines[i] = row;
        lines.insert(end, rest);
        bottoms_of_rests.insert(end, Some(bottom));
        i = end;
    }
    lines
}

fn get_line_parts(line: &TextLine) -> Vec<(f32, f32)> {
    let min_gap = MIN_COLUMN_GAP * line.font_size.0;
    let mut parts: Vec<(f32, f32)> = Vec::new();
    for span in &line.spans {
        if span.is_empty() || span.is_whitespace_only() {
            continue;
        }
        if let Some(prev) = parts.last_mut()
            && span.bbox.left.0 - prev.1 < min_gap
        {
            prev.1 = prev.1.max(span.bbox.right.0);
        } else {
            parts.push((span.bbox.left.0, span.bbox.right.0));
        }
    }
    parts
}

fn get_part_of_other_line(
    line: &TextLine,
    parts: &[(f32, f32)],
    above_baseline: f32,
    below: &TextLine,
) -> Option<usize> {
    let font_size = line.font_size.0;
    let distance = above_baseline - below.baseline.0;
    if below.is_hidden != line.is_hidden
        || (below.font_size.0 - font_size).abs() > 0.1 * font_size
        || distance <= MAX_ROW_BASELINE_DIFF * font_size
        || distance >= MIN_COLUMN_ROW_DISTANCE * font_size
        || get_line_parts(below).len() != 1
    {
        return None;
    }
    let alignment = MAX_LABEL_ALIGNMENT_DIFF * font_size;
    (0..parts.len().saturating_sub(1)).find(|&k| {
        (below.bbox.left.0 - parts[k].0).abs() <= alignment && below.bbox.right.0 < parts[k + 1].0
    })
}

fn is_row_of_table(
    line: &TextLine,
    bottom: f32,
    part: (f32, f32),
    next: (f32, f32),
    all_lines: &[TextLine],
) -> bool {
    let font_size = line.font_size.0;
    let alignment = MAX_LABEL_ALIGNMENT_DIFF * font_size;
    let near = MIN_COLUMN_ROW_DISTANCE * font_size;
    let far = MAX_COLUMN_ROW_DISTANCE * font_size;
    for other in all_lines {
        if other.is_hidden != line.is_hidden {
            continue;
        }
        let b = other.baseline.0;
        let above_ok = b >= line.baseline.0 + near && b <= line.baseline.0 + far;
        let below_ok = b >= bottom - far && b <= bottom - near;
        if !above_ok && !below_ok {
            continue;
        }
        let other_parts = get_line_parts(other);
        for (a, p_a) in other_parts.iter().enumerate() {
            if (p_a.0 - part.0).abs() > alignment {
                continue;
            }
            for cand in &other_parts[a + 1..] {
                let mid_diff = ((cand.0 + cand.1) - (next.0 + next.1)).abs() * 0.5;
                if (cand.0 - next.0).abs() <= alignment
                    || (cand.1 - next.1).abs() <= alignment
                    || mid_diff <= alignment
                {
                    return true;
                }
            }
        }
    }
    false
}

fn is_part_before_row(candidate: &TextLine, row: &TextLine, first_part: (f32, f32)) -> bool {
    let font_size = row.font_size.0;
    candidate.is_hidden == row.is_hidden
        && are_on_one_row(row, candidate)
        && (candidate.font_size.0 - font_size).abs() <= 0.1 * font_size
        && get_line_parts(candidate).len() == 1
        && candidate.bbox.right.0 < first_part.0
}

fn join_rows_with_leaders(
    lines: Vec<TextLine>,
    line_arts: &[BBox],
    vector_lines: &[VectorLine],
) -> Vec<TextLine> {
    let mut leaders: Vec<BBox> = line_arts.to_vec();
    for vl in vector_lines {
        if vl.orientation == LineOrientation::Horizontal {
            leaders.push(vl.bbox());
        }
    }
    if leaders.is_empty() || lines.len() < 2 {
        return lines;
    }
    let mut next_part: Vec<Option<usize>> = vec![None; lines.len()];
    let mut prev_part: Vec<Option<usize>> = vec![None; lines.len()];
    for leader in &leaders {
        match_leader_to_lines(*leader, &lines, &mut next_part, &mut prev_part);
    }
    if next_part.iter().all(Option::is_none) {
        return lines;
    }
    attach_leader_row_labels(&lines, &mut next_part, &mut prev_part);
    assemble_linked_rows(lines, &next_part, &prev_part)
}

fn match_leader_to_lines(
    leader: BBox,
    lines: &[TextLine],
    next_part: &mut [Option<usize>],
    prev_part: &mut [Option<usize>],
) {
    let mut before: Option<usize> = None;
    let mut after: Option<usize> = None;
    let mut underline = false;
    for (idx, line) in lines.iter().enumerate() {
        if !is_leader_of_line(leader, line) {
            continue;
        }
        underline |= is_underline_of_leader(leader, line);
        let max_gap = MAX_LEADER_END_GAP * line.font_size.0;
        let gap_before = leader.left.0 - line.bbox.right.0;
        let gap_after = line.bbox.left.0 - leader.right.0;
        if gap_before >= 0.0
            && gap_before < max_gap
            && before.is_none_or(|b| line.bbox.right.0 > lines[b].bbox.right.0)
        {
            before = Some(idx);
        } else if gap_after >= 0.0
            && gap_after < max_gap
            && after.is_none_or(|a| line.bbox.left.0 < lines[a].bbox.left.0)
        {
            after = Some(idx);
        }
    }
    if !underline
        && let (Some(b), Some(a)) = (before, after)
        && b != a
        && next_part[b].is_none()
        && prev_part[a].is_none()
        && are_on_one_row(&lines[b], &lines[a])
        && is_page_label(lines[a].text().trim())
    {
        next_part[b] = Some(a);
        prev_part[a] = Some(b);
    }
}

fn attach_leader_row_labels(
    lines: &[TextLine],
    next_part: &mut [Option<usize>],
    prev_part: &mut [Option<usize>],
) {
    let row_starts: Vec<usize> = (0..lines.len())
        .filter(|&i| next_part[i].is_some() && prev_part[i].is_none())
        .collect();
    let mut labels: Vec<(usize, usize)> = Vec::new();
    for &first in &row_starts {
        let mut best: Option<usize> = None;
        for (idx, line) in lines.iter().enumerate() {
            let gap = lines[first].bbox.left.0 - line.bbox.right.0;
            if gap >= 0.0
                && gap < MIN_COLUMN_GAP * lines[first].font_size.0
                && next_part[idx].is_none()
                && prev_part[idx].is_none()
                && are_on_one_row(line, &lines[first])
                && is_number_label(line)
                && best.is_none_or(|b| line.bbox.right.0 > lines[b].bbox.right.0)
            {
                best = Some(idx);
            }
        }
        if let Some(label_idx) = best
            && !labels.iter().any(|&(_, l)| l == label_idx)
        {
            labels.push((first, label_idx));
        }
    }
    for &(first, label_idx) in &labels {
        if row_starts.len() == 1 || is_in_label_column(label_idx, &labels, lines) {
            next_part[label_idx] = Some(first);
            prev_part[first] = Some(label_idx);
        }
    }
}

fn assemble_linked_rows(
    lines: Vec<TextLine>,
    next_part: &[Option<usize>],
    prev_part: &[Option<usize>],
) -> Vec<TextLine> {
    let mut slots: Vec<Option<TextLine>> = lines.into_iter().map(Some).collect();
    let mut placed = vec![false; slots.len()];
    let mut result = Vec::with_capacity(slots.len());
    for i in 0..slots.len() {
        if next_part[i].is_none() && prev_part[i].is_none() {
            if let Some(line) = slots[i].take() {
                result.push(line);
            }
            continue;
        }
        let mut first = i;
        while let Some(p) = prev_part[first] {
            first = p;
        }
        if placed[first] {
            continue;
        }
        placed[first] = true;
        let mut row = slots[first].take().unwrap();
        let mut cur = next_part[first];
        while let Some(nxt) = cur {
            if let Some(part) = slots[nxt].take() {
                row = concat_lines_with_space(row, part);
            }
            cur = next_part[nxt];
        }
        result.push(row);
    }
    result
}

fn is_leader_of_line(leader: BBox, line: &TextLine) -> bool {
    let font_size = line.font_size.0;
    let middle = (leader.bottom.0 + leader.top.0) * 0.5;
    leader.height().0 < MAX_LEADER_HEIGHT * font_size
        && leader.width().0 > font_size
        && middle > line.baseline.0 - MAX_ROW_BASELINE_DIFF * font_size
        && middle < line.baseline.0 + font_size
}

fn is_underline_of_leader(leader: BBox, line: &TextLine) -> bool {
    let overlap = line.bbox.right.0.min(leader.right.0) - line.bbox.left.0.max(leader.left.0);
    overlap >= MIN_UNDERLINED_WIDTH * leader.width().0
}

fn is_in_label_column(label_idx: usize, labels: &[(usize, usize)], lines: &[TextLine]) -> bool {
    let label = &lines[label_idx];
    let max_diff = MAX_LABEL_ALIGNMENT_DIFF * label.font_size.0;
    labels.iter().any(|&(_, other_idx)| {
        other_idx != label_idx
            && ((lines[other_idx].bbox.left.0 - label.bbox.left.0).abs() <= max_diff
                || (lines[other_idx].bbox.right.0 - label.bbox.right.0).abs() <= max_diff)
    })
}

fn is_number_label(line: &TextLine) -> bool {
    let text = line.text();
    let trimmed = text.trim();
    !trimmed.chars().any(char::is_whitespace) && is_page_label(trimmed)
}

fn are_on_one_row(first: &TextLine, second: &TextLine) -> bool {
    let font_size = first.font_size.0.min(second.font_size.0);
    (first.baseline.0 - second.baseline.0).abs() <= MAX_ROW_BASELINE_DIFF * font_size
}

fn join_rows_of_numbered_tables(lines: Vec<TextLine>) -> Vec<TextLine> {
    let numbers: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| !line.is_hidden && is_row_number(line.text().trim()))
        .map(|(i, _)| i)
        .collect();
    if numbers.len() < MIN_NUMBERED_ROWS {
        return lines;
    }
    let mut member_table: Vec<Option<usize>> = vec![None; lines.len()];
    let mut tables: Vec<Vec<TextLine>> = Vec::new();
    for column in get_columns_of_row_numbers(&numbers, &lines) {
        add_numbered_tables(&column, &lines, &mut member_table, &mut tables);
    }
    if tables.is_empty() {
        return lines;
    }
    let mut placed = vec![false; tables.len()];
    let mut table_slots: Vec<Option<Vec<TextLine>>> = tables.into_iter().map(Some).collect();
    let mut result = Vec::with_capacity(lines.len());
    for (idx, line) in lines.into_iter().enumerate() {
        match member_table[idx] {
            None => result.push(line),
            Some(tid) if !placed[tid] => {
                placed[tid] = true;
                if let Some(rows) = table_slots[tid].take() {
                    result.extend(rows);
                }
            }
            Some(_) => {}
        }
    }
    result
}

fn is_row_number(text: &str) -> bool {
    (1..=3).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit())
}

fn get_columns_of_row_numbers(numbers: &[usize], lines: &[TextLine]) -> Vec<Vec<usize>> {
    let mut sorted = numbers.to_vec();
    sorted.sort_by(|&a, &b| lines[b].baseline.0.total_cmp(&lines[a].baseline.0));
    let mut runs: Vec<Vec<usize>> = Vec::new();
    for num_idx in sorted {
        let value: i32 = lines[num_idx].text().trim().parse().unwrap_or(-1);
        let max_diff = MAX_LABEL_ALIGNMENT_DIFF * lines[num_idx].font_size.0;
        let found = runs.iter_mut().find(|run| {
            let last = &lines[*run.last().unwrap()];
            let last_val: i32 = last.text().trim().parse().unwrap_or(-2);
            last_val + 1 == value
                && ((last.bbox.left.0 - lines[num_idx].bbox.left.0).abs() <= max_diff
                    || (last.bbox.right.0 - lines[num_idx].bbox.right.0).abs() <= max_diff
                    || (last.bbox.center().0.0 - lines[num_idx].bbox.center().0.0).abs()
                        <= max_diff)
        });
        if let Some(run) = found {
            run.push(num_idx);
        } else {
            runs.push(vec![num_idx]);
        }
    }
    runs.retain(|run| run.len() >= MIN_NUMBERED_ROWS);
    runs
}

fn add_numbered_tables(
    numbers: &[usize],
    lines: &[TextLine],
    member_table: &mut [Option<usize>],
    tables: &mut Vec<Vec<TextLine>>,
) {
    if add_rows_of_numbered_table(numbers, lines, member_table, tables)
        || numbers.len() < 2 * MIN_NUMBERED_ROWS
    {
        return;
    }
    let mut split = MIN_NUMBERED_ROWS;
    for i in MIN_NUMBERED_ROWS..=(numbers.len() - MIN_NUMBERED_ROWS) {
        let cur_gap = lines[numbers[i - 1]].baseline.0 - lines[numbers[i]].baseline.0;
        let best_gap = lines[numbers[split - 1]].baseline.0 - lines[numbers[split]].baseline.0;
        if cur_gap > best_gap {
            split = i;
        }
    }
    add_numbered_tables(&numbers[..split], lines, member_table, tables);
    add_numbered_tables(&numbers[split..], lines, member_table, tables);
}

fn add_rows_of_numbered_table(
    numbers: &[usize],
    lines: &[TextLine],
    member_table: &mut [Option<usize>],
    tables: &mut Vec<Vec<TextLine>>,
) -> bool {
    let font_size = lines[numbers[0]].font_size.0;
    let alignment = MAX_LABEL_ALIGNMENT_DIFF * font_size;
    let numbers_right = numbers
        .iter()
        .map(|&i| lines[i].bbox.right.0)
        .fold(f32::NEG_INFINITY, f32::max);
    let first_lines: Vec<Vec<(f32, usize)>> = numbers
        .iter()
        .map(|&num_idx| get_first_lines_of_row(num_idx, numbers_right, lines, member_table))
        .collect();
    let Some(columns) = find_numbered_table_columns(&first_lines, lines, alignment) else {
        return false;
    };
    let Some(cells) = collect_numbered_table_cells(&first_lines, &columns, alignment) else {
        return false;
    };
    let table_id = tables.len();
    let (table_rows, members) =
        build_numbered_table_rows(numbers, &cells, lines, alignment, font_size);
    for idx in members {
        member_table[idx] = Some(table_id);
    }
    tables.push(table_rows);
    true
}

fn get_first_lines_of_row(
    num_idx: usize,
    numbers_right: f32,
    lines: &[TextLine],
    member_table: &[Option<usize>],
) -> Vec<(f32, usize)> {
    let number = &lines[num_idx];
    let mut row: Vec<(f32, usize)> = Vec::new();
    for (idx, line) in lines.iter().enumerate() {
        let diff = (line.baseline.0 - number.baseline.0).abs();
        let min_fs = number.font_size.0.min(line.font_size.0);
        if line.is_hidden
            || line.bbox.left.0 <= numbers_right
            || member_table[idx].is_some()
            || diff > MAX_CELL_BASELINE_DIFF * min_fs
        {
            continue;
        }
        if let Some(existing) = row
            .iter_mut()
            .find(|(x, _)| (*x - line.bbox.left.0).abs() <= 1e-4)
        {
            let prev_diff = (lines[existing.1].baseline.0 - number.baseline.0).abs();
            if diff < prev_diff {
                existing.1 = idx;
            }
        } else {
            row.push((line.bbox.left.0, idx));
        }
    }
    row.sort_by(|a, b| a.0.total_cmp(&b.0));
    row
}

fn find_numbered_table_columns(
    first_lines: &[Vec<(f32, usize)>],
    lines: &[TextLine],
    alignment: f32,
) -> Option<Vec<f32>> {
    let mut starts: Vec<f32> = first_lines
        .iter()
        .flat_map(|row| row.iter().map(|&(x, _)| x))
        .collect();
    starts.sort_by(f32::total_cmp);
    let mut groups: Vec<f32> = Vec::new();
    for x in starts {
        if groups.last().is_none_or(|&prev| x - prev > 2.0 * alignment) {
            groups.push(x);
        }
    }
    let mut columns = Vec::new();
    for x in groups {
        let rows_with = first_lines
            .iter()
            .filter(|row| {
                row.iter()
                    .any(|&(rx, _)| rx >= x - alignment && rx <= x + 2.0 * alignment)
            })
            .count();
        let one_each = first_lines.iter().all(|row| {
            row.iter()
                .filter(|&&(rx, _)| rx >= x - alignment && rx <= x + alignment)
                .count()
                == 1
        });
        if rows_with == first_lines.len() && one_each {
            if column_goes_beyond_rows(x, first_lines, lines, alignment) {
                return None;
            }
            columns.push(x);
        } else if rows_with > 1 {
            return None;
        }
    }
    (!columns.is_empty()).then_some(columns)
}

fn column_goes_beyond_rows(
    x: f32,
    first_lines: &[Vec<(f32, usize)>],
    lines: &[TextLine],
    alignment: f32,
) -> bool {
    let top_idx = first_lines[0]
        .iter()
        .rfind(|&&(rx, _)| rx <= x + alignment)
        .unwrap()
        .1;
    let bottom_idx = first_lines
        .last()
        .unwrap()
        .iter()
        .rfind(|&&(rx, _)| rx <= x + alignment)
        .unwrap()
        .1;
    let max_dist = MAX_CELL_LINE_DISTANCE
        * lines[top_idx]
            .font_size
            .0
            .max(lines[bottom_idx].font_size.0);
    lines.iter().any(|line| {
        !line.is_hidden
            && (line.bbox.left.0 - x).abs() <= alignment
            && ((line.baseline.0 - lines[top_idx].baseline.0 > 0.0
                && line.baseline.0 - lines[top_idx].baseline.0 <= max_dist)
                || (lines[bottom_idx].baseline.0 - line.baseline.0 > 0.0
                    && lines[bottom_idx].baseline.0 - line.baseline.0 <= max_dist))
    })
}

fn collect_numbered_table_cells(
    first_lines: &[Vec<(f32, usize)>],
    columns: &[f32],
    alignment: f32,
) -> Option<Vec<Vec<usize>>> {
    let mut cells = Vec::with_capacity(first_lines.len());
    for row in first_lines {
        let mut row_cells = Vec::with_capacity(columns.len());
        for &x in columns {
            let idx = row.iter().rfind(|&&(rx, _)| rx <= x + alignment)?.1;
            if row_cells.contains(&idx) {
                return None;
            }
            row_cells.push(idx);
        }
        cells.push(row_cells);
    }
    Some(cells)
}

fn build_numbered_table_rows(
    numbers: &[usize],
    cells: &[Vec<usize>],
    lines: &[TextLine],
    alignment: f32,
    font_size: f32,
) -> (Vec<TextLine>, Vec<usize>) {
    let baseline_diff = MAX_CELL_BASELINE_DIFF * font_size;
    let mut table_rows = Vec::new();
    let mut members = Vec::new();
    for (i, &num_idx) in numbers.iter().enumerate() {
        members.push(num_idx);
        let mut row = lines[num_idx].clone();
        let mut other_lines = Vec::new();
        for &cell_idx in &cells[i] {
            members.push(cell_idx);
            row = concat_lines_with_space(row, lines[cell_idx].clone());
            if i + 1 < numbers.len() {
                let bottom = lines[numbers[i + 1]].baseline.0 + baseline_diff;
                let extras = get_other_lines_of_cell(
                    cell_idx,
                    bottom,
                    lines,
                    alignment,
                    lines[cell_idx].font_size.0,
                );
                for extra_idx in extras {
                    members.push(extra_idx);
                    other_lines.push(lines[extra_idx].clone());
                }
            }
        }
        table_rows.push(row);
        table_rows.extend(other_lines);
    }
    (table_rows, members)
}

fn get_other_lines_of_cell(
    first_idx: usize,
    bottom: f32,
    lines: &[TextLine],
    alignment: f32,
    font_size: f32,
) -> Vec<usize> {
    let first = &lines[first_idx];
    let mut candidates: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|&(idx, line)| {
            idx != first_idx
                && !line.is_hidden
                && (line.bbox.left.0 - first.bbox.left.0).abs() <= alignment
                && line.baseline.0 < first.baseline.0
                && line.baseline.0 > bottom
        })
        .map(|(idx, _)| idx)
        .collect();
    candidates.sort_by(|&a, &b| lines[b].baseline.0.total_cmp(&lines[a].baseline.0));
    let mut cell = Vec::new();
    let mut above_baseline = first.baseline.0;
    for idx in candidates {
        if above_baseline - lines[idx].baseline.0 > MAX_CELL_LINE_DISTANCE * font_size {
            break;
        }
        cell.push(idx);
        above_baseline = lines[idx].baseline.0;
    }
    cell
}

fn link_connected_line_art_bullets(lines: &mut [TextLine], line_arts: &[BBox]) -> Vec<bool> {
    let mut used = vec![false; line_arts.len()];
    if lines.is_empty() || line_arts.is_empty() {
        return used;
    }
    for line in lines.iter_mut() {
        let mut best: Option<(usize, f32)> = None;
        let max_gap = 3.0 * line.font_size.0.max(8.0);
        let v_tol = 0.35 * line.font_size.0.max(6.0);
        for (idx, &art) in line_arts.iter().enumerate() {
            let aw = art.width().0;
            let ah = art.height().0;
            if used[idx] || aw > 12.0 || ah > 12.0 || (ah > 2.5 * aw.max(0.5) && aw <= 3.5) {
                continue;
            }
            let gap = line.bbox.left.0 - art.right.0;
            let cy = art.center().1.0;
            if gap >= -1.0
                && gap <= max_gap
                && art.height().0 < LIST_LABEL_HEIGHT_EPSILON * line.bbox.height().0.max(1.0)
                && cy >= line.bbox.bottom.0 - v_tol
                && cy <= line.bbox.top.0 + v_tol
                && best.is_none_or(|(_, d)| gap.abs() < d)
            {
                best = Some((idx, gap.abs()));
            }
        }
        if let Some((idx, _)) = best {
            used[idx] = true;
            line.connected_bullet = Some(line_arts[idx]);
        }
    }
    used
}

pub fn bind_uri_links(lines: &mut [TextLine], links: &[LinkAnnot]) {
    let valid_links: Vec<(&BBox, &str)> = links
        .iter()
        .filter_map(|link| sanitize_uri(&link.uri).map(|uri| (&link.bbox, uri)))
        .collect();
    if valid_links.is_empty() {
        return;
    }
    for line in lines.iter_mut() {
        let old = std::mem::take(&mut line.spans);
        let mut updated = Vec::with_capacity(old.len());
        for span in old {
            split_span_with_links(span, &valid_links, &mut updated);
        }
        line.spans = updated;
    }
}

fn split_span_with_links(span: StyledSpan, links: &[(&BBox, &str)], out: &mut Vec<StyledSpan>) {
    let count = span.char_len();
    if count == 0 {
        out.push(span);
        return;
    }
    let mut assigned: Vec<Option<usize>> = vec![None; count];
    let mut any_hit = false;
    for (link_idx, &(link_box, _)) in links.iter().enumerate() {
        if !link_overlaps_span(*link_box, span.bbox) {
            continue;
        }
        for (char_idx, slot) in assigned.iter_mut().enumerate() {
            if slot.is_some() {
                continue;
            }
            if let (Some(x0), Some(x1)) =
                (span.symbol_start_x(char_idx), span.symbol_end_x(char_idx))
            {
                let centre = (x0 + x1) * 0.5;
                if centre >= link_box.left.0 && centre < link_box.right.0 {
                    *slot = Some(link_idx);
                    any_hit = true;
                }
            }
        }
    }
    if !any_hit {
        out.push(span);
        return;
    }
    leave_out_link_edges(&span, links, &mut assigned);
    let mut start = 0;
    while start < count {
        let mut end = start + 1;
        while end < count && assigned[end] == assigned[start] {
            end += 1;
        }
        if let Some(mut piece) = span.slice_chars(start, end) {
            piece.uri = assigned[start].map(|idx| links[idx].1.to_string());
            out.push(piece);
        }
        start = end;
    }
}

fn link_overlaps_span(link_box: BBox, span_box: BBox) -> bool {
    link_box.overlap_ratio(span_box) > 0.5 || span_box.overlap_ratio(link_box) > 0.5
}

fn leave_out_link_edges(
    span: &StyledSpan,
    links: &[(&BBox, &str)],
    assigned: &mut [Option<usize>],
) {
    let chars: Vec<char> = span.text.chars().collect();
    let mut start = 0;
    while start < assigned.len() {
        let mut end = start + 1;
        while end < assigned.len() && assigned[end] == assigned[start] {
            end += 1;
        }
        if let Some(link_idx) = assigned[start] {
            let link_box = *links[link_idx].0;
            let mut first = start;
            let mut last = end - 1;
            while first <= last && is_out_of_link(span, &chars, first, link_box) {
                assigned[first] = None;
                first += 1;
            }
            while last >= first && is_out_of_link(span, &chars, last, link_box) {
                assigned[last] = None;
                if last == 0 {
                    break;
                }
                last -= 1;
            }
        }
        start = end;
    }
}

fn is_out_of_link(span: &StyledSpan, chars: &[char], idx: usize, link_box: BBox) -> bool {
    let ch = chars[idx];
    if is_pdf_whitespace(ch) {
        return true;
    }
    if ch.is_alphanumeric() {
        return false;
    }
    let left = span.symbol_start_x(idx).unwrap_or(span.bbox.left.0);
    let right = span.symbol_end_x(idx).unwrap_or(span.bbox.right.0);
    left < link_box.left.0 - LINK_EDGE_TOLERANCE || right > link_box.right.0 + LINK_EDGE_TOLERANCE
}

fn interleave_images(
    page: PageIndex,
    lines: Vec<TextLine>,
    mut images: Vec<ImageBox>,
) -> Vec<LayoutNode> {
    if images.is_empty() {
        return lines.into_iter().map(LayoutNode::TextLine).collect();
    }
    images.sort_by(|a, b| b.bbox.top.0.total_cmp(&a.bbox.top.0));
    let mut nodes: Vec<LayoutNode> = lines.into_iter().map(LayoutNode::TextLine).collect();
    for image in images {
        let img_mid = image.bbox.center().1.0;
        let insert_pos = nodes
            .iter()
            .position(|node| node.bbox().center().1.0 < img_mid)
            .unwrap_or(nodes.len());
        let node = if image.origin == ImageOrigin::RasterSubCrop {
            let source_slot = image.object_slot.unwrap_or_else(|| ImageSlot::new(0));
            LayoutNode::Figure(FigureNode::new_cropped(
                page,
                image.bbox,
                FigureOrigin::RasterSubCrop { source_slot },
            ))
        } else {
            LayoutNode::Image(ImageNode {
                id: None,
                page,
                image,
                alt_text: None,
                asset_file: None,
            })
        };
        nodes.insert(insert_pos, node);
    }
    nodes
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LineArtSource {
    VectorRule,
    StrokedArt,
    FilledFigure,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FilledRectRole {
    Background,
    TextBackdrop,
    Decoration,
    VisualFigure,
}

struct LineArtItem {
    bbox: BBox,
    rule: Option<VectorLine>,
    source: LineArtSource,
}

#[allow(clippy::too_many_arguments)]
fn build_line_art_nodes(
    page: PageIndex,
    page_box: BBox,
    text_lines: &[TextLine],
    vector_lines: &[VectorLine],
    used_lines: &[bool],
    line_arts: &[BBox],
    used_arts: &[bool],
    rects: &[FilledRect],
    table_boxes: &[BBox],
    config: &LayoutConfig,
) -> Vec<LineArtNode> {
    let mut items = Vec::new();
    collect_vector_art_items(
        page_box,
        vector_lines,
        used_lines,
        line_arts,
        used_arts,
        &mut items,
    );
    collect_filled_figure_items(page_box, text_lines, rects, table_boxes, config, &mut items);
    if items.is_empty() {
        return Vec::new();
    }
    let clusters = cluster_line_art_items(&items, 2.0);
    let mut nodes = Vec::with_capacity(clusters.len());
    for cluster in clusters {
        if let Some(node) =
            build_clustered_line_art_node(page, page_box, text_lines, &items, &cluster)
        {
            nodes.push(node);
        }
    }
    nodes
}

fn collect_vector_art_items(
    page_box: BBox,
    vector_lines: &[VectorLine],
    used_lines: &[bool],
    line_arts: &[BBox],
    used_arts: &[bool],
    items: &mut Vec<LineArtItem>,
) {
    for (idx, &line) in vector_lines.iter().enumerate() {
        if !used_lines.get(idx).copied().unwrap_or(false) && line.length().0 >= 1.0 {
            let bbox = line.bbox();
            if page_box.is_empty() || page_box.overlaps(bbox) {
                items.push(LineArtItem {
                    bbox,
                    rule: Some(line),
                    source: LineArtSource::VectorRule,
                });
            }
        }
    }
    for (idx, &art) in line_arts.iter().enumerate() {
        if !used_arts.get(idx).copied().unwrap_or(false)
            && (art.width().0 > 12.0 || art.height().0 > 12.0)
        {
            items.push(LineArtItem {
                bbox: art,
                rule: None,
                source: LineArtSource::StrokedArt,
            });
        }
    }
}

fn collect_filled_figure_items(
    page_box: BBox,
    text_lines: &[TextLine],
    rects: &[FilledRect],
    table_boxes: &[BBox],
    config: &LayoutConfig,
    items: &mut Vec<LineArtItem>,
) {
    for rect in rects {
        let Some(bbox) = clip_rect_to_page(rect.bbox, page_box, config.filter_out_of_page) else {
            continue;
        };
        if classify_filled_rect(rect, bbox, page_box, text_lines, table_boxes, config)
            == FilledRectRole::VisualFigure
        {
            items.push(LineArtItem {
                bbox,
                rule: None,
                source: LineArtSource::FilledFigure,
            });
        }
    }
}

fn clip_rect_to_page(rect_box: BBox, page_box: BBox, clip_to_page: bool) -> Option<BBox> {
    if !clip_to_page || page_box.is_empty() {
        return (!rect_box.is_empty()).then_some(rect_box);
    }
    page_box.intersect(rect_box)
}

fn classify_filled_rect(
    rect: &FilledRect,
    bbox: BBox,
    page_box: BBox,
    text_lines: &[TextLine],
    table_boxes: &[BBox],
    config: &LayoutConfig,
) -> FilledRectRole {
    if !rect.color_uncertain
        && (rect.fill_color.is_transparent() || is_near_white_fill(rect.fill_color))
    {
        return FilledRectRole::Background;
    }
    if table_boxes
        .iter()
        .any(|&tb| bbox.intersection_percent(tb) > 0.5)
    {
        return FilledRectRole::Background;
    }
    let w = bbox.width().0;
    let h = bbox.height().0;
    if w < 6.0 || h < 6.0 || bbox.area() < 64.0 {
        return FilledRectRole::Decoration;
    }
    let page_area = page_box.area();
    if is_page_border_frame(page_box, bbox) || (page_area > 0.0 && bbox.area() / page_area > 0.45) {
        return FilledRectRole::Background;
    }
    let has_caption_clue = has_nearby_figure_caption_line(bbox, text_lines);
    if config.filter_backgrounds && !has_caption_clue && is_background_slab(page_box, bbox) {
        return FilledRectRole::Background;
    }
    if is_text_backdrop_rect(bbox, text_lines, has_caption_clue) {
        return FilledRectRole::TextBackdrop;
    }
    FilledRectRole::VisualFigure
}

fn is_background_slab(page_box: BBox, bbox: BBox) -> bool {
    let pw = page_box.width().0;
    let ph = page_box.height().0;
    if pw <= 0.0 || ph <= 0.0 {
        return false;
    }
    let w = bbox.width().0;
    let h = bbox.height().0;
    (w > 0.5 * pw && h > 0.1 * ph) || (w > 0.1 * pw && h > 0.5 * ph)
}

fn is_text_backdrop_rect(bbox: BBox, text_lines: &[TextLine], has_caption_clue: bool) -> bool {
    let (inside_lines, inside_chars, text_union) = measure_inside_text(bbox, text_lines);
    if inside_lines == 0 {
        return false;
    }
    let text_area_ratio = text_union.map_or(0.0, |u| u.area() / bbox.area().max(1.0));
    if has_caption_clue {
        return inside_chars >= 40 && text_area_ratio >= 0.4;
    }
    let text_height = text_union.map_or(0.0, |u| u.height().0);
    inside_chars >= 10
        || (text_height > 0.0 && bbox.height().0 <= text_height * 2.8)
        || text_area_ratio >= 0.25
}

fn measure_inside_text(bbox: BBox, text_lines: &[TextLine]) -> (usize, usize, Option<BBox>) {
    let mut lines_count = 0usize;
    let mut chars_count = 0usize;
    let mut union_box: Option<BBox> = None;
    for line in text_lines {
        if line.is_whitespace_only() {
            continue;
        }
        if line.bbox.intersection_percent(bbox) > 0.5 || bbox.contains_center_of(line.bbox) {
            lines_count += 1;
            chars_count += line
                .spans
                .iter()
                .flat_map(|s| s.text.chars())
                .filter(|&ch| !is_pdf_whitespace(ch))
                .count();
            union_box = Some(union_box.map_or(line.bbox, |acc| acc.union(line.bbox)));
        }
    }
    (lines_count, chars_count, union_box)
}

fn has_nearby_figure_caption_line(target: BBox, text_lines: &[TextLine]) -> bool {
    text_lines.iter().any(|line| {
        if line.is_whitespace_only() {
            return false;
        }
        let h_overlap =
            line.bbox.right.0 > target.left.0 - 30.0 && line.bbox.left.0 < target.right.0 + 30.0;
        if !h_overlap {
            return false;
        }
        let above =
            line.bbox.bottom.0 >= target.top.0 - 2.0 && line.bbox.bottom.0 <= target.top.0 + 55.0;
        let below =
            line.bbox.top.0 <= target.bottom.0 + 2.0 && line.bbox.top.0 >= target.bottom.0 - 55.0;
        (above || below) && caption::is_figure_caption_text(line.text().trim())
    })
}

fn build_clustered_line_art_node(
    page: PageIndex,
    page_box: BBox,
    text_lines: &[TextLine],
    items: &[LineArtItem],
    cluster: &[usize],
) -> Option<LineArtNode> {
    let mut bbox = items[cluster[0]].bbox;
    let mut rules = Vec::new();
    let mut has_non_filled = false;
    for &idx in cluster {
        bbox = bbox.union(items[idx].bbox);
        if let Some(line) = items[idx].rule {
            rules.push(line);
        }
        if items[idx].source != LineArtSource::FilledFigure {
            has_non_filled = true;
        }
    }
    if is_page_border_frame(page_box, bbox) {
        return None;
    }
    if !has_non_filled && !is_valid_filled_figure_cluster(bbox, cluster.len(), text_lines) {
        return None;
    }
    Some(LineArtNode {
        id: None,
        page,
        bbox,
        rules,
    })
}

fn is_valid_filled_figure_cluster(
    bbox: BBox,
    member_count: usize,
    text_lines: &[TextLine],
) -> bool {
    let w = bbox.width().0;
    let h = bbox.height().0;
    if w < 24.0 || h < 16.0 {
        return false;
    }
    let has_caption = has_nearby_figure_caption_line(bbox, text_lines);
    if has_caption {
        return true;
    }
    let (inside_lines, inside_chars, _) = measure_inside_text(bbox, text_lines);
    if inside_lines >= 2 && inside_chars >= 20 {
        return false;
    }
    let ratio = w.min(h) / w.max(h);
    (w >= 40.0 && h >= 30.0 && ratio >= 0.12) || (member_count >= 3 && w >= 40.0 && h >= 24.0)
}

fn cluster_line_art_items(items: &[LineArtItem], pad: f32) -> Vec<Vec<usize>> {
    let mut visited = vec![false; items.len()];
    let mut clusters = Vec::new();
    for start in 0..items.len() {
        if visited[start] {
            continue;
        }
        visited[start] = true;
        let mut queue = vec![start];
        let mut cursor = 0;
        while cursor < queue.len() {
            let cur = queue[cursor];
            cursor += 1;
            let expanded = expand_bbox(items[cur].bbox, pad);
            for (other, item) in items.iter().enumerate() {
                if !visited[other] && expanded.overlaps(item.bbox) {
                    visited[other] = true;
                    queue.push(other);
                }
            }
        }
        clusters.push(queue);
    }
    clusters
}

fn expand_bbox(bbox: BBox, pad: f32) -> BBox {
    BBox::new(
        bbox.left.0 - pad,
        bbox.bottom.0 - pad,
        bbox.right.0 + pad,
        bbox.top.0 + pad,
    )
}

fn is_page_border_frame(page_box: BBox, bbox: BBox) -> bool {
    let pw = page_box.width().0;
    let ph = page_box.height().0;
    pw > 0.0 && ph > 0.0 && bbox.width().0 > pw * 0.92 && bbox.height().0 > ph * 0.92
}

fn interleave_line_arts(mut nodes: Vec<LayoutNode>, mut arts: Vec<LineArtNode>) -> Vec<LayoutNode> {
    if arts.is_empty() {
        return nodes;
    }
    arts.sort_by(|a, b| b.bbox.top.0.total_cmp(&a.bbox.top.0));
    for art in arts {
        let mid = art.bbox.center().1.0;
        let pos = nodes
            .iter()
            .position(|node| node.bbox().center().1.0 < mid)
            .unwrap_or(nodes.len());
        nodes.insert(pos, LayoutNode::LineArt(art));
    }
    nodes
}

fn split_wide_two_column_page_lines(
    nodes: Vec<LayoutNode>,
    page_box: BBox,
    table_boxes: &[BBox],
) -> Vec<LayoutNode> {
    let page_w = page_box.width().0;
    if page_w <= 0.0 {
        return nodes;
    }
    let candidates: Vec<(usize, f32, f32)> = nodes
        .iter()
        .enumerate()
        .filter_map(|(idx, node)| {
            let LayoutNode::TextLine(line) = node else {
                return None;
            };
            if table_boxes
                .iter()
                .any(|&tb| tb.contains_center_of(line.bbox))
                || super::paragraph::is_toc_entry_line(line)
            {
                return None;
            }
            let (gl, gr) = find_central_two_col_gap(line, page_box)?;
            Some((idx, gl, gr))
        })
        .collect();
    let Some(split_x) = find_consistent_page_gutter(&candidates, &nodes, page_w) else {
        return nodes;
    };
    let matching_indices: Vec<usize> = candidates
        .iter()
        .filter(|&&(_, gl, gr)| gl <= split_x && split_x <= gr)
        .map(|&(idx, _, _)| idx)
        .collect();
    let (Some(&first_idx), Some(&last_idx)) = (matching_indices.first(), matching_indices.last())
    else {
        return nodes;
    };
    reorder_split_two_column_zone(nodes, &matching_indices, first_idx, last_idx, split_x)
}

fn reorder_split_two_column_zone(
    nodes: Vec<LayoutNode>,
    matching_indices: &[usize],
    first_idx: usize,
    last_idx: usize,
    split_x: f32,
) -> Vec<LayoutNode> {
    let mut before = Vec::with_capacity(first_idx);
    let mut left_col = Vec::new();
    let mut right_col = Vec::new();
    let mut after = Vec::new();
    for (idx, node) in nodes.into_iter().enumerate() {
        if idx < first_idx {
            before.push(node);
        } else if idx > last_idx {
            after.push(node);
        } else if matching_indices.binary_search(&idx).is_ok()
            && let LayoutNode::TextLine(line) = &node
            && let Some((left, right)) = split_line_at(line, split_x)
        {
            left_col.push(LayoutNode::TextLine(left));
            right_col.push(LayoutNode::TextLine(right));
        } else if node.bbox().right.0 <= split_x + 4.0 {
            left_col.push(node);
        } else if node.bbox().left.0 >= split_x - 4.0 {
            right_col.push(node);
        } else if node.bbox().center().0.0 < split_x {
            left_col.push(node);
        } else {
            right_col.push(node);
        }
    }
    before.extend(left_col);
    before.extend(right_col);
    before.extend(after);
    before
}

fn find_central_two_col_gap(line: &TextLine, page_box: BBox) -> Option<(f32, f32)> {
    let page_w = page_box.width().0;
    let min_x = page_box.left.0 + page_w * 0.25;
    let max_x = page_box.left.0 + page_w * 0.75;
    let min_gap = (line.font_size.0 * 2.5).max(16.0);
    let mut best: Option<(f32, f32)> = None;
    let mut prev_right: Option<f32> = None;
    for span in &line.spans {
        if span.is_empty() || span.is_whitespace_only() {
            continue;
        }
        if let Some(pr) = prev_right {
            let gap_l = pr;
            let gap_r = span.bbox.left.0;
            let mid = 0.5 * (gap_l + gap_r);
            if gap_r - gap_l >= min_gap
                && mid >= min_x
                && mid <= max_x
                && best.is_none_or(|(bl, br)| gap_r - gap_l > br - bl)
            {
                best = Some((gap_l, gap_r));
            }
        }
        prev_right = Some(span.bbox.right.0);
    }
    best
}

fn find_consistent_page_gutter(
    candidates: &[(usize, f32, f32)],
    nodes: &[LayoutNode],
    page_w: f32,
) -> Option<f32> {
    if candidates.len() < 4 {
        return None;
    }
    let min_col_w = page_w * 0.28;
    let mut best_count = 0usize;
    let mut best_x = 0.0_f32;
    for &(_, gl, gr) in candidates {
        let probe = 0.5 * (gl + gr);
        let matching: Vec<usize> = candidates
            .iter()
            .filter(|&&(_, a, b)| a <= probe && probe <= b)
            .map(|&(idx, _, _)| idx)
            .collect();
        if matching.len() < 4 || matching.len() <= best_count {
            continue;
        }
        if is_two_column_prose_split(&matching, nodes, probe, min_col_w) {
            best_count = matching.len();
            best_x = probe;
        }
    }
    (best_count >= 4).then_some(best_x)
}

fn is_two_column_prose_split(
    matching: &[usize],
    nodes: &[LayoutNode],
    probe: f32,
    min_col_w: f32,
) -> bool {
    let (mut lw_sum, mut rw_sum, mut l_multi, mut r_multi) = (0usize, 0usize, 0usize, 0usize);
    let (mut l_min, mut l_max, mut r_min, mut r_max) = (
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::INFINITY,
        f32::NEG_INFINITY,
    );
    for &idx in matching {
        let LayoutNode::TextLine(line) = &nodes[idx] else {
            continue;
        };
        let Some((left, right)) = split_line_at(line, probe) else {
            continue;
        };
        l_min = l_min.min(left.bbox.left.0);
        l_max = l_max.max(left.bbox.right.0);
        r_min = r_min.min(right.bbox.left.0);
        r_max = r_max.max(right.bbox.right.0);
        let lw = left.text().split_whitespace().count();
        let rw = right.text().split_whitespace().count();
        lw_sum += lw;
        rw_sum += rw;
        l_multi += usize::from(lw >= 4);
        r_multi += usize::from(rw >= 4);
    }
    let left_w = (l_max - l_min).max(0.0);
    let right_w = (r_max - r_min).max(0.0);
    left_w >= min_col_w
        && right_w >= min_col_w
        && l_multi >= 3
        && r_multi >= 3
        && lw_sum >= matching.len() * 3
        && rw_sum >= matching.len() * 3
}

pub fn split_two_column_blocks(nodes: Vec<LayoutNode>) -> Vec<LayoutNode> {
    let mut line_indices: Vec<usize> = Vec::new();
    let mut gaps: Vec<Option<(f32, f32)>> = Vec::new();
    for (idx, node) in nodes.iter().enumerate() {
        if let LayoutNode::TextLine(line) = node {
            line_indices.push(idx);
            gaps.push(get_column_gap(line));
        }
    }
    let mut replacements: Vec<(usize, usize, Vec<LayoutNode>)> = Vec::new();
    let mut start = 0;
    while start < line_indices.len() {
        let mut end = start;
        while end + 1 < line_indices.len()
            && line_indices[end + 1] == line_indices[end] + 1
            && let (Some(gap_a), Some(gap_b)) = (gaps[end], gaps[end + 1])
            && let (LayoutNode::TextLine(above), LayoutNode::TextLine(below)) =
                (&nodes[line_indices[end]], &nodes[line_indices[end + 1]])
            && are_rows_of_columns(above, gap_a, below, gap_b)
        {
            end += 1;
        }
        let size = end - start + 1;
        if (2..=MAX_COLUMN_BLOCK_LINES).contains(&size) {
            let mut left_lines = Vec::with_capacity(size);
            let mut right_lines = Vec::with_capacity(size);
            for k in start..=end {
                if let LayoutNode::TextLine(line) = &nodes[line_indices[k]]
                    && let Some((left, right)) = split_line_at(line, gaps[k].unwrap().1)
                {
                    left_lines.push(left);
                    right_lines.push(right);
                }
            }
            if left_lines.len() == size && right_lines.len() == size {
                replacements.push((
                    line_indices[start],
                    line_indices[end],
                    vec![
                        LayoutNode::Paragraph(Paragraph::from_lines(left_lines).unwrap()),
                        LayoutNode::Paragraph(Paragraph::from_lines(right_lines).unwrap()),
                    ],
                ));
            }
        }
        start = end + 1;
    }
    if replacements.is_empty() {
        return nodes;
    }
    apply_block_replacements(nodes, replacements)
}

fn apply_block_replacements(
    nodes: Vec<LayoutNode>,
    replacements: Vec<(usize, usize, Vec<LayoutNode>)>,
) -> Vec<LayoutNode> {
    let mut result = Vec::with_capacity(nodes.len());
    let mut rep_iter = replacements.into_iter().peekable();
    let mut skip_until: Option<usize> = None;
    for (idx, node) in nodes.into_iter().enumerate() {
        if let Some(end) = skip_until {
            if idx <= end {
                continue;
            }
            skip_until = None;
        }
        if rep_iter.peek().is_some_and(|(s, _, _)| *s == idx) {
            let (_, end, items) = rep_iter.next().unwrap();
            result.extend(items);
            skip_until = Some(end);
        } else {
            result.push(node);
        }
    }
    result
}

fn get_column_gap(line: &TextLine) -> Option<(f32, f32)> {
    if is_labeled_line(line) {
        return None;
    }
    let min_gap = MIN_COLUMN_GAP * line.font_size.0;
    let mut gap: Option<(f32, f32)> = None;
    let mut prev_right: Option<f32> = None;
    for span in &line.spans {
        if span.is_empty() || span.is_whitespace_only() {
            continue;
        }
        if let Some(pr) = prev_right
            && span.bbox.left.0 - pr >= min_gap
        {
            if gap.is_some() {
                return None;
            }
            gap = Some((pr, span.bbox.left.0));
        }
        prev_right = Some(span.bbox.right.0);
    }
    let (_, gap_end) = gap?;
    let mut after = String::new();
    for span in &line.spans {
        if span.bbox.left.0 >= gap_end {
            after.push_str(&span.text);
        }
    }
    let trimmed = after.trim();
    if trimmed.chars().any(char::is_alphabetic) && !is_page_label(trimmed) {
        gap
    } else {
        None
    }
}

fn are_rows_of_columns(
    above: &TextLine,
    above_gap: (f32, f32),
    below: &TextLine,
    below_gap: (f32, f32),
) -> bool {
    let font_size = above.font_size.0;
    let distance = above.baseline.0 - below.baseline.0;
    (font_size - below.font_size.0).abs() <= 0.1 * font_size
        && distance >= MIN_COLUMN_ROW_DISTANCE * font_size
        && distance <= MAX_COLUMN_ROW_DISTANCE * font_size
        && above_gap.0 < below_gap.1
        && below_gap.0 < above_gap.1
}

fn split_line_at(line: &TextLine, x: f32) -> Option<(TextLine, TextLine)> {
    let mut left_spans = Vec::new();
    let mut right_spans = Vec::new();
    for span in &line.spans {
        if span.bbox.left.0 < x {
            left_spans.push(span.clone());
        } else {
            right_spans.push(span.clone());
        }
    }
    while left_spans
        .last()
        .is_some_and(StyledSpan::is_whitespace_only)
    {
        left_spans.pop();
    }
    while right_spans
        .first()
        .is_some_and(StyledSpan::is_whitespace_only)
    {
        right_spans.remove(0);
    }
    let left = TextLine::from_spans(line.page, left_spans)?;
    let right = TextLine::from_spans(line.page, right_spans)?;
    Some((left, right))
}

fn concat_lines_with_space(mut first: TextLine, second: TextLine) -> TextLine {
    if let (Some(last_span), Some(next_span)) = (first.last_span(), second.first_span()) {
        let space = StyledSpan::space(last_span.bbox.right.0, next_span.bbox.left.0, next_span);
        first.push_span(space);
    }
    for span in second.spans {
        first.push_span(span);
    }
    first
}
