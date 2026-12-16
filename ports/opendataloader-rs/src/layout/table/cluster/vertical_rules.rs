use super::*;

/// Statistical tables often rule columns but omit body row borders and the
/// left/right frame. Use persistent vertical separators before text clustering
/// can merge adjacent estimate/error columns into one run.
pub(super) fn detect(
    page: PageIndex,
    spans: &[StyledSpan],
    lines: &[VectorLine],
    rects: &[FilledRect],
    used: &[bool],
    existing: &TableBordersCollection,
) -> Vec<DetectedClusterTable> {
    let vertical: Vec<_> = lines
        .iter()
        .enumerate()
        .filter(|(i, l)| {
            !used.get(*i).copied().unwrap_or(false)
                && l.orientation == LineOrientation::Vertical
                && l.thickness.0 <= MAX_RULE_THICKNESS
        })
        .collect();
    if vertical.len() < 2 || spans.len() < 6 {
        return Vec::new();
    }
    let horizontal = collect_candidate_horizontal_rules(lines, &[], existing);
    let mut found = Vec::new();
    if vertical.len() >= 3 && horizontal.len() >= 2 {
        detect_ruled_vertical_tables(
            page,
            spans,
            rects,
            &vertical,
            &horizontal,
            existing,
            &mut found,
        );
    }
    found
}

