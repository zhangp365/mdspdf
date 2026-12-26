use super::{
    TABLE_OVERLAP_THRESHOLD, TableBordersCollection, chart_guard, is_background_overlay_span,
    median_span_height,
};
use crate::layout::{caption, list_labels};
use crate::model::{
    BBox, CellId, FilledRect, LineOrientation, PageIndex, StyledSpan, Table, TableCell,
    TableCellKind, TableRow, VectorLine, is_pdf_whitespace,
};

mod compact;
mod multirow;
mod shaded_header;
mod single_column;
mod single_hrule;
mod text_grid;
mod vertical_rules;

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
    compact::detect(page, spans, existing)
}

pub fn detect_text_grid_tables(
    page: PageIndex,
    spans: &[StyledSpan],
    existing: &TableBordersCollection,
) -> Vec<DetectedClusterTable> {
    text_grid::detect(page, spans, existing)
}

const MIN_RULE_WIDTH: f32 = 80.0;
const MAX_RULE_THICKNESS: f32 = 5.0;
const RULE_EDGE_TOL: f32 = 12.0;
const RULE_OVERLAP_MIN_RATIO: f32 = 0.85;
const DOUBLE_RULE_GAP: f32 = 3.0;
const ROW_BASELINE_RATIO: f32 = 0.35;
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

#[derive(Clone, Copy, Debug)]
struct ColInterval {
    left: f32,
    right: f32,
}

impl ColInterval {
    fn width(self) -> f32 {
        (self.right - self.left).max(0.0)
    }

