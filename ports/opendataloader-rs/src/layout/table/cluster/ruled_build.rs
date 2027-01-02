// SPDX-License-Identifier: MPL-2.0
// Derived in part from veraPDF-wcag-algs (https://github.com/veraPDF/veraPDF-wcag-algs),
// licensed under MPL-2.0 (see LICENSE-MPL-2.0).

use super::*;

pub(super) struct SegmentInitialBands {
    bands: Vec<RowBand>,
    table_bounds: BBox,
    header_divider_y: Option<f32>,
    effective_segment: Vec<HorizontalRule>,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn build_ruled_table_from_segment(
    page: PageIndex,
    page_width: f32,
    seg: &RuleSegment,
    sub_rules: &[HorizontalRule],
    all_rules: &[HorizontalRule],
    spans: &[StyledSpan],
    rects: &[FilledRect],
) -> Option<DetectedClusterTable> {
    let SegmentInitialBands {
        bands,
        table_bounds,
        mut header_divider_y,
        effective_segment,
    } = collect_segment_initial_bands(seg, all_rules, spans, rects)?;
    let mut raw_header_rows = count_header_bands(&bands, header_divider_y);
    if raw_header_rows >= 2
        && raw_header_rows + 1 == bands.len()
        && bands.last().is_some_and(|b| b.runs.len() == 1)
    {
        header_divider_y = None;
        raw_header_rows = 1;
    }
    let body_start = raw_header_rows.min(bands.len() - 1);
    let (bands, mut cols) =
        resolve_ruled_bands_and_columns(bands, body_start, raw_header_rows, sub_rules)?;
    refine_group_label_column(&bands, &effective_segment, &mut cols);

    let (grouped_bands, row_ys, header_rows, group_spans) = group_segment_bands(
        &effective_segment,
        sub_rules,
        bands,
        &cols,
        header_divider_y,
        rects,
    );
    if grouped_bands.len() < 2
        || !passes_table_guardrails(&grouped_bands, &cols, page_width, true)
        || looks_like_chart_candidate(table_bounds, &grouped_bands, &cols, spans, rects)
    {
        return None;
    }
    let table = build_table_from_bands(
        page,
        &grouped_bands,
        &cols,
        Some((table_bounds, &row_ys, header_divider_y)),
        header_rows,
        sub_rules,
        &group_spans,
        true,
    )?;
    let divider_y = header_divider_y
        .map(|y| GridSolver::normalize_divider_y(&table, HeaderRowCount(header_rows), y));
    let (double_rule_ys, used_line_indices) =
        collect_segment_metadata(&seg.rules, sub_rules, divider_y);
    Some(DetectedClusterTable {
        table,
        double_rule_ys,
        used_line_indices,
    })
}

pub(super) fn build_single_column_ruled_table(
    page: PageIndex,
    rules: &[HorizontalRule],
    spans: &[StyledSpan],
) -> Option<DetectedClusterTable> {
    let [top, divider, bottom] = rules else {
        return None;
    };
    let header = build_row_bands(&collect_spans_in_y_range(
        spans, top.left, top.right, divider.y, top.y,
    ));
    if header.len() != 1
        || header[0].runs.len() != 1
        || top.y - divider.y > header[0].font_size * 3.0
    {
        return None;
    }
    let body = build_row_bands(&collect_spans_in_y_range(
        spans, top.left, top.right, bottom.y, divider.y,
    ));
    if body.len() < 3
        || body
            .iter()
            .any(|b| b.runs.len() != 1 || caption::is_caption_or_note_text(b.text().trim()))
        || has_excessive_vertical_gap(&body, 2.0, 28.0)
    {
        return None;
    }
    let below = build_row_bands(&collect_spans_in_y_range(
        spans,
        top.left - 4.0,
        top.right + 4.0,
        bottom.y - header[0].font_size * 3.5,
        bottom.y,
    ));
    if !below
        .first()
        .is_some_and(|b| caption::is_table_caption_text(&b.text()))
    {
        return None;
    }
    let table = GridSolver::build_uniform_grid(UniformGridSpec::new(
        page,
        vec![top.left, top.right],
        vec![top.y, divider.y, bottom.y],
        HeaderRowCount(1),
        true,
    ))?;
    Some(DetectedClusterTable {
        table,
        double_rule_ys: vec![divider.y],
        used_line_indices: rules
            .iter()
            .flat_map(|r| r.line_indices.iter().copied())
            .collect(),
    })
}

pub(super) fn extract_ruled_columns(
    bands: &[RowBand],
    raw_header_rows: usize,
    sub_rules: &[HorizontalRule],
) -> Option<Vec<ColInterval>> {
    let (raw_header, raw_body) = if raw_header_rows > 0 && raw_header_rows < bands.len() {
        (&bands[..raw_header_rows], &bands[raw_header_rows..])
    } else {
        (&bands[..0], bands)
    };
    let mut cols = extract_column_intervals(raw_body, bands);
    if cols.len() < 2 && raw_header.len() >= 2 {
        cols = extract_column_intervals(bands, bands);
    }
    if cols.len() < 2 {
        insert_missing_header_cols(&mut cols, raw_header, sub_rules);
    }
    if cols.len() < 2 {
        return None;
    }
    refine_cols_with_header_runs(&mut cols, raw_header, sub_rules);
    refine_cols_with_compact_header_groups(&mut cols, raw_header, raw_body, sub_rules);
    insert_missing_header_cols(&mut cols, raw_header, sub_rules);
    if !cols_have_valid_gaps(bands, &cols, true)
        && let [header] = raw_header
        && header.raw_tokens.iter().all(|token| {
            let text = token.text.trim();
            text.chars().count() <= 24 && text.chars().filter(|c| c.is_alphabetic()).count() >= 2
        })
        && raw_body
            .iter()
            .filter(|band| {
                band.raw_tokens
                    .iter()
                    .filter(|token| looks_numeric_or_quantity_cell(token.text.trim()))
                    .count()
                    >= 3
            })
            .count()
            >= 3
    {
        let mut schema = merge_x_intervals(
            header
                .raw_tokens
                .iter()
                .map(|token| (token.bbox.left.0, token.bbox.right.0))
                .collect(),
        );
        for run in raw_body.iter().flat_map(|band| &band.runs) {
            if looks_numeric_or_quantity_cell(run.text.trim()) {
                continue;
            }
            if let Some((index, _)) = schema.iter().enumerate().min_by(|(_, a), (_, b)| {
                (a.center() - run.bbox.center().0.0)
                    .abs()
                    .total_cmp(&(b.center() - run.bbox.center().0.0).abs())
            }) && index < 2
            {
                schema[index].left = schema[index].left.min(run.bbox.left.0);
                schema[index].right = schema[index].right.max(run.bbox.right.0);
            }
        }
        if (4..=16).contains(&schema.len()) && cols_have_valid_gaps(bands, &schema, true) {
            cols = schema;
        }
    }
    Some(cols)
}

pub(super) fn collect_segment_initial_bands(
    seg: &RuleSegment,
    all_rules: &[HorizontalRule],
    spans: &[StyledSpan],
    rects: &[FilledRect],
) -> Option<SegmentInitialBands> {
    let segment = &seg.rules;
    let top_rule = segment.first()?;
    let bot_rule = segment.last()?;
    let left = segment.iter().map(|r| r.left).fold(f32::INFINITY, f32::min);
    let right = segment
        .iter()
        .map(|r| r.right)
        .fold(f32::NEG_INFINITY, f32::max);
    let inside_spans =
        collect_spans_in_y_range(spans, left - 4.0, right + 4.0, bot_rule.y, top_rule.y);
    let mut bands = build_row_bands(&inside_spans);
    if bands.is_empty() {
        return None;
    }
    let mut top_y = top_rule.y;
    let mut bot_y = bot_rule.y;
    let mut header_divider_y = segment.get(1).filter(|_| segment.len() >= 3).map(|r| r.y);
    let mut effective_segment = segment.to_vec();

    if !seg.shared_top {
        extend_segment_top_header(
            segment,
            all_rules,
            spans,
            rects,
            left,
            right,
            top_rule.y,
            bot_rule.y,
            &mut bands,
            &mut top_y,
            &mut header_divider_y,
            &mut effective_segment,
        );
    }
    if !seg.shared_bottom {
        extend_segment_bottom_row(
            segment,
            spans,
            rects,
            left,
            right,
            bot_rule.y,
            &mut bands,
            &mut bot_y,
            &mut effective_segment,
        );
    }
    trim_trailing_footnote_bands(&mut bands, &mut bot_y, right - left);

    (bands.len() >= 2).then_some(SegmentInitialBands {
        bands,
        table_bounds: BBox::new(left, bot_y, right, top_y),
        header_divider_y,
        effective_segment,
    })
}

#[allow(clippy::too_many_arguments)]
fn extend_segment_top_header(
    segment: &[HorizontalRule],
    all_rules: &[HorizontalRule],
    spans: &[StyledSpan],
    rects: &[FilledRect],
    left: f32,
    right: f32,
    top_rule_y: f32,
    bot_rule_y: f32,
    bands: &mut Vec<RowBand>,
    top_y: &mut f32,
    header_divider_y: &mut Option<f32>,
    effective_segment: &mut Vec<HorizontalRule>,
) {
    if let Some(hdr) =
        find_shaded_header_above_rule(rects, all_rules, spans, left, right, top_rule_y)
    {
        let extended =
            collect_spans_in_y_range(spans, left - 4.0, right + 4.0, bot_rule_y, hdr.top.0 + 1.0);
        let ext_bands = build_row_bands(&extended);
        if ext_bands.len() > bands.len() {
            *bands = ext_bands;
            *top_y = hdr.top.0;
            *header_divider_y = Some(hdr.bottom.0);
            if hdr.bottom.0 > top_rule_y + 2.0 {
                effective_segment.insert(0, synthetic_hrule(hdr.bottom.0, left, right));
            }
            effective_segment.insert(0, synthetic_hrule(*top_y, left, right));
        }
    } else if segment.len() >= 2
        && let Some(above) =
            find_header_band_above_rule(spans, left - 4.0, right + 4.0, top_rule_y, bands)
        && (!first_band_looks_like_header(bands) || is_date_header_band(&above))
    {
        *header_divider_y = Some(top_rule_y);
        *top_y = above.top_y + 2.0;
        bands.insert(0, above);
        effective_segment.insert(0, synthetic_hrule(*top_y, left, right));
    }
}

fn is_date_header_band(band: &RowBand) -> bool {
    band.runs.len() >= 3
        && band
            .runs
            .iter()
            .filter(|run| {
                let text = run.text.trim();
                text.chars().any(|c| c.is_ascii_digit())
                    && text.chars().any(|c| c.is_ascii_alphabetic())
                    && text.contains(['-', '/', '.'])
            })
            .count()
            >= 3
}

#[allow(clippy::too_many_arguments)]
fn extend_segment_bottom_row(
    segment: &[HorizontalRule],
    spans: &[StyledSpan],
    rects: &[FilledRect],
    left: f32,
    right: f32,
    bot_rule_y: f32,
    bands: &mut Vec<RowBand>,
    bot_y: &mut f32,
    effective_segment: &mut Vec<HorizontalRule>,
) {
    if segment.len() < 2
        || (segment.len() == 2
            && bands.len() == 1
            && has_zebra_shaded_body_below(rects, left, right, bot_rule_y))
    {
        return;
    }
    let mut cursor_y = bot_rule_y;
    let mut extended_any = false;
    for iter_idx in 0..8 {
        let Some(below) = find_trailing_row_below_rule(
            spans,
            left - 4.0,
            right + 4.0,
            cursor_y,
            bands,
            segment.len() >= 3 && iter_idx == 0,
        ) else {
            break;
        };
        cursor_y = below.bottom_y - 0.5;
        *bot_y = below.bottom_y - 2.0;
        bands.push(below);
        extended_any = true;
    }
    if extended_any {
        effective_segment.push(synthetic_hrule(*bot_y, left, right));
    }
}

pub(super) fn has_zebra_shaded_body_below(
    rects: &[FilledRect],
    left: f32,
    right: f32,
    bot_rule_y: f32,
) -> bool {
    if rects.is_empty() {
        return false;
    }
    let width = (right - left).max(1.0);
    let coalesced = chart_guard::coalesce_adjacent_same_color_rects(rects);
    let mut rows: Vec<f32> = coalesced
        .iter()
        .filter(|r| {
            !r.color_uncertain
                && !r.fill_color.is_transparent()
                && (r.fill_color.r < 248 || r.fill_color.g < 248 || r.fill_color.b < 248)
                && r.bbox.top.0 <= bot_rule_y + 2.0
                && r.bbox.top.0 >= bot_rule_y - 160.0
                && (8.0..=36.0).contains(&r.bbox.height().0)
                && (r.bbox.right.0.min(right) - r.bbox.left.0.max(left)) >= width * 0.85
        })
        .map(|r| r.bbox.top.0)
        .collect();
    rows.sort_by(f32::total_cmp);
    rows.dedup_by(|a, b| (*a - *b).abs() <= 4.0);
    rows.len() >= 2
}

pub(super) fn synthetic_hrule(y: f32, left: f32, right: f32) -> HorizontalRule {
    HorizontalRule {
        y,
        left,
        right,
        is_double: false,
        line_indices: Vec::new(),
    }
}

fn find_shaded_header_above_rule(
    rects: &[FilledRect],
    all_rules: &[HorizontalRule],
    spans: &[StyledSpan],
    left: f32,
    right: f32,
    top_rule_y: f32,
) -> Option<BBox> {
    let width = (right - left).max(1.0);
    let hdr = find_best_shaded_header_rect(rects, all_rules, left, right, width, top_rule_y)?;
    let hdr_spans = collect_spans_in_y_range(
        spans,
        left - 4.0,
        right + 4.0,
        hdr.bottom.0,
        hdr.top.0 + 1.0,
    );
    let hdr_bands = build_row_bands(&hdr_spans);
    if hdr_bands.is_empty()
        || hdr_bands.iter().any(|b| {
            band_has_hard_prose_line(b, width) || caption::is_caption_or_note_text(b.text().trim())
        })
    {
        return None;
    }
    let gap_spans = collect_spans_in_y_range(
        spans,
        left - 4.0,
        right + 4.0,
        top_rule_y + 1.0,
        hdr.bottom.0,
    );
    if !gap_spans.is_empty() {
        let gap_bands = build_row_bands(&gap_spans);
        let upper = synthetic_hrule(hdr.bottom.0, left, right);
        let lower = synthetic_hrule(top_rule_y, left, right);
        if looks_like_inter_table_prose(&gap_bands, &upper, &lower, width)
            || has_excessive_vertical_gap(&gap_bands, MAX_BODY_ROW_GAP_RATIO, MAX_BODY_ROW_GAP_PT)
        {
            return None;
        }
    }
    Some(hdr)
}

fn find_best_shaded_header_rect(
    rects: &[FilledRect],
    all_rules: &[HorizontalRule],
    left: f32,
    right: f32,
    width: f32,
    top_rule_y: f32,
) -> Option<BBox> {
    if rects.is_empty() {
        return None;
    }
    let coalesced = chart_guard::coalesce_adjacent_same_color_rects(rects);
    let mut best: Option<BBox> = None;
    for rect in &coalesced {
        if rect.color_uncertain
            || rect.fill_color.is_transparent()
            || (rect.fill_color.r >= 248 && rect.fill_color.g >= 248 && rect.fill_color.b >= 248)
        {
            continue;
        }
        let h = rect.bbox.height().0;
        if !(14.0..=145.0).contains(&h)
            || rect.bbox.bottom.0 < top_rule_y - 3.0
            || rect.bbox.bottom.0 - top_rule_y > 380.0
            || (rect.bbox.left.0 - left).abs() > 18.0
            || (rect.bbox.right.0 - right).abs() > 18.0
            || (rect.bbox.right.0.min(right) - rect.bbox.left.0.max(left)) < width * 0.85
        {
            continue;
        }
        let blocked_by_rule = all_rules.iter().any(|r| {
            r.y > top_rule_y + 2.0
                && r.y < rect.bbox.bottom.0 - 2.0
                && r.width() >= width * 0.80
                && (r.left - left).abs() <= 18.0
                && (r.right - right).abs() <= 18.0
        });
        if !blocked_by_rule && best.is_none_or(|b| rect.bbox.bottom.0 < b.bottom.0) {
            best = Some(rect.bbox);
        }
    }
    best
}

pub(super) fn first_band_looks_like_header(bands: &[RowBand]) -> bool {
    if bands.len() < 2 || bands[0].runs.len() < 2 {
        return false;
    }
    let first_bold = bands[0].runs.iter().all(|r| r.is_bold);
    let second_not_all_bold = bands[1].runs.iter().any(|r| !r.is_bold);
    if first_bold && second_not_all_bold {
        return true;
    }
    let first_no_numeric = bands[0]
        .runs
        .iter()
        .all(|r| !looks_numeric_cell(r.text.trim()));
    let second_has_numeric = bands[1]
        .runs
        .iter()
        .any(|r| looks_numeric_cell(r.text.trim()));
    first_no_numeric && second_has_numeric
}

pub(super) fn group_segment_bands(
    segment: &[HorizontalRule],
    sub_rules: &[HorizontalRule],
    bands: Vec<RowBand>,
    cols: &[ColInterval],
    header_divider_y: Option<f32>,
    rects: &[FilledRect],
) -> (Vec<RowBand>, Vec<f32>, usize, Vec<GroupRowSpan>) {
    let internal_rules = &segment[1..segment.len().saturating_sub(1)];
    if internal_rules.len() >= 2 && rules_separate_body_rows(segment, &bands) {
        group_bands_by_rules(segment, sub_rules, &bands, cols, rects)
    } else {
        let raw_header = if header_divider_y.is_some() {
            count_header_bands(&bands, header_divider_y)
        } else {
            multirow::detect_unruled_centered_header_rows(&bands, cols)
        };
        let (merged, header_rows, group_spans) = collapse_and_group_ruled_bands(
            bands,
            raw_header,
            cols,
            sub_rules,
            rects,
            HeaderCollapseMode::CenteredMultirow,
        );
        (merged, Vec::new(), header_rows, group_spans)
    }
}

pub(super) fn collect_segment_metadata(
    segment: &[HorizontalRule],
    sub_rules: &[HorizontalRule],
    header_divider_y: Option<f32>,
) -> (Vec<f32>, Vec<usize>) {
    let mut double_rule_ys = Vec::new();
    if let Some(hy) = header_divider_y {
        double_rule_ys.push(hy);
    }
    for rule in segment {
        if rule.is_double && !double_rule_ys.iter().any(|&y| (y - rule.y).abs() <= 2.0) {
            double_rule_ys.push(rule.y);
        }
    }
    let mut used_line_indices: Vec<usize> = segment
        .iter()
        .flat_map(|r| r.line_indices.iter().copied())
        .chain(
            sub_rules
                .iter()
                .flat_map(|r| r.line_indices.iter().copied()),
        )
        .collect();
    used_line_indices.sort_unstable();
    used_line_indices.dedup();
    (double_rule_ys, used_line_indices)
}

fn span_vertical_anchor_y(span: &StyledSpan) -> f32 {
    let fs = span.font_size.0;
    if fs > 0.0
        && span.bbox.height().0 > fs * 1.8
        && span.baseline.0 >= span.bbox.bottom.0
        && span.baseline.0 <= span.bbox.top.0
    {
        (span.baseline.0 + fs * 0.3).min(span.bbox.top.0)
    } else {
        span.bbox.center().1.0
    }
}

pub(super) fn collect_spans_in_y_range(
    spans: &[StyledSpan],
    left: f32,
    right: f32,
    bot_y: f32,
    top_y: f32,
) -> Vec<StyledSpan> {
    spans
        .iter()
        .filter(|s| {
            let cx = s.bbox.center().0.0;
            let cy = span_vertical_anchor_y(s);
            cy >= bot_y - 1.0 && cy <= top_y + 1.0 && cx >= left && cx <= right
        })
        .cloned()
        .collect()
}

pub(super) fn find_header_band_above_rule(
    spans: &[StyledSpan],
    left: f32,
    right: f32,
    rule_y: f32,
    below_bands: &[RowBand],
) -> Option<RowBand> {
    let above: Vec<StyledSpan> = spans
        .iter()
        .filter(|s| {
            let cx = s.bbox.center().0.0;
            let cy = span_vertical_anchor_y(s);
            cy > rule_y + 0.5
                && cy <= rule_y + (s.font_size.0 * 3.0).max(32.0)
                && cx >= left
                && cx <= right
        })
        .cloned()
        .collect();
    let mut bands = build_row_bands(&above);
    // Drop any caption/note lines at the top of the window.
    while bands
        .first()
        .is_some_and(|b| caption::is_caption_or_note_text(b.text().trim()))
    {
        bands.remove(0);
    }
    let bottom_band = bands.last()?;
    if caption::is_caption_or_note_text(bottom_band.text().trim()) {
        return None;
    }
    if bottom_band.bottom_y - rule_y > (bottom_band.font_size * 1.8).max(16.0) {
        return None;
    }
    // Wrapped labels may be unbolded and vertically centered in different columns.
    // Collect the connected suffix, stopping at a caption or full-width prose.
    let mut start = bands.len() - 1;
    while start > 0 {
        let prev = &bands[start - 1];
        let next = &bands[start];
        if prev.bottom_y - next.top_y > next.font_size.max(8.0) * 0.8
            || caption::is_caption_or_note_text(prev.text().trim())
            || prev
                .runs
                .iter()
                .any(|r| r.bbox.width().0 > (right - left) * 0.65)
        {
            break;
        }
        start -= 1;
    }
    let candidate = merge_row_band_slice(&bands[start..].iter().collect::<Vec<_>>());
    if candidate.runs.len() < 2 || caption::is_caption_or_note_text(candidate.text().trim()) {
        return None;
    }
    if !below_bands.is_empty() {
        let cols = extract_column_intervals(below_bands, below_bands);
        let text = candidate.text();
        if cols.len() < 2
            && candidate.runs.iter().any(|run| !run.is_bold)
            && text.split_whitespace().count() >= 8
            && text.trim_end().ends_with(['.', '?', '!', '。'])
        {
            return None;
        }
        if cols.len() >= 2 && count_occupied_cols(&candidate, &cols) < 2 {
            return None;
        }
    }
    Some(candidate)
}

pub(super) fn is_smaller_footnote_band(band: &RowBand, above_bands: &[RowBand]) -> bool {
    median_band_font_size(above_bands)
        .is_some_and(|med| band.font_size > 0.0 && band.font_size < med * 0.82)
}

pub(super) fn is_trailing_prose_or_larger_font(
    first: &RowBand,
    above_bands: &[RowBand],
    rule_w: f32,
) -> bool {
    if median_band_font_size(above_bands).is_some_and(|med| first.font_size > med * 1.18)
        && first
            .runs
            .iter()
            .filter(|run| looks_numeric_or_quantity_cell(run.text.trim()))
            .count()
            < 3
    {
        return true;
    }
    let text = first.text();
    let trimmed = text.trim();
    let ends_hyphen = trimmed.ends_with('-')
        && trimmed
            .chars()
            .rev()
            .nth(1)
            .is_some_and(char::is_alphabetic);
    ends_hyphen || count_sentence_boundaries(trimmed) > 0 || band_has_hard_prose_line(first, rule_w)
}

pub(super) fn median_band_font_size(bands: &[RowBand]) -> Option<f32> {
    let mut sizes: Vec<f32> = bands
        .iter()
        .map(|b| b.font_size)
        .filter(|&f| f > 0.0)
        .collect();
    if sizes.is_empty() {
        return None;
    }
    sizes.sort_by(f32::total_cmp);
    Some(sizes[sizes.len() / 2])
}

pub(super) fn find_trailing_row_below_rule(
    spans: &[StyledSpan],
    left: f32,
    right: f32,
    rule_y: f32,
    above_bands: &[RowBand],
    has_explicit_bottom_rule: bool,
) -> Option<RowBand> {
    let cols = extract_column_intervals(above_bands, above_bands);
    if cols.len() < 2 {
        return None;
    }
    let below: Vec<StyledSpan> = spans
        .iter()
        .filter(|s| {
            let (cx, cy) = s.bbox.center();
            cy.0 < rule_y - 0.5
                && cy.0 >= rule_y - (s.font_size.0 * 4.5).max(48.0)
                && cx.0 >= left
                && cx.0 <= right
        })
        .cloned()
        .collect();
    let bands = build_row_bands(&below);
    let first = bands.first()?;
    let rule_w = (right - left).max(1.0);
    if caption::is_caption_or_note_text(first.text().trim())
        || is_smaller_footnote_band(first, above_bands)
        || is_trailing_prose_or_larger_font(first, above_bands, rule_w)
        || has_cross_boundary_text_at_baseline(spans, first, left + 4.0, right - 4.0)
        || starts_multi_line_prose_below(&bands, &cols)
    {
        return None;
    }
    let gap_from_rule = (rule_y - first.top_y).max(0.0);
    if gap_from_rule > (first.font_size * 1.8).max(16.0)
        || (has_explicit_bottom_rule
            && exceeds_closed_table_step(gap_from_rule, first, above_bands))
    {
        return None;
    }
    let mut row_bands: Vec<&RowBand> = vec![first];
    for next in bands.iter().skip(1) {
        let prev = *row_bands.last()?;
        if prev.bottom_y - next.top_y > first.font_size.max(8.0) * 0.8
            || next.baseline < first.baseline - first.font_size * 1.8
            || caption::is_caption_or_note_text(next.text().trim())
            || next.runs.iter().any(|r| r.bbox.width().0 >= rule_w * 0.65)
        {
            break;
        }
        row_bands.push(next);
    }
    let merged = if row_bands.len() > 1 {
        merge_row_band_slice(&row_bands)
    } else {
        first.clone()
    };
    if merged.runs.len() < 2 || count_occupied_cols(&merged, &cols) < 2 {
        return None;
    }
    if merged.runs.iter().any(|r| r.bbox.width().0 > rule_w * 0.65) {
        return None;
    }
    Some(merged)
}

pub(super) fn has_cross_boundary_text_at_baseline(
    spans: &[StyledSpan],
    first: &RowBand,
    table_left: f32,
    table_right: f32,
) -> bool {
    let y_tol = first.font_size.max(6.0) * 0.65;
    let mut left_ext_min = f32::INFINITY;
    let mut left_ext_max = f32::NEG_INFINITY;
    for s in spans {
        if s.is_empty() || s.is_whitespace_only() {
            continue;
        }
        let cy = s.bbox.center().1.0;
        if (cy - first.baseline).abs() > y_tol && (s.baseline.0 - first.baseline).abs() > y_tol {
            continue;
        }
        if (s.bbox.left.0 < table_left - 1.5 && s.bbox.right.0 > table_left + 1.5)
            || (s.bbox.left.0 < table_right - 1.5 && s.bbox.right.0 > table_right + 1.5)
        {
            return true;
        }
        if s.bbox.right.0 <= table_left + 2.0 && s.bbox.left.0 >= table_left - 220.0 {
            left_ext_min = left_ext_min.min(s.bbox.left.0);
            left_ext_max = left_ext_max.max(s.bbox.right.0);
        }
    }
    left_ext_min.is_finite()
        && table_left - left_ext_max <= 24.0
        && left_ext_max - left_ext_min >= 45.0
}

pub(super) fn starts_multi_line_prose_below(bands: &[RowBand], cols: &[ColInterval]) -> bool {
    if bands.len() < 2 {
        return false;
    }
    let first = &bands[0];
    let second = &bands[1];
    let fs = first.font_size.max(7.0);
    if first.runs.iter().all(|r| r.is_bold)
        || second.runs.iter().all(|r| r.is_bold)
        || (first.font_size - second.font_size).abs() > fs * 0.2
        || first.bottom_y - second.top_y > fs * 1.15
    {
        return false;
    }
    let numeric_cols = cols
        .iter()
        .filter(|&&c| {
            first.runs.iter().any(|r| {
                let cx = r.bbox.center().0.0;
                cx >= c.left - 3.0
                    && cx <= c.right + 3.0
                    && looks_numeric_or_quantity_cell(r.text.trim())
            })
        })
        .count();
    if numeric_cols >= 2 {
        return false;
    }
    let t0 = first.text();
    let t1 = second.text();
    let prose_like = |s: &str| {
        s.split_whitespace().count() >= 6
            || s.chars()
                .filter(|c| ('\u{4e00}'..='\u{9fff}').contains(c))
                .count()
                >= 18
    };
    prose_like(t0.trim()) && prose_like(t1.trim())
}

pub(super) fn exceeds_closed_table_step(
    gap_from_rule: f32,
    first: &RowBand,
    above_bands: &[RowBand],
) -> bool {
    let text = first.text();
    let lower = text.trim().to_ascii_lowercase();
    if lower.starts_with("total")
        || text.trim().starts_with("合计")
        || text.trim().starts_with("总计")
        || text.trim().starts_with("小计")
    {
        return false;
    }
    let mut steps: Vec<f32> = above_bands
        .windows(2)
        .map(|w| (w[0].bottom_y - w[1].top_y).max(0.0))
        .filter(|&g| g > 0.0)
        .collect();
    if steps.is_empty() {
        return false;
    }
    steps.sort_by(f32::total_cmp);
    let med_step = steps[steps.len() / 2];
    gap_from_rule > med_step * 1.35 && gap_from_rule > first.font_size.max(7.0) * 1.25
}

pub(super) fn trim_trailing_footnote_bands(bands: &mut Vec<RowBand>, bot_y: &mut f32, rule_w: f32) {
    while bands.len() > 2 {
        let Some(last) = bands.last() else {
            break;
        };
        let trimmed = last.text();
        let trimmed = trimmed.trim();
        let is_note = caption::is_caption_or_note_text(trimmed);
        let is_small_single_note = is_smaller_footnote_band(last, &bands[..bands.len() - 1])
            && (last.runs.len() == 1 || band_span_width(last) > rule_w * 0.55)
            && last
                .runs
                .iter()
                .filter(|r| looks_numeric_or_quantity_cell(r.text.trim()))
                .count()
                < 2;
        if is_note || is_small_single_note {
            bands.pop();
            if let Some(new_last) = bands.last() {
                *bot_y = (*bot_y).max(new_last.bottom_y - 2.0);
            }
        } else {
            break;
        }
    }
}

pub(super) fn rules_separate_body_rows(segment: &[HorizontalRule], bands: &[RowBand]) -> bool {
    let mut occupied_slots = 0usize;
    for pair in segment.windows(2) {
        let has_band = bands
            .iter()
            .any(|b| b.baseline < pair[0].y + 1.0 && b.baseline > pair[1].y - 1.0);
        if has_band {
            occupied_slots += 1;
        }
    }
    occupied_slots >= 2 && occupied_slots + 1 >= segment.len() - 1
}

pub(super) fn group_bands_by_rules(
    segment: &[HorizontalRule],
    sub_rules: &[HorizontalRule],
    bands: &[RowBand],
    cols: &[ColInterval],
    rects: &[FilledRect],
) -> (Vec<RowBand>, Vec<f32>, usize, Vec<GroupRowSpan>) {
    let mut grouped: Vec<RowBand> = Vec::new();
    let mut y_coords: Vec<f32> = Vec::new();
    let mut group_spans: Vec<GroupRowSpan> = Vec::new();
    let mut header_rows = 1usize;
    let mut non_empty_slots = 0usize;
    let parameter_rows = has_dense_numeric_records(bands, cols.len());

    for pair in segment.windows(2) {
        let upper_y = pair[0].y;
        let lower_y = pair[1].y;
        let slot_bands: Vec<&RowBand> = bands
            .iter()
            .filter(|b| {
                let cy = 0.5 * (b.top_y + b.bottom_y);
                cy <= upper_y + 1.0 && cy >= lower_y - 1.0
            })
            .collect();
        if slot_bands.is_empty() {
            continue;
        }
        if y_coords.is_empty() {
            y_coords.push(upper_y);
        }
        let slot_idx = non_empty_slots;
        non_empty_slots += 1;
        if slot_idx == 0 {
            header_rows = append_header_rule_slot(
                &slot_bands,
                upper_y,
                lower_y,
                cols,
                sub_rules,
                &mut grouped,
                &mut y_coords,
            );
            continue;
        }
        append_body_rule_slot(
            &slot_bands,
            upper_y,
            lower_y,
            cols,
            rects,
            &mut grouped,
            &mut y_coords,
            &mut group_spans,
            parameter_rows,
        );
    }
    (grouped, y_coords, header_rows, group_spans)
}

fn append_header_rule_slot(
    slot_bands: &[&RowBand],
    upper_y: f32,
    lower_y: f32,
    cols: &[ColInterval],
    sub_rules: &[HorizontalRule],
    grouped: &mut Vec<RowBand>,
    y_coords: &mut Vec<f32>,
) -> usize {
    let has_sub = sub_rules
        .iter()
        .any(|sr| sr.y < upper_y - 1.0 && sr.y > lower_y + 1.0);
    if slot_bands.len() >= 2 {
        let mut owned_header: Vec<RowBand> = slot_bands.iter().map(|b| (*b).clone()).collect();
        if has_sub || multirow::header_has_multilevel_parent_span(&owned_header, cols) {
            let orig_len = owned_header.len();
            let header_rows = multirow::collapse_centered_multirow_headers(
                &mut owned_header,
                orig_len,
                cols,
                sub_rules,
            );
            append_owned_slot_records(owned_header, upper_y, lower_y, grouped, y_coords);
            return header_rows;
        }
    }
    grouped.push(merge_row_band_slice(slot_bands));
    y_coords.push(lower_y);
    1
}

#[allow(clippy::too_many_arguments)]
fn append_body_rule_slot(
    slot_bands: &[&RowBand],
    upper_y: f32,
    lower_y: f32,
    cols: &[ColInterval],
    rects: &[FilledRect],
    grouped: &mut Vec<RowBand>,
    y_coords: &mut Vec<f32>,
    group_spans: &mut Vec<GroupRowSpan>,
    parameter_rows: bool,
) {
    if parameter_rows
        && slot_bands.len() >= 2
        && !(slot_bands.len() == 2
            && multirow::has_two_record_parenthetical_label(slot_bands[0], slot_bands[1], cols[0]))
        && slot_bands
            .iter()
            .all(|band| is_shared_parameter_record(band, cols))
    {
        append_owned_slot_records(
            slot_bands.iter().map(|b| (*b).clone()).collect(),
            upper_y,
            lower_y,
            grouped,
            y_coords,
        );
        return;
    }
    if slot_bands.len() >= 2 && should_split_slot_into_records(slot_bands, cols) {
        let start_row = grouped.len();
        let (mut records, spans_in_slot) =
            multirow::split_grouped_slot_with_multirow(slot_bands, cols, start_row);
        if spans_in_slot.is_empty() && records.len() >= 3 {
            records = merge_wrapped_body_bands(records, 0, cols, rects);
        }
        group_spans.extend(spans_in_slot);
        append_owned_slot_records(records, upper_y, lower_y, grouped, y_coords);
    } else {
        grouped.push(merge_row_band_slice(slot_bands));
        y_coords.push(lower_y);
    }
}

fn is_shared_parameter_record(band: &RowBand, cols: &[ColInterval]) -> bool {
    let left = (cols[1].right + cols[2].left) * 0.5;
    let right = cols.last().unwrap().right;
    let mut label_chars = 0;
    let mut value: Option<BBox> = None;
    for token in &band.raw_tokens {
        if token.bbox.center().0.0 < left {
            label_chars += token.text.chars().filter(|c| c.is_alphabetic()).count();
        } else {
            value = Some(value.map_or(token.bbox, |b| b.union(token.bbox)));
        }
    }
    (2..=48).contains(&label_chars)
        && value.is_some_and(|b| {
            b.width().0 < (right - left) * 0.65
                && (b.center().0.0 - (left + right) * 0.5).abs() <= band.font_size * 1.5
        })
}

pub(super) fn should_split_slot_into_records(
    slot_bands: &[&RowBand],
    cols: &[ColInterval],
) -> bool {
    let multi: Vec<&RowBand> = slot_bands
        .iter()
        .copied()
        .filter(|b| count_occupied_cols(b, cols) >= 2)
        .collect();
    if multi.len() < 2 {
        return false;
    }
    // A second baseline in two columns is often a wrapped cell, not another
    // record. Numeric records are strong evidence; text records need separation.
    let numeric_rows = multi
        .iter()
        .filter(|b| {
            b.runs
                .iter()
                .any(|r| looks_numeric_or_quantity_cell(r.text.trim()))
        })
        .count();
    if numeric_rows < 2
        && !multi
            .windows(2)
            .any(|w| w[0].baseline - w[1].baseline >= w[0].font_size.max(w[1].font_size) * 1.5)
    {
        return false;
    }
    if cols.len() >= 3 {
        return true;
    }
    multi.iter().skip(1).any(|b| {
        b.runs
            .iter()
            .any(|r| looks_numeric_cell(r.text.trim()) || r.text.trim().chars().count() <= 16)
    })
}

pub(super) fn occupied_col_indices(band: &RowBand, cols: &[ColInterval]) -> Vec<usize> {
    cols.iter()
        .enumerate()
        .filter_map(|(idx, col)| {
            // Header text extents leave gutters inside real cells. A centered
            // shared value in such a gutter is still a value-bearing record.
            let left = if idx == 0 {
                col.left
            } else {
                (cols[idx - 1].right + col.left) * 0.5
            };
            let right = if idx + 1 == cols.len() {
                col.right
            } else {
                (col.right + cols[idx + 1].left) * 0.5
            };
            band.runs
                .iter()
                .any(|r| r.bbox.right.0 > left + 1.0 && r.bbox.left.0 < right - 1.0)
                .then_some(idx)
        })
        .collect()
}

pub(super) fn band_occupies_col(band: &RowBand, col: ColInterval) -> bool {
    band.runs
        .iter()
        .any(|r| r.bbox.right.0 >= col.left - 1.0 && r.bbox.left.0 <= col.right + 1.0)
}

pub(super) fn find_owner_record_above(
    records: &mut [RowBand],
    baseline: f32,
) -> Option<&mut RowBand> {
    let idx = records
        .iter()
        .rposition(|r| r.baseline >= baseline)
        .unwrap_or(0);
    records.get_mut(idx)
}

pub(super) fn append_owned_slot_records(
    records: Vec<RowBand>,
    upper_y: f32,
    lower_y: f32,
    grouped: &mut Vec<RowBand>,
    y_coords: &mut Vec<f32>,
) {
    let mut prev_y = upper_y;
    for i in 0..records.len() {
        if i + 1 < records.len() {
            let mid = 0.5 * (records[i].bottom_y + records[i + 1].top_y);
            let clamped = mid.clamp(lower_y + 0.1, (prev_y - 0.1).max(lower_y + 0.1));
            y_coords.push(clamped);
            prev_y = clamped;
        } else {
            y_coords.push(lower_y);
        }
    }
    grouped.extend(records);
}

pub(super) fn merge_row_band_slice(slice: &[&RowBand]) -> RowBand {
    let top_y = slice
        .iter()
        .map(|b| b.top_y)
        .fold(f32::NEG_INFINITY, f32::max);
    let bottom_y = slice
        .iter()
        .map(|b| b.bottom_y)
        .fold(f32::INFINITY, f32::min);
    let baseline = slice.first().map_or(bottom_y, |b| b.baseline);
    let font_size = slice.first().map_or(10.0, |b| b.font_size);
    let mut runs = Vec::new();
    let mut raw_tokens = Vec::new();
    for band in slice {
        runs.extend(band.runs.iter().cloned());
        raw_tokens.extend(band.raw_tokens.iter().cloned());
    }
    RowBand {
        top_y,
        bottom_y,
        baseline,
        font_size,
        runs,
        raw_tokens,
    }
}

pub(super) fn count_header_bands(bands: &[RowBand], header_divider_y: Option<f32>) -> usize {
    let Some(mid_y) = header_divider_y else {
        return 1;
    };
    let count = bands
        .iter()
        .take_while(|b| 0.5 * (b.top_y + b.bottom_y) > mid_y)
        .count();
    if count >= 1 && count < bands.len() {
        count
    } else {
        1
    }
}

pub(super) fn merge_wrapped_body_bands(
    mut bands: Vec<RowBand>,
    header_rows: usize,
    cols: &[ColInterval],
    rects: &[FilledRect],
) -> Vec<RowBand> {
    multirow::merge_centered_body_sandwich_records(&mut bands, header_rows, cols);
    multirow::merge_zebra_block_multiline_records(&mut bands, header_rows, cols, rects);
    multirow::merge_bimodal_multiline_records(&mut bands, header_rows, cols);
    if bands.len() <= header_rows + 2 {
        return bands;
    }
    let mut gaps: Vec<f32> = bands[header_rows..]
        .windows(2)
        .map(|w| (w[0].baseline - w[1].baseline).max(0.0))
        .collect();
    gaps.sort_by(f32::total_cmp);
    let median_gap = gaps[gaps.len() / 2];

    let sparse_two_col_cont = cols.len() == 2
        && bands[header_rows..]
            .iter()
            .filter(|b| {
                !b.runs.is_empty() && b.runs.iter().all(|r| r.bbox.left.0 > cols[0].right + 4.0)
            })
            .count()
            >= 3;

    let mut out: Vec<RowBand> = Vec::with_capacity(bands.len());
    let mut prev_last_baseline: Option<f32> = None;
    for (idx, band) in bands.into_iter().enumerate() {
        let only_right_col = cols.len() == 2
            && !band.runs.is_empty()
            && band
                .runs
                .iter()
                .all(|r| r.bbox.left.0 > cols[0].right + 4.0);
        if idx > header_rows
            && let Some(prev) = out.last_mut()
            && prev.runs.len() >= 2
        {
            let ref_base = prev_last_baseline.unwrap_or(prev.baseline);
            let gap = (ref_base - band.baseline).max(0.0);
            let single_merge = (band.runs.len() == 1 || (sparse_two_col_cont && only_right_col))
                && should_merge_single_run_continuation(
                    prev,
                    &band,
                    cols,
                    gap,
                    median_gap,
                    only_right_col,
                    sparse_two_col_cont,
                );
            let multi_merge = !single_merge
                && band.runs.len() >= 2
                && should_merge_multicol_wrapped_continuation(prev, &band, cols, gap, median_gap);
            if single_merge || multi_merge {
                prev_last_baseline = Some(band.baseline);
                prev.bottom_y = prev.bottom_y.min(band.bottom_y);
                prev.runs.extend(band.runs);
                prev.raw_tokens.extend(band.raw_tokens);
                continue;
            }
        }
        prev_last_baseline = Some(band.baseline);
        out.push(band);
    }
    out
}

fn should_merge_multicol_wrapped_continuation(
    prev: &RowBand,
    band: &RowBand,
    cols: &[ColInterval],
    gap: f32,
    median_gap: f32,
) -> bool {
    if cols.len() < 3 {
        return false;
    }
    let prev_occ = occupied_col_indices(prev, cols);
    let curr_occ = occupied_col_indices(band, cols);
    if curr_occ.len() < 2
        || curr_occ.len() >= prev_occ.len()
        || !curr_occ.iter().all(|c| prev_occ.contains(c))
    {
        return false;
    }
    let tight_gap = (median_gap > 0.0 && gap < median_gap * 0.85) || gap <= band.font_size * 1.45;
    if !tight_gap || gap > band.font_size * 1.9 {
        return false;
    }
    let has_new_record_anchor = band.runs.iter().any(|r| {
        let t = r.text.trim();
        looks_numeric_cell(t) || looks_like_date_anchor(t)
    });
    if has_new_record_anchor {
        return false;
    }
    let missing_cols: Vec<usize> = prev_occ
        .iter()
        .copied()
        .filter(|c| !curr_occ.contains(c))
        .collect();
    let prev_missing_is_anchor = missing_cols.iter().any(|&c| {
        prev.runs.iter().any(|r| {
            let cx = r.bbox.center().0.0;
            cx >= cols[c].left - 2.0
                && cx <= cols[c].right + 2.0
                && (looks_numeric_or_quantity_cell(r.text.trim())
                    || looks_like_date_anchor(r.text.trim()))
        })
    });
    if !prev_missing_is_anchor {
        return false;
    }
    curr_occ
        .iter()
        .any(|&c| col_pair_looks_like_wrapped_continuation(prev, band, cols[c]))
}

fn looks_like_date_anchor(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    let has_month = [
        "january",
        "february",
        "march",
        "april",
        "may",
        "june",
        "july",
        "august",
        "september",
        "october",
        "november",
        "december",
        "jan ",
        "feb ",
        "mar ",
        "apr ",
        "jun ",
        "jul ",
        "aug ",
        "sep ",
        "oct ",
        "nov ",
        "dec ",
    ]
    .iter()
    .any(|m| lower.contains(m));
    has_month && text.chars().any(|c| c.is_ascii_digit())
}

fn col_pair_looks_like_wrapped_continuation(
    prev: &RowBand,
    curr: &RowBand,
    col: ColInterval,
) -> bool {
    let Some(prev_run) = prev
        .runs
        .iter()
        .filter(|r| r.bbox.right.0 >= col.left - 1.0 && r.bbox.left.0 <= col.right + 1.0)
        .max_by(|a, b| a.bbox.right.0.total_cmp(&b.bbox.right.0))
    else {
        return false;
    };
    let Some(curr_run) = curr
        .runs
        .iter()
        .find(|r| r.bbox.right.0 >= col.left - 1.0 && r.bbox.left.0 <= col.right + 1.0)
    else {
        return false;
    };
    let pt = prev_run.text.trim();
    let ct = curr_run.text.trim();
    if pt.is_empty() || ct.is_empty() || pt.ends_with(['.', '?', '!', '。']) {
        return false;
    }
    let curr_starts_cont = ct
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_lowercase() || matches!(c, '(' | '[' | ')'));
    let prev_ends_hyphen = pt.ends_with('-');
    let prev_ends_connector = pt
        .split_whitespace()
        .last()
        .map(str::to_ascii_lowercase)
        .is_some_and(|w| {
            matches!(
                w.as_str(),
                "of" | "to"
                    | "for"
                    | "with"
                    | "in"
                    | "on"
                    | "at"
                    | "by"
                    | "and"
                    | "or"
                    | "the"
                    | "a"
                    | "an"
            )
        });
    let unclosed_paren = pt.matches('(').count() > pt.matches(')').count();
    curr_starts_cont || prev_ends_hyphen || prev_ends_connector || unclosed_paren
}