fn detect_ruled_vertical_tables(
    page: PageIndex,
    spans: &[StyledSpan],
    rects: &[FilledRect],
    vertical: &[(usize, &VectorLine)],
    horizontal: &[HorizontalRule],
    existing: &TableBordersCollection,
    found: &mut Vec<DetectedClusterTable>,
) {
    for group in group_aligned_full_rules(horizontal) {
        if group.len() > 64 {
            continue;
        }
        for (i, top) in group.iter().enumerate() {
            for bottom in group.iter().skip(i + 1).rev() {
                let bbox = BBox::new(
                    top.left.max(bottom.left),
                    bottom.y,
                    top.right.min(bottom.right),
                    top.y,
                );
                if bbox.height().0 < 40.0 || overlaps_existing_or_detected(bbox, existing, found) {
                    continue;
                }
                if has_outer_vertical_frame(vertical, bbox) {
                    continue;
                }
                let separators: Vec<_> = vertical
                    .iter()
                    .copied()
                    .filter(|(_, l)| {
                        let b = l.bbox();
                        let x = b.center().0.0;
                        x > bbox.left.0 + 3.0
                            && x < bbox.right.0 - 3.0
                            && b.top.0 <= top.y + 2.0
                            && b.bottom.0 >= bottom.y - 2.0
                            && b.height().0 >= 5.0
                    })
                    .collect();
                let highest = separators
                    .iter()
                    .map(|(_, l)| l.bbox().top.0)
                    .fold(f32::NEG_INFINITY, f32::max);
                let lowest = separators
                    .iter()
                    .map(|(_, l)| l.bbox().bottom.0)
                    .fold(f32::INFINITY, f32::min);
                if (highest - top.y).abs() > 2.0 || (lowest - bottom.y).abs() > 2.0 {
                    continue;
                }
                let mut xs: Vec<_> = separators
                    .iter()
                    .map(|(_, l)| l.bbox().center().0.0)
                    .collect();
                xs.sort_by(f32::total_cmp);
                xs.dedup_by(|a, b| (*a - *b).abs() < 3.2);
                if xs.len() < 3 || xs.len() > 30 {
                    continue;
                }
                if xs.iter().any(|&x| {
                    separators
                        .iter()
                        .filter(|(_, l)| (l.bbox().center().0.0 - x).abs() < 3.2)
                        .map(|(_, l)| l.bbox().height().0)
                        .sum::<f32>()
                        < bbox.height().0 * 0.55
                }) {
                    continue;
                }
                let inside =
                    collect_spans_in_y_range(spans, bbox.left.0, bbox.right.0, bottom.y, top.y);
                let bands: Vec<_> = build_row_bands(&inside)
                    .iter()
                    .map(|b| rebuild_band_runs_with_gutters(b, &xs))
                    .collect();
                let records = bands
                    .iter()
                    .filter(|b| {
                        b.runs
                            .iter()
                            .filter(|r| {
                                crate::layout::numbers::is_formatted_number(
                                    r.text.trim_start_matches(['*', '–']),
                                )
                            })
                            .count()
                            >= 2
                    })
                    .count();
                if records < 3 || looks_like_chart_candidate(bbox, &bands, &[], spans, rects) {
                    continue;
                }
                let (bounds, cols) = build_bounds_and_cols(bbox.left.0, &xs, bbox.right.0);
                let first_record = bands
                    .iter()
                    .position(|b| {
                        b.runs
                            .iter()
                            .filter(|r| {
                                crate::layout::numbers::is_formatted_number(
                                    r.text.trim_start_matches(['*', '–']),
                                )
                            })
                            .count()
                            >= 2
                    })
                    .unwrap_or(0);
                let body_rules = horizontal
                    .iter()
                    .filter(|r| {
                        r.y < bands[first_record].bottom_y
                            && r.y > bottom.y + 1.0
                            && r.left <= bbox.left.0 + 2.0
                            && r.right >= bbox.right.0 - 2.0
                    })
                    .count();
                if body_rules >= 2 {
                    continue;
                }
                let header_bottom = group
                    .iter()
                    .find(|r| {
                        r.y < top.y - 2.0 && first_record > 0 && r.y > bands[first_record].top_y
                    })
                    .map(|r| r.y);
                // A quantitative body fragment inside a larger table is not a
                // complete statistical table. Require a ruled schema above it;
                // headerless records stay with the ordinary cluster detector.
                if header_bottom.is_none() {
                    continue;
                }
                let mut header_rules: Vec<_> = horizontal
                    .iter()
                    .filter(|r| {
                        r.y <= top.y + 1.0
                            && header_bottom.is_some_and(|y| r.y >= y - 1.0)
                            && r.left >= bbox.left.0 - 1.0
                            && r.right <= bbox.right.0 + 1.0
                    })
                    .map(|r| r.y)
                    .collect();
                header_rules.sort_by(|a, b| b.total_cmp(a));
                header_rules.dedup_by(|a, b| (*a - *b).abs() < 1.5);
                let mut logical = Vec::new();
                let mut ys = vec![top.y];
                for pair in header_rules.windows(2) {
                    let slot: Vec<_> = bands
                        .iter()
                        .filter(|b| {
                            let y = (b.top_y + b.bottom_y) * 0.5;
                            y < pair[0] + 0.5 && y > pair[1] - 0.5
                        })
                        .collect();
                    if !slot.is_empty() {
                        logical.push(merge_row_band_slice(&slot));
                        ys.push(pair[1]);
                    }
                }
                let header_rows = logical.len();
                // A header cell with no horizontal subdivision (often the
                // stub label) spans all header tiers, even when vertically
                // centered on their boundary.
                for col in &cols {
                    let cx = col.center();
                    let subdivided = horizontal.iter().any(|rule| {
                        rule.left < cx
                            && cx < rule.right
                            && header_bottom.is_some_and(|y| rule.y > y + 1.0)
                            && rule.y < top.y - 1.0
                    });
                    if !subdivided && header_rows >= 2 {
                        let mut moved = Vec::new();
                        for band in logical.iter_mut().skip(1) {
                            band.runs.retain(|run| {
                                if run.bbox.left.0 >= col.left && run.bbox.right.0 <= col.right {
                                    moved.push(run.clone());
                                    false
                                } else {
                                    true
                                }
                            });
                        }
                        logical[0].runs.extend(moved);
                    }
                }
                let body: Vec<_> = bands
                    .into_iter()
                    .filter(|b| header_bottom.is_none_or(|y| (b.top_y + b.bottom_y) * 0.5 < y))
                    .collect();
                if body.is_empty() {
                    continue;
                }
                let body = merge_wrapped_body_bands(body, 0, &cols, rects);
                append_owned_slot_records(
                    body,
                    *ys.last().unwrap(),
                    bottom.y,
                    &mut logical,
                    &mut ys,
                );
                for band in logical.iter_mut().skip(header_rows) {
                    if band.runs.len() == 1
                        && band.runs[0].is_bold
                        && band.runs[0].text.chars().any(char::is_alphabetic)
                        && band.runs[0].bbox.right.0 < bounds[1]
                    {
                        band.runs[0].bbox.right.0 = bbox.right.0 - 1.0;
                    }
                }
                let sub_rules: Vec<_> = horizontal
                    .iter()
                    .filter(|r| {
                        r.y < top.y - 1.0
                            && header_bottom.is_some_and(|y| r.y > y + 1.0)
                            && r.left >= bbox.left.0 - 1.0
                            && r.right <= bbox.right.0 + 1.0
                            && r.width() < bbox.width().0 * RULE_OVERLAP_MIN_RATIO
                    })
                    .cloned()
                    .collect();
                if let Some(mut table) = build_table_from_bands(
                    page,
                    &logical,
                    &cols,
                    None,
                    header_rows,
                    &sub_rules,
                    &[],
                    true,
                ) {
                    // Use measured separator positions, not centers of intervals.
                    table.x_coords = bounds;
                    table.y_coords = ys;
                    table.bbox = bbox;
                    for cell in &mut table.cells {
                        cell.bbox = BBox::new(
                            table.x_coords[cell.col],
                            table.y_coords[cell.row + cell.row_span],
                            table.x_coords[cell.col + cell.col_span],
                            table.y_coords[cell.row],
                        );
                    }
                    for row in &mut table.rows {
                        row.bbox = BBox::new(
                            bbox.left.0,
                            table.y_coords[row.row_index + 1],
                            bbox.right.0,
                            table.y_coords[row.row_index],
                        );
                    }
                    if table.verify_topology() {
                        found.push(DetectedClusterTable {
                            table,
                            double_rule_ys: header_bottom.into_iter().collect(),
                            used_line_indices: separators
                                .iter()
                                .map(|(i, _)| *i)
                                .chain(top.line_indices.iter().copied())
                                .chain(bottom.line_indices.iter().copied())
                                .collect(),
                        });
                    }
                }
            }
        }
    }
}

