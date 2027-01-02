// SPDX-License-Identifier: MPL-2.0
// Derived in part from veraPDF-wcag-algs (https://github.com/veraPDF/veraPDF-wcag-algs),
// licensed under MPL-2.0 (see LICENSE-MPL-2.0).

use super::*;
use crate::layout::table::{ClusterTableCandidate, TableRefinement, scoring::TableDetectorKind};

pub(super) trait BorderlessSpecialtyDetector {
    fn detector_kind(&self) -> TableDetectorKind;

    fn refinement(&self) -> TableRefinement {
        TableRefinement::Rows
    }

    fn detect_from_scratch(
        &self,
        page: PageIndex,
        spans: &[StyledSpan],
        scratch: &BorderlessPageScratch,
        existing: &TableBordersCollection,
    ) -> Vec<DetectedClusterTable>;
}

pub(super) struct CompactSchemaDetector;

impl BorderlessSpecialtyDetector for CompactSchemaDetector {
    fn detector_kind(&self) -> TableDetectorKind {
        TableDetectorKind::CompactSchema
    }

    fn detect_from_scratch(
        &self,
        page: PageIndex,
        _spans: &[StyledSpan],
        scratch: &BorderlessPageScratch,
        existing: &TableBordersCollection,
    ) -> Vec<DetectedClusterTable> {
        if !scratch.has_compact_candidate {
            return Vec::new();
        }
        detect_compact_from_bands(page, &scratch.bands, existing)
    }
}

pub(super) struct TextGridDetector;

impl BorderlessSpecialtyDetector for TextGridDetector {
    fn detector_kind(&self) -> TableDetectorKind {
        TableDetectorKind::TextGrid
    }

    fn detect_from_scratch(
        &self,
        page: PageIndex,
        spans: &[StyledSpan],
        scratch: &BorderlessPageScratch,
        existing: &TableBordersCollection,
    ) -> Vec<DetectedClusterTable> {
        if !scratch.has_bold_header_candidate {
            return Vec::new();
        }
        detect_text_grid_from_bands(page, &scratch.bands, spans, existing)
    }
}

pub(crate) fn collect_specialty_candidates(
    page: PageIndex,
    spans: &[StyledSpan],
    scratch: &BorderlessPageScratch,
    occupied: &TableBordersCollection,
    out: &mut Vec<ClusterTableCandidate>,
) {
    let detectors: [&dyn BorderlessSpecialtyDetector; 2] =
        [&CompactSchemaDetector, &TextGridDetector];
    for detector in detectors {
        let kind = detector.detector_kind();
        let refinement = detector.refinement();
        for item in detector.detect_from_scratch(page, spans, scratch, occupied) {
            out.push(ClusterTableCandidate {
                item,
                detector: kind,
                refinement,
            });
        }
    }
}

pub(super) fn detect_compact(
    page: PageIndex,
    spans: &[StyledSpan],
    existing: &TableBordersCollection,
) -> Vec<DetectedClusterTable> {
    let bands = build_row_bands(spans);
    detect_compact_from_bands(page, &bands, existing)
}

