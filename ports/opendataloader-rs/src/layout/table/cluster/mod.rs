// SPDX-License-Identifier: MPL-2.0
// Derived in part from veraPDF-wcag-algs (https://github.com/veraPDF/veraPDF-wcag-algs),
// licensed under MPL-2.0 (see LICENSE-MPL-2.0).

use super::{
    ClusterTableCandidate, TABLE_OVERLAP_THRESHOLD, TableBordersCollection, TableRefinement,
    chart_guard, is_background_overlay_span, median_span_height, scoring::TableDetectorKind,
};
use crate::layout::{caption, filter::FilteredPage, list_labels};
use crate::model::{
    BBox, CellId, FilledRect, LineOrientation, PageIndex, StyledSpan, Table, TableCell,
    TableCellKind, VectorLine, is_pdf_whitespace,
};

mod assemble;
mod borderless;
mod borderless_special;
mod captioned;
mod columns;
mod multirow;
mod ruled_build;
mod ruled_rules;
mod shaded_header;
mod single_hrule;
mod validation;
mod vertical_rules;

use assemble::*;
use borderless::*;
use columns::*;
use ruled_build::*;
use ruled_rules::*;
use validation::*;

pub(super) use super::projection::{
    ColumnProjector, MergeTolerance, XInterval as ColInterval, is_english_prose_connector,
};
pub(super) use super::row_segment::{RowClusterConfig, RowSegmenter};
pub(super) use super::solver::{GridSolver, HeaderRowCount, UniformGridSpec};
pub(super) use borderless::looks_numeric_or_quantity_cell;
pub(crate) use borderless_special::collect_specialty_candidates as collect_borderless_specialty_candidates;
pub(crate) use captioned::{detect_captioned_dense_page_tables, detect_captioned_text_tables};
pub(super) use columns::split_span_by_wide_gaps;

pub fn detect_shaded_header_tables(
    page: PageIndex,
    spans: &[StyledSpan],
    lines: &[VectorLine],
    rects: &[FilledRect],
    used_lines: &[bool],
    existing: &TableBordersCollection,
) -> Vec<DetectedClusterTable> {
    shaded_header::detect(page, spans, lines, rects, used_lines, existing)
}

pub fn detect_vertical_rule_tables(
    page: PageIndex,
    spans: &[StyledSpan],
    lines: &[VectorLine],
    rects: &[FilledRect],
    used: &[bool],
    existing: &TableBordersCollection,
) -> Vec<DetectedClusterTable> {
    vertical_rules::detect(page, spans, lines, rects, used, existing)
}

pub fn detect_crossed_single_hrule_tables(
    page: PageIndex,
    spans: &[StyledSpan],
    lines: &[VectorLine],
    rects: &[FilledRect],
    used: &[bool],
    existing: &TableBordersCollection,
) -> Vec<DetectedClusterTable> {
    vertical_rules::detect_crossed_single_hrule_tables(page, spans, lines, rects, used, existing)
}

#[allow(clippy::too_many_arguments)]
pub fn detect_single_hrule_tables(
    page: PageIndex,
    page_box: BBox,
    spans: &[StyledSpan],
    lines: &[VectorLine],
    rects: &[FilledRect],
    used_lines: &[bool],
    existing: &TableBordersCollection,
) -> Vec<DetectedClusterTable> {
    single_hrule::detect(page, page_box, spans, lines, rects, used_lines, existing)
}

pub fn detect_compact_schema_tables(
    page: PageIndex,
    spans: &[StyledSpan],
    existing: &TableBordersCollection,
) -> Vec<DetectedClusterTable> {
    borderless_special::detect_compact(page, spans, existing)
}

pub fn detect_text_grid_tables(
    page: PageIndex,
    spans: &[StyledSpan],
    existing: &TableBordersCollection,
) -> Vec<DetectedClusterTable> {
    borderless_special::detect_text_grid(page, spans, existing)
}

