use super::*;
use crate::layout::table::bordered::is_numeric_value;
use crate::layout::{
    caption::CaptionKind,
    features::{CaptionAnchor, PageFeatures},
};

struct CaptionedRegion {
    rules: Vec<HorizontalRule>,
}

impl CaptionedRegion {
    fn bbox(&self) -> BBox {
        let top = &self.rules[0];
        BBox::new(top.left, self.rules.last().unwrap().y, top.right, top.y)
    }
}

pub(crate) fn detect_captioned_text_tables(
    features: &PageFeatures<'_>,
    existing: &TableBordersCollection,
) -> Vec<DetectedClusterTable> {
    if !has_table_caption(features) {
        return Vec::new();
    }
    let filtered = features.filtered;
    let rules = collect_candidate_horizontal_rules(&filtered.lines, &[], existing);
    let spans = expand_spans_by_wide_gaps(&filtered.spans, existing);
    let mut detected = Vec::new();
    detect_captioned_two_col_tables(features, existing, &rules, &spans, &mut detected);
    detect_captioned_cell_tables(features, existing, &rules, &spans, &mut detected);
    detected
}

pub(crate) fn detect_captioned_dense_page_tables(
    features: &PageFeatures<'_>,
) -> Vec<DetectedClusterTable> {
    if !has_table_caption(features) {
        return Vec::new();
    }
    let empty = TableBordersCollection::new();
    let rules = collect_candidate_horizontal_rules(&features.filtered.lines, &[], &empty);
    let spans = expand_spans_by_wide_gaps(&features.filtered.spans, &empty);
    let mut found = Vec::new();
    for region in collect_captioned_regions(features, &rules, &spans) {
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

fn has_table_caption(features: &PageFeatures<'_>) -> bool {
    features
        .caption_anchors
        .iter()
        .any(|c| c.kind == CaptionKind::Table)
}

fn detect_captioned_two_col_tables(
    features: &PageFeatures<'_>,
    existing: &TableBordersCollection,
    rules: &[HorizontalRule],
    spans: &[StyledSpan],
    detected: &mut Vec<DetectedClusterTable>,
) {
    let filtered = features.filtered;
    for caption in features
        .caption_anchors
        .iter()
        .filter(|c| c.kind == CaptionKind::Table)
    {
        let Some(top) = rules
            .iter()
            .filter(|rule| {
                let gap = caption.bbox.bottom.0 - rule.y;
                gap >= -1.0
                    && gap <= (caption.font_size * 2.5).max(18.0)
                    && rule.width() >= MIN_RULE_WIDTH
                    && rule.left <= caption.bbox.left.0 + 4.0
                    && rule.right >= caption.bbox.right.0 - 4.0
            })
            .max_by(|a, b| a.y.total_cmp(&b.y))
        else {
            continue;
        };
        let mut aligned: Vec<HorizontalRule> = rules
            .iter()
            .filter(|rule| rule.y <= top.y + 0.5 && rules_horizontally_aligned(top, rule))
            .cloned()
            .collect();
        aligned.sort_by(|a, b| b.y.total_cmp(&a.y));
        if aligned.len() < 3 {
            continue;
        }
        if let Some(table) =
            build_captioned_two_col_table(filtered.page, &aligned, spans, &filtered.lines)
            && !overlaps_existing_or_detected(table.table.bbox, existing, detected)
        {
            detected.push(table);
        }
    }
}

fn build_captioned_two_col_table(
    page: PageIndex,
    rules: &[HorizontalRule],
    spans: &[StyledSpan],
    lines: &[VectorLine],
) -> Option<DetectedClusterTable> {
    let (top, bottom) = (rules.first()?, rules.last()?);
    let inside = collect_spans_in_y_range(spans, top.left, top.right, bottom.y, top.y);
    let bands = build_row_bands(&inside);
    let header_bands = count_header_bands(&bands, Some(rules[1].y));
    if !is_valid_two_col_captioned_bands(&bands, header_bands) {
        return None;
    }
    let cols = resolve_two_col_captioned_columns(&bands, header_bands, rules, lines)?;
    let xs = compute_x_coords(&cols, Some((top.left, top.right)));
    if any_token_crosses_internal_xs(&bands, &xs) {
        return None;
    }
    let rows = build_two_col_captioned_rows(&bands, rules, &cols, xs[1])?;
    let ys: Vec<f32> = rules.iter().map(|r| r.y).collect();
    let table = build_table_from_spec(BandGridSpec {
        page,
        bands: &rows,
        cols: &cols,
        x_axis: ColumnAxis::Explicit(xs),
        y_axis: RowAxis::Explicit(ys),
        header_rows: HeaderRowCount(1),
        sub_rules: &[],
        group_spans: &[],
        is_borderless: true,
    })?;
    let (double_rule_ys, used_line_indices) =
        collect_segment_metadata(rules, &[], Some(rules[1].y));
    Some(DetectedClusterTable {
        table,
        double_rule_ys,
        used_line_indices,
    })
}

fn is_valid_two_col_captioned_bands(bands: &[RowBand], header_bands: usize) -> bool {
    if header_bands == 0 || header_bands > 2 || bands.len() < header_bands + 4 {
        return false;
    }
    let header = &bands[..header_bands];
    if header.iter().any(|b| {
        b.runs.iter().any(|r| {
            !r.is_bold
                || r.text.chars().count() > 48
                || looks_numeric_or_quantity_cell(r.text.trim())
        })
    }) {
        return false;
    }
    !bands[header_bands..]
        .iter()
        .flat_map(|b| &b.runs)
        .any(|run| is_numeric_value(run.text.trim()))
}

fn resolve_two_col_captioned_columns(
    bands: &[RowBand],
    header_bands: usize,
    rules: &[HorizontalRule],
    lines: &[VectorLine],
) -> Option<Vec<ColInterval>> {
    let mut cols = merge_x_intervals(
        bands
            .iter()
            .flat_map(|band| {
                band.raw_tokens
                    .iter()
                    .map(|token| (token.bbox.left.0, token.bbox.right.0))
            })
            .collect(),
    );
    let schema = extract_column_intervals(&bands[..header_bands], &bands[..header_bands]);
    if cols.len() != 2 || cols.len() != schema.len() || !cols_have_valid_gaps(bands, &cols, true) {
        return None;
    }
    if let Some(joint) = repeated_rule_joint(rules, lines, cols[0].right, cols[1].left) {
        cols[0].right = joint - 1.5;
        cols[1].left = joint + 1.5;
    }
    Some(cols)
}

fn any_token_crosses_internal_xs(bands: &[RowBand], xs: &[f32]) -> bool {
    bands.iter().flat_map(|b| &b.raw_tokens).any(|token| {
        xs[1..xs.len() - 1]
            .iter()
            .any(|&x| token.bbox.left.0 < x - 1.0 && token.bbox.right.0 > x + 1.0)
    })
}

fn build_two_col_captioned_rows(
    bands: &[RowBand],
    rules: &[HorizontalRule],
    cols: &[ColInterval],
    split_x: f32,
) -> Option<Vec<RowBand>> {
    let slots = collect_rule_slots(bands, rules)?;
    let mut rows = Vec::with_capacity(slots.len());
    let mut wrapped_labels = 0usize;
    for (index, slot) in slots.iter().enumerate() {
        if index > 0 {
            if has_wrapped_row_label(slot, split_x) {
                wrapped_labels += 1;
            } else if index != 1 || !is_leading_row_fragment(slot, split_x) {
                return None;
            }
        }
        rows.push(merge_row_band_slice(slot));
    }
    let right_only = rows[1..].iter().all(|row| !band_occupies_col(row, cols[0]));
    if (wrapped_labels == 0 && !right_only)
        || count_occupied_cols(&rows[0], cols) != cols.len()
        || (!right_only
            && !rows[1..]
                .iter()
                .any(|row| count_occupied_cols(row, cols) >= 2))
    {
        return None;
    }
    Some(rows)
}

fn has_wrapped_row_label(bands: &[&RowBand], split_x: f32) -> bool {
    let mut saw_label = false;
    let mut plain_lines = 0;
    for band in bands {
        let mut left = band
            .raw_tokens
            .iter()
            .filter(|t| t.bbox.center().0.0 < split_x)
            .peekable();
        if left.peek().is_none() {
            continue;
        }
        let has_bold = left.clone().any(|token| token.is_bold);
        if has_bold && plain_lines == 0 {
            saw_label = true;
        } else if has_bold && left.all(|token| token.is_bold) {
            return false;
        } else if saw_label {
            plain_lines += 1;
        } else {
            return false;
        }
    }
    saw_label && plain_lines >= 2
}

fn repeated_rule_joint(
    rules: &[HorizontalRule],
    lines: &[VectorLine],
    gap_left: f32,
    gap_right: f32,
) -> Option<f32> {
    for &index in &rules.first()?.line_indices {
        let line = lines.get(index)?;
        let joint = line.start.0.0.max(line.end.0.0);
        if joint <= gap_left || joint >= gap_right {
            continue;
        }
        let witnesses = rules
            .iter()
            .filter(|rule| {
                let ends = rule
                    .line_indices
                    .iter()
                    .filter_map(|&i| lines.get(i))
                    .any(|l| (l.start.0.0.max(l.end.0.0) - joint).abs() <= 1.0);
                let starts = rule
                    .line_indices
                    .iter()
                    .filter_map(|&i| lines.get(i))
                    .any(|l| (l.start.0.0.min(l.end.0.0) - joint).abs() <= 1.0);
                ends && starts
            })
            .count();
        if witnesses >= 2 {
            return Some(joint);
        }
    }
    None
}

fn is_leading_row_fragment(bands: &[&RowBand], split_x: f32) -> bool {
    bands
        .iter()
        .flat_map(|b| &b.raw_tokens)
        .find(|token| token.bbox.center().0.0 < split_x)
        .is_none_or(|token| {
            token
                .text
                .trim()
                .chars()
                .next()
                .is_some_and(char::is_lowercase)
        })
}

fn detect_captioned_cell_tables(
    features: &PageFeatures<'_>,
    existing: &TableBordersCollection,
    rules: &[HorizontalRule],
    spans: &[StyledSpan],
    found: &mut Vec<DetectedClusterTable>,
) {
    for region in collect_captioned_regions(features, rules, spans) {
        if overlaps_existing_or_detected(region.bbox(), existing, found) {
            continue;
        }
        if let Some(table) = build_captioned_cell_table(features.filtered.page, &region, spans) {
            found.push(table);
        }
    }
}

fn collect_captioned_regions(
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
            if let Some(region) = build_captioned_region_for_group(features, caption, group, spans)
            {
                found.push(region);
            }
        }
    }
    found
}