    fn center(self) -> f32 {
        0.5 * (self.left + self.right)
    }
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
            if let Some(table) = single_column::build(page, rules, &split_spans)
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

pub(crate) fn detect_compact_schema_tables_from_scratch(
    page: PageIndex,
    scratch: &BorderlessPageScratch,
    existing: &TableBordersCollection,
) -> Vec<DetectedClusterTable> {
    if !scratch.has_compact_candidate {
        return Vec::new();
    }
    compact::detect_from_bands(page, &scratch.bands, existing)
}

pub(crate) fn detect_text_grid_tables_from_scratch(
    page: PageIndex,
    spans: &[StyledSpan],
    scratch: &BorderlessPageScratch,
    existing: &TableBordersCollection,
) -> Vec<DetectedClusterTable> {
    if !scratch.has_bold_header_candidate {
        return Vec::new();
    }
    text_grid::detect_from_bands(page, &scratch.bands, spans, existing)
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

fn collect_candidate_horizontal_rules(
    lines: &[VectorLine],
    used_lines: &[bool],
    existing: &TableBordersCollection,
) -> Vec<HorizontalRule> {
    let mut raw: Vec<HorizontalRule> = Vec::new();
    for (idx, vl) in lines.iter().enumerate() {
        if used_lines.get(idx).copied().unwrap_or(false)
            || vl.orientation != LineOrientation::Horizontal
            || vl.thickness.0 > MAX_RULE_THICKNESS
        {
            continue;
        }
        let bbox = vl.bbox();
        if bbox.width().0 < 24.0 || overlaps_collection(bbox, existing) {
            continue;
        }
        raw.push(HorizontalRule {
            y: bbox.center().1.0,
            left: bbox.left.0,
            right: bbox.right.0,
            is_double: false,
            line_indices: vec![idx],
        });
    }
    merge_collinear_and_double_rules(raw)
}

fn merge_collinear_and_double_rules(mut rules: Vec<HorizontalRule>) -> Vec<HorizontalRule> {
    rules.sort_by(|a, b| b.y.total_cmp(&a.y).then_with(|| a.left.total_cmp(&b.left)));
    let mut merged: Vec<HorizontalRule> = Vec::new();
    for rule in rules {
        if let Some(target) = merged.iter_mut().rev().find(|prev| {
            (prev.y - rule.y).abs() <= 1.2
                && rule.left <= prev.right + 4.0
                && prev.left <= rule.right + 4.0
        }) {
            target.left = target.left.min(rule.left);
            target.right = target.right.max(rule.right);
            target.line_indices.extend(rule.line_indices);
            continue;
        }
        merged.push(rule);
    }
    let mut collapsed: Vec<HorizontalRule> = Vec::with_capacity(merged.len());
    for rule in merged {
        if let Some(prev) = collapsed.iter_mut().rev().find(|prev| {
            (prev.y - rule.y).abs() <= DOUBLE_RULE_GAP && rules_horizontally_aligned(prev, &rule)
        }) {
            prev.y = 0.5 * (prev.y + rule.y);
            prev.left = prev.left.min(rule.left);
            prev.right = prev.right.max(rule.right);
            prev.is_double = true;
            prev.line_indices.extend(rule.line_indices);
            continue;
        }
        collapsed.push(rule);
    }
    collapsed
}

fn rules_horizontally_aligned(a: &HorizontalRule, b: &HorizontalRule) -> bool {
    let overlap = (a.right.min(b.right) - a.left.max(b.left)).max(0.0);
    let max_w = a.width().max(b.width());
    if max_w <= 0.0 {
        return false;
    }
    (a.left - b.left).abs() <= RULE_EDGE_TOL
        && (a.right - b.right).abs() <= RULE_EDGE_TOL
        && overlap / max_w >= RULE_OVERLAP_MIN_RATIO
}

fn group_aligned_full_rules(rules: &[HorizontalRule]) -> Vec<Vec<HorizontalRule>> {
    let full: Vec<&HorizontalRule> = rules
        .iter()
        .filter(|r| r.width() >= MIN_RULE_WIDTH)
        .collect();
    let mut groups: Vec<Vec<HorizontalRule>> = Vec::new();
    for rule in full {
        if let Some(group) = groups
            .iter_mut()
            .find(|g| rules_horizontally_aligned(&g[0], rule))
        {
            group.push(rule.clone());
        } else {
            groups.push(vec![rule.clone()]);
        }
    }
    for group in &mut groups {
        group.sort_by(|a, b| b.y.total_cmp(&a.y));
    }
    groups.retain(|g| g.len() >= 2);
    insert_collinear_cmidrule_dividers(&mut groups, rules);
    groups
}

fn insert_collinear_cmidrule_dividers(
    groups: &mut [Vec<HorizontalRule>],
    all_rules: &[HorizontalRule],
) {
    for group in groups.iter_mut() {
        let (Some(top), Some(bot)) = (group.first(), group.last()) else {
            continue;
        };
        let (top_y, bot_y) = (top.y, bot.y);
        let g_left = group.iter().map(|r| r.left).fold(f32::INFINITY, f32::min);
        let g_right = group
            .iter()
            .map(|r| r.right)
            .fold(f32::NEG_INFINITY, f32::max);
        let mut subs: Vec<&HorizontalRule> = all_rules
            .iter()
            .filter(|r| {
                r.y < top_y - 1.5
                    && r.y > bot_y + 1.5
                    && r.left >= g_left - 4.0
                    && r.right <= g_right + 4.0
                    && !group.iter().any(|g| (g.y - r.y).abs() <= 1.5)
            })
            .collect();
        if subs.len() < 2 {
            continue;
        }
        subs.sort_by(|a, b| b.y.total_cmp(&a.y).then_with(|| a.left.total_cmp(&b.left)));
        let mut y_clusters: Vec<Vec<&HorizontalRule>> = Vec::new();
        for s in subs {
            if let Some(last) = y_clusters.last_mut()
                && (last[0].y - s.y).abs() <= 1.2
            {
                last.push(s);
            } else {
                y_clusters.push(vec![s]);
            }
        }
        let mut added = false;
        for cluster in y_clusters {
            if let Some(merged) = try_merge_cmidrule_cluster(cluster, g_left, g_right) {
                group.push(merged);
                added = true;
            }
        }
        if added {
            group.sort_by(|a, b| b.y.total_cmp(&a.y));
        }
    }
}

fn try_merge_cmidrule_cluster(
    mut cluster: Vec<&HorizontalRule>,
    g_left: f32,
    g_right: f32,
) -> Option<HorizontalRule> {
    if cluster.len() < 2 {
        return None;
    }
    cluster.sort_by(|a, b| a.left.total_cmp(&b.left));
    if cluster[0].left > g_left + 4.0 {
        return None;
    }
    let mut running_right = cluster[0].right;
    for seg in cluster.iter().skip(1) {
        if seg.left - running_right > 7.0 {
            return None;
        }
        running_right = running_right.max(seg.right);
    }
    if running_right < g_right - 4.0 {
        return None;
    }
    let avg_y = cluster.iter().map(|r| r.y).sum::<f32>() / cluster.len() as f32;
    let line_indices = cluster
        .iter()
        .flat_map(|r| r.line_indices.iter().copied())
        .collect();
    Some(HorizontalRule {
        y: avg_y,
        left: cluster[0].left,
        right: running_right,
        is_double: false,
        line_indices,
    })
}

struct RuleSegment {
    rules: Vec<HorizontalRule>,
    shared_top: bool,
    shared_bottom: bool,
}

fn partition_rule_group(
    group: &[HorizontalRule],
    all_rules: &[HorizontalRule],
    spans: &[StyledSpan],
) -> Vec<RuleSegment> {
    let mut segments: Vec<RuleSegment> = Vec::new();
    let mut current: Vec<HorizontalRule> = vec![group[0].clone()];
    let mut shared_top = false;
    for pair in group.windows(2) {
        let upper = &pair[0];
        let lower = &pair[1];
        if should_split_between_rules(upper, lower, spans) {
            if current.len() >= 2 {
                segments.push(RuleSegment {
                    rules: current,
                    shared_top,
                    shared_bottom: false,
                });
            }
            current = vec![lower.clone()];
            shared_top = false;
        } else if is_shared_subtable_boundary(&current, upper, lower, all_rules) {
            segments.push(RuleSegment {
                rules: current,
                shared_top,
                shared_bottom: true,
            });
            current = vec![upper.clone(), lower.clone()];
            shared_top = true;
        } else {
            current.push(lower.clone());
        }
    }
    if current.len() >= 2 {
        segments.push(RuleSegment {
            rules: current,
            shared_top,
            shared_bottom: false,
        });
    }
    segments
}

fn is_shared_subtable_boundary(
    current: &[HorizontalRule],
    upper: &HorizontalRule,
    lower: &HorizontalRule,
    all_rules: &[HorizontalRule],
) -> bool {
    if current.len() < 3 {
        return false;
    }
    let prev_gap = current[current.len() - 2].y - upper.y;
    let next_gap = upper.y - lower.y;
    if prev_gap < 30.0 || !(10.0..=52.0).contains(&next_gap) {
        return false;
    }
    let left = upper.left.min(lower.left);
    let right = upper.right.max(lower.right);
    let width = (right - left).max(1.0);
    let cmidrule_count = all_rules
        .iter()
        .filter(|r| {
            r.y < upper.y - 1.5
                && r.y > lower.y + 1.5
                && r.left >= left - 4.0
                && r.right <= right + 4.0
                && r.width() < width * 0.85
        })
        .count();
    cmidrule_count >= 2
}

fn should_split_between_rules(
    upper: &HorizontalRule,
    lower: &HorizontalRule,
    spans: &[StyledSpan],
) -> bool {
    let gap_y = upper.y - lower.y;
    if gap_y <= 2.0 {
        return false;
    }
    let left = upper.left.min(lower.left) - 4.0;
    let right = upper.right.max(lower.right) + 4.0;
    let between: Vec<StyledSpan> = spans
        .iter()
        .filter(|s| {
            let (cx, cy) = s.bbox.center();
            cy.0 < upper.y - 0.5 && cy.0 > lower.y + 0.5 && cx.0 >= left && cx.0 <= right
        })
        .cloned()
        .collect();
    if between.is_empty() {
        return gap_y > 15.0;
    }
    let raw_bands = build_row_bands(&between);
    let rule_w = (right - left).max(1.0);
    if looks_like_inter_table_prose(&raw_bands, upper, lower, rule_w) {
        return true;
    }
    let refined = resegment_block_by_aligned_gutters(&raw_bands);
    let bands = refined.as_deref().unwrap_or(&raw_bands);
    if has_caption_or_wide_single_run(bands, upper, lower, rule_w)
        || is_single_non_banner_prose(bands, upper, lower, rule_w)
        || is_sparse_non_header_block(bands, gap_y, rule_w)
    {
        return true;
    }
    if let (Some(first), Some(last)) = (bands.first(), bands.last()) {
        let max_edge_gap = (first.font_size * MAX_RULE_EDGE_TEXT_GAP_RATIO).max(36.0);
        if upper.y - first.top_y > max_edge_gap || last.bottom_y - lower.y > max_edge_gap {
            return true;
        }
    }
    has_excessive_vertical_gap(bands, MAX_BODY_ROW_GAP_RATIO, MAX_BODY_ROW_GAP_PT)
}

fn has_caption_or_wide_single_run(
    bands: &[RowBand],
    upper: &HorizontalRule,
    lower: &HorizontalRule,
    rule_w: f32,
) -> bool {
    bands.iter().any(|band| {
        let text = band.text();
        let caption_like_layout = band.runs.len() == 1
            || band_max_raw_token_gap(band) <= (band.font_size * 1.6).max(14.0);
        (caption_like_layout && caption::is_caption_or_note_text(text.trim()))
            || (band.runs.len() == 1
                && band.runs[0].bbox.width().0 > rule_w * 0.72
                && !band.runs[0].is_bold
                && !(bands.len() == 1
                    && (single_band_looks_like_compact_header(band, rule_w)
                        || is_tight_table_section_banner(band, upper, lower, rule_w))))
    })
}

fn is_single_non_banner_prose(
    bands: &[RowBand],
    upper: &HorizontalRule,
    lower: &HorizontalRule,
    rule_w: f32,
) -> bool {
    bands.len() == 1
        && bands[0].runs.len() == 1
        && is_left_aligned_non_banner(&bands[0].runs[0], upper.left, upper.right)
        && !single_band_looks_like_compact_header(&bands[0], rule_w)
        && !is_tight_table_section_banner(&bands[0], upper, lower, rule_w)
}

fn is_tight_table_section_banner(
    band: &RowBand,
    upper: &HorizontalRule,
    lower: &HorizontalRule,
    rule_w: f32,
) -> bool {
    let fs = band.font_size.max(6.0);
    let top_pad = (upper.y - band.top_y).max(0.0);
    let bot_pad = (band.bottom_y - lower.y).max(0.0);
    let gap_y = (upper.y - lower.y).max(0.0);
    if top_pad > (fs * 1.45).max(13.0)
        || bot_pad > (fs * 1.45).max(13.0)
        || gap_y > (fs * 3.4).max(34.0)
    {
        return false;
    }
    let text = band.text();
    let trimmed = text.trim();
    if trimmed.is_empty()
        || caption::is_caption_or_note_text(trimmed)
        || trimmed.ends_with(['.', '?', '!', '。', ';'])
        || count_sentence_boundaries(trimmed) > 0
        || looks_like_numbered_section_heading(trimmed)
    {
        return false;
    }
    let words = trimmed.split_whitespace().count();
    let width_ok = band.runs[0].bbox.width().0 <= rule_w * 0.72
        || band.runs[0].is_bold
        || band.runs[0].is_italic;
    (1..=8).contains(&words) && width_ok
}

fn looks_like_numbered_section_heading(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    if lower.starts_with("section ")
        || lower.starts_with("appendix ")
        || lower.starts_with("chapter ")
    {
        return true;
    }
    let cn_section = text.starts_with(['一', '二', '三', '四', '五', '六', '七', '八', '九', '十'])
        && text
            .chars()
            .nth(1)
            .is_some_and(|c| matches!(c, '、' | '.' | '．'));
    if cn_section {
        return true;
    }
    let Some(first) = text.split_whitespace().next() else {
        return false;
    };
    let stripped = first.trim_end_matches('.');
    !stripped.is_empty()
        && stripped.chars().all(|c| c.is_ascii_digit() || c == '.')
        && first.contains('.')
        && text.split_whitespace().count() >= 2
}

fn is_sparse_non_header_block(bands: &[RowBand], gap_y: f32, rule_w: f32) -> bool {
    if bands.len() < 3 {
        return false;
    }
    let multi_run = bands.iter().filter(|b| b.runs.len() >= 2).count();
    let blank_form = bands[0].runs.len() >= 2
        && bands[0].runs.iter().all(|r| r.is_bold)
        && bands[1..]
            .iter()
            .all(|b| b.runs.len() == 1 && b.runs[0].bbox.width().0 < rule_w * 0.4);
    multi_run * 3 < bands.len()
        && !blank_form
        && !looks_like_compact_multilevel_header(bands, gap_y, rule_w)
}

fn is_left_aligned_non_banner(run: &TokenRun, rule_left: f32, rule_right: f32) -> bool {
    let rule_w = (rule_right - rule_left).max(1.0);
    let rule_center = 0.5 * (rule_left + rule_right);
    let run_center = run.bbox.center().0.0;
    let is_centered = (run_center - rule_center).abs() <= rule_w * 0.12;
    let is_left_anchored = (run.bbox.left.0 - rule_left).abs() <= rule_w * 0.15;
    is_left_anchored && !is_centered
}

fn looks_like_inter_table_prose(
    bands: &[RowBand],
    upper: &HorizontalRule,
    lower: &HorizontalRule,
    rule_w: f32,
) -> bool {
    if bands.is_empty() {
        return false;
    }
    let rule_left = upper.left.min(lower.left);
    if has_multi_column_narrative_prose(bands, rule_left, rule_w) {
        return true;
    }
    if bands_have_clear_two_col_table_gutter(bands, rule_left, rule_w) {
        return false;
    }
    if bands.iter().any(|b| band_has_hard_prose_line(b, rule_w))
        || has_hyphen_wrapped_prose(bands, rule_w)
    {
        return true;
    }
    let has_tabular_numeric_row = bands.iter().any(|b| {
        b.runs
            .iter()
            .filter(|r| looks_numeric_or_quantity_cell(r.text.trim()))
            .count()
            >= 2
    });
    if has_tabular_numeric_row {
        return false;
    }
    if has_indented_prose_paragraph(bands, rule_left, rule_w) {
        return true;
    }
    let mut sentence_breaks = 0usize;
    let mut sentence_ending_lines = 0usize;
    let mut wide_non_bold = 0usize;
    for band in bands {
        let max_word_gap = (band.font_size * 0.88).max(7.0);
        if band.runs.iter().all(|r| r.is_bold)
            || band_span_width(band) <= rule_w * 0.55
            || band_max_raw_token_gap(band) > max_word_gap
        {
            continue;
        }
        let text = band.text();
        let trimmed = text.trim();
        wide_non_bold += 1;
        sentence_breaks += count_sentence_boundaries(trimmed);
        if trimmed.ends_with(['.', '?', '!', '。']) && trimmed.split_whitespace().count() >= 5 {
            sentence_ending_lines += 1;
        }
    }
    (sentence_breaks >= 2 && wide_non_bold >= 1) || sentence_ending_lines >= 2
}

struct SideProseMetrics {
    non_empty_lines: usize,
    prose_lines: usize,
    max_consecutive_prose: usize,
    sentence_breaks: usize,
    multi_run_lines: usize,
}

fn has_multi_column_narrative_prose(bands: &[RowBand], rule_left: f32, rule_w: f32) -> bool {
    if bands.len() < 6 || rule_w < 300.0 {
        return false;
    }
    let Some(split_x) = find_dominant_vertical_split(bands, rule_left, rule_w) else {
        return false;
    };
    let left_m = measure_side_prose(bands, rule_left, split_x);
    let right_m = measure_side_prose(bands, split_x, rule_left + rule_w);
    let both_prose = left_m.prose_lines >= 3
        && right_m.prose_lines >= 3
        && left_m.max_consecutive_prose >= 2
        && right_m.max_consecutive_prose >= 2
        && left_m.sentence_breaks + right_m.sentence_breaks >= 3;
    if both_prose {
        return true;
    }
    let total = bands.len();
    let one_side_with_sidebar = |prose: &SideProseMetrics, other: &SideProseMetrics| {
        prose.prose_lines >= 6
            && prose.max_consecutive_prose >= 4
            && prose.prose_lines * 100 >= prose.non_empty_lines.max(1) * 35
            && (other.multi_run_lines >= 3 || other.non_empty_lines * 100 <= total * 55)
    };
    one_side_with_sidebar(&right_m, &left_m) || one_side_with_sidebar(&left_m, &right_m)
}

fn find_dominant_vertical_split(bands: &[RowBand], rule_left: f32, rule_w: f32) -> Option<f32> {
    let min_x = rule_left + rule_w * 0.24;
    let max_x = rule_left + rule_w * 0.76;
    let mut best: Option<(f32, usize, f32)> = None;
    let steps = 26usize;
    for i in 0..=steps {
        let x = min_x + (max_x - min_x) * (i as f32 / steps as f32);
        let mut crossings = 0usize;
        let mut min_clear_gap = f32::INFINITY;
        let mut both_sides = 0usize;
        for band in bands {
            if band
                .raw_tokens
                .iter()
                .any(|t| t.bbox.left.0 < x - 1.0 && t.bbox.right.0 > x + 1.0)
            {
                crossings += 1;
                continue;
            }
            let l_max = band
                .raw_tokens
                .iter()
                .filter(|t| t.bbox.right.0 <= x + 1.0)
                .map(|t| t.bbox.right.0)
                .fold(f32::NEG_INFINITY, f32::max);
            let r_min = band
                .raw_tokens
                .iter()
                .filter(|t| t.bbox.left.0 >= x - 1.0)
                .map(|t| t.bbox.left.0)
                .fold(f32::INFINITY, f32::min);
            if l_max.is_finite() && r_min.is_finite() {
                both_sides += 1;
                min_clear_gap = min_clear_gap.min(r_min - l_max);
            }
        }
        if crossings * 100 > bands.len() * 15 || both_sides < 3 || min_clear_gap < 10.0 {
            continue;
        }
        if best.is_none_or(|(_, bc, bg)| crossings < bc || (crossings == bc && min_clear_gap > bg))
        {
            best = Some((x, crossings, min_clear_gap));
        }
    }
    best.map(|(x, _, _)| x)
}

fn measure_side_prose(bands: &[RowBand], x_min: f32, x_max: f32) -> SideProseMetrics {
    let side_w = (x_max - x_min).max(1.0);
    let mut metrics = SideProseMetrics {
        non_empty_lines: 0,
        prose_lines: 0,
        max_consecutive_prose: 0,
        sentence_breaks: 0,
        multi_run_lines: 0,
    };
    let mut streak = 0usize;
    for band in bands {
        let toks: Vec<&TokenRun> = band
            .raw_tokens
            .iter()
            .filter(|t| {
                let cx = t.bbox.center().0.0;
                cx >= x_min && cx <= x_max
            })
            .collect();
        if toks.is_empty() {
            continue;
        }
        metrics.non_empty_lines += 1;
        let run_count = band
            .runs
            .iter()
            .filter(|r| {
                let cx = r.bbox.center().0.0;
                cx >= x_min && cx <= x_max
            })
            .count();
        if run_count >= 2 {
            metrics.multi_run_lines += 1;
        }
        let is_prose = side_tokens_look_like_prose(&toks, band.font_size, side_w);
        if is_prose {
            metrics.prose_lines += 1;
            streak += 1;
            metrics.max_consecutive_prose = metrics.max_consecutive_prose.max(streak);
            let joined = join_side_tokens(&toks);
            metrics.sentence_breaks +=
                count_sentence_boundaries(&joined) + usize::from(joined.contains(['。', '；']));
        } else {
            streak = 0;
        }
    }
    metrics
}

fn side_tokens_look_like_prose(toks: &[&TokenRun], font_size: f32, side_w: f32) -> bool {
    if toks.iter().all(|t| t.is_bold) {
        return false;
    }
    let left = toks
        .iter()
        .map(|t| t.bbox.left.0)
        .fold(f32::INFINITY, f32::min);
    let right = toks
        .iter()
        .map(|t| t.bbox.right.0)
        .fold(f32::NEG_INFINITY, f32::max);
    if right - left < side_w * 0.55 {
        return false;
    }
    let max_gap = toks
        .windows(2)
        .map(|w| (w[1].bbox.left.0 - w[0].bbox.right.0).max(0.0))
        .fold(0.0_f32, f32::max);
    if max_gap > (font_size * 1.45).max(13.0) {
        return false;
    }
    let joined = join_side_tokens(toks);
    let cjk = joined
        .chars()
        .filter(|c| ('\u{4e00}'..='\u{9fff}').contains(c))
        .count();
    let has_cjk_punct = joined.contains(['。', '，', '；', '：']);
    if cjk >= 22 || (cjk >= 15 && has_cjk_punct) {
        return true;
    }
    let words = joined.split_whitespace().count();
    let trimmed = joined.trim_end();
    let has_en_prose = count_sentence_boundaries(trimmed) >= 1
        || trimmed.ends_with(['.', ',', ';', '-'])
        || joined.contains(", ");
    words >= 6 && has_en_prose
}

fn join_side_tokens(toks: &[&TokenRun]) -> String {
    let mut out = String::new();
    for tok in toks {
        let t = tok.text.trim();
        if t.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(t);
    }
    out
}

fn bands_have_clear_two_col_table_gutter(bands: &[RowBand], rule_left: f32, rule_w: f32) -> bool {
    if bands.len() < 4 || rule_w < 80.0 {
        return false;
    }
    let mut intervals: Vec<(f32, f32)> = bands
        .iter()
        .flat_map(|b| b.raw_tokens.iter().map(|t| (t.bbox.left.0, t.bbox.right.0)))
        .collect();
    if intervals.len() < 6 {
        return false;
    }
    intervals.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
    let mut merged: Vec<(f32, f32)> = Vec::new();
    for (left, right) in intervals {
        if let Some(last) = merged.last_mut()
            && left <= last.1
        {
            last.1 = last.1.max(right);
        } else {
            merged.push((left, right));
        }
    }
    let mut sizes: Vec<f32> = bands.iter().map(|b| b.font_size.max(4.0)).collect();
    sizes.sort_by(f32::total_cmp);
    let min_gap = (sizes[sizes.len() / 2] * 0.75).max(7.5);
    for pair in merged.windows(2) {
        let gap_l = pair[0].1;
        let gap_r = pair[1].0;
        let mid = 0.5 * (gap_l + gap_r);
        if gap_r - gap_l < min_gap || mid < rule_left + 14.0 || mid > rule_left + rule_w * 0.52 {
            continue;
        }
        if is_valid_two_col_glossary_gutter(bands, mid, rule_w) {
            return true;
        }
    }
    false
}

fn is_valid_two_col_glossary_gutter(bands: &[RowBand], mid: f32, rule_w: f32) -> bool {
    let mut both_sides = 0usize;
    let mut right_lefts: Vec<f32> = Vec::new();
    let mut left_chars_total = 0usize;
    let mut left_count = 0usize;
    for band in bands {
        let l_tokens: Vec<&TokenRun> = band
            .raw_tokens
            .iter()
            .filter(|t| t.bbox.right.0 <= mid)
            .collect();
        let r_min = band
            .raw_tokens
            .iter()
            .filter(|t| t.bbox.left.0 >= mid)
            .map(|t| t.bbox.left.0)
            .fold(f32::INFINITY, f32::min);
        if r_min.is_finite() {
            right_lefts.push(r_min);
        }
        if !l_tokens.is_empty() {
            let l_min = l_tokens
                .iter()
                .map(|t| t.bbox.left.0)
                .fold(f32::INFINITY, f32::min);
            let l_max = l_tokens
                .iter()
                .map(|t| t.bbox.right.0)
                .fold(f32::NEG_INFINITY, f32::max);
            if l_max - l_min > rule_w * 0.40 {
                return false;
            }
            let chars: usize = l_tokens
                .iter()
                .map(|t| t.text.chars().filter(|&c| !is_pdf_whitespace(c)).count())
                .sum();
            left_chars_total += chars;
            left_count += 1;
            if r_min.is_finite() {
                both_sides += 1;
            }
        }
    }
    both_sides >= 3
        && right_lefts.len() >= 4
        && right_lefts.len() * 10 >= bands.len() * 8
        && best_alignment_ratio(&right_lefts, 3.0) >= 0.85
        && left_count > 0
        && (left_chars_total as f32 / left_count as f32) <= 18.0
}

fn band_has_hard_prose_line(band: &RowBand, rule_w: f32) -> bool {
    if band.runs.is_empty() || band.runs.iter().all(|r| r.is_bold) {
        return false;
    }
    if band_span_width(band) <= rule_w * 0.58 {
        return false;
    }
    if band_max_raw_token_gap(band) > (band.font_size * 1.45).max(13.0) {
        return false;
    }
    let text = band.text();
    count_sentence_boundaries(&text) >= 1 && text.split_whitespace().count() >= 4
}

fn has_hyphen_wrapped_prose(bands: &[RowBand], rule_w: f32) -> bool {
    bands.windows(2).any(|w| {
        if w[0].runs.iter().all(|r| r.is_bold) {
            return false;
        }
        let t0 = w[0].text();
        let t1 = w[1].text();
        let trimmed0 = t0.trim_end();
        let ends_hyphen = trimmed0.ends_with('-')
            && trimmed0
                .chars()
                .rev()
                .nth(1)
                .is_some_and(char::is_alphabetic);
        let starts_lower = t1
            .trim_start()
            .chars()
            .next()
            .is_some_and(char::is_lowercase);
        ends_hyphen
            && starts_lower
            && band_max_raw_token_gap(&w[0]) <= (w[0].font_size * 1.25).max(11.0)
            && band_span_width(&w[0]) > rule_w * 0.55
    })
}

fn has_indented_prose_paragraph(bands: &[RowBand], rule_left: f32, rule_w: f32) -> bool {
    if bands.len() < 2 || bands.iter().any(|b| b.runs.iter().all(|r| r.is_bold)) {
        return false;
    }
    let first_left = band_min_left(&bands[0]);
    let second_left = band_min_left(&bands[1]);
    let indent = first_left - second_left;
    let max_indent = (bands[0].font_size * 3.2).max(28.0);
    let max_gap0 = (bands[0].font_size * 1.25).max(11.0);
    let max_gap1 = (bands[1].font_size * 1.25).max(11.0);
    let has_sentence_punct = bands[..2].iter().any(|b| {
        let t = b.text();
        let trimmed = t.trim();
        count_sentence_boundaries(trimmed) >= 1 || trimmed.ends_with(['.', '?', '!', '。'])
    });
    indent > 6.0
        && indent <= max_indent
        && second_left <= rule_left + 12.0
        && band_max_raw_token_gap(&bands[0]) <= max_gap0
        && band_max_raw_token_gap(&bands[1]) <= max_gap1
        && band_span_width(&bands[0]) > rule_w * 0.55
        && band_span_width(&bands[1]) > rule_w * 0.55
        && has_sentence_punct
}

fn band_max_raw_token_gap(band: &RowBand) -> f32 {
    band.raw_tokens
        .windows(2)
        .map(|w| (w[1].bbox.left.0 - w[0].bbox.right.0).max(0.0))
        .fold(0.0_f32, f32::max)
}

fn band_min_left(band: &RowBand) -> f32 {
    band.runs
        .iter()
        .map(|r| r.bbox.left.0)
        .fold(f32::INFINITY, f32::min)
}

fn band_span_width(band: &RowBand) -> f32 {
    let left = band_min_left(band);
    let right = band
        .runs
        .iter()
        .map(|r| r.bbox.right.0)
        .fold(f32::NEG_INFINITY, f32::max);
    if left.is_finite() && right.is_finite() {
        (right - left).max(0.0)
    } else {
        0.0
    }
}

fn count_sentence_boundaries(text: &str) -> usize {
    let chars: Vec<char> = text.chars().collect();
    let mut count = 0usize;
    for i in 0..chars.len() {
        if chars[i] == '。' {
            count += 1;
            continue;
        }
        if matches!(chars[i], '.' | '?' | '!')
            && i >= 2
            && chars[i - 1].is_ascii_lowercase()
            && i + 2 < chars.len()
            && chars[i + 1] == ' '
            && chars[i + 2].is_ascii_uppercase()
        {
            count += 1;
        }
    }
    count
}

fn single_band_looks_like_compact_header(band: &RowBand, rule_w: f32) -> bool {
    let text = band.text();
    let trimmed = text.trim();
    if band.raw_tokens.len() < 2
        || count_sentence_boundaries(trimmed) > 0
        || trimmed.ends_with(['.', '?', '!', '。'])
    {
        return false;
    }
    let span_w = band_span_width(band);
    if span_w < rule_w * 0.65 {
        return false;
    }
    if band.raw_tokens.len() >= 3 {
        let separated = band
            .raw_tokens
            .windows(2)
            .filter(|w| w[1].bbox.left.0 - w[0].bbox.right.0 >= band.font_size * 0.45)
            .count();
        return separated >= 2;
    }
    let gap = band.raw_tokens[1].bbox.left.0 - band.raw_tokens[0].bbox.right.0;
    gap >= band.font_size * 0.80
        && band.raw_tokens[0].text.split_whitespace().count() <= 3
        && band.raw_tokens[1].text.split_whitespace().count() <= 3
}

fn looks_like_compact_multilevel_header(bands: &[RowBand], gap_y: f32, rule_w: f32) -> bool {
    if bands.len() > 4 {
        return false;
    }
    let fs = bands.first().map_or(10.0, |b| b.font_size).max(6.0);
    if gap_y > fs * 5.2 {
        return false;
    }
    if bands
        .iter()
        .any(|b| count_sentence_boundaries(&b.text()) > 0)
    {
        return false;
    }
    let has_multi_token_band = bands.iter().any(|b| {
        b.raw_tokens.len() >= 3
            && b.raw_tokens
                .windows(2)
                .filter(|w| w[1].bbox.left.0 - w[0].bbox.right.0 >= fs * 0.45)
                .count()
                >= 2
    });
    let distinct_x_zones = bands
        .windows(2)
        .any(|w| (band_min_left(&w[0]) - band_min_left(&w[1])).abs() >= rule_w * 0.25);
    has_multi_token_band && distinct_x_zones
}

fn collect_sub_rules(
    all_rules: &[HorizontalRule],
    segment: &[HorizontalRule],
) -> Vec<HorizontalRule> {
    let top_y = segment.first().map_or(0.0, |r| r.y);
    let bot_y = segment.last().map_or(0.0, |r| r.y);
    let left = segment.iter().map(|r| r.left).fold(f32::INFINITY, f32::min);
    let right = segment
        .iter()
        .map(|r| r.right)
        .fold(f32::NEG_INFINITY, f32::max);
    let full_w = (right - left).max(1.0);
    all_rules
        .iter()
        .filter(|r| {
            r.y < top_y - 1.5
                && r.y > bot_y + 1.5
                && r.left >= left - RULE_EDGE_TOL
                && r.right <= right + RULE_EDGE_TOL
                && r.width() < full_w * RULE_OVERLAP_MIN_RATIO
        })
        .cloned()
        .collect()
}

struct SegmentInitialBands {
    bands: Vec<RowBand>,
    table_bounds: BBox,
    header_divider_y: Option<f32>,
    effective_segment: Vec<HorizontalRule>,
}

#[allow(clippy::too_many_arguments)]
fn build_ruled_table_from_segment(
    page: PageIndex,
    page_width: f32,
    seg: &RuleSegment,
    sub_rules: &[HorizontalRule],
    all_rules: &[HorizontalRule],
    spans: &[StyledSpan],
    rects: &[FilledRect],
) -> Option<DetectedClusterTable> {
    let SegmentInitialBands {
        bands,
        table_bounds,
        mut header_divider_y,
        effective_segment,
    } = collect_segment_initial_bands(seg, all_rules, spans, rects)?;
    let mut raw_header_rows = count_header_bands(&bands, header_divider_y);
    if raw_header_rows >= 2
        && raw_header_rows + 1 == bands.len()
        && bands.last().is_some_and(|b| b.runs.len() == 1)
    {
        header_divider_y = None;
        raw_header_rows = 1;
    }
    let body_start = raw_header_rows.min(bands.len() - 1);
    let initial_cols = extract_column_intervals(&bands[body_start..], &bands);
    let bands = refine_ruled_segment_bands(bands, body_start, &initial_cols);
    let cols = extract_ruled_columns(&bands, raw_header_rows, sub_rules)?;

    let (grouped_bands, row_ys, header_rows, group_spans) = group_segment_bands(
        &effective_segment,
        sub_rules,
        bands,
        &cols,
        header_divider_y,
        rects,
    );
    if grouped_bands.len() < 2
        || !passes_table_guardrails(&grouped_bands, &cols, page_width, true)
        || looks_like_chart_candidate(table_bounds, &grouped_bands, &cols, spans, rects)
    {
        return None;
    }
    let table = build_table_from_bands(
        page,
        &grouped_bands,
        &cols,
        Some((table_bounds, &row_ys, header_divider_y)),
        header_rows,
        sub_rules,
        &group_spans,
        true,
    )?;
    let divider_y = header_divider_y.map(|y| {
        table
            .y_coords
            .get(header_rows)
            .copied()
            .filter(|&bottom| bottom <= y && y <= table.bbox.top.0)
            .unwrap_or(y)
    });
    let (double_rule_ys, used_line_indices) =
        collect_segment_metadata(&seg.rules, sub_rules, divider_y);
    Some(DetectedClusterTable {
        table,
        double_rule_ys,
        used_line_indices,
    })
}

fn extract_ruled_columns(
    bands: &[RowBand],
    raw_header_rows: usize,
    sub_rules: &[HorizontalRule],
) -> Option<Vec<ColInterval>> {
    let (raw_header, raw_body) = if raw_header_rows > 0 && raw_header_rows < bands.len() {
        (&bands[..raw_header_rows], &bands[raw_header_rows..])
    } else {
        (&bands[..0], bands)
    };
    let mut cols = extract_column_intervals(raw_body, bands);
    if cols.len() < 2 && raw_header.len() >= 2 {
        cols = extract_column_intervals(bands, bands);
    }
    if cols.len() < 2 {
        insert_missing_header_cols(&mut cols, raw_header, sub_rules);
    }
    if cols.len() < 2 {
        return None;
    }
    refine_cols_with_header_runs(&mut cols, raw_header, sub_rules);
    insert_missing_header_cols(&mut cols, raw_header, sub_rules);
    Some(cols)
}

fn collect_segment_initial_bands(
    seg: &RuleSegment,
    all_rules: &[HorizontalRule],
    spans: &[StyledSpan],
    rects: &[FilledRect],
) -> Option<SegmentInitialBands> {
    let segment = &seg.rules;
    let top_rule = segment.first()?;
    let bot_rule = segment.last()?;
    let left = segment.iter().map(|r| r.left).fold(f32::INFINITY, f32::min);
    let right = segment
        .iter()
        .map(|r| r.right)
        .fold(f32::NEG_INFINITY, f32::max);
    let inside_spans =
        collect_spans_in_y_range(spans, left - 4.0, right + 4.0, bot_rule.y, top_rule.y);
    let mut bands = build_row_bands(&inside_spans);
    if bands.is_empty() {
        return None;
    }
    let mut top_y = top_rule.y;
    let mut bot_y = bot_rule.y;
    let mut header_divider_y = segment.get(1).filter(|_| segment.len() >= 3).map(|r| r.y);
    let mut effective_segment = segment.to_vec();

    if !seg.shared_top
        && let Some(hdr) =
            find_shaded_header_above_rule(rects, all_rules, spans, left, right, top_rule.y)
    {
        let extended =
            collect_spans_in_y_range(spans, left - 4.0, right + 4.0, bot_rule.y, hdr.top.0 + 1.0);
        let ext_bands = build_row_bands(&extended);
        if ext_bands.len() > bands.len() {
            bands = ext_bands;
            top_y = hdr.top.0;
            header_divider_y = Some(hdr.bottom.0);
            if hdr.bottom.0 > top_rule.y + 2.0 {
                effective_segment.insert(0, synthetic_hrule(hdr.bottom.0, left, right));
            }
            effective_segment.insert(0, synthetic_hrule(top_y, left, right));
        }
    } else if !seg.shared_top
        && segment.len() >= 2
        && !first_band_looks_like_header(&bands)
        && let Some(above) =
            find_header_band_above_rule(spans, left - 4.0, right + 4.0, top_rule.y, &bands)
    {
        header_divider_y = Some(top_rule.y);
        top_y = above.top_y + 2.0;
        bands.insert(0, above);
        effective_segment.insert(0, synthetic_hrule(top_y, left, right));
    }

    if !seg.shared_bottom
        && segment.len() >= 2
        && !(segment.len() == 2
            && bands.len() == 1
            && has_zebra_shaded_body_below(rects, left, right, bot_rule.y))
        && let Some(below) = find_trailing_row_below_rule(
            spans,
            left - 4.0,
            right + 4.0,
            bot_rule.y,
            &bands,
            segment.len() >= 3,
        )
    {
        bot_y = below.bottom_y - 2.0;
        bands.push(below);
        effective_segment.push(synthetic_hrule(bot_y, left, right));
    }
    trim_trailing_footnote_bands(&mut bands, &mut bot_y, right - left);

    (bands.len() >= 2).then_some(SegmentInitialBands {
        bands,
        table_bounds: BBox::new(left, bot_y, right, top_y),
        header_divider_y,
        effective_segment,
    })
}

fn has_zebra_shaded_body_below(
    rects: &[FilledRect],
    left: f32,
    right: f32,
    bot_rule_y: f32,
) -> bool {
    if rects.is_empty() {
        return false;
    }
    let width = (right - left).max(1.0);
    let coalesced = chart_guard::coalesce_adjacent_same_color_rects(rects);
    let mut rows: Vec<f32> = coalesced
        .iter()
        .filter(|r| {
            !r.color_uncertain
                && !r.fill_color.is_transparent()
                && (r.fill_color.r < 248 || r.fill_color.g < 248 || r.fill_color.b < 248)
                && r.bbox.top.0 <= bot_rule_y + 2.0
                && r.bbox.top.0 >= bot_rule_y - 160.0
                && (8.0..=36.0).contains(&r.bbox.height().0)
                && (r.bbox.right.0.min(right) - r.bbox.left.0.max(left)) >= width * 0.85
        })
        .map(|r| r.bbox.top.0)
        .collect();
    rows.sort_by(f32::total_cmp);
    rows.dedup_by(|a, b| (*a - *b).abs() <= 4.0);
    rows.len() >= 2
}

fn synthetic_hrule(y: f32, left: f32, right: f32) -> HorizontalRule {
    HorizontalRule {
        y,
        left,
        right,
        is_double: false,
        line_indices: Vec::new(),
    }
}

fn find_shaded_header_above_rule(
    rects: &[FilledRect],
    all_rules: &[HorizontalRule],
    spans: &[StyledSpan],
    left: f32,
    right: f32,
    top_rule_y: f32,
) -> Option<BBox> {
    if rects.is_empty() {
        return None;
    }
    let width = (right - left).max(1.0);
    let coalesced = chart_guard::coalesce_adjacent_same_color_rects(rects);
    let mut best: Option<BBox> = None;
    for rect in &coalesced {
        if rect.color_uncertain
            || rect.fill_color.is_transparent()
            || (rect.fill_color.r >= 248 && rect.fill_color.g >= 248 && rect.fill_color.b >= 248)
        {
            continue;
        }
        let h = rect.bbox.height().0;
        if !(14.0..=145.0).contains(&h)
            || rect.bbox.bottom.0 < top_rule_y - 3.0
            || rect.bbox.bottom.0 - top_rule_y > 380.0
            || (rect.bbox.left.0 - left).abs() > 18.0
            || (rect.bbox.right.0 - right).abs() > 18.0
            || (rect.bbox.right.0.min(right) - rect.bbox.left.0.max(left)) < width * 0.85
        {
            continue;
        }
        let blocked_by_rule = all_rules.iter().any(|r| {
            r.y > top_rule_y + 2.0
                && r.y < rect.bbox.bottom.0 - 2.0
                && r.width() >= width * 0.80
                && (r.left - left).abs() <= 18.0
                && (r.right - right).abs() <= 18.0
        });
        if blocked_by_rule {
            continue;
        }
        if best.is_none_or(|b| rect.bbox.bottom.0 < b.bottom.0) {
            best = Some(rect.bbox);
        }
    }
    let hdr = best?;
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
    let gap_spans = collect_spans_in_y_range(
        spans,
        left - 4.0,
        right + 4.0,
        top_rule_y + 1.0,
        hdr.bottom.0,
    );
    if !gap_spans.is_empty() {
        let gap_bands = build_row_bands(&gap_spans);
        let upper = synthetic_hrule(hdr.bottom.0, left, right);
        let lower = synthetic_hrule(top_rule_y, left, right);
        if looks_like_inter_table_prose(&gap_bands, &upper, &lower, width)
            || has_excessive_vertical_gap(&gap_bands, MAX_BODY_ROW_GAP_RATIO, MAX_BODY_ROW_GAP_PT)
        {
            return None;
        }
    }
    Some(hdr)
}

fn first_band_looks_like_header(bands: &[RowBand]) -> bool {
    if bands.len() < 2 || bands[0].runs.len() < 2 {
        return false;
    }
    let first_bold = bands[0].runs.iter().all(|r| r.is_bold);
    let second_not_all_bold = bands[1].runs.iter().any(|r| !r.is_bold);
    if first_bold && second_not_all_bold {
        return true;
    }
    let first_no_numeric = bands[0]
        .runs
        .iter()
        .all(|r| !looks_numeric_cell(r.text.trim()));
    let second_has_numeric = bands[1]
        .runs
        .iter()
        .any(|r| looks_numeric_cell(r.text.trim()));
    first_no_numeric && second_has_numeric
}

fn group_segment_bands(
    segment: &[HorizontalRule],
    sub_rules: &[HorizontalRule],
    mut bands: Vec<RowBand>,
    cols: &[ColInterval],
    header_divider_y: Option<f32>,
    rects: &[FilledRect],
) -> (Vec<RowBand>, Vec<f32>, usize, Vec<GroupRowSpan>) {
    let internal_rules = &segment[1..segment.len().saturating_sub(1)];
    if internal_rules.len() >= 2 && rules_separate_body_rows(segment, &bands) {
        group_bands_by_rules(segment, sub_rules, &bands, cols, rects)
    } else {
        let raw_header = if header_divider_y.is_some() {
            count_header_bands(&bands, header_divider_y)
        } else {
            multirow::detect_unruled_centered_header_rows(&bands, cols)
        };
        let header_rows =
            multirow::collapse_centered_multirow_headers(&mut bands, raw_header, cols, sub_rules);
        let mut merged = merge_wrapped_body_bands(bands, header_rows, cols, rects);
        let group_spans =
            multirow::absorb_centered_body_multirow_bands(&mut merged, header_rows, cols);
        (merged, Vec::new(), header_rows, group_spans)
    }
}

fn collect_segment_metadata(
    segment: &[HorizontalRule],
    sub_rules: &[HorizontalRule],
    header_divider_y: Option<f32>,
) -> (Vec<f32>, Vec<usize>) {
    let mut double_rule_ys = Vec::new();
    if let Some(hy) = header_divider_y {
        double_rule_ys.push(hy);
    }
    for rule in segment {
        if rule.is_double && !double_rule_ys.iter().any(|&y| (y - rule.y).abs() <= 2.0) {
            double_rule_ys.push(rule.y);
        }
    }
    let mut used_line_indices: Vec<usize> = segment
        .iter()
        .flat_map(|r| r.line_indices.iter().copied())
        .chain(
            sub_rules
                .iter()
                .flat_map(|r| r.line_indices.iter().copied()),
        )
        .collect();
    used_line_indices.sort_unstable();
    used_line_indices.dedup();
    (double_rule_ys, used_line_indices)
}

fn collect_spans_in_y_range(
    spans: &[StyledSpan],
    left: f32,
    right: f32,
    bot_y: f32,
    top_y: f32,
) -> Vec<StyledSpan> {
    spans
        .iter()
        .filter(|s| {
            let (cx, cy) = s.bbox.center();
            cy.0 >= bot_y - 1.0 && cy.0 <= top_y + 1.0 && cx.0 >= left && cx.0 <= right
        })
        .cloned()
        .collect()
}

fn find_header_band_above_rule(
    spans: &[StyledSpan],
    left: f32,
    right: f32,
    rule_y: f32,
    below_bands: &[RowBand],
) -> Option<RowBand> {
    let above: Vec<StyledSpan> = spans
        .iter()
        .filter(|s| {
            let (cx, cy) = s.bbox.center();
            cy.0 > rule_y + 0.5
                && cy.0 <= rule_y + (s.font_size.0 * 3.0).max(32.0)
                && cx.0 >= left
                && cx.0 <= right
        })
        .cloned()
        .collect();
    let mut bands = build_row_bands(&above);
    // Drop any caption/note lines at the top of the window.
    while bands
        .first()
        .is_some_and(|b| caption::is_caption_or_note_text(b.text().trim()))
    {
        bands.remove(0);
    }
    let bottom_band = bands.last()?;
    if caption::is_caption_or_note_text(bottom_band.text().trim()) {
        return None;
    }
    if bottom_band.bottom_y - rule_y > (bottom_band.font_size * 1.8).max(16.0) {
        return None;
    }
    // Wrapped labels may be unbolded and vertically centered in different columns.
    // Collect the connected suffix, stopping at a caption or full-width prose.
    let mut start = bands.len() - 1;
    while start > 0 {
        let prev = &bands[start - 1];
        let next = &bands[start];
        if prev.bottom_y - next.top_y > next.font_size.max(8.0) * 0.8
            || caption::is_caption_or_note_text(prev.text().trim())
            || prev
                .runs
                .iter()
                .any(|r| r.bbox.width().0 > (right - left) * 0.65)
        {
            break;
        }
        start -= 1;
    }
    let candidate = merge_row_band_slice(&bands[start..].iter().collect::<Vec<_>>());
    if candidate.runs.len() < 2 || caption::is_caption_or_note_text(candidate.text().trim()) {
        return None;
    }
    if !below_bands.is_empty() {
        let cols = extract_column_intervals(below_bands, below_bands);
        if cols.len() >= 2 && count_occupied_cols(&candidate, &cols) < 2 {
            return None;
        }
    }
    Some(candidate)
}

fn is_smaller_footnote_band(band: &RowBand, above_bands: &[RowBand]) -> bool {
    median_band_font_size(above_bands)
        .is_some_and(|med| band.font_size > 0.0 && band.font_size < med * 0.82)
}

fn is_trailing_prose_or_larger_font(first: &RowBand, above_bands: &[RowBand], rule_w: f32) -> bool {
    if median_band_font_size(above_bands).is_some_and(|med| first.font_size > med * 1.18) {
        return true;
    }
    let text = first.text();
    let trimmed = text.trim();
    let ends_hyphen = trimmed.ends_with('-')
        && trimmed
            .chars()
            .rev()
            .nth(1)
            .is_some_and(char::is_alphabetic);
    ends_hyphen || count_sentence_boundaries(trimmed) > 0 || band_has_hard_prose_line(first, rule_w)
}

fn median_band_font_size(bands: &[RowBand]) -> Option<f32> {
    let mut sizes: Vec<f32> = bands
        .iter()
        .map(|b| b.font_size)
        .filter(|&f| f > 0.0)
        .collect();
    if sizes.is_empty() {
        return None;
    }
    sizes.sort_by(f32::total_cmp);
    Some(sizes[sizes.len() / 2])
}

fn find_trailing_row_below_rule(
    spans: &[StyledSpan],
    left: f32,
    right: f32,
    rule_y: f32,
    above_bands: &[RowBand],
    has_explicit_bottom_rule: bool,
) -> Option<RowBand> {
    let cols = extract_column_intervals(above_bands, above_bands);
    if cols.len() < 2 {
        return None;
    }
    let below: Vec<StyledSpan> = spans
        .iter()
        .filter(|s| {
            let (cx, cy) = s.bbox.center();
            cy.0 < rule_y - 0.5
                && cy.0 >= rule_y - (s.font_size.0 * 4.5).max(48.0)
                && cx.0 >= left
                && cx.0 <= right
        })
        .cloned()
        .collect();
    let bands = build_row_bands(&below);
    let first = bands.first()?;
    let rule_w = (right - left).max(1.0);
    if caption::is_caption_or_note_text(first.text().trim())
        || is_smaller_footnote_band(first, above_bands)
        || is_trailing_prose_or_larger_font(first, above_bands, rule_w)
        || has_cross_boundary_text_at_baseline(spans, first, left + 4.0, right - 4.0)
        || starts_multi_line_prose_below(&bands, &cols)
    {
        return None;
    }
    let gap_from_rule = (rule_y - first.top_y).max(0.0);
    if gap_from_rule > (first.font_size * 1.8).max(16.0)
        || (has_explicit_bottom_rule
            && exceeds_closed_table_step(gap_from_rule, first, above_bands))
    {
        return None;
    }
    let mut row_bands: Vec<&RowBand> = vec![first];
    for next in bands.iter().skip(1) {
        let prev = *row_bands.last()?;
        if prev.bottom_y - next.top_y > first.font_size.max(8.0) * 0.8
            || next.baseline < first.baseline - first.font_size * 1.8
            || caption::is_caption_or_note_text(next.text().trim())
            || next.runs.iter().any(|r| r.bbox.width().0 >= rule_w * 0.65)
        {
            break;
        }
        row_bands.push(next);
    }
    let merged = if row_bands.len() > 1 {
        merge_row_band_slice(&row_bands)
    } else {
        first.clone()
    };
    if merged.runs.len() < 2 || count_occupied_cols(&merged, &cols) < 2 {
        return None;
    }
    if merged.runs.iter().any(|r| r.bbox.width().0 > rule_w * 0.65) {
        return None;
    }
    Some(merged)
}

fn has_cross_boundary_text_at_baseline(
    spans: &[StyledSpan],
    first: &RowBand,
    table_left: f32,
    table_right: f32,
) -> bool {
    let y_tol = first.font_size.max(6.0) * 0.65;
    let mut left_ext_min = f32::INFINITY;
    let mut left_ext_max = f32::NEG_INFINITY;
    for s in spans {
        if s.is_empty() || s.is_whitespace_only() {
            continue;
        }
        let cy = s.bbox.center().1.0;
        if (cy - first.baseline).abs() > y_tol && (s.baseline.0 - first.baseline).abs() > y_tol {
            continue;
        }
        if (s.bbox.left.0 < table_left - 1.5 && s.bbox.right.0 > table_left + 1.5)
            || (s.bbox.left.0 < table_right - 1.5 && s.bbox.right.0 > table_right + 1.5)
        {
            return true;
        }
        if s.bbox.right.0 <= table_left + 2.0 && s.bbox.left.0 >= table_left - 220.0 {
            left_ext_min = left_ext_min.min(s.bbox.left.0);
            left_ext_max = left_ext_max.max(s.bbox.right.0);
        }
    }
    left_ext_min.is_finite()
        && table_left - left_ext_max <= 24.0
        && left_ext_max - left_ext_min >= 45.0
}

fn starts_multi_line_prose_below(bands: &[RowBand], cols: &[ColInterval]) -> bool {
    if bands.len() < 2 {
        return false;
    }
    let first = &bands[0];
    let second = &bands[1];
    let fs = first.font_size.max(7.0);
    if first.runs.iter().all(|r| r.is_bold)
        || second.runs.iter().all(|r| r.is_bold)
        || (first.font_size - second.font_size).abs() > fs * 0.2
        || first.bottom_y - second.top_y > fs * 1.15
    {
        return false;
    }
    let numeric_cols = cols
        .iter()
        .filter(|&&c| {
            first.runs.iter().any(|r| {
                let cx = r.bbox.center().0.0;
                cx >= c.left - 3.0
                    && cx <= c.right + 3.0
                    && looks_numeric_or_quantity_cell(r.text.trim())
            })
        })
        .count();
    if numeric_cols >= 2 {
        return false;
    }
    let t0 = first.text();
    let t1 = second.text();
    let prose_like = |s: &str| {
        s.split_whitespace().count() >= 6
            || s.chars()
                .filter(|c| ('\u{4e00}'..='\u{9fff}').contains(c))
                .count()
                >= 18
    };
    prose_like(t0.trim()) && prose_like(t1.trim())
}

fn exceeds_closed_table_step(gap_from_rule: f32, first: &RowBand, above_bands: &[RowBand]) -> bool {
    let text = first.text();
    let lower = text.trim().to_ascii_lowercase();
    if lower.starts_with("total")
        || text.trim().starts_with("合计")
        || text.trim().starts_with("总计")
        || text.trim().starts_with("小计")
    {
        return false;
    }
    let mut steps: Vec<f32> = above_bands
        .windows(2)
        .map(|w| (w[0].bottom_y - w[1].top_y).max(0.0))
        .filter(|&g| g > 0.0)
        .collect();
    if steps.is_empty() {
        return false;
    }
    steps.sort_by(f32::total_cmp);
    let med_step = steps[steps.len() / 2];
    gap_from_rule > med_step * 1.35 && gap_from_rule > first.font_size.max(7.0) * 1.25
}

fn trim_trailing_footnote_bands(bands: &mut Vec<RowBand>, bot_y: &mut f32, rule_w: f32) {
    while bands.len() > 2 {
        let Some(last) = bands.last() else {
            break;
        };
        let trimmed = last.text();
        let trimmed = trimmed.trim();
        let is_note = caption::is_caption_or_note_text(trimmed);
        let is_small_single_note = is_smaller_footnote_band(last, &bands[..bands.len() - 1])
            && (last.runs.len() == 1 || band_span_width(last) > rule_w * 0.55)
            && last
                .runs
                .iter()
                .filter(|r| looks_numeric_or_quantity_cell(r.text.trim()))
                .count()
                < 2;
        if is_note || is_small_single_note {
            bands.pop();
            if let Some(new_last) = bands.last() {
                *bot_y = (*bot_y).max(new_last.bottom_y - 2.0);
            }
        } else {
            break;
        }
    }
}

fn rules_separate_body_rows(segment: &[HorizontalRule], bands: &[RowBand]) -> bool {
    let mut occupied_slots = 0usize;
    for pair in segment.windows(2) {
        let has_band = bands
            .iter()
            .any(|b| b.baseline < pair[0].y + 1.0 && b.baseline > pair[1].y - 1.0);
        if has_band {
            occupied_slots += 1;
        }
    }
    occupied_slots >= 2 && occupied_slots + 1 >= segment.len() - 1
}

fn group_bands_by_rules(
    segment: &[HorizontalRule],
    sub_rules: &[HorizontalRule],
    bands: &[RowBand],
    cols: &[ColInterval],
    rects: &[FilledRect],
) -> (Vec<RowBand>, Vec<f32>, usize, Vec<GroupRowSpan>) {
    let mut grouped: Vec<RowBand> = Vec::new();
    let mut y_coords: Vec<f32> = Vec::new();
    let mut group_spans: Vec<GroupRowSpan> = Vec::new();
    let mut header_rows = 1usize;
    let mut non_empty_slots = 0usize;

    for pair in segment.windows(2) {
        let upper_y = pair[0].y;
        let lower_y = pair[1].y;
        let slot_bands: Vec<&RowBand> = bands
            .iter()
            .filter(|b| {
                let cy = 0.5 * (b.top_y + b.bottom_y);
                cy <= upper_y + 1.0 && cy >= lower_y - 1.0
            })
            .collect();
        if slot_bands.is_empty() {
            continue;
        }
        if y_coords.is_empty() {
            y_coords.push(upper_y);
        }
        let slot_idx = non_empty_slots;
        non_empty_slots += 1;
        if slot_idx == 0 {
            let has_sub = sub_rules
                .iter()
                .any(|sr| sr.y < upper_y - 1.0 && sr.y > lower_y + 1.0);
            if has_sub && slot_bands.len() >= 2 {
                let mut owned_header: Vec<RowBand> =
                    slot_bands.iter().map(|b| (*b).clone()).collect();
                let orig_len = owned_header.len();
                header_rows = multirow::collapse_centered_multirow_headers(
                    &mut owned_header,
                    orig_len,
                    cols,
                    sub_rules,
                );
                append_owned_slot_records(
                    owned_header,
                    upper_y,
                    lower_y,
                    &mut grouped,
                    &mut y_coords,
                );
            } else {
                grouped.push(merge_row_band_slice(&slot_bands));
                y_coords.push(lower_y);
            }
            continue;
        }
        if slot_bands.len() >= 2 && should_split_slot_into_records(&slot_bands, cols) {
            let start_row = grouped.len();
            let (mut records, spans_in_slot) =
                multirow::split_grouped_slot_with_multirow(&slot_bands, cols, start_row);
            if spans_in_slot.is_empty() && records.len() >= 3 {
                records = merge_wrapped_body_bands(records, 0, cols, rects);
            }
            group_spans.extend(spans_in_slot);
            append_owned_slot_records(records, upper_y, lower_y, &mut grouped, &mut y_coords);
        } else {
            grouped.push(merge_row_band_slice(&slot_bands));
            y_coords.push(lower_y);
        }
    }
    (grouped, y_coords, header_rows, group_spans)
}

fn should_split_slot_into_records(slot_bands: &[&RowBand], cols: &[ColInterval]) -> bool {
    let multi: Vec<&RowBand> = slot_bands
        .iter()
        .copied()
        .filter(|b| count_occupied_cols(b, cols) >= 2)
        .collect();
    if multi.len() < 2 {
        return false;
    }
    // A second baseline in two columns is often a wrapped cell, not another
    // record. Numeric records are strong evidence; text records need separation.
    let numeric_rows = multi
        .iter()
        .filter(|b| {
            b.runs
                .iter()
                .any(|r| looks_numeric_or_quantity_cell(r.text.trim()))
        })
        .count();
    if numeric_rows < 2
        && !multi
            .windows(2)
            .any(|w| w[0].baseline - w[1].baseline >= w[0].font_size.max(w[1].font_size) * 1.5)
    {
        return false;
    }
    if cols.len() >= 3 {
        return true;
    }
    multi.iter().skip(1).any(|b| {
        b.runs
            .iter()
            .any(|r| looks_numeric_cell(r.text.trim()) || r.text.trim().chars().count() <= 16)
    })
}

fn occupied_col_indices(band: &RowBand, cols: &[ColInterval]) -> Vec<usize> {
    cols.iter()
        .enumerate()
        .filter_map(|(idx, &col)| band_occupies_col(band, col).then_some(idx))
        .collect()
}

fn band_occupies_col(band: &RowBand, col: ColInterval) -> bool {
    band.runs
        .iter()
        .any(|r| r.bbox.right.0 >= col.left - 1.0 && r.bbox.left.0 <= col.right + 1.0)
}

fn find_owner_record_above(records: &mut [RowBand], baseline: f32) -> Option<&mut RowBand> {
    let idx = records
        .iter()
        .rposition(|r| r.baseline >= baseline)
        .unwrap_or(0);
    records.get_mut(idx)
}

fn append_owned_slot_records(
    records: Vec<RowBand>,
    upper_y: f32,
    lower_y: f32,
    grouped: &mut Vec<RowBand>,
    y_coords: &mut Vec<f32>,
) {
    let mut prev_y = upper_y;
    for i in 0..records.len() {
        if i + 1 < records.len() {
            let mid = 0.5 * (records[i].bottom_y + records[i + 1].top_y);
            let clamped = mid.clamp(lower_y + 0.1, (prev_y - 0.1).max(lower_y + 0.1));
            y_coords.push(clamped);
            prev_y = clamped;
        } else {
            y_coords.push(lower_y);
        }
    }
    grouped.extend(records);
}

fn merge_row_band_slice(slice: &[&RowBand]) -> RowBand {
    let top_y = slice
        .iter()
        .map(|b| b.top_y)
        .fold(f32::NEG_INFINITY, f32::max);
    let bottom_y = slice
        .iter()
        .map(|b| b.bottom_y)
        .fold(f32::INFINITY, f32::min);
    let baseline = slice.first().map_or(bottom_y, |b| b.baseline);
    let font_size = slice.first().map_or(10.0, |b| b.font_size);
    let mut runs = Vec::new();
    let mut raw_tokens = Vec::new();
    for band in slice {
        runs.extend(band.runs.iter().cloned());
        raw_tokens.extend(band.raw_tokens.iter().cloned());
    }
    RowBand {
        top_y,
        bottom_y,
        baseline,
        font_size,
        runs,
        raw_tokens,
    }
}

fn count_header_bands(bands: &[RowBand], header_divider_y: Option<f32>) -> usize {
    let Some(mid_y) = header_divider_y else {
        return 1;
    };
    let count = bands
        .iter()
        .take_while(|b| 0.5 * (b.top_y + b.bottom_y) > mid_y)
        .count();
    if count >= 1 && count < bands.len() {
        count
    } else {
        1
    }
}

fn merge_wrapped_body_bands(
    mut bands: Vec<RowBand>,
    header_rows: usize,
    cols: &[ColInterval],
    rects: &[FilledRect],
) -> Vec<RowBand> {
    multirow::merge_centered_body_sandwich_records(&mut bands, header_rows, cols);
    multirow::merge_zebra_block_multiline_records(&mut bands, header_rows, cols, rects);
    multirow::merge_bimodal_multiline_records(&mut bands, header_rows, cols);
    if bands.len() <= header_rows + 2 {
        return bands;
    }
    let mut gaps: Vec<f32> = bands[header_rows..]
        .windows(2)
        .map(|w| (w[0].baseline - w[1].baseline).max(0.0))
        .collect();
    gaps.sort_by(f32::total_cmp);
    let median_gap = gaps[gaps.len() / 2];

    let sparse_two_col_cont = cols.len() == 2
        && bands[header_rows..]
            .iter()
            .filter(|b| {
                !b.runs.is_empty() && b.runs.iter().all(|r| r.bbox.left.0 > cols[0].right + 4.0)
            })
            .count()
            >= 3;

    let mut out: Vec<RowBand> = Vec::with_capacity(bands.len());
    let mut prev_last_baseline: Option<f32> = None;
    for (idx, band) in bands.into_iter().enumerate() {
        let only_right_col = cols.len() == 2
            && !band.runs.is_empty()
            && band
                .runs
                .iter()
                .all(|r| r.bbox.left.0 > cols[0].right + 4.0);
        if idx > header_rows
            && (band.runs.len() == 1 || (sparse_two_col_cont && only_right_col))
            && let Some(prev) = out.last_mut()
            && prev.runs.len() >= 2
        {
            let ref_base = prev_last_baseline.unwrap_or(prev.baseline);
            let gap = (ref_base - band.baseline).max(0.0);
            if should_merge_single_run_continuation(
                prev,
                &band,
                cols,
                gap,
                median_gap,
                only_right_col,
                sparse_two_col_cont,
            ) {
                prev_last_baseline = Some(band.baseline);
                prev.bottom_y = prev.bottom_y.min(band.bottom_y);
                prev.runs.extend(band.runs);
                prev.raw_tokens.extend(band.raw_tokens);
                continue;
            }
        }
        prev_last_baseline = Some(band.baseline);
        out.push(band);
    }
    out
}

fn should_merge_single_run_continuation(
    prev: &RowBand,
    band: &RowBand,
    cols: &[ColInterval],
    gap: f32,
    median_gap: f32,
    only_right_col: bool,
    sparse_two_col_cont: bool,
) -> bool {
    let tight_wrap = band.runs.len() == 1 && median_gap > 0.0 && gap < median_gap * 0.85;
    let is_right_side =
        only_right_col || band.runs[0].bbox.left.0 > prev.runs[0].bbox.right.0 + 4.0;
    let right_col_cont = is_right_side
        && (gap <= band.font_size * 1.45
            || (sparse_two_col_cont && gap <= (median_gap * 1.25).max(band.font_size * 2.4)));
    if tight_wrap || right_col_cont {
        return true;
    }
    if band.runs.len() != 1 {
        return false;
    }
    let run = &band.runs[0];
    let text = run.text.trim();
    if !text.chars().next().is_some_and(|c| c.is_ascii_lowercase())
        || looks_numeric_or_quantity_cell(text)
    {
        return false;
    }
    let Some(col_idx) = (0..cols.len()).find(|&c| {
        run.bbox.center().0.0 >= cols[c].left - 2.0 && run.bbox.center().0.0 <= cols[c].right + 2.0
    }) else {
        return false;
    };
    let prev_in_col = prev
        .runs
        .iter()
        .filter(|r| {
            r.bbox.center().0.0 >= cols[col_idx].left - 2.0
                && r.bbox.center().0.0 <= cols[col_idx].right + 2.0
        })
        .max_by(|a, b| a.bbox.right.0.total_cmp(&b.bbox.right.0));
    let Some(prev_run) = prev_in_col else {
        return false;
    };
    let prev_txt = prev_run.text.trim();
    if prev_txt.is_empty() || prev_txt.ends_with(['.', '?', '!', '。']) {
        return false;
    }
    if col_idx == 0 {
        count_occupied_cols(prev, cols) >= 2
            && gap <= band.font_size * 1.65
            && (median_gap <= 0.0 || gap <= median_gap * 1.08)
    } else {
        gap <= (band.font_size * 1.65).max(median_gap * 1.08)
    }
}

fn segment_borderless_blocks(bands: &[RowBand]) -> Vec<Vec<RowBand>> {
    let mut blocks: Vec<Vec<RowBand>> = Vec::new();
    let mut current: Vec<RowBand> = Vec::new();
    let mut pending: Vec<RowBand> = Vec::new();
    let mut typical_gap: Option<f32> = None;

    for band in bands {
        if is_tabular_row_band(band) {
            handle_tabular_band(
                band,
                &mut current,
                &mut pending,
                &mut typical_gap,
                &mut blocks,
            );
        } else if !current.is_empty() && band.runs.len() == 1 {
            handle_single_run_band(
                band,
                &mut current,
                &mut pending,
                &mut typical_gap,
                &mut blocks,
            );
        } else {
            finalize_trailing_pending(&mut current, &mut pending);
            flush_borderless_block(&mut current, &mut blocks);
            typical_gap = None;
        }
    }
    finalize_trailing_pending(&mut current, &mut pending);
    flush_borderless_block(&mut current, &mut blocks);
    blocks
}

fn handle_tabular_band(
    band: &RowBand,
    current: &mut Vec<RowBand>,
    pending: &mut Vec<RowBand>,
    typical_gap: &mut Option<f32>,
    blocks: &mut Vec<Vec<RowBand>>,
) {
    if let Some(prev) = current.last() {
        let ref_band = pending.last().unwrap_or(prev);
        let step_gap = (ref_band.baseline - band.baseline).max(0.0);
        let max_gap = (band.font_size * MAX_BORDERLESS_ROW_GAP_RATIO).max(34.0);
        let gap_jump = typical_gap.is_some_and(|g| step_gap > (g * 2.2).max(24.0));
        let size_jump = (prev.font_size - band.font_size).abs() > prev.font_size * 0.4;
        let all_indented =
            !pending.is_empty() && pending.iter().all(|p| is_indented_subline(current, p));
        let anchor_ok =
            pending.is_empty() || bands_share_column_anchor(current, band, all_indented);
        let new_schema = current.len() >= 3
            && pending.is_empty()
            && typical_gap.is_some_and(|g| step_gap > g * 1.5)
            && band.runs.len() >= 3
            && band.runs.iter().all(|r| {
                r.text.chars().any(char::is_alphabetic)
                    && !crate::layout::numbers::is_formatted_number(r.text.trim())
            })
            && current
                .iter()
                .filter(|b| {
                    b.runs
                        .iter()
                        .filter(|r| crate::layout::numbers::is_formatted_number(r.text.trim()))
                        .count()
                        >= 2
                })
                .count()
                >= 2;
        if step_gap > max_gap
            || (current.len() >= 2 && (gap_jump || size_jump))
            || !anchor_ok
            || new_schema
        {
            finalize_trailing_pending(current, pending);
            flush_borderless_block(current, blocks);
            *typical_gap = None;
        } else {
            absorb_pending_into_block(current, pending);
            *typical_gap = Some(typical_gap.map_or(step_gap, |g| 0.5 * (g + step_gap)));
        }
    }
    current.push(band.clone());
}

fn handle_single_run_band(
    band: &RowBand,
    current: &mut Vec<RowBand>,
    pending: &mut Vec<RowBand>,
    typical_gap: &mut Option<f32>,
    blocks: &mut Vec<Vec<RowBand>>,
) {
    if pending.is_empty() && can_attach_wrapped_line(current.last().unwrap(), band, *typical_gap) {
        attach_band_to_prev(current.last_mut().unwrap(), band);
        return;
    }
    let ref_band = pending.last().unwrap_or_else(|| current.last().unwrap());
    if pending.len() < 2 && can_buffer_pending_line(current, ref_band, band) {
        pending.push(band.clone());
    } else {
        finalize_trailing_pending(current, pending);
        flush_borderless_block(current, blocks);
        *typical_gap = None;
    }
}

fn attach_band_to_prev(prev: &mut RowBand, band: &RowBand) {
    prev.bottom_y = prev.bottom_y.min(band.bottom_y);
    prev.runs.extend(band.runs.iter().cloned());
    prev.raw_tokens.extend(band.raw_tokens.iter().cloned());
}

fn can_buffer_pending_line(current: &[RowBand], ref_band: &RowBand, band: &RowBand) -> bool {
    let gap = (ref_band.baseline - band.baseline).max(0.0);
    let max_gap = (band.font_size * 2.5).max(20.0);
    if gap > max_gap {
        return false;
    }
    let prev_fs = current.last().map_or(band.font_size, |b| b.font_size);
    if (prev_fs - band.font_size).abs() > prev_fs * 0.4 {
        return false;
    }
    let (block_left, block_right) = bands_x_bounds(current);
    let block_w = (block_right - block_left).max(1.0);
    let run = &band.runs[0];
    run.bbox.left.0 >= block_left - 16.0
        && run.bbox.right.0 <= block_right + 16.0
        && run.bbox.width().0 <= block_w * 0.72
}

fn bands_x_bounds(bands: &[RowBand]) -> (f32, f32) {
    let left = bands
        .iter()
        .flat_map(|b| b.runs.iter().map(|r| r.bbox.left.0))
        .fold(f32::INFINITY, f32::min);
    let right = bands
        .iter()
        .flat_map(|b| b.runs.iter().map(|r| r.bbox.right.0))
        .fold(f32::NEG_INFINITY, f32::max);
    (left, right)
}

fn bands_share_column_anchor(current: &[RowBand], candidate: &RowBand, all_indented: bool) -> bool {
    let mut matches = 0usize;
    for run in &candidate.runs {
        let aligned = current.iter().any(|b| {
            b.runs.iter().any(|other| {
                (run.bbox.left.0 - other.bbox.left.0).abs() <= 10.0
                    || (run.bbox.right.0 - other.bbox.right.0).abs() <= 10.0
            })
        });
        if aligned {
            matches += 1;
        }
    }
    let required = if all_indented {
        1
    } else {
        2.min(candidate.runs.len())
    };
    matches >= required
}

fn is_indented_subline(current: &[RowBand], band: &RowBand) -> bool {
    let Some(run) = band.runs.first() else {
        return false;
    };
    let (block_left, _) = bands_x_bounds(current);
    if run.bbox.left.0 <= block_left + 12.0 {
        return false;
    }
    current.iter().rev().take(3).any(|prev| {
        prev.runs
            .iter()
            .skip(1)
            .any(|r| (run.bbox.left.0 - r.bbox.left.0).abs() <= (band.font_size * 1.1).max(8.0))
    })
}

fn absorb_pending_into_block(current: &mut Vec<RowBand>, pending: &mut Vec<RowBand>) {
    for p_band in pending.drain(..) {
        if is_indented_subline(current, &p_band)
            && let Some(last) = current.last_mut()
        {
            attach_band_to_prev(last, &p_band);
        } else {
            current.push(p_band);
        }
    }
}

fn finalize_trailing_pending(current: &mut [RowBand], pending: &mut Vec<RowBand>) {
    if pending.len() == 1
        && is_indented_subline(current, &pending[0])
        && let Some(last) = current.last_mut()
    {
        attach_band_to_prev(last, &pending[0]);
    }
    pending.clear();
}

fn is_tabular_row_band(band: &RowBand) -> bool {
    if band.runs.len() < 2 {
        return false;
    }
    let min_gap = (band.font_size * 1.15).max(9.0);
    band.runs
        .windows(2)
        .any(|w| w[1].bbox.left.0 - w[0].bbox.right.0 >= min_gap)
}

fn can_attach_wrapped_line(prev: &RowBand, band: &RowBand, typical_gap: Option<f32>) -> bool {
    let gap = (prev.baseline - band.baseline).max(0.0);
    if gap > band.font_size * 1.45 {
        return false;
    }
    if typical_gap.is_some_and(|g| gap >= g * 0.85) {
        return false;
    }
    let run = &band.runs[0];
    prev.runs.iter().skip(1).any(|r| {
        (run.bbox.left.0 - r.bbox.left.0).abs() <= band.font_size * 0.8
            && run.bbox.right.0 <= r.bbox.right.0 + band.font_size * 2.0
    })
}

fn flush_borderless_block(current: &mut Vec<RowBand>, blocks: &mut Vec<Vec<RowBand>>) {
    if current.len() >= 2 {
        blocks.push(std::mem::take(current));
    } else {
        current.clear();
    }
}

fn build_borderless_table_from_block(
    page: PageIndex,
    page_width: f32,
    block: &[RowBand],
    page_spans: &[StyledSpan],
    rects: &[FilledRect],
    precision: BorderlessPrecision,
) -> Option<Table> {
    let block = if block.first().is_some_and(is_numbered_table_intro) {
        &block[1..]
    } else {
        block
    };
    if block.len() < 2 {
        return None;
    }
    let refined_block = resegment_block_by_aligned_gutters(block);
    let active_block = refined_block.as_deref().unwrap_or(block);
    // Infer columns from quantitative records, not from left-aligned schema
    // labels above right-aligned values. A wrapped schema can occupy more
    // than one baseline and must not invent extra columns.
    let first_record = active_block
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
        .filter(|&i| (2..=4).contains(&i))
        .unwrap_or(usize::from(active_block.len() >= 3));
    let legacy_header = usize::from(active_block.len() >= 3);
    build_borderless_with_schema(
        page,
        page_width,
        active_block,
        page_spans,
        rects,
        precision,
        legacy_header,
    )
    .or_else(|| {
        if first_record != legacy_header {
            build_borderless_with_schema(
                page,
                page_width,
                active_block,
                page_spans,
                rects,
                precision,
                first_record,
            )
        } else {
            None
        }
    })
}

fn is_numbered_table_intro(band: &RowBand) -> bool {
    if band.runs.len() > 2 {
        return false;
    }
    let text = band.text();
    let Some((marker, rest)) = text
        .trim_start()
        .strip_prefix('(')
        .and_then(|line| line.split_once(')'))
    else {
        return false;
    };
    let marker = marker.trim();
    !marker.is_empty()
        && marker.len() <= 3
        && marker.bytes().all(|byte| byte.is_ascii_digit())
        && rest.trim_end().ends_with(':')
        && rest.split_whitespace().take(6).count() == 6
}

fn build_borderless_with_schema(
    page: PageIndex,
    page_width: f32,
    active_block: &[RowBand],
    page_spans: &[StyledSpan],
    rects: &[FilledRect],
    precision: BorderlessPrecision,
    header_end: usize,
) -> Option<Table> {
    let (header_slice, body_slice) = active_block.split_at(header_end);
    let mut cols = extract_column_intervals(body_slice, active_block);
    if cols.len() >= 2 {
        refine_cols_with_header_runs(&mut cols, header_slice, &[]);
        insert_missing_header_cols(&mut cols, header_slice, &[]);
    }
    let wrapped_header = merge_wrapped_borderless_header(active_block, &cols);
    let collapsed_wrapped_header = wrapped_header.is_some();
    let active_block = wrapped_header.as_deref().unwrap_or(active_block);
    let offset_records = merge_offset_record_bands(active_block, &cols);
    let mut body_merged = offset_records.unwrap_or_else(|| active_block.to_vec());
    let pre_header_rows = usize::from(first_band_looks_like_header(&body_merged));
    multirow::merge_centered_body_sandwich_records(&mut body_merged, pre_header_rows, &cols);
    let active_block = body_merged.as_slice();
    if !passes_table_guardrails(active_block, &cols, page_width, false) {
        return None;
    }
    if looks_like_toc_block(active_block, &cols) && !has_label_value_records(active_block, &cols) {
        return None;
    }
    let block_bbox = bands_bounding_box(active_block)?;
    if looks_like_chart_candidate(block_bbox, active_block, &cols, page_spans, rects)
        || looks_like_math_formula_fragment(block_bbox, active_block, page_spans)
    {
        return None;
    }
    if precision == BorderlessPrecision::HighPrecision
        && !has_strong_borderless_table_evidence(active_block, &cols, block_bbox, page_width, rects)
    {
        return None;
    }
    let header_rows =
        if !collapsed_wrapped_header && is_borderless_multilevel_header(active_block, &cols) {
            2
        } else {
            usize::from(first_band_looks_like_header(active_block))
        };
    build_table_from_bands(page, active_block, &cols, None, header_rows, &[], &[], true)
}

fn is_borderless_multilevel_header(active_block: &[RowBand], cols: &[ColInterval]) -> bool {
    if active_block.len() < 4 {
        return false;
    }
    let second = &active_block[1];
    let has_decimal_or_pct = second.runs.iter().any(|r| {
        let t = r.text.trim();
        looks_numeric_or_quantity_cell(t) && (t.contains('.') || t.contains('%'))
    });
    let non_numeric_runs = second
        .runs
        .iter()
        .filter(|r| !looks_numeric_cell(r.text.trim()))
        .count();
    if has_decimal_or_pct || non_numeric_runs * 2 < second.runs.len().max(1) {
        return false;
    }
    active_block[0]
        .runs
        .iter()
        .all(|r| !looks_numeric_or_quantity_cell(r.text.trim()))
        && multirow::header_has_multilevel_parent_span(&active_block[..2], cols)
        && active_block[2]
            .runs
            .iter()
            .filter(|r| looks_numeric_or_quantity_cell(r.text.trim()))
            .count()
            >= 2
}

fn merge_offset_record_bands(bands: &[RowBand], cols: &[ColInterval]) -> Option<Vec<RowBand>> {
    if cols.len() < 3 {
        return None;
    }
    let mut out = Vec::with_capacity(bands.len());
    let mut merged = false;
    let mut i = 0;
    while i < bands.len() {
        let label = &bands[i];
        if i + 1 < bands.len()
            && label
                .runs
                .iter()
                .all(|r| r.bbox.center().0.0 <= cols[0].right + 2.0)
            && label
                .runs
                .iter()
                .any(|r| r.text.chars().any(char::is_alphabetic))
        {
            let values = &bands[i + 1];
            let close = label.baseline - values.baseline < label.font_size * 0.85;
            let numeric = values
                .runs
                .iter()
                .filter(|r| crate::layout::numbers::is_formatted_number(r.text.trim()))
                .count();
            if close
                && numeric >= 2
                && values
                    .runs
                    .iter()
                    .all(|r| r.bbox.left.0 > cols[0].right + 2.0)
            {
                let mut parts = vec![label, values];
                i += 2;
                if let Some(suffix) = bands.get(i)
                    && values.baseline - suffix.baseline < suffix.font_size * 0.85
                    && suffix
                        .runs
                        .iter()
                        .all(|r| r.bbox.center().0.0 <= cols[0].right + 2.0)
                {
                    parts.push(suffix);
                    i += 1;
                }
                out.push(merge_row_band_slice(&parts));
                merged = true;
                continue;
            }
        }
        out.push(label.clone());
        i += 1;
    }
    merged.then_some(out)
}

fn merge_wrapped_borderless_header(
    bands: &[RowBand],
    cols: &[ColInterval],
) -> Option<Vec<RowBand>> {
    // Locate the first quantitative record. Everything above it must form a
    // compact text-only header, rather than multiple evenly spaced text records.
    let first_data = bands.iter().position(|b| {
        b.runs
            .iter()
            .filter(|r| looks_numeric_or_quantity_cell(r.text.trim()))
            .count()
            >= 2
    })?;
    if !(2..=4).contains(&first_data) || cols.len() < 2 {
        return None;
    }
    let prefix = &bands[..first_data];
    if first_band_looks_like_header(prefix)
        || prefix
            .iter()
            .any(|b| b.runs.iter().any(|r| looks_numeric_cell(r.text.trim())))
        || prefix.windows(2).any(|w| {
            let font_size = w[0].font_size.max(w[1].font_size);
            w[0].bottom_y - w[1].top_y > font_size * 0.5
                || w[0].baseline - w[1].baseline > font_size * 1.5
        })
    {
        return None;
    }
    let header = merge_row_band_slice(&prefix.iter().collect::<Vec<_>>());
    let mut merged = Vec::with_capacity(bands.len() - first_data + 1);
    merged.push(header);
    merged.extend_from_slice(&bands[first_data..]);
    Some(merged)
}

fn has_strong_borderless_table_evidence(
    bands: &[RowBand],
    cols: &[ColInterval],
    block_bbox: BBox,
    page_width: f32,
    rects: &[FilledRect],
) -> bool {
    if bands.len() < 3 || cols.len() < 2 {
        return false;
    }
    // Reject blocks whose runs contain inline figure callouts (e.g. "Figure 8: ...").
    if bands.iter().any(|b| {
        b.runs.iter().any(|r| {
            let t = r.text.trim();
            t.starts_with("Figure ") || t.starts_with("Fig. ")
        })
    }) {
        return false;
    }
    let data_cols = count_borderless_data_columns(bands, cols);
    if has_marker_matrix_evidence(bands, cols) {
        return true;
    }
    if data_cols >= 2 {
        return true;
    }
    if data_cols == 1 && has_label_value_records(bands, cols) {
        return true;
    }
    if data_cols == 1 && has_contact_register_records(bands, cols) {
        return true;
    }
    let has_shading = has_table_shading_rects(block_bbox, bands, rects);
    if has_shading && (data_cols >= 1 || (cols.len() >= 3 && !has_prose_wall_column(bands, cols))) {
        return true;
    }
    has_glossary_pair_records(bands, cols, page_width)
}

fn has_glossary_pair_records(bands: &[RowBand], cols: &[ColInterval], page_width: f32) -> bool {
    if cols.len() != 2 || bands.len() < 3 || !has_column_alignment(bands, cols) {
        return false;
    }
    let gap = cols[1].left - cols[0].right;
    if gap < 16.0
        || cols[0].width() > (page_width * 0.25).min(130.0)
        || cols[0].width() >= cols[1].width()
    {
        return false;
    }
    let mut valid_rows = 0usize;
    let mut left_chars = 0usize;
    let mut right_chars = 0usize;
    let mut left_cells: Vec<&str> = Vec::with_capacity(bands.len());
    let mut right_cells: Vec<&str> = Vec::with_capacity(bands.len());
    for band in bands {
        if band.runs.len() != 2 {
            continue;
        }
        let left = band.runs[0].text.trim();
        let right = band.runs[1].text.trim();
        left_cells.push(left);
        right_cells.push(right);
        if is_glossary_term_cell(left) && is_glossary_definition_cell(right) {
            valid_rows += 1;
            left_chars += left.chars().count();
            right_chars += right.chars().count();
        }
    }
    if valid_rows < 3 || valid_rows * 5 < bands.len() * 4 || right_chars <= left_chars {
        return false;
    }
    !looks_like_wrapped_prose_column(&left_cells, false)
        && !looks_like_wrapped_prose_column(&right_cells, true)
}

fn looks_like_wrapped_prose_column(cells: &[&str], require_prose_punct: bool) -> bool {
    if cells.len() < 3 {
        return false;
    }
    let mut wraps = 0usize;
    let mut punct_rows = 0usize;
    for (idx, &cur) in cells.iter().enumerate() {
        if cur.contains(". ") || cur.ends_with(['.', ',', ';', '?', '!', '-', '。', '，', '；'])
        {
            punct_rows += 1;
        }
        if idx == 0 {
            continue;
        }
        let prev = cells[idx - 1];
        let prev_continues =
            !prev.ends_with(['.', '?', '!', ':', ';', '。', '？', '！', '：', '；']);
        let cur_lower = cur.chars().next().is_some_and(|c| c.is_ascii_lowercase());
        let has_multi_word = prev.contains(' ') || cur.contains(' ');
        if prev_continues && cur_lower && has_multi_word {
            wraps += 1;
        }
    }
    wraps >= 2 && wraps * 3 >= cells.len() && (!require_prose_punct || punct_rows >= 2)
}

fn is_glossary_term_cell(text: &str) -> bool {
    let chars = text.chars().count();
    if chars == 0 || chars > 24 || text.split_whitespace().count() > 3 {
        return false;
    }
    if looks_numeric_cell(text)
        || text.ends_with(['.', '?', '!', '。', '？', '！', ':', '：'])
        || text.starts_with(['•', '·', '-', '–', '—', '*'])
        || text
            .split_whitespace()
            .next()
            .is_some_and(list_labels::is_list_marker_token)
    {
        return false;
    }
    text.chars().any(char::is_alphabetic)
}

fn is_glossary_definition_cell(text: &str) -> bool {
    let chars = text.chars().count();
    chars >= 3
        && !looks_numeric_cell(text)
        && !text.contains("...")
        && !text.contains(". . .")
        && text.chars().any(char::is_alphabetic)
}

fn has_contact_register_records(bands: &[RowBand], cols: &[ColInterval]) -> bool {
    if !(3..=6).contains(&cols.len()) || bands.len() < 4 {
        return false;
    }
    let email_rows = bands
        .iter()
        .filter(|band| {
            band.runs.iter().any(|run| {
                let text = run.text.trim();
                let Some((local, domain)) = text.split_once('@') else {
                    return false;
                };
                !local.is_empty()
                    && !domain.contains('@')
                    && domain.contains('.')
                    && domain
                        .chars()
                        .last()
                        .is_some_and(|c| c.is_ascii_alphabetic())
                    && text.chars().count() <= 80
            })
        })
        .count();
    email_rows >= 3 && email_rows * 5 >= bands.len() * 3 && has_column_alignment(bands, cols)
}

fn has_marker_matrix_evidence(bands: &[RowBand], cols: &[ColInterval]) -> bool {
    if cols.len() < 3 || !has_column_alignment(bands, cols) {
        return false;
    }
    let mut rows = 0;
    let mut marks = 0;
    for band in bands {
        let count = band
            .runs
            .iter()
            .filter(|run| matches!(run.text.trim(), "√" | "✓" | "✔" | "X" | "×" | "✗"))
            .count();
        marks += count;
        rows += usize::from(count > 0);
    }
    rows >= 3 && marks >= 9
}

fn has_label_value_records(bands: &[RowBand], cols: &[ColInterval]) -> bool {
    if cols.len() != 2 || bands.len() < 4 || !has_column_alignment(bands, cols) {
        return false;
    }
    let mut records = 0;
    let mut formatted = 0;
    let mut measured = 0;
    for band in bands {
        if band.runs.len() != 2 {
            continue;
        }
        let label = band.runs[0].text.trim();
        let value = band.runs[1].text.trim();
        if label.chars().any(char::is_alphabetic)
            && label.chars().count() <= 72
            && label.split_whitespace().count() <= 9
            && !label.ends_with(['.', '?', '!', ':'])
            && (looks_numeric_or_quantity_cell(value) || is_currency_record(value))
        {
            records += 1;
            measured += usize::from(
                (label.contains('(') && label.contains(')'))
                    || (label.contains('（') && label.contains('）')),
            );
            formatted += usize::from(
                value.contains([',', '.', '€', '$', '£', '%'])
                    || value.split_whitespace().count() > 1,
            );
        }
    }
    // Decimal/amount syntax separates a quantitative register from a ToC,
    // numbered list, date sidebar or two prose columns.
    records >= 3
        && records * 5 >= (bands.len() - 1) * 4
        && (formatted * 5 >= records * 4 || (measured >= 3 && formatted >= 1))
}

fn is_currency_record(value: &str) -> bool {
    value.split('/').all(|amount| {
        amount.split('-').all(|part| {
            let part = part.trim();
            let Some(number) = ["Rmb", "RMB", "US$", "USD", "EUR", "HK$", "HKD", "CNY"]
                .iter()
                .find_map(|prefix| part.strip_prefix(prefix))
            else {
                return false;
            };
            let number = ["mn", "bn", "m", "b", "k"]
                .iter()
                .find_map(|suffix| number.strip_suffix(suffix))
                .unwrap_or(number);
            crate::layout::numbers::is_formatted_number(number.trim())
        })
    })
}

fn looks_like_toc_block(bands: &[RowBand], cols: &[ColInterval]) -> bool {
    if bands.len() < 2 || cols.len() < 2 || cols.len() > 3 {
        return false;
    }
    let last_col = *cols.last().unwrap();
    let mut non_empty_last = 0usize;
    let mut page_tokens = 0usize;
    let mut arabic_pages: Vec<u32> = Vec::new();
    for band in bands {
        let mut cell_text = String::new();
        for run in &band.runs {
            let cx = run.bbox.center().0.0;
            if cx >= last_col.left - 2.0 && cx <= last_col.right + 2.0 {
                let t = run.text.trim();
                if !t.is_empty() {
                    if !cell_text.is_empty() {
                        cell_text.push(' ');
                    }
                    cell_text.push_str(t);
                }
            }
        }
        let trimmed = cell_text.trim();
        if trimmed.is_empty() {
            continue;
        }
        non_empty_last += 1;
        if let Some(num) = parse_toc_page_token(trimmed) {
            page_tokens += 1;
            if let Some(n) = num {
                arabic_pages.push(n);
            }
        }
    }
    if non_empty_last < 2 || page_tokens * 10 < non_empty_last * 6 {
        return false;
    }
    // Check that preceding columns are not numeric data columns.
    let earlier_data_cols = cols[..cols.len() - 1]
        .iter()
        .enumerate()
        .filter(|&(idx, &col)| {
            !(idx == 0 && is_sequential_index_column(bands, col))
                && column_numeric_or_quantity_count(bands, col).0 >= 2
                && column_is_numeric_or_quantity(bands, col)
        })
        .count();
    if earlier_data_cols >= 1 {
        return false;
    }
    if arabic_pages.len() >= 2 {
        let non_dec = arabic_pages.windows(2).filter(|w| w[1] >= w[0]).count();
        return non_dec * 4 >= (arabic_pages.len() - 1) * 3;
    }
    // Pure roman numeral ToC (e.g. v, vi, vii, viii).
    page_tokens >= 3
}

fn parse_toc_page_token(text: &str) -> Option<Option<u32>> {
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.len() > 8 {
        return None;
    }
    if trimmed.chars().all(|c| c.is_ascii_digit()) {
        let val = trimmed.parse::<u32>().ok()?;
        return (1..=9999).contains(&val).then_some(Some(val));
    }
    if trimmed.len() <= 7
        && trimmed
            .chars()
            .all(|c| matches!(c, 'i' | 'v' | 'x' | 'l' | 'c' | 'I' | 'V' | 'X' | 'L' | 'C'))
    {
        return Some(None);
    }
    None
}

fn count_borderless_data_columns(bands: &[RowBand], cols: &[ColInterval]) -> usize {
    let body = if bands.len() >= 4 && first_band_looks_like_header(bands) {
        &bands[1..]
    } else {
        bands
    };
    let mut data_cols = 0usize;
    for (idx, &col) in cols.iter().enumerate() {
        if idx == 0 && is_sequential_index_column(body, col) {
            continue;
        }
        let (num_count, total_count) = column_numeric_or_quantity_count(body, col);
        if num_count >= 2 && total_count > 0 && num_count * 2 >= total_count {
            data_cols += 1;
        }
    }
    data_cols
}

fn is_sequential_index_column(bands: &[RowBand], col: ColInterval) -> bool {
    let mut nums = Vec::new();
    let mut non_empty = 0usize;
    for band in bands {
        let mut cell = String::new();
        for run in &band.runs {
            let cx = run.bbox.center().0.0;
            if cx >= col.left - 2.0 && cx <= col.right + 2.0 {
                let t = run.text.trim();
                if !t.is_empty() {
                    if !cell.is_empty() {
                        cell.push(' ');
                    }
                    cell.push_str(t);
                }
            }
        }
        let trimmed = cell.trim().trim_end_matches('.');
        if trimmed.is_empty() {
            continue;
        }
        non_empty += 1;
        if let Ok(v) = trimmed.parse::<u32>() {
            nums.push(v);
        }
    }
    if nums.len() < 3 || nums.len() * 10 < non_empty * 7 {
        return false;
    }
    let step_one = nums.windows(2).filter(|w| w[1] == w[0] + 1).count();
    step_one * 10 >= (nums.len() - 1) * 7
}

fn column_is_numeric_or_quantity(bands: &[RowBand], col: ColInterval) -> bool {
    let (num, total) = column_numeric_or_quantity_count(bands, col);
    total > 0 && num * 2 >= total
}

fn column_numeric_or_quantity_count(bands: &[RowBand], col: ColInterval) -> (usize, usize) {
    let mut total = 0usize;
    let mut numeric = 0usize;
    for band in bands {
        let mut cell = String::new();
        for run in &band.runs {
            let cx = run.bbox.center().0.0;
            if cx >= col.left - 2.0 && cx <= col.right + 2.0 {
                let t = run.text.trim();
                if !t.is_empty() {
                    if !cell.is_empty() {
                        cell.push(' ');
                    }
                    cell.push_str(t);
                }
            }
        }
        let t = cell.trim();
        if !t.is_empty() {
            total += 1;
            if looks_numeric_or_quantity_cell(t) {
                numeric += 1;
            }
        }
    }
    (numeric, total)
}

pub(super) fn looks_numeric_or_quantity_cell(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return false;
    }
    // Reject form item labels like "3(a) $", "4(b) $", "2(c)".
    let bytes = trimmed.as_bytes();
    for w in bytes.windows(3) {
        if w[0] == b'(' && w[1].is_ascii_alphabetic() && w[2] == b')' {
            return false;
        }
    }
    if looks_numeric_cell(trimmed) {
        return true;
    }
    // Short measurement/quantity cell like "*8 ml", "24 ml", "130 ft", "1.8X", "12.5万".
    let mut digits = 0usize;
    let mut unit_chars = 0usize;
    let mut total_non_ws = 0usize;
    for ch in trimmed.chars() {
        if is_pdf_whitespace(ch) {
            continue;
        }
        total_non_ws += 1;
        if ch.is_ascii_digit() || ('\u{FF10}'..='\u{FF19}').contains(&ch) {
            digits += 1;
        } else if matches!(
            ch,
            '.' | ','
                | '-'
                | '+'
                | '%'
                | '$'
                | '€'
                | '£'
                | '¥'
                | '*'
                | '~'
                | '<'
                | '>'
                | '±'
                | '/'
                | '('
                | ')'
                | '–'
                | '—'
                | '↑'
                | '↓'
        ) {
            // numeric punctuation/marker
        } else {
            unit_chars += 1;
        }
    }
    digits >= 1 && total_non_ws <= 12 && unit_chars <= 4 && digits + unit_chars <= 10
}

fn has_table_shading_rects(block_bbox: BBox, bands: &[RowBand], rects: &[FilledRect]) -> bool {
    if rects.is_empty() {
        return false;
    }
    let bw = block_bbox.width().0.max(1.0);
    let bh = block_bbox.height().0.max(1.0);
    let mut row_strips: Vec<(f32, f32)> = Vec::new();
    let mut has_header_strip = false;
    let header_cy = 0.5 * (bands[0].top_y + bands[0].bottom_y);

    for rect in rects {
        if rect.fill_color.is_transparent() {
            continue;
        }
        // Ignore pure white / near-white page background rects.
        if rect.fill_color.r >= 250 && rect.fill_color.g >= 250 && rect.fill_color.b >= 250 {
            continue;
        }
        let rb = rect.bbox;
        let overlap_x =
            (rb.right.0.min(block_bbox.right.0) - rb.left.0.max(block_bbox.left.0)).max(0.0);
        let overlap_y = (rb.top.0.min(block_bbox.top.0 + 4.0)
            - rb.bottom.0.max(block_bbox.bottom.0 - 4.0))
        .max(0.0);
        if overlap_x < bw * 0.60 || overlap_y <= 0.0 {
            continue;
        }
        let rh = rb.height().0;
        if rh < 6.0 || rh > (bh * 0.45).min(48.0) {
            continue;
        }
        let cy = rb.center().1.0;
        if header_cy >= rb.bottom.0 - 2.0 && header_cy <= rb.top.0 + 2.0 {
            has_header_strip = true;
        }
        if !row_strips
            .iter()
            .any(|&(prev_cy, _)| (prev_cy - cy).abs() <= 4.0)
        {
            row_strips.push((cy, rh));
        }
    }
    row_strips.len() >= 2 || has_header_strip
}

fn has_prose_wall_column(bands: &[RowBand], cols: &[ColInterval]) -> bool {
    cols.iter().any(|&col| {
        let (avg_chars, is_prose) = column_text_profile(bands, col);
        is_prose && avg_chars >= 28.0
    })
}

fn resegment_block_by_aligned_gutters(block: &[RowBand]) -> Option<Vec<RowBand>> {
    let mut spanning_header = block.first().is_some_and(|b| {
        b.runs.len() == 1
            && b.runs[0].is_bold
            && block
                .iter()
                .skip(1)
                .any(|b| b.runs.iter().any(|r| !r.is_bold))
    });
    let mut merged = merge_raw_token_projection(&block[usize::from(spanning_header)..])?;
    if spanning_header && merged.len() < 2 {
        spanning_header = false;
        merged = merge_raw_token_projection(block)?;
    }
    let (gutters, has_compact_gutter) = collect_aligned_block_gutters(block, &merged);
    let splits_merged_run = block.iter().any(|b| {
        b.runs.iter().any(|r| {
            gutters
                .iter()
                .any(|&x| r.bbox.left.0 < x && r.bbox.right.0 > x)
        })
    });
    if !has_compact_gutter && !splits_merged_run {
        return None;
    }
    Some(
        block
            .iter()
            .enumerate()
            .map(|(i, b)| {
                if i == 0 && spanning_header {
                    b.clone()
                } else {
                    rebuild_band_runs_with_gutters(b, &gutters)
                }
            })
            .collect(),
    )
}

fn merge_raw_token_projection(bands: &[RowBand]) -> Option<Vec<(f32, f32)>> {
    let intervals: Vec<(f32, f32)> = bands
        .iter()
        .flat_map(|b| b.raw_tokens.iter().map(|t| (t.bbox.left.0, t.bbox.right.0)))
        .collect();
    if intervals.len() < 4 {
        return None;
    }
    let cols = merge_x_intervals(intervals);
    Some(cols.into_iter().map(|c| (c.left, c.right)).collect())
}

fn collect_aligned_block_gutters(block: &[RowBand], merged: &[(f32, f32)]) -> (Vec<f32>, bool) {
    let mut gutters = Vec::new();
    let mut has_compact_gutter = false;
    let scale = block
        .iter()
        .map(|b| small_text_scale(b.font_size))
        .fold(1.0_f32, f32::min);
    for pair in merged.windows(2) {
        let (gap_l, gap_r) = (pair[0].1, pair[1].0);
        let gap = gap_r - gap_l;
        let mid = 0.5 * (gap_l + gap_r);
        if gutter_looks_like_false_split(block, mid, gap, scale) {
            continue;
        }
        let small_numeric_gap = scale < 1.0 && gutter_has_numeric_anchor(block, gap_l, gap_r);
        if gap >= MIN_COL_SEPARATOR_GAP
            || (gap >= MIN_COL_SEPARATOR_GAP * scale && small_numeric_gap)
        {
            gutters.push(mid);
        } else if gap >= 2.0 * scale
            && (gap >= 2.0 || small_numeric_gap)
            && gutter_has_strong_column_anchor(block, gap_l, gap_r)
        {
            gutters.push(mid);
            has_compact_gutter = true;
        }
    }
    (gutters, has_compact_gutter)
}

fn gutter_has_numeric_anchor(block: &[RowBand], left: f32, right: f32) -> bool {
    block
        .iter()
        .filter(|b| {
            b.raw_tokens.iter().any(|t| {
                ((t.bbox.right.0 - left).abs() < 1.5 || (t.bbox.left.0 - right).abs() < 1.5)
                    && looks_numeric_cell(t.text.trim())
            })
        })
        .count()
        >= 3
}

fn gutter_has_strong_column_anchor(block: &[RowBand], gap_l: f32, gap_r: f32) -> bool {
    let mid = 0.5 * (gap_l + gap_r);
    let mut right_lefts: Vec<f32> = Vec::new();
    let mut right_rights: Vec<f32> = Vec::new();
    let mut left_rights: Vec<f32> = Vec::new();
    for band in block {
        let mut tokens: Vec<&TokenRun> = band.raw_tokens.iter().collect();
        tokens.sort_by(|a, b| a.bbox.left.0.total_cmp(&b.bbox.left.0));
        if let Some(r_tok) = tokens.iter().find(|t| t.bbox.left.0 >= mid) {
            if r_tok.bbox.left.0 <= gap_r + 3.5 {
                right_lefts.push(r_tok.bbox.left.0);
            }
            if r_tok.bbox.left.0 <= gap_r + 24.0
                && looks_numeric_or_quantity_cell(r_tok.text.trim())
            {
                right_rights.push(r_tok.bbox.right.0);
            }
        }
        if let Some(l_tok) = tokens.iter().rev().find(|t| t.bbox.right.0 <= mid)
            && l_tok.bbox.right.0 >= gap_l - 3.5
        {
            left_rights.push(l_tok.bbox.right.0);
        }
    }
    let min_rows = 3.max(block.len().div_ceil(2));
    let right_left_aligned =
        right_lefts.len() >= min_rows && best_alignment_ratio(&right_lefts, 2.2) >= 0.75;
    let right_edge_aligned =
        right_rights.len() >= min_rows && best_alignment_ratio(&right_rights, 2.5) >= 0.75;
    let left_aligned =
        left_rights.len() >= min_rows && best_alignment_ratio(&left_rights, 2.2) >= 0.75;
    right_left_aligned || right_edge_aligned || left_aligned
}

fn rebuild_band_runs_with_gutters(band: &RowBand, gutters: &[f32]) -> RowBand {
    let mut sorted = band.raw_tokens.clone();
    sorted.sort_by(|a, b| a.bbox.left.0.total_cmp(&b.bbox.left.0));
    let mut runs: Vec<TokenRun> = Vec::new();
    for token in sorted {
        let merge_gap = cell_merge_gap(token.font_size);
        if let Some(last) = runs.last_mut() {
            let crosses_gutter = gutters
                .iter()
                .any(|&gx| last.bbox.right.0 <= gx && token.bbox.left.0 >= gx);
            if !crosses_gutter && token.bbox.left.0 - last.bbox.right.0 < merge_gap {
                merge_token_into_run(last, &token);
                continue;
            }
        }
        runs.push(token);
    }
    RowBand {
        top_y: band.top_y,
        bottom_y: band.bottom_y,
        baseline: band.baseline,
        font_size: band.font_size,
        runs,
        raw_tokens: band.raw_tokens.clone(),
    }
}

fn refine_ruled_segment_bands(
    bands: Vec<RowBand>,
    body_start: usize,
    initial_cols: &[ColInterval],
) -> Vec<RowBand> {
    if initial_cols.len() < 2 {
        return resegment_block_by_aligned_gutters(&bands).unwrap_or(bands);
    }
    let bridged_record = bands[body_start..].iter().any(|b| {
        b.runs.len() == 1
            && initial_cols
                .iter()
                .filter(|c| {
                    c.center() > b.runs[0].bbox.left.0 && c.center() < b.runs[0].bbox.right.0
                })
                .count()
                >= 2
    });
    let mut bands = if bridged_record {
        resegment_block_by_aligned_gutters(&bands[body_start..])
            .map(|body| {
                let mut result = bands[..body_start].to_vec();
                result.extend(body);
                result
            })
            .unwrap_or(bands)
    } else {
        bands
    };
    let body_gutters = collect_clear_body_gutters(&bands[body_start..]);
    let col_gutters: Vec<f32> = initial_cols
        .windows(2)
        .map(|w| 0.5 * (w[0].right + w[1].left))
        .collect();
    let split_xs = if !body_gutters.is_empty() {
        body_gutters
    } else {
        col_gutters
    };
    if split_xs.is_empty() {
        return bands;
    }
    for band in &mut bands {
        let rebuilt = rebuild_band_runs_at_x_boundaries(band, &split_xs);
        if rebuilt.runs.len() > band.runs.len() {
            *band = rebuilt;
        }
    }
    bands
}

fn collect_clear_body_gutters(body: &[RowBand]) -> Vec<f32> {
    let multi_count = body.iter().filter(|b| b.runs.len() >= 2).count();
    let active: Vec<&RowBand> = if multi_count >= 2 {
        body.iter().filter(|b| b.runs.len() >= 2).collect()
    } else {
        body.iter().collect()
    };
    if active.len() < 2 {
        return Vec::new();
    }
    let mut intervals: Vec<(f32, f32)> = active
        .iter()
        .flat_map(|b| b.raw_tokens.iter().map(|t| (t.bbox.left.0, t.bbox.right.0)))
        .collect();
    if intervals.len() < 4 {
        return Vec::new();
    }
    intervals.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
    let mut merged: Vec<(f32, f32)> = Vec::new();
    for (left, right) in intervals {
        if let Some(last) = merged.last_mut()
            && left <= last.1
        {
            last.1 = last.1.max(right);
        } else {
            merged.push((left, right));
        }
    }
    let mut sizes: Vec<f32> = active.iter().map(|b| b.font_size.max(1.0)).collect();
    sizes.sort_by(f32::total_cmp);
    let median_fs = sizes[sizes.len() / 2];
    let scale = small_text_scale(median_fs);
    let min_gap = (median_fs * COL_BOUNDARY_SPLIT_GAP_RATIO).max(MIN_COL_SEPARATOR_GAP * scale);
    let compact_num_gap = (median_fs * 0.36).max(3.5 * scale);
    let mut gutters = Vec::new();
    for pair in merged.windows(2) {
        let gap_l = pair[0].1;
        let gap_r = pair[1].0;
        let gap = gap_r - gap_l;
        if gap < compact_num_gap {
            continue;
        }
        let mid = 0.5 * (gap_l + gap_r);
        if gutter_looks_like_false_split(body, mid, gap, scale) {
            continue;
        }
        if gap < min_gap && !is_compact_numeric_body_gutter(&active, mid, gap_l, gap_r) {
            continue;
        }
        let flanking_rows = active
            .iter()
            .filter(|b| {
                b.raw_tokens.iter().any(|t| t.bbox.right.0 <= mid)
                    && b.raw_tokens.iter().any(|t| t.bbox.left.0 >= mid)
            })
            .count();
        if flanking_rows >= 2 {
            gutters.push(mid);
        }
    }
    gutters
}

fn is_compact_numeric_body_gutter(active: &[&RowBand], mid: f32, gap_l: f32, gap_r: f32) -> bool {
    let mut right_lefts = Vec::new();
    let mut right_rights = Vec::new();
    let mut numeric_right = 0usize;
    let mut both_sides = 0usize;
    for band in active {
        let l_tok = band
            .raw_tokens
            .iter()
            .filter(|t| t.bbox.right.0 <= mid)
            .max_by(|a, b| a.bbox.right.0.total_cmp(&b.bbox.right.0));
        let r_tok = band
            .raw_tokens
            .iter()
            .filter(|t| t.bbox.left.0 >= mid)
            .min_by(|a, b| a.bbox.left.0.total_cmp(&b.bbox.left.0));
        let (Some(lt), Some(rt)) = (l_tok, r_tok) else {
            continue;
        };
        if lt.bbox.right.0 < gap_l - 12.0 || rt.bbox.left.0 > gap_r + 12.0 {
            continue;
        }
        both_sides += 1;
        let r_str = rt.text.trim();
        if !r_str.starts_with(['(', '[']) && looks_numeric_or_quantity_cell(r_str) {
            numeric_right += 1;
            right_lefts.push(rt.bbox.left.0);
            right_rights.push(rt.bbox.right.0);
        }
    }
    both_sides >= 2
        && numeric_right >= 2
        && numeric_right * 4 >= both_sides * 3
        && (best_alignment_ratio(&right_lefts, 2.5) >= 0.70
            || best_alignment_ratio(&right_rights, 2.5) >= 0.70)
}

fn gutter_looks_like_false_split(block: &[RowBand], mid: f32, gap: f32, scale: f32) -> bool {
    let mut pairs = 0usize;
    let mut formula_or_list = 0usize;
    let mut prose_join = 0usize;
    let mut numeric_pairs = 0usize;
    for band in block {
        let l_tok = band
            .raw_tokens
            .iter()
            .filter(|t| t.bbox.right.0 <= mid)
            .max_by(|a, b| a.bbox.right.0.total_cmp(&b.bbox.right.0));
        let r_tok = band
            .raw_tokens
            .iter()
            .filter(|t| t.bbox.left.0 >= mid)
            .min_by(|a, b| a.bbox.left.0.total_cmp(&b.bbox.left.0));
        let (Some(lt), Some(rt)) = (l_tok, r_tok) else {
            continue;
        };
        pairs += 1;
        let band_fs = band.font_size.max(4.0);
        let l_str = lt.text.trim();
        let r_str = rt.text.trim();
        let l_num = looks_numeric_or_quantity_cell(l_str);
        let r_num = looks_numeric_or_quantity_cell(r_str);
        if l_num || r_num {
            numeric_pairs += 1;
        }
        if is_cluster_formula_or_list_split(l_str, r_str) {
            formula_or_list += 1;
        }
        if !l_num && !r_num && is_cluster_prose_word_join(l_str, r_str, gap, band_fs, scale) {
            prose_join += 1;
        }
    }
    if pairs < 2 {
        return false;
    }
    if formula_or_list * 2 >= pairs {
        return true;
    }
    prose_join * 2 >= pairs && numeric_pairs * 3 < pairs
}

fn is_cluster_formula_or_list_split(lt: &str, rt: &str) -> bool {
    if lt.ends_with([',', ';', '、', '，']) {
        return true;
    }
    let is_op = |c: char| {
        matches!(
            c,
            '=' | '∈' | '≤' | '≥' | '→' | '←' | '↔' | '⇒' | '×' | '±' | '÷' | '/'
        )
    };
    if lt.chars().last().is_some_and(is_op)
        || rt.chars().next().is_some_and(is_op)
        || matches!(lt, "+" | "-" | "−" | "·" | "/")
        || matches!(rt, "+" | "−" | "·" | "/" | ")" | "]" | "}")
    {
        return true;
    }
    let open_delta = |s: &str| -> isize {
        s.chars().fold(0isize, |acc, c| match c {
            '(' | '[' | '{' => acc + 1,
            ')' | ']' | '}' => acc - 1,
            _ => acc,
        })
    };
    open_delta(lt) > 0
}

fn is_cluster_prose_word_join(lt: &str, rt: &str, gap: f32, fs: f32, scale: f32) -> bool {
    let word_gap_limit = (fs * 0.52).max(4.8 * scale);
    if gap < word_gap_limit {
        return true;
    }
    let last_word = lt
        .split_whitespace()
        .last()
        .unwrap_or("")
        .to_ascii_lowercase();
    let connector = matches!(
        last_word.as_str(),
        "the"
            | "a"
            | "an"
            | "of"
            | "in"
            | "to"
            | "for"
            | "with"
            | "and"
            | "or"
            | "by"
            | "from"
            | "on"
            | "at"
            | "as"
    );
    let right_lower = rt.chars().next().is_some_and(char::is_lowercase);
    gap < MIN_COL_SEPARATOR_GAP && (connector || right_lower)
}

fn tokens_split_at_col_boundary(
    left_tok: &TokenRun,
    right_tok: &TokenRun,
    x_boundaries: &[f32],
) -> bool {
    let gap = right_tok.bbox.left.0 - left_tok.bbox.right.0;
    let fs = left_tok.font_size.max(right_tok.font_size).max(1.0);
    let scale = small_text_scale(fs);
    let l_str = left_tok.text.trim();
    let r_str = right_tok.text.trim();
    let numeric_boundary = !r_str.starts_with(['(', '['])
        && looks_numeric_or_quantity_cell(r_str)
        && !is_cluster_formula_or_list_split(l_str, r_str);
    let min_gap = if numeric_boundary {
        (fs * 0.36).max(3.4 * scale)
    } else {
        (fs * COL_BOUNDARY_SPLIT_GAP_RATIO).max(MIN_COL_BOUNDARY_SPLIT_GAP * scale)
    };
    if gap < min_gap {
        return false;
    }
    let tol = (gap * 0.5).clamp(2.0, 6.0);
    let left_cx = left_tok.bbox.center().0.0;
    let right_cx = right_tok.bbox.center().0.0;
    x_boundaries.iter().any(|&gx| {
        left_cx < gx
            && right_cx > gx
            && gx >= left_tok.bbox.right.0 - tol
            && gx <= right_tok.bbox.left.0 + tol
    })
}

fn rebuild_band_runs_at_x_boundaries(band: &RowBand, x_boundaries: &[f32]) -> RowBand {
    let mut sorted = band.raw_tokens.clone();
    sorted.sort_by(|a, b| a.bbox.left.0.total_cmp(&b.bbox.left.0));
    let mut runs: Vec<TokenRun> = Vec::new();
    let mut last_raw: Option<TokenRun> = None;
    for token in sorted {
        let merge_gap = cell_merge_gap(token.font_size);
        if let (Some(last), Some(prev_tok)) = (runs.last_mut(), last_raw.as_ref()) {
            let split = tokens_split_at_col_boundary(prev_tok, &token, x_boundaries);
            if !split && token.bbox.left.0 - last.bbox.right.0 < merge_gap {
                merge_token_into_run(last, &token);
                last_raw = Some(token);
                continue;
            }
        }
        last_raw = Some(token.clone());
        runs.push(token);
    }
    RowBand {
        top_y: band.top_y,
        bottom_y: band.bottom_y,
        baseline: band.baseline,
        font_size: band.font_size,
        runs,
        raw_tokens: band.raw_tokens.clone(),
    }
}

fn split_run_at_x_boundaries(
    run: &TokenRun,
    raw_tokens: &[TokenRun],
    x_boundaries: &[f32],
) -> Vec<TokenRun> {
    if x_boundaries.is_empty() {
        return vec![run.clone()];
    }
    let mut members: Vec<&TokenRun> = raw_tokens
        .iter()
        .filter(|t| {
            t.bbox.left.0 >= run.bbox.left.0 - 1.5
                && t.bbox.right.0 <= run.bbox.right.0 + 1.5
                && (t.bbox.vertical_intersection_percent(run.bbox) >= 0.4
                    || run.bbox.vertical_intersection_percent(t.bbox) >= 0.4
                    || (t.bbox.center().1.0 - run.bbox.center().1.0).abs()
                        <= run.font_size.max(t.font_size) * 0.5)
        })
        .collect();
    if members.len() < 2 {
        return vec![run.clone()];
    }
    members.sort_by(|a, b| a.bbox.left.0.total_cmp(&b.bbox.left.0));
    let mut parts: Vec<TokenRun> = Vec::new();
    let mut prev_tok: Option<&TokenRun> = None;
    for tok in members {
        if let (Some(last), Some(prev)) = (parts.last_mut(), prev_tok)
            && !tokens_split_at_col_boundary(prev, tok, x_boundaries)
        {
            merge_token_into_run(last, tok);
            prev_tok = Some(tok);
            continue;
        }
        prev_tok = Some(tok);
        parts.push(tok.clone());
    }
    if parts.len() <= 1 {
        vec![run.clone()]
    } else {
        parts
    }
}

fn bands_bounding_box(bands: &[RowBand]) -> Option<BBox> {
    let mut merged: Option<BBox> = None;
    for band in bands {
        for run in &band.runs {
            merged = Some(merged.map_or(run.bbox, |acc| acc.union(run.bbox)));
        }
    }
    merged
}

fn looks_like_chart_candidate(
    bbox: BBox,
    bands: &[RowBand],
    cols: &[ColInterval],
    page_spans: &[StyledSpan],
    rects: &[FilledRect],
) -> bool {
    // Header/bottom shading can resemble three horizontal bars, especially on
    // sparse comparison matrices. Repeated check cells with labelled rows are
    // stronger table evidence than those fills.
    if cols.len() >= 3 && bands.len() >= 3 && bands[0].runs.len() >= 3 {
        let mut checks = 0;
        let mut check_rows = 0;
        for band in bands.iter().skip(1) {
            let row_checks = band
                .runs
                .iter()
                .filter(|r| chart_guard::is_checkmark_cell(&r.text))
                .count();
            let has_label = band
                .runs
                .iter()
                .any(|r| r.text.chars().any(char::is_alphabetic));
            if row_checks > 0 && has_label {
                checks += row_checks;
                check_rows += 1;
            }
        }
        if checks >= 3 && check_rows >= 2 {
            return false;
        }
    }
    if chart_guard::has_chart_bar_rects(bbox, rects)
        || chart_guard::has_chart_area_polygons(bbox, rects)
    {
        return true;
    }
    if chart_guard::has_nearby_figure_caption(bbox, page_spans) {
        let all_num = all_bands_numeric(bands);
        let fill_ratio = cell_fill_ratio(bands, cols);
        if all_num || fill_ratio < 0.6 || !has_column_alignment(bands, cols) {
            return true;
        }
    }
    false
}

fn expand_spans_by_wide_gaps(
    spans: &[StyledSpan],
    existing: &TableBordersCollection,
) -> Vec<StyledSpan> {
    let median_h = median_span_height(spans);
    let mut out = Vec::with_capacity(spans.len());
    for span in spans {
        if span.is_empty()
            || span.is_whitespace_only()
            || is_background_overlay_span(span, spans, median_h)
            || overlaps_collection(span.bbox, existing)
        {
            continue;
        }
        split_span_by_wide_gaps(span, &mut out);
    }
    out
}

pub(super) fn split_span_by_wide_gaps(span: &StyledSpan, out: &mut Vec<StyledSpan>) {
    let chars: Vec<char> = span.text.chars().collect();
    if chars.len() < 4 || crate::layout::numbers::is_atomic_number(span) {
        out.push(span.clone());
        return;
    }
    let min_gap = (span.font_size.0 * WIDE_SPACE_GAP_RATIO).max(MIN_WIDE_SPACE_GAP);
    let mut split_ranges: Vec<(usize, usize)> = Vec::new();
    let mut seg_start = 0usize;
    let mut i = 0usize;
    while i < chars.len() {
        if is_pdf_whitespace(chars[i]) {
            let ws_start = i;
            while i < chars.len() && is_pdf_whitespace(chars[i]) {
                i += 1;
            }
            let ws_len = i - ws_start;
            let x_start = span.symbol_boundary_x(ws_start).unwrap_or(0.0);
            let x_end = span.symbol_boundary_x(i).unwrap_or(x_start);
            let ws_gap = x_end - x_start;
            let compact_num_split = ws_start > seg_start
                && i < chars.len()
                && ws_gap
                    >= (span.font_size.0 * 0.36).max(3.4 * small_text_scale(span.font_size.0))
                && compact_span_space_separates_table_cells(&chars, seg_start, ws_start, i);
            if ws_start > seg_start
                && i < chars.len()
                && (ws_len >= 3 || ws_gap >= min_gap || compact_num_split)
            {
                split_ranges.push((seg_start, ws_start));
                seg_start = i;
            }
        } else {
            i += 1;
        }
    }
    if split_ranges.is_empty() {
        out.push(span.clone());
        return;
    }
    split_ranges.push((seg_start, chars.len()));
    for (s, e) in split_ranges {
        if let Some(part) = span.slice_chars(s, e)
            && let Some(trimmed) = part.trimmed()
        {
            out.push(trimmed);
        }
    }
}

fn compact_span_space_separates_table_cells(
    chars: &[char],
    seg_start: usize,
    ws_start: usize,
    next_start: usize,
) -> bool {
    let mut lt_start = ws_start;
    while lt_start > seg_start && !is_pdf_whitespace(chars[lt_start - 1]) {
        lt_start -= 1;
    }
    let mut rt_end = next_start;
    while rt_end < chars.len() && !is_pdf_whitespace(chars[rt_end]) {
        rt_end += 1;
    }
    if lt_start >= ws_start || next_start >= rt_end {
        return false;
    }
    let left_tok: String = chars[lt_start..ws_start].iter().collect();
    let right_tok: String = chars[next_start..rt_end].iter().collect();
    if left_tok.ends_with(['.', ',', ';', ':', '-', '+', '−', '×', '±', '=']) {
        return false;
    }
    let right_is_decimal = (right_tok.contains('.') || right_tok.ends_with('%'))
        && looks_numeric_or_quantity_cell(&right_tok);
    if !right_is_decimal {
        return false;
    }
    let left_is_decimal = (left_tok.contains('.') || left_tok.ends_with('%'))
        && looks_numeric_or_quantity_cell(&left_tok);
    left_is_decimal || left_tok.ends_with([')', ']'])
}

fn build_row_bands(spans: &[StyledSpan]) -> Vec<RowBand> {
    let mut ordered: Vec<&StyledSpan> = spans.iter().collect();
    ordered.sort_by(|a, b| {
        b.baseline
            .0
            .total_cmp(&a.baseline.0)
            .then_with(|| a.bbox.left.0.total_cmp(&b.bbox.left.0))
    });
    let mut grouped: Vec<(f32, f32, Vec<&StyledSpan>)> = Vec::new();
    for span in ordered {
        let mut target = None;
        for idx in (0..grouped.len()).rev() {
            let (base, max_h, ref row) = grouped[idx];
            if spans_share_row(row[0], span) {
                target = Some(idx);
                break;
            }
            if base - span.baseline.0 > max_h.max(span.bbox.height().0) * 1.6 + 8.0 {
                break;
            }
        }
        if let Some(idx) = target {
            grouped[idx].1 = grouped[idx].1.max(span.bbox.height().0);
            grouped[idx].2.push(span);
        } else {
            grouped.push((span.baseline.0, span.bbox.height().0, vec![span]));
        }
    }
    let mut bands = Vec::with_capacity(grouped.len());
    for (_, _, mut row) in grouped {
        row.sort_by(|a, b| a.bbox.left.0.total_cmp(&b.bbox.left.0));
        bands.push(coalesce_row_runs(&row));
    }
    bands.sort_by(|a, b| b.baseline.total_cmp(&a.baseline));
    multirow::merge_script_sub_bands(&mut bands);
    bands
}

fn spans_share_row(a: &StyledSpan, b: &StyledSpan) -> bool {
    let min_fs = a.font_size.0.min(b.font_size.0).max(1.0);
    if (a.baseline.0 - b.baseline.0).abs() <= min_fs * ROW_BASELINE_RATIO {
        return true;
    }
    a.bbox.vertical_intersection_percent(b.bbox) >= 0.5
        && b.bbox.vertical_intersection_percent(a.bbox) >= 0.5
}

fn token_run_from_span(span: &StyledSpan) -> TokenRun {
    let bold = span.is_bold || span.font_weight >= 600.0;
    let total_chars = span.text.chars().filter(|&c| !is_pdf_whitespace(c)).count();
    let mono_chars = if span.is_monospace { total_chars } else { 0 };
    TokenRun {
        bbox: span.bbox,
        font_size: span.font_size.0,
        is_bold: bold,
        is_monospace: span.is_monospace,
        is_italic: span.is_italic,
        is_symbol: span_is_math_symbol(span),
        mono_chars,
        total_chars,
        text: span.text.clone(),
    }
}

fn span_is_math_symbol(span: &StyledSpan) -> bool {
    let font_lower = span.font_name.to_ascii_lowercase();
    if font_lower.contains("symbol")
        || font_lower.contains("cmmi")
        || font_lower.contains("cmsy")
        || font_lower.contains("math")
    {
        return true;
    }
    span.text.chars().any(|ch| {
        ('\u{F000}'..='\u{F0FF}').contains(&ch)
            || matches!(
                ch,
                '∑' | '∫'
                    | '√'
                    | '∞'
                    | '±'
                    | '×'
                    | '÷'
                    | '≤'
                    | '≥'
                    | '≠'
                    | '≈'
                    | '→'
                    | '←'
                    | '−'
            )
    })
}

fn merge_token_into_run(last: &mut TokenRun, token: &TokenRun) {
    if token.bbox.left.0 - last.bbox.right.0 > token.font_size * 0.16
        && !last.text.ends_with(char::is_whitespace)
        && !token.text.starts_with(char::is_whitespace)
    {
        last.text.push(' ');
    }
    last.text.push_str(&token.text);
    last.bbox = last.bbox.union(token.bbox);
    last.is_bold = last.is_bold && token.is_bold;
    last.is_italic = last.is_italic || token.is_italic;
    last.is_symbol = last.is_symbol || token.is_symbol;
    last.mono_chars += token.mono_chars;
    last.total_chars += token.total_chars;
    last.is_monospace = last.total_chars > 0 && last.mono_chars * 2 >= last.total_chars;
}

fn coalesce_row_runs(row: &[&StyledSpan]) -> RowBand {
    let mut runs: Vec<TokenRun> = Vec::new();
    let mut raw_tokens: Vec<TokenRun> = Vec::with_capacity(row.len());
    let mut top_y = f32::NEG_INFINITY;
    let mut bottom_y = f32::INFINITY;
    let mut baseline_sum = 0.0f32;
    let mut fs_sum = 0.0f32;

    for &span in row {
        top_y = top_y.max(span.bbox.top.0);
        bottom_y = bottom_y.min(span.bbox.bottom.0);
        baseline_sum += span.baseline.0;
        fs_sum += span.font_size.0;
        let token = token_run_from_span(span);
        raw_tokens.push(token.clone());
        let merge_gap = cell_merge_gap(span.font_size.0);
        if let Some(last) = runs.last_mut()
            && span.bbox.left.0 - last.bbox.right.0 < merge_gap
        {
            merge_token_into_run(last, &token);
            continue;
        }
        runs.push(token);
    }
    let n = row.len().max(1) as f32;
    RowBand {
        top_y,
        bottom_y,
        baseline: baseline_sum / n,
        font_size: fs_sum / n,
        runs,
        raw_tokens,
    }
}

fn extract_column_intervals(primary_bands: &[RowBand], all_bands: &[RowBand]) -> Vec<ColInterval> {
    let block_left = all_bands
        .iter()
        .flat_map(|b| b.runs.iter().map(|r| r.bbox.left.0))
        .fold(f32::INFINITY, f32::min);
    let block_right = all_bands
        .iter()
        .flat_map(|b| b.runs.iter().map(|r| r.bbox.right.0))
        .fold(f32::NEG_INFINITY, f32::max);
    let block_w = (block_right - block_left).max(1.0);

    let mut intervals: Vec<(f32, f32)> = Vec::new();
    for band in primary_bands {
        for run in &band.runs {
            let skip_wide_banner =
                band.runs.len() == 1 && run.bbox.width().0 > block_w * MAX_WIDE_RUN_RATIO;
            if !skip_wide_banner && !run_bridges_split_columns(run, all_bands) {
                intervals.push((run.bbox.left.0, run.bbox.right.0));
            }
        }
    }
    if intervals.is_empty() {
        for band in all_bands {
            for run in &band.runs {
                intervals.push((run.bbox.left.0, run.bbox.right.0));
            }
        }
    }
    merge_x_intervals(intervals)
}

fn run_bridges_split_columns(run: &TokenRun, all_bands: &[RowBand]) -> bool {
    if all_bands.len() < 4 {
        return false;
    }
    let rl = run.bbox.left.0 - 2.0;
    let rr = run.bbox.right.0 + 2.0;
    let mut split_witnesses = 0usize;
    for band in all_bands {
        let mut overlapping: Vec<(f32, f32)> = band
            .runs
            .iter()
            .filter(|r| r.bbox.right.0 > rl && r.bbox.left.0 < rr)
            .map(|r| (r.bbox.left.0, r.bbox.right.0))
            .collect();
        if overlapping.len() < 2 {
            continue;
        }
        overlapping.sort_by(|a, b| a.0.total_cmp(&b.0));
        if overlapping
            .windows(2)
            .any(|w| w[1].0 - w[0].1 >= MIN_COL_SEPARATOR_GAP)
        {
            split_witnesses += 1;
        }
    }
    split_witnesses >= 3
}

fn insert_missing_header_cols(
    cols: &mut Vec<ColInterval>,
    header_bands: &[RowBand],
    sub_rules: &[HorizontalRule],
) {
    let last_idx = header_bands.len().saturating_sub(1);
    for (band_idx, band) in header_bands.iter().enumerate() {
        let is_upper_tier = header_bands.len() >= 2 && band_idx < last_idx;
        for run in &band.runs {
            if is_upper_tier && header_run_looks_like_group_span(run, cols, sub_rules) {
                continue;
            }
            let overlaps_any = cols.iter().any(|c| {
                run.bbox.right.0 >= c.left - MIN_COL_SEPARATOR_GAP
                    && run.bbox.left.0 <= c.right + MIN_COL_SEPARATOR_GAP
            });
            if !overlaps_any && !run.text.trim().is_empty() {
                cols.push(ColInterval {
                    left: run.bbox.left.0,
                    right: run.bbox.right.0,
                });
            }
        }
    }
    cols.sort_by(|a, b| a.left.total_cmp(&b.left));
}

fn refine_cols_with_header_runs(
    cols: &mut [ColInterval],
    header_bands: &[RowBand],
    sub_rules: &[HorizontalRule],
) {
    if cols.len() < 2 || header_bands.is_empty() {
        return;
    }
    let scale = header_bands
        .iter()
        .map(|b| small_text_scale(b.font_size))
        .fold(1.0_f32, f32::min);
    let min_gap = (MIN_COL_SEPARATOR_GAP * 0.5 * scale).max(3.0);
    let last_header_idx = header_bands.len() - 1;
    for (band_idx, band) in header_bands.iter().enumerate() {
        let is_upper_tier = band_idx < last_header_idx;
        for run in &band.runs {
            if is_upper_tier && header_run_looks_like_group_span(run, cols, sub_rules) {
                continue;
            }
            let cx = run.bbox.center().0.0;
            let Some((best_idx, _)) = cols.iter().enumerate().min_by(|(_, a), (_, b)| {
                (cx - a.center()).abs().total_cmp(&(cx - b.center()).abs())
            }) else {
                continue;
            };
            let clear_left = best_idx == 0 || run.bbox.left.0 >= cols[best_idx - 1].right + min_gap;
            let clear_right =
                best_idx + 1 == cols.len() || run.bbox.right.0 <= cols[best_idx + 1].left - min_gap;
            if clear_left && clear_right {
                cols[best_idx].left = cols[best_idx].left.min(run.bbox.left.0);
                cols[best_idx].right = cols[best_idx].right.max(run.bbox.right.0);
            }
        }
    }
}

fn header_run_looks_like_group_span(
    run: &TokenRun,
    cols: &[ColInterval],
    sub_rules: &[HorizontalRule],
) -> bool {
    let cx = run.bbox.center().0.0;
    if sub_rules.iter().any(|sr| {
        cx >= sr.left - 4.0
            && cx <= sr.right + 4.0
            && sr.y < run.bbox.bottom.0 + 2.0
            && sr.y > run.bbox.bottom.0 - run.font_size * 2.5
    }) {
        return true;
    }
    let covered_centers = cols
        .iter()
        .filter(|c| c.center() >= run.bbox.left.0 - 2.0 && c.center() <= run.bbox.right.0 + 2.0)
        .count();
    if covered_centers >= 2 {
        return true;
    }
    cols.windows(2).any(|w| {
        let gap_mid = 0.5 * (w[0].right + w[1].left);
        (cx - gap_mid).abs() <= (w[1].left - w[0].right).max(6.0) * 0.65
            || (run.bbox.left.0 < gap_mid && run.bbox.right.0 > gap_mid)
    })
}

fn merge_x_intervals(mut intervals: Vec<(f32, f32)>) -> Vec<ColInterval> {
    if intervals.is_empty() {
        return Vec::new();
    }
    intervals.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
    let mut cols: Vec<ColInterval> = Vec::new();
    for (left, right) in intervals {
        if let Some(last) = cols.last_mut()
            && left <= last.right + 1.0
        {
            last.right = last.right.max(right);
        } else {
            cols.push(ColInterval { left, right });
        }
    }
    cols
}

fn passes_table_guardrails(
    bands: &[RowBand],
    cols: &[ColInterval],
    page_width: f32,
    has_horizontal_rules: bool,
) -> bool {
    if bands.len() < 2 || cols.len() < 2 {
        return false;
    }
    if !has_horizontal_rules && cols.len() == 2 && bands.len() < 3 {
        return false;
    }
    if !cols_have_valid_gaps(bands, cols, has_horizontal_rules) {
        return false;
    }
    let multi_col_rows = bands
        .iter()
        .filter(|b| count_occupied_cols(b, cols) >= 2)
        .count();
    let required_pct = if has_horizontal_rules { 50 } else { 70 };
    let blank_form = has_horizontal_rules
        && bands.len() >= 3
        && bands[0].runs.len() == cols.len()
        && bands[0].runs.iter().all(|r| r.is_bold)
        && bands[1..].iter().all(|b| {
            b.runs.len() == 1
                && band_occupies_col(b, cols[0])
                && b.runs[0].bbox.width().0 < cols[0].width() + 2.0
        });
    if multi_col_rows * 100 < bands.len() * required_pct && !blank_form {
        return false;
    }
    if !check_rows_monotonic(bands) {
        return false;
    }
    if cols.len() == 2
        && ((looks_like_two_col_list(bands, cols)
            && (!has_horizontal_rules || !has_tabular_two_col_signal(bands, cols)))
            || looks_like_numbered_code_listing(bands, cols))
    {
        return false;
    }
    if looks_like_multi_col_prose(bands, cols, page_width, has_horizontal_rules) {
        return false;
    }
    if all_bands_numeric(bands) && (bands.len() <= 2 || !has_column_alignment(bands, cols)) {
        return false;
    }
    if !has_horizontal_rules {
        let min_fill = if is_structured_sparse_ledger(bands, cols, multi_col_rows) {
            0.36
        } else {
            0.5
        };
        if (cell_fill_ratio(bands, cols) < min_fill && !has_marker_matrix_evidence(bands, cols))
            || !has_column_alignment(bands, cols)
        {
            return false;
        }
    }
    if has_horizontal_rules
        && bands.len() <= 3
        && cols.len() <= 2
        && !has_column_alignment(bands, cols)
    {
        return false;
    }
    true
}

fn all_bands_numeric(bands: &[RowBand]) -> bool {
    let mut non_empty = 0usize;
    for band in bands {
        for run in &band.runs {
            let trimmed = run.text.trim();
            if trimmed.is_empty() {
                continue;
            }
            non_empty += 1;
            if !looks_numeric_cell(trimmed) {
                return false;
            }
        }
    }
    non_empty > 0
}

fn cell_fill_ratio(bands: &[RowBand], cols: &[ColInterval]) -> f32 {
    let total = (bands.len() * cols.len()).max(1);
    let filled: usize = bands.iter().map(|b| count_occupied_cols(b, cols)).sum();
    filled as f32 / total as f32
}

fn is_structured_sparse_ledger(
    bands: &[RowBand],
    cols: &[ColInterval],
    multi_col_rows: usize,
) -> bool {
    if cols.len() < 4 || bands.len() < 5 || multi_col_rows * 100 < bands.len() * 80 {
        return false;
    }
    let numeric_cols = cols
        .iter()
        .filter(|&&col| column_is_numeric(bands, col))
        .count();
    numeric_cols >= 2
}

fn looks_like_multi_col_prose(
    bands: &[RowBand],
    cols: &[ColInterval],
    page_width: f32,
    has_horizontal_rules: bool,
) -> bool {
    if cols.len() == 2 && looks_like_two_col_prose(bands, cols, page_width, has_horizontal_rules) {
        return true;
    }
    let wide_threshold = (page_width * 0.24).clamp(120.0, 155.0);
    let mut wide_prose_cols = 0usize;
    let mut very_long_prose_cols = 0usize;
    let mut non_numeric_text_cols = 0usize;
    for &col in cols {
        let (avg_chars, is_prose) = column_text_profile(bands, col);
        if col.width() >= wide_threshold && is_prose && avg_chars >= 14.0 {
            wide_prose_cols += 1;
        }
        if col.width() >= 150.0 && is_prose && avg_chars >= 26.0 {
            very_long_prose_cols += 1;
        }
        if avg_chars >= 8.0 && !column_is_numeric(bands, col) {
            non_numeric_text_cols += 1;
        }
    }
    if wide_prose_cols >= 2 {
        if has_horizontal_rules && cols.len() >= 3 {
            let numeric_cols = cols
                .iter()
                .filter(|&&col| column_is_numeric_or_quantity(bands, col))
                .count();
            if numeric_cols >= 2 || numeric_cols * 2 >= cols.len() {
                return false;
            }
        }
        return true;
    }
    let cjk_stats = count_cjk_prose_columns(bands, cols);
    if cjk_stats.prose_cols >= 3
        || (cjk_stats.prose_cols >= 2
            && bands.len() >= 8
            && cjk_stats.period_cols >= 2
            && cols.iter().all(|&col| !column_is_numeric(bands, col)))
    {
        return true;
    }
    !has_horizontal_rules
        && bands.len() <= 3
        && very_long_prose_cols >= 1
        && non_numeric_text_cols == cols.len()
        && has_large_cross_col_font_disparity(bands)
}

struct CjkProseColumnStats {
    prose_cols: usize,
    period_cols: usize,
    total_punct: usize,
}

fn count_cjk_prose_columns(bands: &[RowBand], cols: &[ColInterval]) -> CjkProseColumnStats {
    let mut prose_cols = 0usize;
    let mut period_cols = 0usize;
    let mut total_punct = 0usize;
    for col in cols {
        let mut weighted_chars = 0.0f32;
        let mut row_hits = 0usize;
        let mut punct_hits = 0usize;
        let mut period_hits = 0usize;
        for band in bands {
            let mut line_w = 0.0f32;
            for run in &band.runs {
                let cx = run.bbox.center().0.0;
                if cx < col.left - 2.0 || cx > col.right + 2.0 {
                    continue;
                }
                for ch in run.text.chars() {
                    if is_pdf_whitespace(ch) {
                        continue;
                    }
                    let is_cjk = (0x3400..=0x9FFF).contains(&(ch as u32));
                    line_w += if is_cjk { 2.2 } else { 1.0 };
                    if matches!(ch, '。' | '，' | '；' | '？' | '！') {
                        punct_hits += 1;
                        total_punct += 1;
                        if matches!(ch, '。' | '？' | '！') {
                            period_hits += 1;
                        }
                    }
                }
            }
            if line_w > 0.0 {
                weighted_chars += line_w;
                row_hits += 1;
            }
        }
        if row_hits >= 3 && weighted_chars / row_hits as f32 >= 24.0 && punct_hits >= 2 {
            prose_cols += 1;
            if period_hits >= 1 {
                period_cols += 1;
            }
        }
    }
    CjkProseColumnStats {
        prose_cols,
        period_cols,
        total_punct,
    }
}

fn column_is_numeric(bands: &[RowBand], col: ColInterval) -> bool {
    let mut total = 0usize;
    let mut numeric = 0usize;
    for band in bands {
        for run in &band.runs {
            let cx = run.bbox.center().0.0;
            if cx >= col.left - 2.0 && cx <= col.right + 2.0 {
                let t = run.text.trim();
                if !t.is_empty() {
                    total += 1;
                    if looks_numeric_cell(t) {
                        numeric += 1;
                    }
                }
            }
        }
    }
    total > 0 && numeric * 2 >= total
}

fn has_large_cross_col_font_disparity(bands: &[RowBand]) -> bool {
    bands.iter().any(|b| {
        let mut min_fs = f32::INFINITY;
        let mut max_fs = 0.0f32;
        for run in &b.runs {
            if !run.text.trim().is_empty() && run.font_size > 0.0 {
                min_fs = min_fs.min(run.font_size);
                max_fs = max_fs.max(run.font_size);
            }
        }
        min_fs.is_finite() && max_fs >= min_fs * 1.35
    })
}

fn looks_like_numbered_code_listing(bands: &[RowBand], cols: &[ColInterval]) -> bool {
    if cols.len() != 2 || cols[0].width() > 36.0 {
        return false;
    }
    let mut non_empty_left = 0usize;
    let mut numbered_rows = 0usize;
    let mut mono_right_rows = 0usize;
    let mut prev_num: Option<u32> = None;
    let mut has_seq_increment = false;
    for band in bands {
        let left_run = band
            .runs
            .iter()
            .find(|r| r.bbox.center().0.0 <= cols[0].right + 2.0 && !r.text.trim().is_empty());
        let Some(left) = left_run else {
            continue;
        };
        non_empty_left += 1;
        let trimmed = left.text.trim();
        let Ok(num) = trimmed.parse::<u32>() else {
            prev_num = None;
            continue;
        };
        if num == 0 || num > 9999 {
            prev_num = None;
            continue;
        }
        if prev_num.is_some_and(|p| num == p + 1) {
            has_seq_increment = true;
        }
        prev_num = Some(num);
        numbered_rows += 1;
        let right_has_mono = band
            .runs
            .iter()
            .any(|r| r.bbox.center().0.0 >= cols[1].left - 2.0 && r.is_monospace);
        if right_has_mono {
            mono_right_rows += 1;
        }
    }
    numbered_rows >= 2
        && non_empty_left > 0
        && numbered_rows * 10 >= non_empty_left * 8
        && has_seq_increment
        && mono_right_rows * 10 >= numbered_rows * 6
}

fn looks_like_math_formula_fragment(
    bbox: BBox,
    bands: &[RowBand],
    page_spans: &[StyledSpan],
) -> bool {
    if bands.len() > 3 || bbox.width().0 > 120.0 {
        return false;
    }
    let mut run_count = 0usize;
    let mut tiny_math_runs = 0usize;
    let mut total_chars = 0usize;
    let mut has_italic_var = false;
    let mut has_symbol_font = false;
    let mut min_fs = f32::INFINITY;
    let mut max_fs = 0.0f32;
    for band in bands {
        for run in &band.runs {
            let trimmed = run.text.trim();
            if trimmed.is_empty() {
                continue;
            }
            let chars: Vec<char> = trimmed.chars().filter(|&c| !is_pdf_whitespace(c)).collect();
            run_count += 1;
            total_chars += chars.len();
            min_fs = min_fs.min(run.font_size);
            max_fs = max_fs.max(run.font_size);
            if run.is_symbol {
                has_symbol_font = true;
            }
            if chars.len() <= 2
                && chars
                    .iter()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '=' | '/' | '^'))
            {
                tiny_math_runs += 1;
                if run.is_italic && chars.iter().any(|c| c.is_ascii_alphabetic()) {
                    has_italic_var = true;
                }
            }
        }
    }
    if run_count == 0 {
        return false;
    }
    let size_spread = min_fs.is_finite() && min_fs > 0.0 && max_fs >= min_fs * 1.25;
    if tiny_math_runs == run_count && (has_italic_var || has_symbol_font || size_spread) {
        return true;
    }
    total_chars <= run_count * 2 && has_adjacent_math_operator(bbox, page_spans)
}

