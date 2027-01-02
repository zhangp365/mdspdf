// SPDX-License-Identifier: MPL-2.0
// Derived in part from veraPDF-wcag-algs (https://github.com/veraPDF/veraPDF-wcag-algs),
// licensed under MPL-2.0 (see LICENSE-MPL-2.0).

use super::*;

const MIN_HEADER_RECT_COLS: usize = 3;
const MIN_HEADER_RECT_WIDTH: f32 = 24.0;
const MIN_HEADER_RECT_HEIGHT: f32 = 10.0;
const MAX_HEADER_RECT_HEIGHT: f32 = 64.0;
const MAX_HEADER_RECT_GAP: f32 = 8.0;
const MIN_HEADER_BAND_WIDTH: f32 = 120.0;
const HEADER_Y_TOL: f32 = 3.0;
const MAX_HEADER_CELL_CHARS: usize = 48;

pub(super) fn detect(
    page: PageIndex,
    spans: &[StyledSpan],
    lines: &[VectorLine],
    rects: &[FilledRect],
    used_lines: &[bool],
    existing: &TableBordersCollection,
) -> Vec<DetectedClusterTable> {
    if rects.is_empty() || spans.len() < MIN_HEADER_RECT_COLS * 2 {
        return Vec::new();
    }
    let rules = collect_candidate_horizontal_rules(lines, used_lines, existing);
    let mut detected = Vec::new();
    if rects.len() >= MIN_HEADER_RECT_COLS {
        for chain in find_shaded_header_chains(rects, existing) {
            if let Some(table) = build_table_from_header_chain(
                page, &chain, spans, &rules, rects, existing, &detected,
            ) {
                detected.push(table);
            }
        }
    }
    detect_banded_shaded_tables(page, spans, &rules, rects, existing, &mut detected);
    detected
}

fn is_colored_opaque_rect(rect: &FilledRect) -> bool {
    !rect.fill_color.is_transparent()
        && (rect.fill_color.r < 248 || rect.fill_color.g < 248 || rect.fill_color.b < 248)
}

fn is_candidate_header_rect(rect: &FilledRect) -> bool {
    if rect.color_uncertain || !is_colored_opaque_rect(rect) {
        return false;
    }
    let w = rect.bbox.width().0;
    let h = rect.bbox.height().0;
    w >= MIN_HEADER_RECT_WIDTH && (MIN_HEADER_RECT_HEIGHT..=MAX_HEADER_RECT_HEIGHT).contains(&h)
}

fn find_shaded_header_chains(
    rects: &[FilledRect],
    existing: &TableBordersCollection,
) -> Vec<Vec<FilledRect>> {
    let mut groups: Vec<Vec<FilledRect>> = Vec::new();
    for rect in rects {
        if !is_candidate_header_rect(rect) || overlaps_collection(rect.bbox, existing) {
            continue;
        }
        if let Some(group) = groups.iter_mut().find(|g| {
            let first = &g[0];
            (first.bbox.top.0 - rect.bbox.top.0).abs() <= HEADER_Y_TOL
                && (first.bbox.bottom.0 - rect.bbox.bottom.0).abs() <= HEADER_Y_TOL
                && first.fill_color.is_near(rect.fill_color, 24)
        }) {
            group.push(rect.clone());
        } else {
            groups.push(vec![rect.clone()]);
        }
    }
    let mut chains = Vec::new();
    for mut group in groups {
        if group.len() < MIN_HEADER_RECT_COLS {
            continue;
        }
        group.sort_by(|a, b| a.bbox.left.0.total_cmp(&b.bbox.left.0));
        let mut current = vec![group[0].clone()];
        for rect in group.into_iter().skip(1) {
            let prev = current.last().unwrap();
            let gap = rect.bbox.left.0 - prev.bbox.right.0;
            if (-2.0..=MAX_HEADER_RECT_GAP).contains(&gap) {
                current.push(rect);
            } else {
                push_valid_chain(&mut current, &mut chains);
                current.push(rect);
            }
        }
        push_valid_chain(&mut current, &mut chains);
    }
    chains
}