pub(super) fn detect_compact_from_bands(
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
        if let Some(table) = build_compact(page, &pair[0], &bands[index + 1..])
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

fn build_compact(page: PageIndex, header: &RowBand, below: &[RowBand]) -> Option<Table> {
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
    build_table_from_spec(BandGridSpec {
        page,
        bands: &rows,
        cols: &cols,
        x_axis: ColumnAxis::Projected { outer: None },
        y_axis: RowAxis::FromBands { ruled: None },
        header_rows: HeaderRowCount(1),
        sub_rules: &[],
        group_spans: &[],
        is_borderless: true,
    })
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

pub(super) fn detect_text_grid(
    page: PageIndex,
    spans: &[StyledSpan],
    existing: &TableBordersCollection,
) -> Vec<DetectedClusterTable> {
    let candidates = build_row_bands(spans);
    detect_text_grid_from_bands(page, &candidates, spans, existing)
}

pub(super) fn detect_text_grid_from_bands(
    page: PageIndex,
    candidates: &[RowBand],
    spans: &[StyledSpan],
    existing: &TableBordersCollection,
) -> Vec<DetectedClusterTable> {
    let mut found = Vec::new();
    for header in candidates {
        if !(3..=8).contains(&header.runs.len())
            || !header.runs.iter().all(|r| r.is_bold)
            || overlaps_collection(
                bands_bounding_box(std::slice::from_ref(header)).unwrap(),
                existing,
            )
        {
            continue;
        }
        if let Some(table) = build_text_grid(page, header, spans)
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

fn build_text_grid(page: PageIndex, header: &RowBand, spans: &[StyledSpan]) -> Option<Table> {
    let starts: Vec<_> = header.runs.iter().map(|r| r.bbox.left.0).collect();
    let body = collect_text_grid_body_spans(header, &starts, spans);
    let mut by_col: Vec<Vec<StyledSpan>> = vec![Vec::new(); starts.len()];
    for s in &body {
        let col = starts
            .partition_point(|&x| s.bbox.left.0 >= x - 2.0)
            .saturating_sub(1);
        by_col[col].push((*s).clone());
    }
    let anchor_groups = find_bold_anchor_groups(&by_col)?;
    if anchor_groups.len() < 3 || by_col.iter().filter(|c| !c.is_empty()).count() != starts.len() {
        return None;
    }
    if count_aligned_descriptive_cols(&by_col, &anchor_groups, header.font_size) < 2 {
        return None;
    }
    let right = body
        .iter()
        .map(|s| s.bbox.right.0)
        .chain(header.runs.iter().map(|r| r.bbox.right.0))
        .fold(0.0, f32::max)
        + 3.0;
    let mut xs: Vec<_> = starts.iter().map(|x| x - 3.0).collect();
    xs.push(right);
    let ys = compute_text_grid_y_coords(header, &body, &anchor_groups);
    GridSolver::build_uniform_grid(UniformGridSpec::new(page, xs, ys, HeaderRowCount(1), true))
}

fn collect_text_grid_body_spans<'a>(
    header: &RowBand,
    starts: &[f32],
    spans: &'a [StyledSpan],
) -> Vec<&'a StyledSpan> {
    let stop = spans
        .iter()
        .filter(|s| {
            s.bbox.top.0 < header.bottom_y - header.font_size
                && s.font_size.0 > header.font_size * 1.3
        })
        .map(|s| s.bbox.top.0)
        .fold(f32::NEG_INFINITY, f32::max);
    spans
        .iter()
        .filter(|s| {
            !s.is_empty()
                && !s.is_whitespace_only()
                && s.bbox.top.0 < header.bottom_y
                && s.bbox.bottom.0 > stop
                && s.bbox.left.0 >= starts[0] - 2.0
        })
        .collect()
}

fn find_bold_anchor_groups(by_col: &[Vec<StyledSpan>]) -> Option<Vec<BBox>> {
    let mut anchor_groups = Vec::new();
    for column in by_col.iter().skip(1) {
        if column.is_empty() || column.iter().filter(|s| s.is_bold).count() * 5 < column.len() * 4 {
            continue;
        }
        let lines = build_row_bands(column);
        let mut groups: Vec<BBox> = Vec::new();
        for line in lines {
            let bbox = bands_bounding_box(std::slice::from_ref(&line))?;
            if let Some(prev) = groups.last_mut()
                && prev.bottom.0 - bbox.top.0 <= prev.height().0.min(bbox.height().0) * 0.75
            {
                *prev = prev.union(bbox);
            } else {
                groups.push(bbox);
            }
        }
        if groups.len() > anchor_groups.len() {
            anchor_groups = groups;
        }
    }
    Some(anchor_groups)
}

fn count_aligned_descriptive_cols(
    by_col: &[Vec<StyledSpan>],
    anchor_groups: &[BBox],
    header_font: f32,
) -> usize {
    by_col
        .iter()
        .filter(|c| {
            c.iter().filter(|s| !s.is_bold).count() * 2 > c.len()
                && anchor_groups
                    .iter()
                    .filter(|g| {
                        c.iter()
                            .any(|s| (s.bbox.top.0 - g.top.0).abs() < header_font)
                    })
                    .count()
                    * 4
                    >= anchor_groups.len() * 3
        })
        .count()
}

fn compute_text_grid_y_coords(
    header: &RowBand,
    body: &[&StyledSpan],
    anchor_groups: &[BBox],
) -> Vec<f32> {
    let mut ys = vec![header.top_y + 2.0];
    let first_top = body.iter().map(|s| s.bbox.top.0).fold(0.0, f32::max);
    ys.push((header.bottom_y + first_top) * 0.5);
    for pair in anchor_groups.windows(2) {
        let next_top = pair[1].top.0;
        let prev_bottom = body
            .iter()
            .filter(|s| {
                s.bbox.top.0 > next_top + header.font_size * 0.5
                    && s.bbox.bottom.0 > next_top
                    && s.bbox.bottom.0 < pair[0].bottom.0
            })
            .map(|s| s.bbox.bottom.0)
            .fold(pair[0].bottom.0, f32::min);
        ys.push((prev_bottom + next_top) * 0.5);
    }
    ys.push(
        body.iter()
            .map(|s| s.bbox.bottom.0)
            .fold(f32::INFINITY, f32::min)
            - 2.0,
    );
    ys
}