fn has_adjacent_math_operator(bbox: BBox, page_spans: &[StyledSpan]) -> bool {
    page_spans.iter().any(|s| {
        if s.is_empty() || s.is_whitespace_only() || !span_is_math_symbol(s) {
            return false;
        }
        let v_overlap = s.bbox.bottom.0 < bbox.top.0 + 4.0 && s.bbox.top.0 > bbox.bottom.0 - 4.0;
        let h_near = s.bbox.right.0 >= bbox.left.0 - 24.0 && s.bbox.left.0 <= bbox.right.0 + 24.0;
        v_overlap && h_near
    })
}

fn cols_have_valid_gaps(
    bands: &[RowBand],
    cols: &[ColInterval],
    has_horizontal_rules: bool,
) -> bool {
    let scale = bands
        .iter()
        .map(|b| small_text_scale(b.font_size))
        .fold(1.0_f32, f32::min);
    let min_gap = if has_horizontal_rules {
        MIN_COL_SEPARATOR_GAP * 0.5
    } else {
        MIN_COL_SEPARATOR_GAP
    };
    cols.windows(2).all(|w| {
        let gap = w[1].left - w[0].right;
        gap >= min_gap * scale
            || (gap >= 2.0 * scale && gutter_has_strong_column_anchor(bands, w[0].right, w[1].left))
    })
}