fn push_valid_chain(current: &mut Vec<FilledRect>, out: &mut Vec<Vec<FilledRect>>) {
    if current.len() >= MIN_HEADER_RECT_COLS {
        let total_w = current.last().unwrap().bbox.right.0 - current[0].bbox.left.0;
        if total_w >= MIN_HEADER_BAND_WIDTH {
            out.push(std::mem::take(current));
            return;
        }
    }
    current.clear();
}

fn build_table_from_header_chain(
    page: PageIndex,
    chain: &[FilledRect],
    spans: &[StyledSpan],
    rules: &[HorizontalRule],
    rects: &[FilledRect],
    existing: &TableBordersCollection,
    detected: &[DetectedClusterTable],
) -> Option<DetectedClusterTable> {
    let left = chain.first()?.bbox.left.0;
    let right = chain.last()?.bbox.right.0;
    let header_top = chain
        .iter()
        .map(|r| r.bbox.top.0)
        .fold(f32::NEG_INFINITY, f32::max);
    let header_bottom = chain
        .iter()
        .map(|r| r.bbox.bottom.0)
        .fold(f32::INFINITY, f32::min);
    if !header_chain_has_valid_labels(chain, spans) {
        return None;
    }
    let x_coords = header_chain_x_coords(chain);
    let (y_coords, used_line_indices) = resolve_body_rows_below_header(
        header_top,
        header_bottom,
        left,
        right,
        &x_coords,
        spans,
        rules,
        rects,
    )?;
    let bbox = BBox::new(left, *y_coords.last()?, right, header_top);
    if overlaps_existing_or_detected(bbox, existing, detected) {
        return None;
    }
    let table = build_fixed_grid_table(page, x_coords, y_coords, 1)?;
    Some(DetectedClusterTable {
        table,
        double_rule_ys: vec![header_bottom],
        used_line_indices,
    })
}

fn header_chain_has_valid_labels(chain: &[FilledRect], spans: &[StyledSpan]) -> bool {
    let mut populated = 0usize;
    for rect in chain {
        let mut chars = 0usize;
        for span in spans {
            if span.is_empty() || span.is_whitespace_only() {
                continue;
            }
            if rect.bbox.contains_center_of(span.bbox) {
                chars += span.text.trim().chars().count();
            }
        }
        if chars > MAX_HEADER_CELL_CHARS {
            return false;
        }
        if chars > 0 {
            populated += 1;
        }
    }
    populated * 5 >= chain.len() * 4
}

fn header_chain_x_coords(chain: &[FilledRect]) -> Vec<f32> {
    let mut xs = Vec::with_capacity(chain.len() + 1);
    xs.push(chain[0].bbox.left.0);
    for pair in chain.windows(2) {
        xs.push(0.5 * (pair[0].bbox.right.0 + pair[1].bbox.left.0));
    }
    xs.push(chain.last().unwrap().bbox.right.0);
    xs
}

#[allow(clippy::too_many_arguments)]
fn resolve_body_rows_below_header(
    header_top: f32,
    header_bottom: f32,
    left: f32,
    right: f32,
    x_coords: &[f32],
    spans: &[StyledSpan],
    rules: &[HorizontalRule],
    rects: &[FilledRect],
) -> Option<(Vec<f32>, Vec<usize>)> {
    let width = (right - left).max(1.0);
    let mut aligned_rules: Vec<&HorizontalRule> = rules
        .iter()
        .filter(|r| {
            r.y < header_bottom - 4.0
                && (r.left - left).abs() <= 18.0
                && (r.right - right).abs() <= 18.0
                && (r.right.min(right) - r.left.max(left)) >= width * 0.85
        })
        .collect();
    aligned_rules.sort_by(|a, b| b.y.total_cmp(&a.y));
    if aligned_rules.len() >= 2 {
        return collect_ruled_body_rows(
            header_top,
            header_bottom,
            left,
            right,
            x_coords,
            spans,
            &aligned_rules,
        );
    }
    collect_shaded_or_gap_body_rows(
        header_top,
        header_bottom,
        left,
        right,
        x_coords,
        spans,
        rects,
    )
}