fn has_outer_vertical_frame(vertical: &[(usize, &VectorLine)], bbox: BBox) -> bool {
    let min_h = bbox.height().0 * 0.7;
    let edge_height = |target_x: f32| -> f32 {
        vertical
            .iter()
            .filter(|(_, l)| {
                let b = l.bbox();
                (b.center().0.0 - target_x).abs() <= 3.0
                    && b.top.0 <= bbox.top.0 + 3.0
                    && b.bottom.0 >= bbox.bottom.0 - 3.0
            })
            .map(|(_, l)| l.bbox().height().0)
            .sum()
    };
    edge_height(bbox.left.0) >= min_h && edge_height(bbox.right.0) >= min_h
}

struct MergedVRule {
    x: f32,
    bottom: f32,
    top: f32,
    line_indices: Vec<usize>,
}

impl MergedVRule {
    fn height(&self) -> f32 {
        (self.top - self.bottom).max(0.0)
    }
}

fn detect_pure_vertical_tables(
    page: PageIndex,
    spans: &[StyledSpan],
    rects: &[FilledRect],
    vertical: &[(usize, &VectorLine)],
    horizontal: &[HorizontalRule],
    existing: &TableBordersCollection,
    found: &mut Vec<DetectedClusterTable>,
) {
    let merged = merge_collinear_vertical_rules(vertical, 3.0, 32.0);
    let groups = group_aligned_vertical_rules(&merged);
    for group in groups {
        if group.len() < 2 || group.len() > 20 {
            continue;
        }
        if let Some(candidate) =
            build_pure_vertical_table(page, &group, spans, rects, horizontal, existing, found)
        {
            found.push(candidate);
        }
    }
}

pub(super) fn detect_crossed_single_hrule_tables(
    page: PageIndex,
    spans: &[StyledSpan],
    lines: &[VectorLine],
    rects: &[FilledRect],
    used: &[bool],
    existing: &TableBordersCollection,
) -> Vec<DetectedClusterTable> {
    let vertical: Vec<_> = lines
        .iter()
        .enumerate()
        .filter(|(i, l)| {
            !used.get(*i).copied().unwrap_or(false)
                && l.orientation == LineOrientation::Vertical
                && l.thickness.0 <= MAX_RULE_THICKNESS
        })
        .collect();
    if vertical.is_empty() || spans.len() < 3 {
        return Vec::new();
    }
    let merged_v = merge_collinear_vertical_rules(&vertical, 6.0, 20.0);
    if merged_v.is_empty() {
        return Vec::new();
    }
    let mut horizontal = collect_candidate_horizontal_rules(lines, used, existing);
    horizontal.sort_by(|a, b| {
        b.width()
            .total_cmp(&a.width())
            .then_with(|| b.y.total_cmp(&a.y))
    });
    let mut found = Vec::new();
    for h_rule in &horizontal {
        if let Some(candidate) = build_crossed_single_hrule_table(
            page,
            h_rule,
            &merged_v,
            &horizontal,
            spans,
            rects,
            existing,
            &found,
        ) {
            found.push(candidate);
        }
    }
    if vertical.len() >= 2 && spans.len() >= 6 {
        detect_pure_vertical_tables(
            page,
            spans,
            rects,
            &vertical,
            &horizontal,
            existing,
            &mut found,
        );
    }
    found
}