fn build_captioned_region_for_group(
    features: &PageFeatures<'_>,
    caption: &CaptionAnchor,
    group: &[HorizontalRule],
    spans: &[StyledSpan],
) -> Option<CaptionedRegion> {
    let overlaps = |b: BBox| b.right.0 >= group[0].left && b.left.0 <= group[0].right;
    if !overlaps(caption.bbox) {
        return None;
    }
    let limit = (caption.font_size * 3.5).max(24.0);
    let (anchor, above, _) = group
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
        .min_by(|a, b| a.2.total_cmp(&b.2))?;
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
    (start + 1 < end).then(|| CaptionedRegion {
        rules: group[start..end].to_vec(),
    })
}

fn build_captioned_cell_table(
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
    let all_projection = project_captioned_columns(&bands);
    let mut rows = collect_rule_slot_rows(&bands, &region.rules)?;
    let mut ys: Vec<f32> = region.rules.iter().map(|r| r.y).collect();
    let (cols, header) = if all_projection.len() == 1 {
        resolve_single_col_captioned_cells(&bands, &mut rows, &mut ys, all_projection)?
    } else {
        resolve_multi_col_captioned_cells(&bands, &rows, region.rules[1].y)?
    };
    let divider = (header > 0).then_some(ys[1]);
    let table = build_table_from_spec(BandGridSpec {
        page,
        bands: &rows,
        cols: &cols,
        x_axis: ColumnAxis::Projected {
            outer: Some((bounds.left.0, bounds.right.0)),
        },
        y_axis: RowAxis::Explicit(ys),
        header_rows: HeaderRowCount(header),
        sub_rules: &[],
        group_spans: &[],
        is_borderless: true,
    })?;
    let (double_rule_ys, used_line_indices) = collect_segment_metadata(&region.rules, &[], divider);
    Some(DetectedClusterTable {
        table,
        double_rule_ys,
        used_line_indices,
    })
}

