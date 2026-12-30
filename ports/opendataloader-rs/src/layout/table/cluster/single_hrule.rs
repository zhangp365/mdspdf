// SPDX-License-Identifier: MPL-2.0
// Derived in part from veraPDF-wcag-algs (https://github.com/veraPDF/veraPDF-wcag-algs),
// licensed under MPL-2.0 (see LICENSE-MPL-2.0).

use super::*;

const MIN_SINGLE_HRULE_WIDTH: f32 = 100.0;
const EDGE_MARGIN_PT: f32 = 42.0;

#[allow(clippy::too_many_arguments)]
pub(super) fn detect(
    page: PageIndex,
    page_box: BBox,
    spans: &[StyledSpan],
    lines: &[VectorLine],
    rects: &[FilledRect],
    used_lines: &[bool],
    existing: &TableBordersCollection,
) -> Vec<DetectedClusterTable> {
    let rules = collect_candidate_horizontal_rules(lines, used_lines, existing);
    if rules.is_empty() || spans.is_empty() {
        return Vec::new();
    }
    let split_spans = expand_spans_by_wide_gaps(spans, existing);
    if split_spans.is_empty() {
        return Vec::new();
    }
    let page_width = page_box.width().0.max(595.0);
    let page_height = page_box.height().0.max(792.0);
    let top_header_band = (page_height * 0.11).max(78.0);
    let bot_footer_band = (page_height * 0.09).max(65.0);
    let mut detected: Vec<DetectedClusterTable> = Vec::new();
    for rule in &rules {
        let near_edge_banner = (rule.y > page_box.top.0 - top_header_band
            || rule.y < page_box.bottom.0 + bot_footer_band)
            && rule.width() >= page_width * 0.72;
        if rule.width() < MIN_SINGLE_HRULE_WIDTH
            || rule.y > page_box.top.0 - EDGE_MARGIN_PT
            || rule.y < page_box.bottom.0 + EDGE_MARGIN_PT
            || near_edge_banner
            || has_nearby_aligned_peer_rule(rule, &rules)
        {
            continue;
        }
        if let Some(table) = build_single_hrule_table(
            page,
            page_box,
            page_width,
            rule,
            &rules,
            &split_spans,
            rects,
            existing,
            &detected,
        ) {
            detected.push(table);
        }
    }
    detected
}

#[allow(clippy::too_many_arguments)]
fn build_single_hrule_table(
    page: PageIndex,
    page_box: BBox,
    page_width: f32,
    rule: &HorizontalRule,
    all_rules: &[HorizontalRule],
    spans: &[StyledSpan],
    rects: &[FilledRect],
    existing: &TableBordersCollection,
    detected: &[DetectedClusterTable],
) -> Option<DetectedClusterTable> {
    let header = collect_header_above_rule(rule, all_rules, spans)?;
    let raw_header_rows = header.len();
    let sub_rules = collect_single_hrule_sub_rules(rule, all_rules, header.first()?.top_y);
    let min_body = if !sub_rules.is_empty() && raw_header_rows >= 2 {
        2
    } else {
        3
    };
    let body = collect_body_below_rule(rule, all_rules, page_box, spans, min_body)?;
    let mut bands = Vec::with_capacity(raw_header_rows + body.len());
    bands.extend(header);
    bands.extend(body);

    let initial_cols = extract_column_intervals(&bands[raw_header_rows..], &bands);
    let mut bands = refine_ruled_segment_bands(bands, raw_header_rows, &initial_cols);
    let cols = extract_ruled_columns(&bands, raw_header_rows, &sub_rules)?;
    if cols.len() < 3 {
        return None;
    }
    let header_rows = multirow::collapse_centered_multirow_headers(
        &mut bands,
        raw_header_rows,
        &cols,
        &sub_rules,
    );
    let mut grouped = merge_wrapped_body_bands(bands, header_rows, &cols, rects);
    let group_spans =
        multirow::absorb_centered_body_multirow_bands(&mut grouped, header_rows, &cols);
    if grouped.len() < header_rows + min_body
        || !passes_table_guardrails(&grouped, &cols, page_width, false)
        || !has_single_hrule_tabular_proof(
            &grouped,
            header_rows,
            &cols,
            page_width,
            !sub_rules.is_empty(),
        )
    {
        return None;
    }
    let bbox = single_hrule_table_bbox(rule, &grouped, &cols)?;
    if overlaps_existing_or_detected(bbox, existing, detected)
        || looks_like_chart_candidate(bbox, &grouped, &cols, spans, rects)
    {
        return None;
    }
    assemble_single_hrule_table(
        page,
        rule,
        bbox,
        &grouped,
        &cols,
        header_rows,
        &sub_rules,
        &group_spans,
    )
}