#[allow(clippy::too_many_arguments)]
fn build_crossed_single_hrule_table(
    page: PageIndex,
    h_rule: &HorizontalRule,
    merged_v: &[MergedVRule],
    horizontal: &[HorizontalRule],
    spans: &[StyledSpan],
    rects: &[FilledRect],
    existing: &TableBordersCollection,
    found: &[DetectedClusterTable],
) -> Option<DetectedClusterTable> {
    let mut crossers: Vec<&MergedVRule> = merged_v
        .iter()
        .filter(|v| {
            v.x > h_rule.left + 2.0
                && v.x < h_rule.right - 2.0
                && v.top > h_rule.y + 3.0
                && v.bottom < h_rule.y - 3.0
        })
        .collect();
    if crossers.is_empty() || crossers.len() > 20 {
        return None;
    }
    crossers.sort_by(|a, b| a.x.total_cmp(&b.x));
    crossers.dedup_by(|a, b| (a.x - b.x).abs() < 2.0);
    let top_y = crossers
        .iter()
        .map(|v| v.top)
        .fold(f32::NEG_INFINITY, f32::max);
    let bot_y = crossers
        .iter()
        .map(|v| v.bottom)
        .fold(f32::INFINITY, f32::min);
    if crossed_hrule_is_superseded(h_rule, horizontal, bot_y, top_y) {
        return None;
    }
    let bbox = BBox::new(h_rule.left, bot_y, h_rule.right, top_y);
    if overlaps_existing_or_detected(bbox, existing, found) {
        return None;
    }
    let xs: Vec<f32> = crossers.iter().map(|v| v.x).collect();
    let inside = collect_spans_in_y_range(
        spans,
        h_rule.left - 3.0,
        h_rule.right + 3.0,
        bot_y - 2.0,
        top_y + 2.0,
    );
    if inside.len() < 3 {
        return None;
    }
    let bands: Vec<RowBand> = build_row_bands(&inside)
        .iter()
        .map(|b| rebuild_band_runs_with_gutters(b, &xs))
        .collect();
    let above_count = bands
        .iter()
        .take_while(|b| 0.5 * (b.top_y + b.bottom_y) > h_rule.y)
        .count();
    if above_count == 0 || above_count > 3 || above_count >= bands.len() {
        return None;
    }
    finalize_crossed_single_hrule_table(
        page,
        h_rule,
        &crossers,
        &xs,
        &inside,
        &bands,
        above_count,
        bbox,
        spans,
        rects,
    )
}

fn crossed_hrule_is_superseded(
    h_rule: &HorizontalRule,
    horizontal: &[HorizontalRule],
    bot_y: f32,
    top_y: f32,
) -> bool {
    let extra_full_hrules = horizontal
        .iter()
        .filter(|other| {
            (other.y - h_rule.y).abs() > 2.0
                && other.y > bot_y + 2.0
                && other.y < top_y - 2.0
                && rules_horizontally_aligned(other, h_rule)
        })
        .count();
    let has_wider_header_rule_below = horizontal.iter().any(|other| {
        other.y < h_rule.y - 2.0
            && other.y >= bot_y - 4.0
            && other.width() > h_rule.width() * 1.15
            && other.left <= h_rule.left + 4.0
            && other.right >= h_rule.right - 4.0
    });
    extra_full_hrules >= 2 || has_wider_header_rule_below
}