fn collect_ruled_body_rows(
    header_top: f32,
    header_bottom: f32,
    left: f32,
    right: f32,
    x_coords: &[f32],
    spans: &[StyledSpan],
    rules: &[&HorizontalRule],
) -> Option<(Vec<f32>, Vec<usize>)> {
    let mut ys = vec![header_top, header_bottom];
    let mut used = Vec::new();
    let mut prev_y = header_bottom;
    let mut first_slot_h: Option<f32> = None;

    for rule in rules {
        let slot_h = prev_y - rule.y;
        if slot_h < 8.0 {
            continue;
        }
        if let Some(h0) = first_slot_h
            && slot_h > (h0 * 2.5).max(180.0)
        {
            break;
        }
        let slot_spans = collect_spans_in_y_range(spans, left - 4.0, right + 4.0, rule.y, prev_y);
        if slot_spans.is_empty() || slot_contains_prose_or_note(&slot_spans, x_coords, left, right)
        {
            break;
        }
        let occupied =
            count_occupied_cols_in_slot(&slot_spans, x_coords, left, right, rule.y, prev_y);
        if occupied < 2 {
            break;
        }
        first_slot_h.get_or_insert(slot_h);
        ys.push(rule.y);
        used.extend_from_slice(&rule.line_indices);
        prev_y = rule.y;
    }
    if ys.len() >= 4 {
        Some((ys, used))
    } else {
        None
    }
}

fn slot_contains_prose_or_note(
    slot_spans: &[StyledSpan],
    x_coords: &[f32],
    left: f32,
    right: f32,
) -> bool {
    let bands = build_row_bands(slot_spans);
    let Some(first) = bands.first() else {
        return true;
    };
    if caption::is_caption_or_note_text(first.text().trim()) {
        return true;
    }
    bands
        .iter()
        .any(|band| band_crosses_column_boundaries(band, x_coords, left, right))
}

fn band_crosses_column_boundaries(band: &RowBand, x_coords: &[f32], left: f32, right: f32) -> bool {
    let internal = if x_coords.len() > 2 {
        &x_coords[1..x_coords.len() - 1]
    } else {
        return false;
    };
    let width = (right - left).max(1.0);
    let mut crossed_by_merged_run = 0usize;
    for run in &band.runs {
        let hits = internal
            .iter()
            .filter(|&&gx| run.bbox.left.0 < gx - 4.0 && run.bbox.right.0 > gx + 4.0)
            .count();
        crossed_by_merged_run = crossed_by_merged_run.max(hits);
        if run.bbox.width().0 > width * 0.68 && hits >= 2 {
            return true;
        }
    }
    crossed_by_merged_run >= 2
}

fn collect_gap_row_bands(
    header_bottom: f32,
    left: f32,
    right: f32,
    x_coords: &[f32],
    spans: &[StyledSpan],
) -> Vec<RowBand> {
    let width = (right - left).max(1.0);
    let body_spans: Vec<StyledSpan> = spans
        .iter()
        .filter(|s| {
            let (cx, cy) = s.bbox.center();
            !s.is_empty()
                && !s.is_whitespace_only()
                && cy.0 < header_bottom - 1.0
                && cx.0 >= left - 4.0
                && cx.0 <= right + 4.0
        })
        .cloned()
        .collect();
    if body_spans.is_empty() {
        return Vec::new();
    }
    let bands = build_row_bands(&body_spans);
    let mut row_bands = Vec::new();
    let mut prev_bottom = header_bottom;
    for band in bands {
        let gap = prev_bottom - band.top_y;
        if gap > (band.font_size * 4.5).max(48.0) {
            break;
        }
        if caption::is_caption_or_note_text(band.text().trim())
            || band_crosses_column_boundaries(&band, x_coords, left, right)
        {
            break;
        }
        let occ = count_occupied_cols_in_slot(
            &body_spans,
            x_coords,
            left,
            right,
            band.bottom_y - 0.5,
            band.top_y + 0.5,
        );
        if occ < 2 && band.runs.iter().any(|r| r.bbox.width().0 > width * 0.68) {
            break;
        }
        prev_bottom = band.bottom_y;
        row_bands.push(band);
    }
    row_bands
}