fn count_occupied_cols(band: &RowBand, cols: &[ColInterval]) -> usize {
    cols.iter()
        .filter(|col| {
            band.runs
                .iter()
                .any(|r| r.bbox.right.0 >= col.left - 1.0 && r.bbox.left.0 <= col.right + 1.0)
        })
        .count()
}

fn check_rows_monotonic(bands: &[RowBand]) -> bool {
    bands
        .windows(2)
        .all(|w| w[0].baseline > w[1].baseline + 0.5)
}

fn looks_like_two_col_list(bands: &[RowBand], cols: &[ColInterval]) -> bool {
    let mut label_rows = 0usize;
    let mut total = 0usize;
    for band in bands {
        let Some(first_run) = band
            .runs
            .iter()
            .find(|r| r.bbox.center().0.0 <= cols[0].right + 2.0)
        else {
            continue;
        };
        total += 1;
        let t = first_run.text.trim();
        if is_list_marker_token(t) {
            label_rows += 1;
        }
    }
    total >= 2 && label_rows * 10 >= total * 6
}

fn is_list_marker_token(text: &str) -> bool {
    list_labels::is_list_marker_token(text)
}

fn looks_like_two_col_prose(
    bands: &[RowBand],
    cols: &[ColInterval],
    page_width: f32,
    has_horizontal_rules: bool,
) -> bool {
    let wide_threshold = (page_width * 0.28).max(150.0);
    let both_wide = cols[0].width() >= wide_threshold && cols[1].width() >= wide_threshold;
    let (avg_chars_0, prose_0) = column_text_profile(bands, cols[0]);
    let (avg_chars_1, prose_1) = column_text_profile(bands, cols[1]);
    if both_wide && avg_chars_0 >= 14.0 && avg_chars_1 >= 14.0 {
        return true;
    }
    if !has_horizontal_rules && prose_0 && prose_1 && avg_chars_0 >= 12.0 && avg_chars_1 >= 12.0 {
        return true;
    }
    if !has_horizontal_rules
        && bands.len() <= 3
        && !has_tabular_two_col_signal(bands, cols)
        && !has_glossary_pair_records(bands, cols, page_width)
    {
        return true;
    }
    false
}