#[allow(clippy::too_many_arguments)]
fn finalize_crossed_single_hrule_table(
    page: PageIndex,
    h_rule: &HorizontalRule,
    crossers: &[&MergedVRule],
    xs: &[f32],
    inside: &[StyledSpan],
    bands: &[RowBand],
    header_rows: usize,
    bbox: BBox,
    spans: &[StyledSpan],
    rects: &[FilledRect],
) -> Option<DetectedClusterTable> {
    let left_edge = inside
        .iter()
        .map(|s| s.bbox.left.0)
        .fold(h_rule.left, f32::min)
        .min(h_rule.left)
        - 1.0;
    let right_edge = inside
        .iter()
        .map(|s| s.bbox.right.0)
        .fold(h_rule.right, f32::max)
        .max(h_rule.right)
        + 1.0;
    let (bounds, cols) = build_bounds_and_cols(left_edge, xs, right_edge);
    if looks_like_chart_candidate(bbox, bands, &cols, spans, rects)
        || has_prose_wall_column(bands, &cols)
        || looks_like_newspaper_or_prose_columns(bands, &cols, bbox)
    {
        return None;
    }
    let multi_rows = bands
        .iter()
        .filter(|b| count_occupied_cols(b, &cols) >= 2)
        .count();
    if multi_rows == 0 || multi_rows * 2 < bands.len() {
        return None;
    }
    let mut table = build_table_from_bands(
        page,
        bands,
        &cols,
        Some((bbox, &[], Some(h_rule.y))),
        header_rows,
        &[],
        &[],
        true,
    )?;
    apply_measured_x_bounds(&mut table, bounds, left_edge, right_edge);
    let used_line_indices: Vec<usize> = h_rule
        .line_indices
        .iter()
        .copied()
        .chain(crossers.iter().flat_map(|v| v.line_indices.iter().copied()))
        .collect();
    table.verify_topology().then_some(DetectedClusterTable {
        table,
        double_rule_ys: vec![h_rule.y],
        used_line_indices,
    })
}

fn merge_collinear_vertical_rules(
    vertical: &[(usize, &VectorLine)],
    max_gap: f32,
    min_height: f32,
) -> Vec<MergedVRule> {
    let mut items: Vec<MergedVRule> = vertical
        .iter()
        .map(|&(idx, l)| {
            let b = l.bbox();
            MergedVRule {
                x: b.center().0.0,
                bottom: b.bottom.0,
                top: b.top.0,
                line_indices: vec![idx],
            }
        })
        .collect();
    items.sort_by(|a, b| {
        a.x.total_cmp(&b.x)
            .then_with(|| a.bottom.total_cmp(&b.bottom))
    });
    let mut out: Vec<MergedVRule> = Vec::new();
    for item in items {
        if let Some(last) = out.last_mut()
            && (last.x - item.x).abs() <= 1.5
            && item.bottom <= last.top + max_gap
        {
            last.top = last.top.max(item.top);
            last.bottom = last.bottom.min(item.bottom);
            last.line_indices.extend(item.line_indices);
            continue;
        }
        out.push(item);
    }
    out.retain(|r| r.height() >= min_height);
    out
}

fn group_aligned_vertical_rules(rules: &[MergedVRule]) -> Vec<Vec<&MergedVRule>> {
    let mut groups: Vec<Vec<&MergedVRule>> = Vec::new();
    for rule in rules {
        if let Some(group) = groups.iter_mut().find(|g| {
            let first = g[0];
            let overlap = (first.top.min(rule.top) - first.bottom.max(rule.bottom)).max(0.0);
            let max_h = first.height().max(rule.height()).max(1.0);
            overlap / max_h >= 0.75
        }) {
            group.push(rule);
        } else {
            groups.push(vec![rule]);
        }
    }
    for group in &mut groups {
        group.sort_by(|a, b| a.x.total_cmp(&b.x));
    }
    groups
}