fn collect_shaded_or_gap_body_rows(
    header_top: f32,
    header_bottom: f32,
    left: f32,
    right: f32,
    x_coords: &[f32],
    spans: &[StyledSpan],
    rects: &[FilledRect],
) -> Option<(Vec<f32>, Vec<usize>)> {
    let width = (right - left).max(1.0);
    let row_bands = collect_gap_row_bands(header_bottom, left, right, x_coords, spans);
    let multi_rows = row_bands
        .iter()
        .filter(|b| {
            count_occupied_cols_in_slot(
                spans,
                x_coords,
                left,
                right,
                b.bottom_y - 0.5,
                b.top_y + 0.5,
            ) >= 2
        })
        .count();
    let has_body_shading = rects.iter().any(|r| {
        is_colored_opaque_rect(r)
            && r.bbox.top.0 < header_bottom + 2.0
            && (r.bbox.right.0.min(right) - r.bbox.left.0.max(left)) >= width * 0.75
    });
    if row_bands.len() < 2
        || multi_rows < 2
        || (!has_body_shading && multi_rows * 10 < row_bands.len() * 6)
    {
        return None;
    }
    let mut ys = vec![header_top, header_bottom];
    for pair in row_bands.windows(2) {
        ys.push(0.5 * (pair[0].bottom_y + pair[1].top_y));
    }
    ys.push(row_bands.last().unwrap().bottom_y - 2.0);
    Some((ys, Vec::new()))
}

fn count_occupied_cols_in_slot(
    spans: &[StyledSpan],
    x_coords: &[f32],
    left: f32,
    right: f32,
    bot_y: f32,
    top_y: f32,
) -> usize {
    let col_count = x_coords.len().saturating_sub(1);
    let mut hit = vec![false; col_count];
    for span in spans {
        if span.is_empty() || span.is_whitespace_only() {
            continue;
        }
        let (cx, cy) = span.bbox.center();
        if cy.0 < bot_y - 1.0 || cy.0 > top_y + 1.0 || cx.0 < left - 4.0 || cx.0 > right + 4.0 {
            continue;
        }
        for c in 0..col_count {
            if cx.0 >= x_coords[c] - 2.0 && cx.0 <= x_coords[c + 1] + 2.0 {
                hit[c] = true;
                break;
            }
        }
    }
    hit.into_iter().filter(|&v| v).count()
}

fn build_fixed_grid_table(
    page: PageIndex,
    x_coords: Vec<f32>,
    y_coords: Vec<f32>,
    header_rows: usize,
) -> Option<Table> {
    let row_count = y_coords.len().checked_sub(1)?;
    let col_count = x_coords.len().checked_sub(1)?;
    if row_count < 2 || col_count < MIN_HEADER_RECT_COLS {
        return None;
    }
    let mut cells = Vec::with_capacity(row_count * col_count);
    for r in 0..row_count {
        for c in 0..col_count {
            let mut cell = TableCell::new(
                page,
                r,
                c,
                1,
                1,
                BBox::new(x_coords[c], y_coords[r + 1], x_coords[c + 1], y_coords[r]),
            );
            cell.kind = if r < header_rows {
                TableCellKind::Header
            } else {
                TableCellKind::Data
            };
            cells.push(cell);
        }
    }
    let mut table = Table::from_cells(page, row_count, col_count, cells)?;
    table.x_coords = x_coords;
    table.y_coords = y_coords;
    table.is_borderless = true;
    table.verify_topology().then_some(table)
}