fn column_text_profile(bands: &[RowBand], col: ColInterval) -> (f32, bool) {
    let mut char_total = 0usize;
    let mut count = 0usize;
    let mut sentence_like = 0usize;
    for band in bands {
        let mut text = String::new();
        for run in &band.runs {
            let cx = run.bbox.center().0.0;
            if cx >= col.left - 2.0 && cx <= col.right + 2.0 {
                if !text.is_empty() {
                    text.push(' ');
                }
                text.push_str(run.text.trim());
            }
        }
        let non_ws = text.chars().filter(|&c| !is_pdf_whitespace(c)).count();
        if non_ws == 0 {
            continue;
        }
        count += 1;
        char_total += non_ws;
        if non_ws >= 12 && !looks_numeric_cell(&text) {
            sentence_like += 1;
        }
    }
    if count == 0 {
        return (0.0, false);
    }
    (char_total as f32 / count as f32, sentence_like * 2 >= count)
}

fn has_tabular_two_col_signal(bands: &[RowBand], cols: &[ColInterval]) -> bool {
    let header_bold = bands[0].runs.iter().all(|r| r.is_bold)
        && bands[1..].iter().any(|b| b.runs.iter().any(|r| !r.is_bold));
    if header_bold {
        return true;
    }
    let col1_numeric = bands[1..]
        .iter()
        .filter(|b| {
            b.runs.iter().any(|r| {
                r.bbox.center().0.0 >= cols[1].left - 2.0 && looks_numeric_cell(r.text.trim())
            })
        })
        .count();
    col1_numeric * 2 >= bands.len().saturating_sub(1)
}