#[allow(clippy::too_many_arguments)]
fn build_pure_vertical_table(
    page: PageIndex,
    group: &[&MergedVRule],
    spans: &[StyledSpan],
    rects: &[FilledRect],
    horizontal: &[HorizontalRule],
    existing: &TableBordersCollection,
    found: &[DetectedClusterTable],
) -> Option<DetectedClusterTable> {
    let top_y = group
        .iter()
        .map(|r| r.top)
        .fold(f32::NEG_INFINITY, f32::max);
    let bottom_y = group.iter().map(|r| r.bottom).fold(f32::INFINITY, f32::min);
    let xs: Vec<f32> = group.iter().map(|r| r.x).collect();
    if xs
        .windows(2)
        .any(|w| w[1] - w[0] < 14.0 || w[1] - w[0] > 180.0)
    {
        return None;
    }
    let has_crossing_hrule = horizontal.iter().any(|h| {
        h.y >= bottom_y - 4.0
            && h.y <= top_y + 4.0
            && xs.iter().any(|&x| h.left <= x + 4.0 && h.right >= x - 4.0)
    });
    if has_crossing_hrule {
        return None;
    }
    let inside = collect_pure_vertical_spans(spans, &xs, bottom_y, top_y);
    if inside.len() < 6 {
        return None;
    }
    let left_edge = inside
        .iter()
        .map(|s| s.bbox.left.0)
        .fold(xs[0] - 2.0, f32::min)
        - 2.0;
    let right_edge = inside
        .iter()
        .map(|s| s.bbox.right.0)
        .fold(*xs.last()? + 2.0, f32::max)
        + 2.0;
    let bbox = BBox::new(left_edge, bottom_y, right_edge, top_y);
    if overlaps_existing_or_detected(bbox, existing, found) {
        return None;
    }
    let (bounds, cols) = build_bounds_and_cols(left_edge, &xs, right_edge);
    let bands: Vec<RowBand> = build_row_bands(&inside)
        .iter()
        .map(|b| rebuild_band_runs_with_gutters(b, &xs))
        .collect();
    if bands.len() < 3 || looks_like_chart_candidate(bbox, &bands, &cols, spans, rects) {
        return None;
    }
    let multi_rows = bands
        .iter()
        .filter(|b| count_occupied_cols(b, &cols) >= 2)
        .count();
    if multi_rows * 4 < bands.len() * 3
        || has_prose_wall_column(&bands, &cols)
        || looks_like_newspaper_or_prose_columns(&bands, &cols, bbox)
    {
        return None;
    }
    let mut table = build_table_from_bands(page, &bands, &cols, None, 0, &[], &[], true)?;
    apply_measured_x_bounds(&mut table, bounds, left_edge, right_edge);
    let used_line_indices = group
        .iter()
        .flat_map(|r| r.line_indices.iter().copied())
        .collect();
    table.verify_topology().then_some(DetectedClusterTable {
        table,
        double_rule_ys: Vec::new(),
        used_line_indices,
    })
}

fn build_bounds_and_cols(left: f32, xs: &[f32], right: f32) -> (Vec<f32>, Vec<ColInterval>) {
    let mut bounds = Vec::with_capacity(xs.len() + 2);
    bounds.push(left);
    bounds.extend_from_slice(xs);
    bounds.push(right);
    let cols = bounds
        .windows(2)
        .map(|w| ColInterval {
            left: w[0],
            right: w[1],
        })
        .collect();
    (bounds, cols)
}

fn collect_pure_vertical_spans(
    spans: &[StyledSpan],
    xs: &[f32],
    bottom_y: f32,
    top_y: f32,
) -> Vec<StyledSpan> {
    let avg_step = (*xs.last().unwrap() - xs[0]) / (xs.len() - 1) as f32;
    let max_wing = (avg_step * 1.45).clamp(40.0, 140.0);
    let search_left = xs[0] - max_wing;
    let search_right = *xs.last().unwrap() + max_wing;
    spans
        .iter()
        .filter(|s| {
            if s.is_empty() || s.is_whitespace_only() {
                return false;
            }
            let (cx, cy) = s.bbox.center();
            cy.0 >= bottom_y - 2.0
                && cy.0 <= top_y + 2.0
                && cx.0 >= search_left
                && cx.0 <= search_right
                && !xs
                    .iter()
                    .any(|&gx| s.bbox.left.0 < gx - 2.0 && s.bbox.right.0 > gx + 2.0)
        })
        .cloned()
        .collect()
}

fn apply_measured_x_bounds(table: &mut Table, bounds: Vec<f32>, left: f32, right: f32) {
    table.x_coords = bounds;
    table.bbox = BBox::new(left, table.bbox.bottom.0, right, table.bbox.top.0);
    for cell in &mut table.cells {
        cell.bbox = BBox::new(
            table.x_coords[cell.col],
            table.y_coords[cell.row + cell.row_span],
            table.x_coords[cell.col + cell.col_span],
            table.y_coords[cell.row],
        );
    }
    for row in &mut table.rows {
        row.bbox = BBox::new(
            left,
            table.y_coords[row.row_index + 1],
            right,
            table.y_coords[row.row_index],
        );
    }
}

fn looks_like_newspaper_or_prose_columns(
    bands: &[RowBand],
    cols: &[ColInterval],
    bbox: BBox,
) -> bool {
    let stats = count_cjk_prose_columns(bands, cols);
    stats.prose_cols >= 1 || (bbox.height().0 > 220.0 && stats.total_punct >= 4)
}