fn detect_banded_shaded_tables(
    page: PageIndex,
    spans: &[StyledSpan],
    rules: &[HorizontalRule],
    rects: &[FilledRect],
    existing: &TableBordersCollection,
    detected: &mut Vec<DetectedClusterTable>,
) {
    let coalesced = coalesce_row_cell_rects(
        &chart_guard::coalesce_adjacent_same_color_rects(rects),
        12.0,
    );
    let mut headers: Vec<&FilledRect> = coalesced
        .iter()
        .filter(|r| is_banded_header_rect(r, existing, detected))
        .collect();
    if headers.is_empty() {
        return;
    }
    headers.sort_by(|a, b| b.bbox.top.0.total_cmp(&a.bbox.top.0));
    let split_spans = expand_spans_by_wide_gaps(spans, existing);
    if split_spans.is_empty() {
        return;
    }
    for (idx, &hdr_rect) in headers.iter().enumerate() {
        if overlaps_existing_or_detected(hdr_rect.bbox, existing, detected) {
            continue;
        }
        let hdr = hdr_rect.bbox;
        let zebra_bottom = find_zebra_stripe_bottom(hdr_rect, &headers[idx + 1..]);
        if hdr.height().0 < 14.0 && zebra_bottom.is_none() {
            continue;
        }
        let skip_above = zebra_bottom.map(|y| y - 2.0);
        let next_hdr_top = headers
            .iter()
            .skip(idx + 1)
            .filter(|other| skip_above.is_none_or(|min_y| other.bbox.top.0 < min_y))
            .find(|other| {
                other.bbox.top.0 < hdr.bottom.0 - 2.0
                    && other.bbox.right.0 > hdr.left.0
                    && other.bbox.left.0 < hdr.right.0
            })
            .map(|r| r.bbox.top.0);
        if let Some(table) = build_banded_shaded_table(
            page,
            hdr,
            next_hdr_top,
            zebra_bottom,
            &split_spans,
            rules,
            &coalesced,
            existing,
            detected,
        ) {
            detected.push(table);
        }
    }
}

fn find_zebra_stripe_bottom(hdr: &FilledRect, below: &[&FilledRect]) -> Option<f32> {
    let hdr_h = hdr.bbox.height().0;
    let mut cursor_bottom = hdr.bbox.bottom.0;
    let mut stripe_color: Option<crate::model::Rgba> = None;
    let mut count = 0usize;
    let mut bottom = f32::INFINITY;
    for &rect in below {
        let b = rect.bbox;
        if b.top.0 > cursor_bottom + 2.0 {
            continue;
        }
        if (b.left.0 - hdr.bbox.left.0).abs() > 6.0 || (b.right.0 - hdr.bbox.right.0).abs() > 6.0 {
            continue;
        }
        let h = b.height().0;
        let gap = (cursor_bottom - b.top.0).max(0.0);
        if !(6.5..=36.0).contains(&h) || gap > (hdr_h * 2.5).max(36.0) {
            break;
        }
        let matches_stripe = match stripe_color {
            None => {
                !rect.fill_color.is_near(hdr.fill_color, 8)
                    || (rect.fill_color.is_near(hdr.fill_color, 8) && gap >= h * 0.45)
            }
            Some(c) => rect.fill_color.is_near(c, 8),
        };
        if !matches_stripe {
            break;
        }
        stripe_color.get_or_insert(rect.fill_color);
        cursor_bottom = b.bottom.0;
        bottom = bottom.min(b.bottom.0);
        count += 1;
    }
    (count >= 2 && bottom.is_finite()).then_some(bottom)
}

fn is_banded_header_rect(
    rect: &FilledRect,
    existing: &TableBordersCollection,
    detected: &[DetectedClusterTable],
) -> bool {
    if rect.color_uncertain || !is_colored_opaque_rect(rect) {
        return false;
    }
    let w = rect.bbox.width().0;
    let h = rect.bbox.height().0;
    w >= MIN_HEADER_BAND_WIDTH
        && (7.0..=145.0).contains(&h)
        && !overlaps_existing_or_detected(rect.bbox, existing, detected)
}