#[allow(clippy::too_many_arguments)]
fn assemble_single_hrule_table(
    page: PageIndex,
    rule: &HorizontalRule,
    bbox: BBox,
    grouped: &[RowBand],
    cols: &[ColInterval],
    header_rows: usize,
    sub_rules: &[HorizontalRule],
    group_spans: &[GroupRowSpan],
) -> Option<DetectedClusterTable> {
    let table = build_table_from_bands(
        page,
        grouped,
        cols,
        Some((bbox, &[], Some(rule.y))),
        header_rows,
        sub_rules,
        group_spans,
        true,
    )?;
    let divider_y = table
        .y_coords
        .get(header_rows)
        .copied()
        .filter(|&b| b <= rule.y && rule.y <= table.bbox.top.0)
        .unwrap_or(rule.y);
    let used_line_indices = merge_single_hrule_used_indices(rule, sub_rules);
    Some(DetectedClusterTable {
        table,
        double_rule_ys: vec![divider_y],
        used_line_indices,
    })
}

fn collect_single_hrule_sub_rules(
    rule: &HorizontalRule,
    all_rules: &[HorizontalRule],
    header_top: f32,
) -> Vec<HorizontalRule> {
    all_rules
        .iter()
        .filter(|sr| {
            sr.y > rule.y + 1.0
                && sr.y < header_top - 1.0
                && sr.left >= rule.left - RULE_EDGE_TOL
                && sr.right <= rule.right + RULE_EDGE_TOL
                && sr.width() < rule.width() * RULE_OVERLAP_MIN_RATIO
        })
        .cloned()
        .collect()
}

fn merge_single_hrule_used_indices(
    rule: &HorizontalRule,
    sub_rules: &[HorizontalRule],
) -> Vec<usize> {
    let mut used = rule.line_indices.clone();
    for sr in sub_rules {
        used.extend_from_slice(&sr.line_indices);
    }
    used.sort_unstable();
    used.dedup();
    used
}

fn single_hrule_table_bbox(
    rule: &HorizontalRule,
    grouped: &[RowBand],
    cols: &[ColInterval],
) -> Option<BBox> {
    let top_y = grouped.first()?.top_y + 2.0;
    let bot_y = grouped.last()?.bottom_y - 2.0;
    let left = rule
        .left
        .min(cols.first().map_or(rule.left, |c| c.left) - 1.0);
    let right = rule
        .right
        .max(cols.last().map_or(rule.right, |c| c.right) + 1.0);
    Some(BBox::new(left, bot_y, right, top_y))
}

fn has_nearby_aligned_peer_rule(rule: &HorizontalRule, all_rules: &[HorizontalRule]) -> bool {
    all_rules.iter().any(|other| {
        let dy = (other.y - rule.y).abs();
        dy > 2.0 && dy <= 220.0 && rules_horizontally_aligned(other, rule)
    })
}

