use super::*;
use crate::layout::table::bordered::is_numeric_value;
use crate::layout::{caption::CaptionKind, features::PageFeatures};

/// A numbered caption, a compact schema header and aligned horizontal rules
/// distinguish wrapped text cells from independent newspaper-style columns.
pub(crate) fn detect_captioned_text_tables(
    features: &PageFeatures<'_>,
    existing: &TableBordersCollection,
) -> Vec<DetectedClusterTable> {
    if !features
        .caption_anchors
        .iter()
        .any(|c| c.kind == CaptionKind::Table)
    {
        return Vec::new();
    }
    let filtered = features.filtered;
    let rules = collect_candidate_horizontal_rules(&filtered.lines, &[], existing);
    let spans = expand_spans_by_wide_gaps(&filtered.spans, existing);
    let mut detected = Vec::new();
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
            build_captioned_text_table(filtered.page, &aligned, &spans, &filtered.lines)
            && !overlaps_existing_or_detected(table.table.bbox, existing, &detected)
        {
            detected.push(table);
        }
    }
    super::captioned_cells::detect(features, existing, &rules, &spans, &mut detected);
    detected
}

fn build_captioned_text_table(
    page: PageIndex,
    rules: &[HorizontalRule],
    spans: &[StyledSpan],
    lines: &[VectorLine],
) -> Option<DetectedClusterTable> {
    let top = rules.first()?;
    let bottom = rules.last()?;
    let inside = collect_spans_in_y_range(spans, top.left, top.right, bottom.y, top.y);
    let bands = build_row_bands(&inside);
    let header_bands = count_header_bands(&bands, Some(rules[1].y));
    if header_bands == 0 || header_bands > 2 || bands.len() < header_bands + 4 {
        return None;
    }
    let header = &bands[..header_bands];
    if header.iter().any(|b| {
        b.runs.iter().any(|r| {
            !r.is_bold
                || r.text.chars().count() > 48
                || looks_numeric_or_quantity_cell(r.text.trim())
        })
    }) {
        return None;
    }
    if bands[header_bands..]
        .iter()
        .flat_map(|b| &b.runs)
        .any(|run| is_numeric_value(run.text.trim()))
    {
        return None;
    }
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
    let schema = extract_column_intervals(header, header);
    if cols.len() != 2 || cols.len() != schema.len() || !cols_have_valid_gaps(&bands, &cols, true) {
        return None;
    }
    if let Some(joint) = repeated_rule_joint(rules, lines, cols[0].right, cols[1].left) {
        cols[0].right = joint - 1.5;
        cols[1].left = joint + 1.5;
    }
    let xs = compute_x_coords(&cols, Some((top.left, top.right)));
    if bands.iter().flat_map(|b| &b.raw_tokens).any(|token| {
        xs[1..xs.len() - 1]
            .iter()
            .any(|&x| token.bbox.left.0 < x - 1.0 && token.bbox.right.0 > x + 1.0)
    }) {
        return None;
    }
    let mut rows = Vec::with_capacity(rules.len() - 1);
    let mut wrapped_labels = 0;
    for (index, pair) in rules.windows(2).enumerate() {
        let slot: Vec<&RowBand> = bands
            .iter()
            .filter(|b| b.baseline < pair[0].y + 1.0 && b.baseline > pair[1].y - 1.0)
            .collect();
        if slot.is_empty() {
            return None;
        }
        if index > 0 {
            if has_wrapped_row_label(&slot, xs[1]) {
                wrapped_labels += 1;
            } else if index != 1 || !is_leading_row_fragment(&slot, xs[1]) {
                return None;
            }
        }
        rows.push(merge_row_band_slice(&slot));
    }
    let right_only = rows[1..].iter().all(|row| !band_occupies_col(row, cols[0]));
    if (wrapped_labels == 0 && !right_only)
        || count_occupied_cols(&rows[0], &cols) != cols.len()
        || (!right_only
            && !rows[1..]
                .iter()
                .any(|row| count_occupied_cols(row, &cols) >= 2))
    {
        return None;
    }
    let bounds = BBox::new(top.left, bottom.y, top.right, top.y);
    let ys: Vec<f32> = rules.iter().map(|r| r.y).collect();
    let table = build_table_from_bands(
        page,
        &rows,
        &cols,
        Some((bounds, &ys, Some(rules[1].y))),
        1,
        &[],
        &[],
        true,
    )?;
    let (double_rule_ys, used_line_indices) =
        collect_segment_metadata(rules, &[], Some(rules[1].y));
    Some(DetectedClusterTable {
        table,
        double_rule_ys,
        used_line_indices,
    })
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