#[allow(clippy::too_many_arguments)]
fn build_banded_shaded_table(
    page: PageIndex,
    hdr: BBox,
    next_hdr_top: Option<f32>,
    zebra_bottom: Option<f32>,
    spans: &[StyledSpan],
    rules: &[HorizontalRule],
    coalesced: &[FilledRect],
    existing: &TableBordersCollection,
    detected: &[DetectedClusterTable],
) -> Option<DetectedClusterTable> {
    let (left, right) = (hdr.left.0, hdr.right.0);
    let width = (right - left).max(1.0);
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
    let (body_bottom, used_line_indices, has_bottom_rule) =
        resolve_banded_body_bottom(hdr, next_hdr_top, zebra_bottom, rules, coalesced)?;
    let search_bottom = if let Some(zb) = zebra_bottom {
        let extra_bottom = zb - (hdr.height().0 * 2.2).max(24.0);
        let min_y = next_hdr_top.map_or(extra_bottom, |y| extra_bottom.max(y + 2.0));
        body_bottom.min(min_y)
    } else {
        body_bottom
    };
    let body_spans = collect_spans_in_y_range(
        spans,
        left - 4.0,
        right + 4.0,
        search_bottom - 1.0,
        hdr.bottom.0 - 0.5,
    );
    let body_bands = collect_valid_banded_body(build_row_bands(&body_spans), hdr.bottom.0, width);
    if body_bands.is_empty() {
        return None;
    }
    let mut effective_hdr = hdr;
    let (all_bands, header_rows) =
        if zebra_bottom.is_some() && hdr_bands_look_like_numeric_data(&hdr_bands) {
            let above = collect_unshaded_headers_above_zebra(spans, left, right, hdr.top.0, width);
            if !above.is_empty() {
                effective_hdr.top.0 = above[0].top_y;
                let h_rows = above.len();
                let mut combined = above;
                combined.extend(hdr_bands);
                combined.extend(body_bands);
                (combined, h_rows)
            } else {
                let h_rows = hdr_bands.len();
                let mut combined = hdr_bands;
                combined.extend(body_bands);
                (combined, h_rows)
            }
        } else {
            let h_rows = hdr_bands.len();
            let mut combined = hdr_bands;
            combined.extend(body_bands);
            (combined, h_rows)
        };
    assemble_banded_table(
        page,
        effective_hdr,
        body_bottom,
        header_rows,
        all_bands,
        has_bottom_rule,
        used_line_indices,
        spans,
        coalesced,
        existing,
        detected,
    )
}

#[allow(clippy::too_many_arguments)]
fn assemble_banded_table(
    page: PageIndex,
    hdr: BBox,
    body_bottom: f32,
    header_rows: usize,
    all_bands: Vec<RowBand>,
    has_bottom_rule: bool,
    used_line_indices: Vec<usize>,
    spans: &[StyledSpan],
    coalesced: &[FilledRect],
    existing: &TableBordersCollection,
    detected: &[DetectedClusterTable],
) -> Option<DetectedClusterTable> {
    let width = (hdr.right.0 - hdr.left.0).max(1.0);
    let initial_cols = extract_column_intervals(&all_bands[header_rows..], &all_bands);
    let mut bands = refine_ruled_segment_bands(all_bands, header_rows, &initial_cols);
    let cols = extract_ruled_columns(&bands, header_rows, &[])?;
    let header_rows =
        multirow::collapse_single_tier_wrapped_header(&mut bands, header_rows, &cols, &[], true);
    let mut grouped = merge_wrapped_body_bands(bands, header_rows, &cols, coalesced);
    let group_spans =
        multirow::absorb_centered_body_multirow_bands(&mut grouped, header_rows, &cols);
    let bot_y = body_bottom.min(grouped.last()?.bottom_y - 2.0);
    let bbox = BBox::new(hdr.left.0, bot_y, hdr.right.0, hdr.top.0);
    if !passes_banded_shaded_checks(
        bbox,
        &grouped,
        header_rows,
        &cols,
        width,
        has_bottom_rule,
        spans,
        coalesced,
        existing,
        detected,
    ) {
        return None;
    }
    let table = build_table_from_bands(
        page,
        &grouped,
        &cols,
        Some((bbox, &[], Some(hdr.bottom.0))),
        header_rows,
        &[],
        &group_spans,
        true,
    )?;
    let divider_y = table
        .y_coords
        .get(header_rows)
        .copied()
        .filter(|&b| b <= hdr.bottom.0 && hdr.bottom.0 <= table.bbox.top.0)
        .unwrap_or(hdr.bottom.0);
    Some(DetectedClusterTable {
        table,
        double_rule_ys: vec![divider_y],
        used_line_indices,
    })
}

