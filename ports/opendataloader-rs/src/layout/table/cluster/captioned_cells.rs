use super::*;
use crate::layout::{caption::CaptionKind, features::PageFeatures};

/// A caption bounds a ruled region; other captions stop the search in either
/// direction. This keeps neighboring tables and plots outside a candidate.
struct CaptionedRegion {
    rules: Vec<HorizontalRule>,
}

impl CaptionedRegion {
    fn bbox(&self) -> BBox {
        let top = &self.rules[0];
        BBox::new(top.left, self.rules.last().unwrap().y, top.right, top.y)
    }
}

fn regions(
    features: &PageFeatures<'_>,
    rules: &[HorizontalRule],
    spans: &[StyledSpan],
) -> Vec<CaptionedRegion> {
    let groups = group_aligned_full_rules(rules);
    let mut found = Vec::new();
    for caption in features
        .caption_anchors
        .iter()
        .filter(|c| c.kind == CaptionKind::Table)
    {
        for group in &groups {
            let overlaps = |b: BBox| b.right.0 >= group[0].left && b.left.0 <= group[0].right;
            if !overlaps(caption.bbox) {
                continue;
            }
            let limit = (caption.font_size * 3.5).max(24.0);
            let anchor = group
                .iter()
                .enumerate()
                .flat_map(|(index, rule)| {
                    [
                        (caption.bbox.bottom.0 - rule.y, true),
                        (rule.y - caption.bbox.top.0, false),
                    ]
                    .into_iter()
                    .filter(move |(gap, _)| (-1.0..=limit).contains(gap))
                    .map(move |(gap, above)| (index, above, gap.abs()))
                })
                .min_by(|a, b| a.2.total_cmp(&b.2));
            let Some((anchor, above, _)) = anchor else {
                continue;
            };
            let mut start = if above { anchor } else { 0 };
            let mut end = if above { group.len() } else { anchor + 1 };
            for other in features
                .caption_anchors
                .iter()
                .filter(|c| c.bbox != caption.bbox && overlaps(c.bbox))
            {
                if above && other.bbox.top.0 < group[anchor].y {
                    end = end.min(
                        group
                            .iter()
                            .position(|r| r.y < other.bbox.top.0)
                            .unwrap_or(group.len()),
                    );
                } else if !above && other.bbox.bottom.0 > group[anchor].y {
                    start = start.max(
                        group
                            .iter()
                            .position(|r| r.y < other.bbox.bottom.0)
                            .unwrap_or(group.len()),
                    );
                }
            }
            while start + 1 < end
                && collect_spans_in_y_range(
                    spans,
                    group[0].left,
                    group[0].right,
                    group[start + 1].y,
                    group[start].y,
                )
                .is_empty()
            {
                start += 1;
            }
            if start + 1 >= end {
                continue;
            }
            found.push(CaptionedRegion {
                rules: group[start..end].to_vec(),
            });
        }
    }
    found
}

pub(crate) fn detect_dense(features: &PageFeatures<'_>) -> Vec<DetectedClusterTable> {
    if !features
        .caption_anchors
        .iter()
        .any(|c| c.kind == CaptionKind::Table)
    {
        return Vec::new();
    }
    let empty = TableBordersCollection::new();
    let rules = collect_candidate_horizontal_rules(&features.filtered.lines, &[], &empty);
    let spans = expand_spans_by_wide_gaps(&features.filtered.spans, &empty);
    let mut found = Vec::new();
    for region in regions(features, &rules, &spans) {
        let bbox = region.bbox();
        let rects: Vec<_> = features
            .filtered
            .rects
            .iter()
            .filter(|r| r.bbox.overlaps(bbox))
            .cloned()
            .collect();
        let sub = collect_sub_rules(&rules, &region.rules);
        let segment = RuleSegment {
            rules: region.rules,
            shared_top: false,
            shared_bottom: false,
        };
        if let Some(table) = build_ruled_table_from_segment(
            features.filtered.page,
            features.page_box.width().0,
            &segment,
            &sub,
            &rules,
            &spans,
            &rects,
        ) && !overlaps_existing_or_detected(table.table.bbox, &empty, &found)
        {
            found.push(table);
        }
    }
    found
}

pub(super) fn detect(
    features: &PageFeatures<'_>,
    existing: &TableBordersCollection,
    rules: &[HorizontalRule],
    spans: &[StyledSpan],
    found: &mut Vec<DetectedClusterTable>,
) {
    for region in regions(features, rules, spans) {
        if overlaps_existing_or_detected(region.bbox(), existing, found) {
            continue;
        }
        if let Some(table) = build(features.filtered.page, &region, spans) {
            found.push(table);
        }
    }
}