fn resolve_single_col_captioned_cells(
    bands: &[RowBand],
    rows: &mut Vec<RowBand>,
    ys: &mut Vec<f32>,
    all_projection: Vec<ColInterval>,
) -> Option<(Vec<ColInterval>, usize)> {
    if bands.iter().any(|band| {
        band.raw_tokens
            .iter()
            .filter(|t| {
                is_numeric_value(t.text.trim())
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
        *rows = vec![first.clone(), merge_row_band_slice(&rest)];
        ys.insert(1, (first.bottom_y + bands[1].top_y) * 0.5);
        Some((all_projection, 1))
    } else {
        Some((all_projection, 0))
    }
}

fn resolve_multi_col_captioned_cells(
    bands: &[RowBand],
    rows: &[RowBand],
    header_rule_y: f32,
) -> Option<(Vec<ColInterval>, usize)> {
    let count = count_header_bands(bands, Some(header_rule_y));
    if count == 0 || count > 2 || bands.len() <= count || rows.len() < 3 {
        return None;
    }
    let cols = project_captioned_columns(&bands[count..]);
    if !(2..=16).contains(&cols.len())
        || !cols_have_valid_gaps(bands, &cols, true)
        || bands[..count]
            .iter()
            .flat_map(|b| &b.raw_tokens)
            .any(|t| t.text.chars().count() > 48 || is_numeric_value(t.text.trim()))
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
    Some((cols, 1))
}

fn project_captioned_columns(bands: &[RowBand]) -> Vec<ColInterval> {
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