const MIN_RULE_WIDTH: f32 = 80.0;
const MAX_RULE_THICKNESS: f32 = 5.0;
const RULE_EDGE_TOL: f32 = 12.0;
const RULE_OVERLAP_MIN_RATIO: f32 = 0.85;
const DOUBLE_RULE_GAP: f32 = 3.0;
const CELL_MERGE_GAP_RATIO: f32 = 1.1;
const MIN_CELL_MERGE_GAP: f32 = 7.0;
const COL_BOUNDARY_SPLIT_GAP_RATIO: f32 = 0.56;
const MIN_COL_BOUNDARY_SPLIT_GAP: f32 = 4.5;
const WIDE_SPACE_GAP_RATIO: f32 = 1.6;
const MIN_WIDE_SPACE_GAP: f32 = 12.0;
const MIN_COL_SEPARATOR_GAP: f32 = 6.0;
const MAX_RULE_EDGE_TEXT_GAP_RATIO: f32 = 3.5;
const MAX_BODY_ROW_GAP_RATIO: f32 = 4.0;
const MAX_BODY_ROW_GAP_PT: f32 = 56.0;
const MAX_BORDERLESS_ROW_GAP_RATIO: f32 = 3.0;
const MAX_WIDE_RUN_RATIO: f32 = 0.65;
const ALIGN_TOL_RATIO: f32 = 0.8;

pub(super) fn small_text_scale(font_size: f32) -> f32 {
    (font_size / 8.0).clamp(0.25, 1.0)
}

pub(super) fn cell_merge_gap(font_size: f32) -> f32 {
    (font_size * CELL_MERGE_GAP_RATIO).max(MIN_CELL_MERGE_GAP * small_text_scale(font_size))
}

#[derive(Clone, Debug)]
pub struct DetectedClusterTable {
    pub table: Table,
    pub double_rule_ys: Vec<f32>,
    pub used_line_indices: Vec<usize>,
}

#[derive(Clone, Debug)]
struct HorizontalRule {
    y: f32,
    left: f32,
    right: f32,
    is_double: bool,
    line_indices: Vec<usize>,
}

impl HorizontalRule {
    fn width(&self) -> f32 {
        (self.right - self.left).max(0.0)
    }
}

#[derive(Clone, Debug)]
struct TokenRun {
    bbox: BBox,
    font_size: f32,
    is_bold: bool,
    is_monospace: bool,
    is_italic: bool,
    is_symbol: bool,
    mono_chars: usize,
    total_chars: usize,
    text: String,
}

#[derive(Clone, Debug)]
struct RowBand {
    top_y: f32,
    bottom_y: f32,
    baseline: f32,
    font_size: f32,
    runs: Vec<TokenRun>,
    raw_tokens: Vec<TokenRun>,
}

impl RowBand {
    fn text(&self) -> String {
        self.runs
            .iter()
            .map(|r| r.text.trim())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    }
}

#[derive(Clone, Copy, Debug)]
struct GroupRowSpan {
    start_row: usize,
    row_span: usize,
    col: usize,
}

pub fn detect_horizontal_rule_tables(
    page: PageIndex,
    page_box: BBox,
    spans: &[StyledSpan],
    lines: &[VectorLine],
    used_lines: &[bool],
    existing: &TableBordersCollection,
) -> Vec<DetectedClusterTable> {
    detect_horizontal_rule_tables_with_rects(
        page,
        page_box,
        spans,
        lines,
        &[],
        used_lines,
        existing,
    )
}