fn looks_numeric_cell(text: &str) -> bool {
    let mut digits = 0usize;
    let mut total = 0usize;
    for ch in text.chars() {
        if is_pdf_whitespace(ch) {
            continue;
        }
        total += 1;
        if ch.is_ascii_digit() || ('\u{FF10}'..='\u{FF19}').contains(&ch) {
            digits += 1;
        }
    }
    digits > 0 && digits * 2 >= total
}

fn has_column_alignment(bands: &[RowBand], cols: &[ColInterval]) -> bool {
    let mut aligned_cols = 0usize;
    for col in cols {
        let mut lefts = Vec::new();
        let mut rights = Vec::new();
        let mut centers = Vec::new();
        let mut tol = 6.0f32;
        for band in bands {
            let mut l = f32::INFINITY;
            let mut r = f32::NEG_INFINITY;
            for run in &band.runs {
                let cx = run.bbox.center().0.0;
                if cx >= col.left - 2.0 && cx <= col.right + 2.0 {
                    l = l.min(run.bbox.left.0);
                    r = r.max(run.bbox.right.0);
                    tol = (run.font_size * ALIGN_TOL_RATIO).max(4.0);
                }
            }
            if l.is_finite() {
                lefts.push(l);
                rights.push(r);
                centers.push(0.5 * (l + r));
            }
        }
        if lefts.len() < 2 {
            continue;
        }
        let best = best_alignment_ratio(&lefts, tol)
            .max(best_alignment_ratio(&rights, tol))
            .max(best_alignment_ratio(&centers, tol));
        if best >= 0.65 {
            aligned_cols += 1;
        }
    }
    aligned_cols >= cols.len().saturating_sub(1).max(2).min(cols.len())
}

