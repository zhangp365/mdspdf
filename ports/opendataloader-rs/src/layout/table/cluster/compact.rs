// SPDX-License-Identifier: MPL-2.0
// Derived in part from veraPDF-wcag-algs (https://github.com/veraPDF/veraPDF-wcag-algs),
// licensed under MPL-2.0 (see LICENSE-MPL-2.0).

use super::*;

/// Compact quantitative tables can consist of one schema row and one record.
/// Match each record's left anchor to a schema token before separating tightly
/// spaced header labels; a single baseline is not enough to infer a gutter.
pub(super) fn detect(
    page: PageIndex,
    spans: &[StyledSpan],
    existing: &TableBordersCollection,
) -> Vec<DetectedClusterTable> {
    let bands = build_row_bands(spans);
    detect_from_bands(page, &bands, existing)
}

pub(super) fn detect_from_bands(
    page: PageIndex,
    bands: &[RowBand],
    existing: &TableBordersCollection,
) -> Vec<DetectedClusterTable> {
    let mut found = Vec::new();
    for (index, pair) in bands.windows(2).enumerate() {
        if bands_bounding_box(std::slice::from_ref(&pair[0]))
            .is_some_and(|b| overlaps_collection(b, existing))
        {
            continue;
        }
        if let Some(table) = build(page, &pair[0], &bands[index + 1..])
            && !overlaps_existing_or_detected(table.bbox, existing, &found)
        {
            found.push(DetectedClusterTable {
                table,
                double_rule_ys: Vec::new(),
                used_line_indices: Vec::new(),
            });
        }
    }
    found
}

fn build(page: PageIndex, header: &RowBand, below: &[RowBand]) -> Option<Table> {
    let first = below.first()?;
    if !is_compact_schema_pair(header, first) {
        return None;
    }
    let tolerance = (header.font_size * 0.35).max(2.0);
    let starts = match_header_column_starts(header, first, tolerance)?;
    let rows = build_compact_rows(header, first, below, &starts, tolerance)?;
    let cols: Vec<_> = (0..starts.len())
        .map(|c| ColInterval {
            left: rows
                .iter()
                .map(|r| r.runs[c].bbox.left.0)
                .fold(f32::INFINITY, f32::min),
            right: rows
                .iter()
                .map(|r| r.runs[c].bbox.right.0)
                .fold(f32::NEG_INFINITY, f32::max),
        })
        .collect();
    if cols.windows(2).any(|w| w[1].left - w[0].right < 2.0) {
        return None;
    }
    build_table_from_bands(page, &rows, &cols, None, 1, &[], &[], true)
}

fn is_compact_schema_pair(header: &RowBand, first: &RowBand) -> bool {
    (3..=10).contains(&first.runs.len())
        && !header.raw_tokens.is_empty()
        && header.raw_tokens.iter().all(|t| t.is_bold)
        && !header
            .raw_tokens
            .iter()
            .any(|t| t.is_symbol || looks_numeric_cell(t.text.trim()))
        && !caption::is_caption_or_note_text(&header.text())
        && header.baseline - first.baseline <= header.font_size * 2.5
        && first
            .runs
            .iter()
            .filter(|r| looks_numeric_or_quantity_cell(r.text.trim()))
            .count()
            >= 3
}

fn match_header_column_starts(
    header: &RowBand,
    first: &RowBand,
    tolerance: f32,
) -> Option<Vec<f32>> {
    let starts: Vec<_> = first
        .runs
        .iter()
        .map(|r| {
            header
                .raw_tokens
                .iter()
                .filter(|t| (t.bbox.left.0 - r.bbox.left.0).abs() <= tolerance)
                .min_by(|a, b| {
                    (a.bbox.left.0 - r.bbox.left.0)
                        .abs()
                        .total_cmp(&(b.bbox.left.0 - r.bbox.left.0).abs())
                })
                .map(|t| t.bbox.left.0)
        })
        .collect::<Option<_>>()?;
    (!starts.windows(2).any(|w| w[1] <= w[0])).then_some(starts)
}

fn build_compact_rows(
    header: &RowBand,
    first: &RowBand,
    below: &[RowBand],
    starts: &[f32],
    tolerance: f32,
) -> Option<Vec<RowBand>> {
    let mut header_runs: Vec<Option<TokenRun>> = vec![None; starts.len()];
    for token in &header.raw_tokens {
        let col = starts
            .partition_point(|&x| token.bbox.left.0 >= x - 0.5)
            .saturating_sub(1);
        if let Some(last) = &mut header_runs[col] {
            merge_token_into_run(last, token);
        } else {
            header_runs[col] = Some(token.clone());
        }
    }
    let mut schema = header.clone();
    schema.runs = header_runs.into_iter().collect::<Option<_>>()?;
    let mut rows = vec![schema];
    for band in below {
        let prev = rows.last()?;
        if prev.baseline - band.baseline > first.font_size * 2.5
            || band.runs.len() != starts.len()
            || band
                .runs
                .iter()
                .filter(|r| looks_numeric_or_quantity_cell(r.text.trim()))
                .count()
                < 3
            || band
                .runs
                .iter()
                .zip(&first.runs)
                .any(|(r, a)| (r.bbox.left.0 - a.bbox.left.0).abs() > tolerance)
        {
            break;
        }
        rows.push(band.clone());
    }
    (rows.len() >= 2).then_some(rows)
}