pub fn detect_horizontal_rule_tables_with_rects(
    page: PageIndex,
    page_box: BBox,
    spans: &[StyledSpan],
    lines: &[VectorLine],
    rects: &[FilledRect],
    used_lines: &[bool],
    existing: &TableBordersCollection,
) -> Vec<DetectedClusterTable> {
    let rules = collect_candidate_horizontal_rules(lines, used_lines, existing);
    if rules.len() < 2 || spans.is_empty() {
        return Vec::new();
    }
    let split_spans = expand_spans_by_wide_gaps(spans, existing);
    if split_spans.is_empty() {
        return Vec::new();
    }
    let mut groups = group_aligned_full_rules(&rules);
    groups.sort_by(|a, b| {
        let wa = a.iter().map(HorizontalRule::width).fold(0.0_f32, f32::max);
        let wb = b.iter().map(HorizontalRule::width).fold(0.0_f32, f32::max);
        wb.total_cmp(&wa)
    });
    let mut detected = Vec::new();
    let page_width = page_box.width().0.max(595.0);

    for group in groups {
        let segments = partition_rule_group(&group, &rules, &split_spans);
        for seg in segments {
            let sub_rules = collect_sub_rules(&rules, &seg.rules);
            if let Some(table) = build_ruled_table_from_segment(
                page,
                page_width,
                &seg,
                &sub_rules,
                &rules,
                &split_spans,
                rects,
            ) && !overlaps_existing_or_detected(table.table.bbox, existing, &detected)
            {
                detected.push(table);
            }
        }
        for rules in group.windows(3) {
            if let Some(table) = build_single_column_ruled_table(page, rules, &split_spans)
                && !overlaps_existing_or_detected(table.table.bbox, existing, &detected)
            {
                detected.push(table);
            }
        }
    }
    detected
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BorderlessPrecision {
    /// Conservative mode enabled by default: requires strong quantitative or
    /// shaded-row tabular evidence and rejects ToCs, callout sidebars, and lists.
    HighPrecision,
    /// Broad cluster mode (`TableMethod::Cluster`): allows unshaded pure-text
    /// borderless tables while still rejecting ToCs and multi-column prose.
    Broad,
}

pub fn detect_cluster_tables(
    page: PageIndex,
    page_box: BBox,
    spans: &[StyledSpan],
    existing: &TableBordersCollection,
) -> Vec<DetectedClusterTable> {
    detect_cluster_tables_with_precision(
        page,
        page_box,
        spans,
        &[],
        existing,
        BorderlessPrecision::Broad,
    )
}

pub fn detect_cluster_tables_with_rects(
    page: PageIndex,
    page_box: BBox,
    spans: &[StyledSpan],
    rects: &[FilledRect],
    existing: &TableBordersCollection,
) -> Vec<DetectedClusterTable> {
    detect_cluster_tables_with_precision(
        page,
        page_box,
        spans,
        rects,
        existing,
        BorderlessPrecision::Broad,
    )
}

pub(crate) struct BorderlessPageScratch {
    split_spans: Vec<StyledSpan>,
    bands: Vec<RowBand>,
    has_multi_run_rows: bool,
    has_compact_candidate: bool,
    has_bold_header_candidate: bool,
}

pub(crate) fn prepare_borderless_scratch(
    spans: &[StyledSpan],
    existing: &TableBordersCollection,
) -> Option<BorderlessPageScratch> {
    if spans.len() < 4 {
        return None;
    }
    let split_spans = expand_spans_by_wide_gaps(spans, existing);
    if split_spans.len() < 4 {
        return None;
    }
    let bands = build_row_bands(&split_spans);
    if bands.len() < 2 {
        return None;
    }
    let mut multi_run_rows = 0usize;
    let mut has_compact_candidate = false;
    let mut has_bold_header_candidate = false;
    for (idx, band) in bands.iter().enumerate() {
        if band.runs.len() >= 2 {
            multi_run_rows += 1;
        }
        if !has_compact_candidate
            && (3..=10).contains(&band.runs.len())
            && idx > 0
            && !bands[idx - 1].raw_tokens.is_empty()
            && bands[idx - 1].raw_tokens.iter().all(|t| t.is_bold)
        {
            has_compact_candidate = true;
        }
        if !has_bold_header_candidate
            && (3..=8).contains(&band.runs.len())
            && band.runs.iter().all(|r| r.is_bold)
        {
            has_bold_header_candidate = true;
        }
    }
    Some(BorderlessPageScratch {
        split_spans,
        bands,
        has_multi_run_rows: multi_run_rows >= 2,
        has_compact_candidate,
        has_bold_header_candidate,
    })
}

pub(crate) fn detect_cluster_tables_from_scratch(
    page: PageIndex,
    page_box: BBox,
    scratch: &BorderlessPageScratch,
    rects: &[FilledRect],
    existing: &TableBordersCollection,
    precision: BorderlessPrecision,
) -> Vec<DetectedClusterTable> {
    if !scratch.has_multi_run_rows {
        return Vec::new();
    }
    let blocks = segment_borderless_blocks(&scratch.bands);
    if blocks.is_empty() {
        return Vec::new();
    }
    let page_width = page_box.width().0.max(595.0);
    let mut detected = Vec::new();
    for block in blocks {
        let candidates = split_cross_column_prose_block(&block, page_width, &scratch.split_spans);
        for candidate in candidates {
            if let Some(table) = build_borderless_table_from_block(
                page,
                page_width,
                &candidate,
                &scratch.split_spans,
                rects,
                precision,
            ) && !overlaps_existing_or_detected(table.bbox, existing, &detected)
            {
                detected.push(DetectedClusterTable {
                    table,
                    double_rule_ys: Vec::new(),
                    used_line_indices: Vec::new(),
                });
            }
        }
    }
    detected
}

fn split_cross_column_prose_block(
    block: &[RowBand],
    page_width: f32,
    page_spans: &[StyledSpan],
) -> Vec<Vec<RowBand>> {
    let Some(bbox) = bands_bounding_box(block) else {
        return Vec::new();
    };
    if bbox.width().0 <= page_width * 0.68 || block.len() < 3 {
        return vec![block.to_vec()];
    }
    let cols = extract_column_intervals(block, block);
    if cols.len() < 3 {
        return vec![block.to_vec()];
    }
    let split_gap = cols
        .windows(2)
        .enumerate()
        .filter_map(|(i, w)| {
            let gap = w[1].left - w[0].right;
            let mid = 0.5 * (w[0].right + w[1].left);
            (gap >= 16.0 && mid >= page_width * 0.36 && mid <= page_width * 0.64).then_some((
                i + 1,
                mid,
                gap,
            ))
        })
        .max_by(|a, b| a.2.total_cmp(&b.2));
    let Some((split_idx, split_x, _)) = split_gap else {
        return vec![block.to_vec()];
    };
    let left_prose = side_looks_like_narrative_prose(block, &cols[..split_idx], page_width);
    let right_prose = side_looks_like_narrative_prose(block, &cols[split_idx..], page_width);
    if left_prose == right_prose {
        return vec![block.to_vec()];
    }
    let keep_right = left_prose;
    let table_cols = if keep_right {
        &cols[split_idx..]
    } else {
        &cols[..split_idx]
    };
    if table_cols.len() < 2
        || !table_cols
            .iter()
            .any(|&c| column_is_numeric_or_quantity(block, c))
    {
        return vec![block.to_vec()];
    }
    // Baseline clustering across the gutter can merge two records or separate
    // a label from its value. Rebuild rows from the original spans on this side,
    // then segment again so independent sidebar tables keep their own schemas.
    let local: Vec<_> = page_spans
        .iter()
        .filter(|s| {
            if keep_right {
                s.bbox.left.0 >= split_x
            } else {
                s.bbox.right.0 <= split_x
            }
        })
        .cloned()
        .collect();
    segment_borderless_blocks(&build_row_bands(&local))
}

fn side_looks_like_narrative_prose(
    block: &[RowBand],
    side_cols: &[ColInterval],
    page_width: f32,
) -> bool {
    let Some(first) = side_cols.first() else {
        return false;
    };
    let last = side_cols.last().unwrap();
    if last.right - first.left < page_width * 0.28 {
        return false;
    }
    let mut lines = Vec::new();
    for band in block {
        let mut text = String::new();
        for run in &band.runs {
            let cx = run.bbox.center().0.0;
            if cx >= first.left - 2.0 && cx <= last.right + 2.0 {
                if !text.is_empty() {
                    text.push(' ');
                }
                text.push_str(run.text.trim());
            }
        }
        if !text.is_empty() {
            lines.push(text);
        }
    }
    if lines.len() < 2 {
        return false;
    }
    let sentence_hits: usize = lines.iter().map(|l| count_sentence_boundaries(l)).sum();
    let hyphen_wraps = lines
        .windows(2)
        .filter(|w| {
            let t0 = w[0].trim_end();
            t0.ends_with('-')
                && t0.chars().rev().nth(1).is_some_and(char::is_alphabetic)
                && w[1]
                    .trim_start()
                    .chars()
                    .next()
                    .is_some_and(char::is_lowercase)
        })
        .count();
    let ended_sentences = lines.iter().filter(|l| l.trim_end().ends_with('.')).count();
    let long_cjk_lines = lines
        .iter()
        .filter(|line| {
            line.chars()
                .filter(|c| ('\u{4e00}'..='\u{9fff}').contains(c))
                .count()
                >= 20
        })
        .count();
    sentence_hits >= 2
        || hyphen_wraps >= 1
        || (ended_sentences >= 2 && lines.len() >= 3)
        || (long_cjk_lines >= 3 && long_cjk_lines * 2 >= lines.len())
}

trait RuledCandidateDetector {
    fn detect_candidates(
        &self,
        filtered: &FilteredPage,
        used_lines: &[bool],
        occupied: &TableBordersCollection,
        out: &mut Vec<ClusterTableCandidate>,
    );
}

struct HorizontalRuleDetector;

impl RuledCandidateDetector for HorizontalRuleDetector {
    fn detect_candidates(
        &self,
        filtered: &FilteredPage,
        used_lines: &[bool],
        occupied: &TableBordersCollection,
        out: &mut Vec<ClusterTableCandidate>,
    ) {
        let items = detect_horizontal_rule_tables_with_rects(
            filtered.page,
            filtered.page_box,
            &filtered.spans,
            &filtered.lines,
            &filtered.rects,
            used_lines,
            occupied,
        );
        for item in items {
            let detector = if item.table.col_count() == 1 {
                TableDetectorKind::SingleColumnRule
            } else {
                TableDetectorKind::HorizontalRule
            };
            out.push(ClusterTableCandidate {
                item,
                detector,
                refinement: TableRefinement::Rows,
            });
        }
    }
}

struct ShadedHeaderDetector;

impl RuledCandidateDetector for ShadedHeaderDetector {
    fn detect_candidates(
        &self,
        filtered: &FilteredPage,
        used_lines: &[bool],
        occupied: &TableBordersCollection,
        out: &mut Vec<ClusterTableCandidate>,
    ) {
        let items = detect_shaded_header_tables(
            filtered.page,
            &filtered.spans,
            &filtered.lines,
            &filtered.rects,
            used_lines,
            occupied,
        );
        for item in items {
            out.push(ClusterTableCandidate {
                item,
                detector: TableDetectorKind::ShadedHeader,
                refinement: TableRefinement::Rows,
            });
        }
    }
}

struct CrossedSingleRuleDetector;

impl RuledCandidateDetector for CrossedSingleRuleDetector {
    fn detect_candidates(
        &self,
        filtered: &FilteredPage,
        used_lines: &[bool],
        occupied: &TableBordersCollection,
        out: &mut Vec<ClusterTableCandidate>,
    ) {
        let items = detect_crossed_single_hrule_tables(
            filtered.page,
            &filtered.spans,
            &filtered.lines,
            &filtered.rects,
            used_lines,
            occupied,
        );
        for item in items {
            out.push(ClusterTableCandidate {
                item,
                detector: TableDetectorKind::CrossedSingleRule,
                refinement: TableRefinement::RowsAndColumns,
            });
        }
    }
}

struct SingleHruleDetector;

impl RuledCandidateDetector for SingleHruleDetector {
    fn detect_candidates(
        &self,
        filtered: &FilteredPage,
        used_lines: &[bool],
        occupied: &TableBordersCollection,
        out: &mut Vec<ClusterTableCandidate>,
    ) {
        let items = detect_single_hrule_tables(
            filtered.page,
            filtered.page_box,
            &filtered.spans,
            &filtered.lines,
            &filtered.rects,
            used_lines,
            occupied,
        );
        for item in items {
            out.push(ClusterTableCandidate {
                item,
                detector: TableDetectorKind::SingleHrule,
                refinement: TableRefinement::Rows,
            });
        }
    }
}

pub(crate) fn collect_ruled_and_shaded_candidates(
    filtered: &FilteredPage,
    used_lines: &[bool],
    occupied: &TableBordersCollection,
) -> Vec<ClusterTableCandidate> {
    let detectors: [&dyn RuledCandidateDetector; 4] = [
        &HorizontalRuleDetector,
        &ShadedHeaderDetector,
        &CrossedSingleRuleDetector,
        &SingleHruleDetector,
    ];
    let mut out = Vec::new();
    for detector in detectors {
        detector.detect_candidates(filtered, used_lines, occupied, &mut out);
    }
    out
}

pub fn detect_cluster_tables_with_precision(
    page: PageIndex,
    page_box: BBox,
    spans: &[StyledSpan],
    rects: &[FilledRect],
    existing: &TableBordersCollection,
    precision: BorderlessPrecision,
) -> Vec<DetectedClusterTable> {
    let Some(scratch) = prepare_borderless_scratch(spans, existing) else {
        return Vec::new();
    };
    detect_cluster_tables_from_scratch(page, page_box, &scratch, rects, existing, precision)
}
