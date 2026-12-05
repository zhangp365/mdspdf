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
    // A table's header divider can be mistaken for text underlining. Persistent
    // vertical separators provide independent evidence to reclaim that rule.
    let horizontal = collect_candidate_horizontal_rules(lines, &[], existing);
    let vertical: Vec<_> = lines
        .iter()
        .enumerate()
        .filter(|(i, l)| {
            !used.get(*i).copied().unwrap_or(false)
                && l.orientation == LineOrientation::Vertical
                && l.thickness.0 <= MAX_RULE_THICKNESS
        })
        .collect();
    let mut found = Vec::new();
    for group in group_aligned_full_rules(&horizontal) {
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
                if bbox.height().0 < 40.0 || overlaps_existing_or_detected(bbox, existing, &found) {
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
                xs.dedup_by(|a, b| (*a - *b).abs() < 1.5);
                if xs.len() < 3 || xs.len() > 30 {
                    continue;
                }
                // Every separator needs substantial support down the body.
                if xs.iter().any(|&x| {
                    separators
                        .iter()
                        .filter(|(_, l)| (l.bbox().center().0.0 - x).abs() < 1.5)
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
                let mut bounds = vec![bbox.left.0];
                bounds.extend_from_slice(&xs);
                bounds.push(bbox.right.0);
                let cols: Vec<_> = bounds
                    .windows(2)
                    .map(|w| ColInterval {
                        left: w[0],
                        right: w[1],
                    })
                    .collect();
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
    found
}