fn collect_header_above_rule(
    rule: &HorizontalRule,
    all_rules: &[HorizontalRule],
    spans: &[StyledSpan],
) -> Option<Vec<RowBand>> {
    let left = rule.left - 6.0;
    let right = rule.right + 6.0;
    let ceil_y = all_rules
        .iter()
        .filter(|other| {
            other.y > rule.y + 2.0
                && other.right >= rule.left - 6.0
                && other.left <= rule.right + 6.0
                && other.width() >= rule.width() * 0.80
        })
        .map(|other| other.y - 0.5)
        .fold(rule.y + 42.0, f32::min);
    if ceil_y <= rule.y + 4.0 {
        return None;
    }
    let above = collect_spans_in_y_range(spans, left, right, rule.y + 0.5, ceil_y);
    let bands = build_row_bands(&above);
    let bottom = bands.last()?;
    let fs = bottom.font_size.max(6.0);
    let rule_w = rule.width().max(1.0);
    if bottom.bottom_y - rule.y > (fs * 1.8).max(16.0)
        || bottom.runs.len() < 3
        || caption::is_caption_or_note_text(bottom.text().trim())
        || count_sentence_boundaries(&bottom.text()) > 0
        || bottom
            .runs
            .iter()
            .any(|r| r.bbox.width().0 > rule_w * 0.48 || r.text.trim().ends_with('.'))
    {
        return None;
    }
    let mut header = vec![bottom.clone()];
    if bands.len() >= 2 {
        let prev = &bands[bands.len() - 2];
        let gap = (prev.bottom_y - bottom.top_y).max(0.0);
        let ptxt = prev.text();
        let trimmed = ptxt.trim();
        let valid_super = gap <= (fs * 1.8).max(16.0)
            && !trimmed.is_empty()
            && !caption::is_caption_or_note_text(trimmed)
            && count_sentence_boundaries(trimmed) == 0
            && !trimmed.ends_with(['.', '?', '!', '。'])
            && prev
                .runs
                .iter()
                .all(|r| r.bbox.width().0 <= rule_w * 0.65 && !r.text.trim().ends_with('.'));
        if valid_super {
            header.insert(0, prev.clone());
        }
    }
    Some(header)
}

fn collect_body_below_rule(
    rule: &HorizontalRule,
    all_rules: &[HorizontalRule],
    page_box: BBox,
    spans: &[StyledSpan],
    min_body: usize,
) -> Option<Vec<RowBand>> {
    let stop_y = all_rules
        .iter()
        .filter(|other| {
            other.y < rule.y - 2.0
                && other.right >= rule.left - 6.0
                && other.left <= rule.right + 6.0
        })
        .map(|other| other.y)
        .fold(page_box.bottom.0 + 30.0, f32::max);
    let below = collect_spans_in_y_range(
        spans,
        rule.left - 6.0,
        rule.right + 6.0,
        stop_y,
        rule.y - 0.5,
    );
    let bands = build_row_bands(&below);
    let first = bands.first()?;
    let fs = first.font_size.max(6.0);
    if rule.y - first.top_y > (fs * 1.8).max(18.0) {
        return None;
    }
    let rule_w = rule.width().max(1.0);
    let mut body: Vec<RowBand> = Vec::new();
    let mut pitches: Vec<f32> = Vec::new();
    for band in bands {
        let txt = band.text();
        if caption::is_caption_or_note_text(txt.trim())
            || band_has_hard_prose_line(&band, rule_w)
            || band
                .runs
                .iter()
                .any(|r| r.bbox.width().0 > rule_w * 0.65 && band.runs.len() == 1)
        {
            break;
        }
        if let Some(prev) = body.last() {
            let pitch = (prev.baseline - band.baseline).max(0.0);
            let gap = (prev.bottom_y - band.top_y).max(0.0);
            let median_pitch = if pitches.is_empty() {
                fs * 1.6
            } else {
                let mut sorted = pitches.clone();
                sorted.sort_by(f32::total_cmp);
                sorted[sorted.len() / 2]
            };
            if gap > (fs * 2.3).max(20.0) || pitch > (median_pitch * 2.1).max(fs * 3.0) {
                break;
            }
            if pitch > 1.0 {
                pitches.push(pitch);
            }
        }
        body.push(band);
    }
    (body.len() >= min_body).then_some(body)
}

fn has_single_hrule_tabular_proof(
    grouped: &[RowBand],
    header_rows: usize,
    cols: &[ColInterval],
    page_width: f32,
    has_sub_rules: bool,
) -> bool {
    let header = &grouped[..header_rows];
    let body = &grouped[header_rows..];
    let min_body = if has_sub_rules { 2 } else { 3 };
    if body.len() < min_body || cols.len() < 3 || has_prose_wall_column(grouped, cols) {
        return false;
    }
    if header.iter().any(|b| b.text().matches('/').count() >= 2)
        || cols.iter().any(|c| c.width() >= page_width * 0.45)
    {
        return false;
    }
    let numeric_cols = cols
        .iter()
        .filter(|&&col| column_is_numeric_or_quantity(body, col))
        .count();
    let min_num_cols = if has_sub_rules && body.len() == 2 {
        3
    } else {
        2
    };
    numeric_cols >= min_num_cols && cell_fill_ratio(grouped, cols) >= 0.65
}