pub(super) fn should_merge_single_run_continuation(
    prev: &RowBand,
    band: &RowBand,
    cols: &[ColInterval],
    gap: f32,
    median_gap: f32,
    only_right_col: bool,
    sparse_two_col_cont: bool,
) -> bool {
    let tight_wrap = band.runs.len() == 1 && median_gap > 0.0 && gap < median_gap * 0.85;
    let is_right_side =
        only_right_col || band.runs[0].bbox.left.0 > prev.runs[0].bbox.right.0 + 4.0;
    let right_col_cont = is_right_side
        && (gap <= band.font_size * 1.45
            || (sparse_two_col_cont && gap <= (median_gap * 1.25).max(band.font_size * 2.4)));
    if tight_wrap || right_col_cont {
        return true;
    }
    if band.runs.len() != 1 {
        return false;
    }
    let run = &band.runs[0];
    let text = run.text.trim();
    if !text.chars().next().is_some_and(|c| c.is_ascii_lowercase())
        || looks_numeric_or_quantity_cell(text)
    {
        return false;
    }
    let Some(col_idx) = (0..cols.len()).find(|&c| {
        run.bbox.center().0.0 >= cols[c].left - 2.0 && run.bbox.center().0.0 <= cols[c].right + 2.0
    }) else {
        return false;
    };
    let prev_in_col = prev
        .runs
        .iter()
        .filter(|r| {
            r.bbox.center().0.0 >= cols[col_idx].left - 2.0
                && r.bbox.center().0.0 <= cols[col_idx].right + 2.0
        })
        .max_by(|a, b| a.bbox.right.0.total_cmp(&b.bbox.right.0));
    let Some(prev_run) = prev_in_col else {
        return false;
    };
    let prev_txt = prev_run.text.trim();
    if prev_txt.is_empty() || prev_txt.ends_with(['.', '?', '!', '。']) {
        return false;
    }
    if col_idx == 0 {
        count_occupied_cols(prev, cols) >= 2
            && gap <= band.font_size * 1.65
            && (median_gap <= 0.0 || gap <= median_gap * 1.08)
    } else {
        gap <= (band.font_size * 1.65).max(median_gap * 1.08)
    }
}