fn build(
    page: PageIndex,
    region: &CaptionedRegion,
    spans: &[StyledSpan],
) -> Option<DetectedClusterTable> {
    let bounds = region.bbox();
    let inside = collect_spans_in_y_range(
        spans,
        bounds.left.0,
        bounds.right.0,
        bounds.bottom.0,
        bounds.top.0,
    );
    let bands = build_row_bands(&inside);
    if bands.len() < 3
        || bands
            .iter()
            .any(|b| caption::is_table_caption_text(&b.text()))
    {
        return None;
    }
    let all_projection = project_columns(&bands);
    let mut rows = Vec::with_capacity(region.rules.len() - 1);
    for pair in region.rules.windows(2) {
        let slot: Vec<_> = bands
            .iter()
            .filter(|b| b.baseline < pair[0].y + 1.0 && b.baseline > pair[1].y - 1.0)
            .collect();
        if slot.is_empty() {
            return None;
        }
        rows.push(merge_row_band_slice(&slot));
    }
    let mut ys: Vec<_> = region.rules.iter().map(|r| r.y).collect();
    let (cols, header) = if all_projection.len() == 1 {
        // A spanning header can join every projected column. Repeated compact
        // numeric/checkmark fields below it still establish separate records;
        // leave those to the quantitative table proposer.
        if bands.iter().any(|band| {
            band.raw_tokens
                .iter()
                .filter(|t| {
                    super::super::bordered::is_numeric_value(t.text.trim())
                        || t.text.chars().any(|c| matches!(c, '✓' | '✗' | '✔' | '✘'))
                })
                .take(3)
                .count()
                == 3
        }) {
            return None;
        }
        if !rows
            .iter()
            .any(|r| has_wrapped_prose_cell(r, &all_projection))
        {
            return None;
        }
        if rows.len() == 1 {
            let first = bands.first()?;
            if first.text().chars().count() > 72 || !first.text().trim().ends_with(':') {
                return None;
            }
            let rest: Vec<_> = bands[1..].iter().collect();
            rows = vec![first.clone(), merge_row_band_slice(&rest)];
            ys.insert(1, (first.bottom_y + bands[1].top_y) * 0.5);
            (all_projection, 1)
        } else {
            (all_projection, 0)
        }
    } else {
        let count = count_header_bands(&bands, Some(region.rules[1].y));
        if count == 0 || count > 2 || bands.len() <= count || rows.len() < 3 {
            return None;
        }
        let cols = project_columns(&bands[count..]);
        if !(2..=16).contains(&cols.len())
            || !cols_have_valid_gaps(&bands, &cols, true)
            || bands[..count].iter().flat_map(|b| &b.raw_tokens).any(|t| {
                t.text.chars().count() > 48
                    || super::super::bordered::is_numeric_value(t.text.trim())
            })
            || count_occupied_cols(&rows[0], &cols) != cols.len()
            || rows[1..]
                .iter()
                .filter(|r| count_occupied_cols(r, &cols) >= 2)
                .count()
                < 2
            || !rows[1..].iter().any(|r| has_wrapped_prose_cell(r, &cols))
        {
            return None;
        }
        (cols, 1)
    };
    let divider = (header > 0).then_some(ys[1]);
    let table = build_table_from_bands(
        page,
        &rows,
        &cols,
        Some((bounds, &ys, divider)),
        header,
        &[],
        &[],
        true,
    )?;
    let (double_rule_ys, used_line_indices) = collect_segment_metadata(&region.rules, &[], divider);
    Some(DetectedClusterTable {
        table,
        double_rule_ys,
        used_line_indices,
    })
}

fn project_columns(bands: &[RowBand]) -> Vec<ColInterval> {
    let projection = merge_x_intervals(
        bands
            .iter()
            .flat_map(|b| b.raw_tokens.iter().map(|t| (t.bbox.left.0, t.bbox.right.0)))
            .collect(),
    );
    let gap = bands.first().map_or(0.0, |b| b.font_size * 0.65);
    let mut cols: Vec<ColInterval> = Vec::new();
    for col in projection {
        if let Some(previous) = cols.last_mut()
            && col.left - previous.right < gap
        {
            previous.right = col.right;
        } else {
            cols.push(col);
        }
    }
    cols
}

fn has_wrapped_prose_cell(row: &RowBand, cols: &[ColInterval]) -> bool {
    cols.iter().any(|col| {
        let mut alpha = 0;
        let mut words = 0;
        let mut bounds: Option<BBox> = None;
        for token in row
            .raw_tokens
            .iter()
            .filter(|t| t.bbox.center().0.0 >= col.left && t.bbox.center().0.0 <= col.right)
        {
            alpha += token.text.chars().filter(|c| c.is_alphabetic()).count();
            words += token.text.split_whitespace().count();
            bounds = Some(bounds.map_or(token.bbox, |b| b.union(token.bbox)));
        }
        alpha >= 64 && words >= 16 && bounds.is_some_and(|b| b.height().0 >= row.font_size * 2.0)
    })
}