#[allow(clippy::too_many_arguments)]
fn passes_banded_shaded_checks(
    bbox: BBox,
    grouped: &[RowBand],
    header_rows: usize,
    cols: &[ColInterval],
    width: f32,
    has_bottom_rule: bool,
    spans: &[StyledSpan],
    coalesced: &[FilledRect],
    existing: &TableBordersCollection,
    detected: &[DetectedClusterTable],
) -> bool {
    let body_slice = &grouped[header_rows.min(grouped.len())..];
    let numeric_cols = cols
        .iter()
        .filter(|&&c| column_is_numeric_or_quantity(body_slice, c))
        .count();
    let min_body_rows = if has_bottom_rule && numeric_cols >= 1 {
        1
    } else {
        2
    };
    if body_slice.len() < min_body_rows || cols.len() < 2 || (numeric_cols == 0 && cols.len() < 3) {
        return false;
    }
    if body_slice.len() >= 2
        && !passes_table_guardrails(grouped, cols, width.max(595.0), has_bottom_rule)
    {
        return false;
    }
    !overlaps_existing_or_detected(bbox, existing, detected)
        && !looks_like_chart_candidate(bbox, grouped, cols, spans, coalesced)
}

fn resolve_banded_body_bottom(
    hdr: BBox,
    next_hdr_top: Option<f32>,
    zebra_bottom: Option<f32>,
    rules: &[HorizontalRule],
    coalesced: &[FilledRect],
) -> Option<(f32, Vec<usize>, bool)> {
    let left = hdr.left.0;
    let right = hdr.right.0;
    let width = (right - left).max(1.0);
    let min_y = next_hdr_top.map_or(f32::NEG_INFINITY, |y| y + 2.0);
    let col_strip_bottom = coalesced
        .iter()
        .filter(|r| {
            !r.color_uncertain
                && is_colored_opaque_rect(r)
                && (r.bbox.top.0 - hdr.bottom.0).abs() <= 3.0
                && r.bbox.left.0 >= left - 4.0
                && r.bbox.right.0 <= right + 4.0
                && r.bbox.bottom.0 >= min_y - 4.0
                && r.bbox.height().0 >= 12.0
        })
        .map(|r| r.bbox.bottom.0)
        .fold(f32::INFINITY, f32::min);
    let mut aligned_rules: Vec<&HorizontalRule> = rules
        .iter()
        .filter(|r| {
            r.y < hdr.bottom.0 - 6.0
                && r.y >= min_y
                && (r.left - left).abs() <= 18.0
                && (r.right - right).abs() <= 18.0
                && (r.right.min(right) - r.left.max(left)) >= width * 0.85
        })
        .collect();
    aligned_rules.sort_by(|a, b| b.y.total_cmp(&a.y));
    let shaded_bottom = match (col_strip_bottom.is_finite(), zebra_bottom) {
        (true, Some(zb)) => Some(col_strip_bottom.min(zb)),
        (true, None) => Some(col_strip_bottom),
        (false, Some(zb)) => Some(zb),
        (false, None) => None,
    };
    if let Some(strip_bottom) = shaded_bottom {
        let matched: Vec<&HorizontalRule> = aligned_rules
            .into_iter()
            .filter(|r| r.y >= strip_bottom - 4.0)
            .collect();
        let used = matched
            .iter()
            .flat_map(|r| r.line_indices.iter().copied())
            .collect();
        let bottom = matched
            .last()
            .map_or(strip_bottom, |r| r.y.min(strip_bottom));
        return Some((bottom, used, !matched.is_empty()));
    }
    if let Some(first_rule) = aligned_rules.first()
        && hdr.bottom.0 - first_rule.y <= 260.0
    {
        return Some((first_rule.y, first_rule.line_indices.clone(), true));
    }
    None
}