pub(super) fn best_alignment_ratio(values: &[f32], tol: f32) -> f32 {
    if values.is_empty() {
        return 0.0;
    }
    let best_count = values
        .iter()
        .map(|&anchor| {
            values
                .iter()
                .filter(|&&v| (v - anchor).abs() <= tol)
                .count()
        })
        .max()
        .unwrap_or(0);
    best_count as f32 / values.len() as f32
}

fn has_excessive_vertical_gap(bands: &[RowBand], ratio: f32, max_pt: f32) -> bool {
    if bands.windows(2).any(|w| {
        let gap = (w[0].bottom_y - w[1].top_y).max(0.0);
        let limit = (w[0].font_size * ratio).min(max_pt);
        gap > limit
    }) {
        return true;
    }
    if bands.len() < 3 {
        return false;
    }
    let mut pitches: Vec<f32> = bands
        .windows(2)
        .map(|w| (w[0].baseline - w[1].baseline).max(0.0))
        .filter(|&p| p > 1.0)
        .collect();
    if pitches.len() < 2 {
        return false;
    }
    pitches.sort_by(f32::total_cmp);
    let median_pitch = pitches[pitches.len() / 2];
    bands.windows(2).any(|w| {
        let fs = w[0].font_size.max(w[1].font_size).max(6.0);
        let gap = (w[0].bottom_y - w[1].top_y).max(0.0);
        let pitch = (w[0].baseline - w[1].baseline).max(0.0);
        gap >= (fs * 2.8).max(24.0) && pitch >= (median_pitch * 2.4).max(32.0)
    })
}

