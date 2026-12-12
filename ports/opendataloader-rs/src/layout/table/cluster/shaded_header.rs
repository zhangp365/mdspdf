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
    if rects.len() < MIN_HEADER_RECT_COLS || spans.len() < MIN_HEADER_RECT_COLS * 2 {
        return Vec::new();
    }
    let header_chains = find_shaded_header_chains(rects, existing);
    if header_chains.is_empty() {
        return Vec::new();
    }
    let rules = collect_candidate_horizontal_rules(lines, used_lines, existing);
    let mut detected = Vec::new();
    for chain in header_chains {
        if let Some(table) =
            build_table_from_header_chain(page, &chain, spans, &rules, rects, existing, &detected)
        {
            detected.push(table);
        }
    }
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