fn collect_valid_banded_body(bands: Vec<RowBand>, header_bottom: f32, width: f32) -> Vec<RowBand> {
    let mut out = Vec::new();
    let mut prev_bottom = header_bottom;
    for band in bands {
        let gap = prev_bottom - band.top_y;
        if gap > (band.font_size * 4.5).max(48.0) {
            break;
        }
        if caption::is_caption_or_note_text(band.text().trim())
            || band_has_hard_prose_line(&band, width)
        {
            break;
        }
        prev_bottom = band.bottom_y;
        out.push(band);
    }
    out
}

fn coalesce_row_cell_rects(rects: &[FilledRect], max_gap: f32) -> Vec<FilledRect> {
    let mut row_groups: Vec<Vec<FilledRect>> = Vec::new();
    let mut passthrough: Vec<FilledRect> = Vec::new();
    for rect in rects {
        let h = rect.bbox.height().0;
        let w = rect.bbox.width().0;
        if rect.color_uncertain
            || !is_colored_opaque_rect(rect)
            || w < 2.0
            || !(6.5..=64.0).contains(&h)
        {
            passthrough.push(rect.clone());
            continue;
        }
        if let Some(g) = row_groups.iter_mut().find(|g| {
            let first = &g[0];
            (first.bbox.top.0 - rect.bbox.top.0).abs() <= 2.5
                && (first.bbox.bottom.0 - rect.bbox.bottom.0).abs() <= 2.5
                && first.fill_color.is_near(rect.fill_color, 12)
        }) {
            g.push(rect.clone());
        } else {
            row_groups.push(vec![rect.clone()]);
        }
    }
    let mut out = passthrough;
    for mut g in row_groups {
        g.sort_by(|a, b| a.bbox.left.0.total_cmp(&b.bbox.left.0));
        let mut cur = g[0].clone();
        for next in g.into_iter().skip(1) {
            let gap = next.bbox.left.0 - cur.bbox.right.0;
            if gap <= max_gap {
                cur.bbox = cur.bbox.union(next.bbox);
            } else {
                out.push(cur);
                cur = next;
            }
        }
        out.push(cur);
    }
    out
}

fn hdr_bands_look_like_numeric_data(hdr_bands: &[RowBand]) -> bool {
    hdr_bands.iter().any(|b| {
        b.runs
            .iter()
            .filter(|r| looks_numeric_or_quantity_cell(r.text.trim()))
            .count()
            >= 2
    })
}

fn collect_unshaded_headers_above_zebra(
    spans: &[StyledSpan],
    left: f32,
    right: f32,
    zebra_top: f32,
    width: f32,
) -> Vec<RowBand> {
    let search_spans = collect_spans_in_y_range(
        spans,
        left - 4.0,
        right + 4.0,
        zebra_top + 0.5,
        zebra_top + 48.0,
    );
    let candidates = build_row_bands(&search_spans);
    let mut picked: Vec<RowBand> = Vec::new();
    let mut prev_top = zebra_top;
    for band in candidates.into_iter().rev() {
        let gap = band.bottom_y - prev_top;
        if gap > (band.font_size * 2.2).max(18.0) {
            break;
        }
        let text = band.text();
        let trimmed = text.trim();
        if trimmed.is_empty()
            || band_has_hard_prose_line(&band, width)
            || caption::is_caption_or_note_text(trimmed)
        {
            break;
        }
        // Stop at centered statement titles (single centered run with no year/column tokens)
        let is_centered_title = band.runs.len() == 1
            && (band.runs[0].bbox.left.0 - left) > width * 0.20
            && (right - band.runs[0].bbox.right.0) > width * 0.20
            && !trimmed.to_ascii_lowercase().contains("year")
            && !trimmed.to_ascii_lowercase().contains("december")
            && !trimmed.to_ascii_lowercase().contains("stock price")
            && !trimmed.to_ascii_lowercase().contains("ended");
        if is_centered_title {
            break;
        }
        prev_top = band.top_y;
        picked.push(band);
        if picked.len() >= 3 {
            break;
        }
    }
    picked.reverse();
    picked
}