#[allow(clippy::too_many_arguments)]
fn build_table_from_bands(
    page: PageIndex,
    bands: &[RowBand],
    cols: &[ColInterval],
    ruled: Option<(BBox, &[f32], Option<f32>)>,
    header_rows: usize,
    sub_rules: &[HorizontalRule],
    group_spans: &[GroupRowSpan],
    is_borderless: bool,
) -> Option<Table> {
    let row_count = bands.len();
    let col_count = cols.len();
    let x_coords = compute_x_coords(cols, ruled.map(|(b, _, _)| (b.left.0, b.right.0)));
    let y_coords = compute_y_coords(bands, ruled, header_rows);
    if x_coords.len() != col_count + 1 || y_coords.len() != row_count + 1 {
        return None;
    }
    let mut cells: Vec<TableCell> = Vec::with_capacity(row_count * col_count);
    let mut grid: Vec<Vec<Option<CellId>>> = vec![vec![None; col_count]; row_count];
    if header_rows >= 2 || (header_rows == 1 && cols.len() == 2 && bands[0].runs.len() == 1) {
        populate_spanning_header_cells(
            page,
            &bands[..header_rows],
            cols,
            &x_coords,
            &y_coords,
            sub_rules,
            &mut cells,
            &mut grid,
        );
    }
    populate_group_row_spans(
        page,
        group_spans,
        &x_coords,
        &y_coords,
        &mut cells,
        &mut grid,
    );
    if is_borderless {
        populate_spanning_body_cells(
            page,
            bands,
            header_rows,
            &x_coords,
            &y_coords,
            &mut cells,
            &mut grid,
        );
    }
    fill_remaining_grid_cells(
        page,
        header_rows,
        &x_coords,
        &y_coords,
        &mut cells,
        &mut grid,
    );
    assemble_table(
        page,
        col_count,
        x_coords,
        y_coords,
        cells,
        &grid,
        header_rows,
        is_borderless,
    )
}

fn populate_group_row_spans(
    page: PageIndex,
    group_spans: &[GroupRowSpan],
    x_coords: &[f32],
    y_coords: &[f32],
    cells: &mut Vec<TableCell>,
    grid: &mut [Vec<Option<CellId>>],
) {
    let row_count = grid.len();
    let col_count = grid.first().map_or(0, Vec::len);
    for span in group_spans {
        if span.row_span < 2 || span.col >= col_count || span.start_row + span.row_span > row_count
        {
            continue;
        }
        let range = span.start_row..span.start_row + span.row_span;
        if range.clone().any(|r| grid[r][span.col].is_some()) {
            continue;
        }
        let cid = CellId::new(cells.len());
        let bbox = BBox::new(
            x_coords[span.col],
            y_coords[span.start_row + span.row_span],
            x_coords[span.col + 1],
            y_coords[span.start_row],
        );
        cells.push(TableCell::new(
            page,
            span.start_row,
            span.col,
            span.row_span,
            1,
            bbox,
        ));
        for row in grid.iter_mut().skip(span.start_row).take(span.row_span) {
            row[span.col] = Some(cid);
        }
    }
}

fn populate_spanning_body_cells(
    page: PageIndex,
    bands: &[RowBand],
    header_rows: usize,
    x_coords: &[f32],
    y_coords: &[f32],
    cells: &mut Vec<TableCell>,
    grid: &mut [Vec<Option<CellId>>],
) {
    let col_count = grid.first().map_or(0, Vec::len);
    let inner_xs = if x_coords.len() > 2 {
        &x_coords[1..x_coords.len() - 1]
    } else {
        &[]
    };
    for (r, band) in bands.iter().enumerate().skip(header_rows) {
        for run in &band.runs {
            let sub_runs = split_run_at_x_boundaries(run, &band.raw_tokens, inner_xs);
            for sub in &sub_runs {
                let Some(c_start) =
                    (0..col_count).find(|&c| sub.bbox.left.0 < x_coords[c + 1] - 2.0)
                else {
                    continue;
                };
                let Some(c_end) = (0..col_count)
                    .rev()
                    .find(|&c| sub.bbox.right.0 > x_coords[c] + 2.0)
                else {
                    continue;
                };
                if c_end <= c_start || (c_start..=c_end).any(|c| grid[r][c].is_some()) {
                    continue;
                }
                let conflicts_other = band.runs.iter().any(|other| {
                    !std::ptr::eq(other, run)
                        && other.bbox.right.0 > x_coords[c_start] + 2.0
                        && other.bbox.left.0 < x_coords[c_end + 1] - 2.0
                }) || sub_runs.iter().any(|other| {
                    !std::ptr::eq(other, sub)
                        && other.bbox.right.0 > x_coords[c_start] + 2.0
                        && other.bbox.left.0 < x_coords[c_end + 1] - 2.0
                });
                if conflicts_other {
                    continue;
                }
                let cid = CellId::new(cells.len());
                let bbox = BBox::new(
                    x_coords[c_start],
                    y_coords[r + 1],
                    x_coords[c_end + 1],
                    y_coords[r],
                );
                cells.push(TableCell::new(
                    page,
                    r,
                    c_start,
                    1,
                    c_end - c_start + 1,
                    bbox,
                ));
                for slot in grid[r].iter_mut().skip(c_start).take(c_end - c_start + 1) {
                    *slot = Some(cid);
                }
            }
        }
    }
}

fn fill_remaining_grid_cells(
    page: PageIndex,
    header_rows: usize,
    x_coords: &[f32],
    y_coords: &[f32],
    cells: &mut Vec<TableCell>,
    grid: &mut [Vec<Option<CellId>>],
) {
    for (r, row_slots) in grid.iter_mut().enumerate() {
        for (c, slot) in row_slots.iter_mut().enumerate() {
            if slot.is_some() {
                continue;
            }
            let cid = CellId::new(cells.len());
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
            *slot = Some(cid);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn assemble_table(
    page: PageIndex,
    col_count: usize,
    x_coords: Vec<f32>,
    y_coords: Vec<f32>,
    cells: Vec<TableCell>,
    grid: &[Vec<Option<CellId>>],
    header_rows: usize,
    is_borderless: bool,
) -> Option<Table> {
    let row_count = grid.len();
    let rows: Vec<TableRow> = (0..row_count)
        .map(|r| TableRow {
            id: None,
            row_index: r,
            bbox: BBox::new(
                x_coords[0],
                y_coords[r + 1],
                x_coords[col_count],
                y_coords[r],
            ),
            cell_ids: grid[r].iter().map(|id| id.unwrap()).collect(),
            is_header_row: r < header_rows,
        })
        .collect();
    let table_bbox = BBox::new(
        x_coords[0],
        y_coords[row_count],
        x_coords[col_count],
        y_coords[0],
    );
    let table = Table {
        id: None,
        page,
        end_page: page,
        bbox: table_bbox,
        col_count,
        x_widths: vec![0.0; x_coords.len()],
        y_widths: vec![0.0; y_coords.len()],
        x_coords,
        y_coords,
        page_segments: Vec::new(),
        rows,
        cells,
        is_borderless,
        is_text_block: false,
        level: None,
        previous_table_id: None,
        next_table_id: None,
    };
    table.verify_topology().then_some(table)
}

fn compute_x_coords(cols: &[ColInterval], outer: Option<(f32, f32)>) -> Vec<f32> {
    let mut xs = Vec::with_capacity(cols.len() + 1);
    let left_edge = outer.map_or(cols[0].left - 2.0, |(l, _)| l.min(cols[0].left - 1.0));
    let right_edge = outer.map_or(cols[cols.len() - 1].right + 2.0, |(_, r)| {
        r.max(cols[cols.len() - 1].right + 1.0)
    });
    xs.push(left_edge);
    for pair in cols.windows(2) {
        xs.push(0.5 * (pair[0].right + pair[1].left));
    }
    xs.push(right_edge);
    xs
}

fn compute_y_coords(
    bands: &[RowBand],
    ruled: Option<(BBox, &[f32], Option<f32>)>,
    header_rows: usize,
) -> Vec<f32> {
    if let Some((_, fixed_ys, _)) = ruled
        && fixed_ys.len() == bands.len() + 1
    {
        return fixed_ys.to_vec();
    }
    let mut ys = Vec::with_capacity(bands.len() + 1);
    let top_edge = ruled.map_or(bands[0].top_y + 0.8, |(b, _, _)| {
        b.top.0.max(bands[0].top_y + 1.0)
    });
    let bot_edge = ruled.map_or(bands[bands.len() - 1].bottom_y - 0.8, |(b, _, _)| {
        b.bottom.0.min(bands[bands.len() - 1].bottom_y - 1.0)
    });
    let mut prev_y = top_edge;
    ys.push(top_edge);
    for pair in bands.windows(2) {
        let raw_mid = 0.5 * (pair[0].bottom_y + pair[1].top_y);
        let base_mid = 0.5 * (pair[0].baseline + pair[1].baseline);
        let candidate = if raw_mid < prev_y - 0.1 && raw_mid > bot_edge + 0.1 {
            raw_mid
        } else {
            base_mid
        };
        let clamped = candidate.clamp(bot_edge + 0.1, (prev_y - 0.1).max(bot_edge + 0.1));
        ys.push(clamped);
        prev_y = clamped;
    }
    ys.push(bot_edge);
    if let Some((_, _, Some(hy))) = ruled
        && header_rows > 0
        && header_rows < bands.len()
        && hy <= bands[header_rows - 1].bottom_y + 2.0
        && hy >= bands[header_rows].top_y - 2.0
        && hy < ys[header_rows - 1] - 0.2
        && hy > ys[header_rows + 1] + 0.2
    {
        ys[header_rows] = hy;
    }
    ys
}

#[allow(clippy::too_many_arguments)]
fn populate_spanning_header_cells(
    page: PageIndex,
    header_bands: &[RowBand],
    cols: &[ColInterval],
    x_coords: &[f32],
    y_coords: &[f32],
    sub_rules: &[HorizontalRule],
    cells: &mut Vec<TableCell>,
    grid: &mut [Vec<Option<CellId>>],
) {
    let inner_xs = if x_coords.len() > 2 {
        &x_coords[1..x_coords.len() - 1]
    } else {
        &[]
    };
    for (r, band) in header_bands.iter().enumerate() {
        let sub_runs: Vec<TokenRun> = band
            .runs
            .iter()
            .flat_map(|run| split_run_at_x_boundaries(run, &band.raw_tokens, inner_xs))
            .collect();
        if r == 0
            && header_bands.len() >= 2
            && sub_runs.len() == 1
            && cols.len() >= 3
            && header_top_run_is_full_banner(band, &sub_runs[0], cols)
        {
            let cid = CellId::new(cells.len());
            let mut cell = TableCell::new(
                page,
                0,
                0,
                1,
                cols.len(),
                BBox::new(x_coords[0], y_coords[1], x_coords[cols.len()], y_coords[0]),
            );
            cell.kind = TableCellKind::Header;
            cells.push(cell);
            for slot in grid[0].iter_mut().take(cols.len()) {
                *slot = Some(cid);
            }
            continue;
        }
        for (sub_idx, sub) in sub_runs.iter().enumerate() {
            let Some((c_start, c_end)) = resolve_header_run_col_span(
                sub,
                sub_idx,
                &sub_runs,
                header_bands,
                r,
                cols,
                x_coords,
                sub_rules,
                r == 0,
            ) else {
                continue;
            };
            if c_end <= c_start || (c_start..=c_end).any(|c| grid[r][c].is_some()) {
                continue;
            }
            let cid = CellId::new(cells.len());
            let mut cell = TableCell::new(
                page,
                r,
                c_start,
                1,
                c_end - c_start + 1,
                BBox::new(
                    x_coords[c_start],
                    y_coords[r + 1],
                    x_coords[c_end + 1],
                    y_coords[r],
                ),
            );
            cell.kind = TableCellKind::Header;
            cells.push(cell);
            for slot in grid[r].iter_mut().skip(c_start).take(c_end - c_start + 1) {
                *slot = Some(cid);
            }
        }
    }
    populate_vertical_header_spans(
        page,
        header_bands,
        cols.len(),
        x_coords,
        y_coords,
        sub_rules,
        cells,
        grid,
    );
}

fn header_top_run_is_full_banner(band: &RowBand, run: &TokenRun, cols: &[ColInterval]) -> bool {
    let max_gap = band_max_raw_token_gap(band);
    if max_gap > (band.font_size * 0.95).max(8.0) {
        return false;
    }
    let covered = cols
        .iter()
        .filter(|c| run.bbox.right.0 > c.left + 2.0 && run.bbox.left.0 < c.right - 2.0)
        .count();
    covered >= 2 && run.bbox.left.0 <= cols[0].right
}

#[allow(clippy::too_many_arguments)]
fn populate_vertical_header_spans(
    page: PageIndex,
    header_bands: &[RowBand],
    col_count: usize,
    x_coords: &[f32],
    y_coords: &[f32],
    sub_rules: &[HorizontalRule],
    cells: &mut Vec<TableCell>,
    grid: &mut [Vec<Option<CellId>>],
) {
    let header_rows = header_bands.len();
    let header_top = y_coords[0];
    let header_bot = y_coords[header_rows];
    let has_header_sub_rules = sub_rules
        .iter()
        .any(|sr| sr.y < header_top - 1.0 && sr.y > header_bot + 1.0);
    let has_spanning_parent = cells.iter().any(|cell| {
        cell.kind == TableCellKind::Header && cell.col_span >= 2 && cell.col_span < col_count
    });
    for c in 0..col_count {
        if (0..header_rows).any(|r| grid[r][c].is_some()) {
            continue;
        }
        let col_has_top = band_has_run_in_col(&header_bands[0], x_coords[c], x_coords[c + 1]);
        let below_empty = (1..header_rows)
            .all(|r| !band_has_run_in_col(&header_bands[r], x_coords[c], x_coords[c + 1]));
        let col_cx = 0.5 * (x_coords[c] + x_coords[c + 1]);
        let col_subdivided_by_rule = sub_rules.iter().any(|sr| {
            sr.y < header_top - 1.0
                && sr.y > header_bot + 1.0
                && sr.left <= col_cx + 2.0
                && sr.right >= col_cx - 2.0
        });
        let occupied_rows = (0..header_rows)
            .filter(|&r| band_has_run_in_col(&header_bands[r], x_coords[c], x_coords[c + 1]))
            .count();
        let unsplit_wrapped_header = (has_header_sub_rules || has_spanning_parent)
            && !col_subdivided_by_rule
            && header_rows >= 2
            && (occupied_rows >= 2 || (has_spanning_parent && occupied_rows == 1));
        if (col_has_top && below_empty) || unsplit_wrapped_header {
            let cid = CellId::new(cells.len());
            let mut cell = TableCell::new(
                page,
                0,
                c,
                header_rows,
                1,
                BBox::new(
                    x_coords[c],
                    y_coords[header_rows],
                    x_coords[c + 1],
                    y_coords[0],
                ),
            );
            cell.kind = TableCellKind::Header;
            cells.push(cell);
            for row in grid.iter_mut().take(header_rows) {
                row[c] = Some(cid);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn resolve_header_run_col_span(
    run: &TokenRun,
    run_idx: usize,
    band_runs: &[TokenRun],
    header_bands: &[RowBand],
    row_idx: usize,
    cols: &[ColInterval],
    x_coords: &[f32],
    sub_rules: &[HorizontalRule],
    allow_sub_rule: bool,
) -> Option<(usize, usize)> {
    if allow_sub_rule
        && let Some(rule) = sub_rules.iter().find(|sr| {
            run.bbox.center().0.0 >= sr.left - 4.0
                && run.bbox.center().0.0 <= sr.right + 4.0
                && sr.y < run.bbox.bottom.0 + 2.0
                && sr.y > run.bbox.bottom.0 - run.font_size * 2.0
        })
    {
        let start = (0..cols.len()).find(|&c| cols[c].center() >= rule.left - 4.0)?;
        let end = (0..cols.len())
            .rev()
            .find(|&c| cols[c].center() <= rule.right + 4.0)?;
        if end > start {
            if let Some(partitioned) =
                partition_shared_sub_rule_span(run_idx, band_runs, cols, rule, start, end)
            {
                return Some(partitioned);
            }
            return Some((start, end));
        }
    }
    if allow_sub_rule
        && let Some(next_band) = header_bands.get(row_idx + 1)
        && let Some(inferred) =
            multirow::infer_unruled_parent_col_span(run, run_idx, band_runs, next_band, cols)
    {
        return Some((inferred.start_col, inferred.end_col));
    }
    let start = (0..cols.len()).find(|&c| run.bbox.left.0 < x_coords[c + 1] - 1.0)?;
    let end = (0..cols.len())
        .rev()
        .find(|&c| run.bbox.right.0 > x_coords[c] + 1.0)?;
    Some((start, end))
}

fn partition_shared_sub_rule_span(
    run_idx: usize,
    band_runs: &[TokenRun],
    cols: &[ColInterval],
    rule: &HorizontalRule,
    rule_start: usize,
    rule_end: usize,
) -> Option<(usize, usize)> {
    let mut in_rule: Vec<(usize, f32, f32)> = band_runs
        .iter()
        .enumerate()
        .filter_map(|(i, r)| {
            let cx = r.bbox.center().0.0;
            (cx >= rule.left - 4.0 && cx <= rule.right + 4.0).then_some((
                i,
                r.bbox.left.0,
                r.bbox.right.0,
            ))
        })
        .collect();
    if in_rule.len() < 2 {
        return None;
    }
    in_rule.sort_by(|a, b| a.1.total_cmp(&b.1));
    let mut groups: Vec<(Vec<usize>, f32, f32)> = Vec::new();
    for (idx, left, right) in in_rule {
        if let Some(last) = groups.last_mut()
            && left <= last.2 + 2.0
        {
            last.0.push(idx);
            last.2 = last.2.max(right);
        } else {
            groups.push((vec![idx], left, right));
        }
    }
    if groups.len() < 2 {
        return None;
    }
    let my_group = groups.iter().position(|g| g.0.contains(&run_idx))?;
    let mut owned_start: Option<usize> = None;
    let mut owned_end: Option<usize> = None;
    for (c, col) in cols.iter().enumerate().take(rule_end + 1).skip(rule_start) {
        let ccx = col.center();
        let owner = groups
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| {
                let ca = 0.5 * (a.1 + a.2);
                let cb = 0.5 * (b.1 + b.2);
                (ca - ccx).abs().total_cmp(&(cb - ccx).abs())
            })?
            .0;
        if owner == my_group {
            owned_start = Some(owned_start.map_or(c, |prev| prev.min(c)));
            owned_end = Some(owned_end.map_or(c, |prev| prev.max(c)));
        }
    }
    let (s, e) = (owned_start?, owned_end?);
    Some((s, e))
}

fn band_has_run_in_col(band: &RowBand, left: f32, right: f32) -> bool {
    band.runs.iter().any(|r| {
        let cx = r.bbox.center().0.0;
        cx >= left && cx <= right
    })
}

fn overlaps_collection(bbox: BBox, collection: &TableBordersCollection) -> bool {
    collection.entries().iter().any(|entry| {
        entry.table.bbox.intersection_percent(bbox) > TABLE_OVERLAP_THRESHOLD
            || bbox.intersection_percent(entry.table.bbox) > TABLE_OVERLAP_THRESHOLD
    })
}

fn overlaps_existing_or_detected(
    bbox: BBox,
    existing: &TableBordersCollection,
    detected: &[DetectedClusterTable],
) -> bool {
    overlaps_collection(bbox, existing)
        || detected.iter().any(|d| {
            d.table.bbox.intersection_percent(bbox) > TABLE_OVERLAP_THRESHOLD
                || bbox.intersection_percent(d.table.bbox) > TABLE_OVERLAP_THRESHOLD
        })
}
