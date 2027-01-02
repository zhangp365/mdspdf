use std::fmt;

use crate::{
    layout::{
        arbiter::{RotatedTableBundle, TableProposalSource},
        caption::CaptionKind,
        color::is_near_white,
        features::PageFeatures,
        table::{
            bordered::is_numeric_value, cluster::looks_numeric_or_quantity_cell,
            is_diagonal_watermark_span,
        },
    },
    model::{BBox, LayoutNode, LineOrientation, StyledSpan, Table, is_pdf_whitespace},
};

const MAX_QUALITY_POINTS: u16 = 1000;
const LINE_AXIS_TOL: f32 = 2.5;
const SLICE_MARGIN_PT: f32 = 2.0;
const CAPTION_MAX_GAP_PT: f32 = 48.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct QualityPoints(pub u16);

impl QualityPoints {
    pub(crate) const fn new(value: u16) -> Self {
        if value > MAX_QUALITY_POINTS {
            Self(MAX_QUALITY_POINTS)
        } else {
            Self(value)
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum TableDetectorKind {
    SummaryRow = 1,
    TextGrid = 2,
    CompactSchema = 3,
    #[default]
    BorderlessCluster = 4,
    SingleHrule = 5,
    SingleColumnRule = 6,
    CrossedSingleRule = 7,
    ShadedHeader = 8,
    HorizontalRule = 9,
    CaptionedDense = 10,
    CaptionedText = 11,
    BorderedGrid = 12,
    VerticalRule = 13,
    Rotated = 14,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct TableQualityScore {
    pub visual_support: u16,
    pub cleanliness: u16,
    pub occupancy_alignment: u16,
    pub semantic_signal: u16,
    pub prose_penalty: u16,
}

impl TableQualityScore {
    pub(crate) fn total(self) -> QualityPoints {
        let positive = self
            .visual_support
            .saturating_add(self.cleanliness)
            .saturating_add(self.occupancy_alignment)
            .saturating_add(self.semantic_signal);
        QualityPoints::new(positive.saturating_sub(self.prose_penalty))
    }

    pub(crate) fn competitive_score(
        self,
        source: TableProposalSource,
        detector: TableDetectorKind,
    ) -> QualityPoints {
        let prior = detector_prior(source, detector);
        QualityPoints::new(self.total().0.saturating_add(prior))
    }
}

impl fmt::Display for TableQualityScore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "score={}(vis={},clean={},occ={},sem={},pen={})",
            self.total().0,
            self.visual_support,
            self.cleanliness,
            self.occupancy_alignment,
            self.semantic_signal,
            self.prose_penalty
        )
    }
}

pub(crate) const fn detector_prior(
    source: TableProposalSource,
    detector: TableDetectorKind,
) -> u16 {
    match detector {
        TableDetectorKind::Rotated => 120,
        TableDetectorKind::VerticalRule => 70,
        TableDetectorKind::BorderedGrid => 60,
        TableDetectorKind::CaptionedText | TableDetectorKind::CaptionedDense => 50,
        TableDetectorKind::HorizontalRule
        | TableDetectorKind::ShadedHeader
        | TableDetectorKind::CrossedSingleRule => 35,
        TableDetectorKind::SingleColumnRule | TableDetectorKind::SingleHrule => 15,
        TableDetectorKind::BorderlessCluster
        | TableDetectorKind::CompactSchema
        | TableDetectorKind::TextGrid
        | TableDetectorKind::SummaryRow => match source {
            TableProposalSource::Rotated => 120,
            TableProposalSource::VerticalRule => 70,
            TableProposalSource::BorderedGrid => 60,
            TableProposalSource::RuledOrShaded => 35,
            TableProposalSource::BorderlessCluster => 0,
        },
    }
}

pub(crate) fn score_table_candidate(
    features: &PageFeatures<'_>,
    table: &Table,
) -> TableQualityScore {
    if table.cells.is_empty() || table.x_coords.len() < 2 || table.y_coords.len() < 2 {
        return TableQualityScore::default();
    }
    let visual_support = score_visual_support(features, table);
    let stats = collect_span_stats(features, table);
    let cleanliness = score_cleanliness(&stats);
    let occupancy_alignment = score_occupancy_and_structure(table, &stats);
    let semantic_signal = score_semantic_signal(features, table, &stats);
    let prose_penalty = score_prose_penalty(features, table, &stats, visual_support);
    TableQualityScore {
        visual_support,
        cleanliness,
        occupancy_alignment,
        semantic_signal,
        prose_penalty,
    }
}

pub(crate) fn score_rotated_bundle(
    features: &PageFeatures<'_>,
    bundle: &RotatedTableBundle,
) -> TableQualityScore {
    let mut best = TableQualityScore::default();
    for node in &bundle.nodes {
        if let LayoutNode::Table(table) = node
            && !table.is_text_block()
        {
            let candidate = score_finalized_rotated_table(features, table);
            if candidate.total() > best.total() {
                best = candidate;
            }
        }
    }
    best
}

fn score_finalized_rotated_table(features: &PageFeatures<'_>, table: &Table) -> TableQualityScore {
    let total_cells = table.cells.len().max(1);
    let filled_cells = table.cells.iter().filter(|c| !c.is_empty()).count();
    let occ_score = ((filled_cells * 130) / total_cells).min(130) as u16;
    let struct_bonus = if table.row_count() >= 2 && table.col_count() >= 2 {
        70
    } else {
        25
    };
    let visual_support = if table.is_borderless { 90 } else { 220 };
    let caption_bonus = if has_adjacent_table_caption(features, table.bbox) {
        60
    } else {
        0
    };
    TableQualityScore {
        visual_support,
        cleanliness: 220,
        occupancy_alignment: occ_score.saturating_add(struct_bonus).min(200),
        semantic_signal: (55u16).saturating_add(caption_bonus).min(150),
        prose_penalty: 0,
    }
}

struct TableSpanStats {
    total_spans: usize,
    severe_cuts: usize,
    soft_cuts: usize,
    filled_cells: usize,
    rows_with_multi_cells: usize,
    undersegmented_numeric_cells: usize,
    horiz_undersegmented_numeric_cells: usize,
    header_filled: usize,
    header_bold: usize,
    header_numeric: usize,
    header_sentence_end: usize,
    body_filled: usize,
    body_numeric: usize,
    sentence_cells: usize,
    has_image: bool,
}

fn collect_span_stats(features: &PageFeatures<'_>, table: &Table) -> TableSpanStats {
    let mut cell_chars = vec![0usize; table.cells.len()];
    let mut cell_alpha = vec![0usize; table.cells.len()];
    let mut cell_bold = vec![false; table.cells.len()];
    let mut cell_numeric = vec![false; table.cells.len()];
    let mut cell_sentence = vec![false; table.cells.len()];
    let mut cell_numeric_spans: Vec<Vec<(f32, f32, f32, f32)>> =
        vec![Vec::new(); table.cells.len()];
    let mut total_spans = 0usize;
    let mut severe_cuts = 0usize;
    let mut soft_cuts = 0usize;

    for span in &features.filtered.spans {
        if span.is_empty()
            || span.is_whitespace_only()
            || is_diagonal_watermark_span(span)
            || !table.bbox.contains_center_of(span.bbox)
        {
            continue;
        }
        total_spans += 1;
        let row_idx = locate_row_for_y(table, span.bbox.center().1.0);
        let col_idx = locate_col_for_x(table, span.bbox.center().0.0);
        let (severe, soft) = count_span_column_cuts(table, row_idx, span);
        severe_cuts += severe;
        soft_cuts += soft;
        if let Some(cid) = table.cell_id_at(row_idx, col_idx) {
            update_cell_metrics(
                cid.index(),
                span,
                &mut cell_chars,
                &mut cell_alpha,
                &mut cell_bold,
                &mut cell_numeric,
                &mut cell_sentence,
                &mut cell_numeric_spans,
            );
        }
    }

    summarize_cell_stats(
        features,
        table,
        total_spans,
        severe_cuts,
        soft_cuts,
        &cell_chars,
        &cell_alpha,
        &cell_bold,
        &cell_numeric,
        &cell_sentence,
        &cell_numeric_spans,
    )
}

#[allow(clippy::too_many_arguments)]
fn update_cell_metrics(
    idx: usize,
    span: &StyledSpan,
    cell_chars: &mut [usize],
    cell_alpha: &mut [usize],
    cell_bold: &mut [bool],
    cell_numeric: &mut [bool],
    cell_sentence: &mut [bool],
    cell_numeric_spans: &mut [Vec<(f32, f32, f32, f32)>],
) {
    let trimmed = span.text.trim();
    if trimmed.is_empty() {
        return;
    }
    let chars = trimmed.chars().count();
    let alpha = trimmed.chars().filter(|c| c.is_alphabetic()).count();
    cell_chars[idx] += chars;
    cell_alpha[idx] += alpha;
    if span.is_bold {
        cell_bold[idx] = true;
    }
    if is_numeric_value(trimmed) || looks_numeric_or_quantity_cell(trimmed) {
        cell_numeric[idx] = true;
        cell_numeric_spans[idx].push((
            span.baseline.0,
            span.bbox.left.0,
            span.bbox.right.0,
            span.font_size.0,
        ));
    }
    if trimmed.ends_with(['.', '。', '!', '?', '！', '？']) {
        cell_sentence[idx] = true;
    }
}

#[allow(clippy::too_many_arguments)]
fn summarize_cell_stats(
    features: &PageFeatures<'_>,
    table: &Table,
    total_spans: usize,
    severe_cuts: usize,
    soft_cuts: usize,
    cell_chars: &[usize],
    cell_alpha: &[usize],
    cell_bold: &[bool],
    cell_numeric: &[bool],
    cell_sentence: &[bool],
    cell_numeric_spans: &[Vec<(f32, f32, f32, f32)>],
) -> TableSpanStats {
    let mut filled_cells = 0usize;
    let mut header_filled = 0usize;
    let mut header_bold = 0usize;
    let mut header_numeric = 0usize;
    let mut header_sentence_end = 0usize;
    let mut body_filled = 0usize;
    let mut body_numeric = 0usize;
    let mut sentence_cells = 0usize;
    let mut undersegmented_numeric_cells = 0usize;
    let mut horiz_undersegmented_numeric_cells = 0usize;

    for (idx, cell) in table.cells.iter().enumerate() {
        if cell_chars[idx] == 0 {
            continue;
        }
        filled_cells += 1;
        if cell.row == 0 {
            header_filled += 1;
            header_bold += usize::from(cell_bold[idx]);
            header_numeric += usize::from(cell_numeric[idx]);
            header_sentence_end += usize::from(cell_sentence[idx]);
        } else {
            body_filled += 1;
            body_numeric += usize::from(cell_numeric[idx]);
            let horiz_gaps = count_horiz_undersegmented_numeric_gaps(&cell_numeric_spans[idx]);
            if horiz_gaps > 0 {
                horiz_undersegmented_numeric_cells += horiz_gaps;
            } else if is_undersegmented_numeric_cell(&cell_numeric_spans[idx]) {
                undersegmented_numeric_cells += 1;
            }
        }
        if cell_sentence[idx] && cell_alpha[idx] >= 24 {
            sentence_cells += 1;
        }
    }

    let rows_with_multi_cells = count_multi_cell_rows(table, cell_chars);
    let has_image = features
        .filtered
        .images
        .iter()
        .any(|img| img.bbox.intersection_percent(table.bbox) > 0.5);

    TableSpanStats {
        total_spans,
        severe_cuts,
        soft_cuts,
        filled_cells,
        rows_with_multi_cells,
        undersegmented_numeric_cells,
        horiz_undersegmented_numeric_cells,
        header_filled,
        header_bold,
        header_numeric,
        header_sentence_end,
        body_filled,
        body_numeric,
        sentence_cells,
        has_image,
    }
}

fn count_horiz_undersegmented_numeric_gaps(entries: &[(f32, f32, f32, f32)]) -> usize {
    if entries.len() < 2 {
        return 0;
    }
    let mut sorted = entries.to_vec();
    sorted.sort_by(|a, b| a.1.total_cmp(&b.1));
    let mut rows: Vec<(f32, f32, f32, usize)> = Vec::new();
    for (baseline, left, right, fs) in sorted {
        let y_tol = (fs * 0.45).max(3.5);
        let x_gap_min = (fs * 0.75).max(5.5);
        if let Some(row) = rows.iter_mut().find(|r| (r.0 - baseline).abs() <= y_tol) {
            if left - row.1 >= x_gap_min {
                row.3 += 1;
            }
            row.1 = row.1.max(right);
            row.2 = row.2.max(fs);
        } else {
            rows.push((baseline, right, fs, 0));
        }
    }
    rows.into_iter().map(|r| r.3).max().unwrap_or(0)
}

fn is_undersegmented_numeric_cell(entries: &[(f32, f32, f32, f32)]) -> bool {
    if entries.len() < 2 {
        return false;
    }
    let mut baselines: Vec<f32> = Vec::new();
    for &(b, _, _, fs) in entries {
        let tol = (fs * 0.45).max(3.5);
        if !baselines.iter().any(|&prev| (prev - b).abs() <= tol) {
            baselines.push(b);
            if baselines.len() >= 2 {
                return true;
            }
        }
    }
    false
}

fn count_multi_cell_rows(table: &Table, cell_chars: &[usize]) -> usize {
    let mut multi = 0usize;
    for row in &table.rows {
        let mut occupied = 0usize;
        let mut prev_id = None;
        for &cid in &row.cell_ids {
            if prev_id == Some(cid) {
                continue;
            }
            prev_id = Some(cid);
            if cell_chars.get(cid.index()).copied().unwrap_or(0) > 0 {
                occupied += 1;
            }
        }
        if occupied >= 2 {
            multi += 1;
        }
    }
    multi
}

fn locate_row_for_y(table: &Table, y: f32) -> usize {
    let rows = table.row_count();
    if rows <= 1 {
        return 0;
    }
    for r in 0..rows {
        if r + 1 < table.y_coords.len() && y >= table.y_coords[r + 1] {
            return r;
        }
    }
    rows - 1
}

fn locate_col_for_x(table: &Table, x: f32) -> usize {
    let cols = table.col_count();
    if cols <= 1 {
        return 0;
    }
    for c in 0..cols {
        if c + 1 < table.x_coords.len() && x <= table.x_coords[c + 1] {
            return c;
        }
    }
    cols - 1
}

fn count_span_column_cuts(table: &Table, row_idx: usize, span: &StyledSpan) -> (usize, usize) {
    if table.x_coords.len() <= 2 {
        return (0, 0);
    }
    let has_whitespace = span.text.trim().chars().any(is_pdf_whitespace);
    let mut severe = 0usize;
    let mut soft = 0usize;
    for c in 1..table.x_coords.len() - 1 {
        let x = table.x_coords[c];
        if span.bbox.left.0 >= x - SLICE_MARGIN_PT || span.bbox.right.0 <= x + SLICE_MARGIN_PT {
            continue;
        }
        let merged = table.cell_id_at(row_idx, c - 1) == table.cell_id_at(row_idx, c);
        if merged {
            continue;
        }
        let is_top_group_header = row_idx == 0 && !is_numeric_value(span.text.trim());
        if has_whitespace || is_top_group_header {
            soft += 1;
        } else {
            severe += 1;
        }
    }
    (severe, soft)
}

fn score_visual_support(features: &PageFeatures<'_>, table: &Table) -> u16 {
    let table_w = table.bbox.width().0.max(1.0);
    let table_h = table.bbox.height().0.max(1.0);
    let y_score = score_horizontal_visual_support(features, table, table_w);
    let hit_x = table
        .x_coords
        .iter()
        .filter(|&&x| has_vertical_visual_at(features, table.bbox, table_h, x))
        .count();
    let x_score = (hit_x * 130) / table.x_coords.len().max(1);
    (y_score + x_score).min(300) as u16
}

fn score_horizontal_visual_support(
    features: &PageFeatures<'_>,
    table: &Table,
    table_w: f32,
) -> usize {
    let ny = table.y_coords.len();
    if ny < 2 {
        return 0;
    }
    let top_hit = usize::from(has_horizontal_visual_at(
        features,
        table.bbox,
        table_w,
        table.y_coords[0],
    ));
    let bottom_hit = usize::from(has_horizontal_visual_at(
        features,
        table.bbox,
        table_w,
        table.y_coords[ny - 1],
    ));
    let outer_score = (top_hit + bottom_hit) * 40;
    let internal = &table.y_coords[1..ny - 1];
    if internal.is_empty() {
        return outer_score;
    }
    let internal_hits = internal
        .iter()
        .filter(|&&y| has_horizontal_visual_at(features, table.bbox, table_w, y))
        .count();
    let base_internal = if internal_hits > 0 { 50 } else { 0 };
    let ratio_internal = (internal_hits * 40) / internal.len().max(1);
    outer_score + base_internal + ratio_internal
}

fn has_horizontal_visual_at(
    features: &PageFeatures<'_>,
    table_box: BBox,
    table_w: f32,
    y: f32,
) -> bool {
    let min_cov = table_w * 0.35;
    let line_hit = features.filtered.lines.iter().any(|line| {
        if line.orientation != LineOrientation::Horizontal {
            return false;
        }
        let b = line.bbox();
        (b.center().1.0 - y).abs() <= LINE_AXIS_TOL
            && overlap_1d(b.left.0, b.right.0, table_box.left.0, table_box.right.0) >= min_cov
    });
    if line_hit {
        return true;
    }
    features.coalesced_rects.iter().any(|rect| {
        !rect.fill_color.is_transparent()
            && !is_near_white(rect.fill_color)
            && ((rect.bbox.top.0 - y).abs() <= LINE_AXIS_TOL
                || (rect.bbox.bottom.0 - y).abs() <= LINE_AXIS_TOL)
            && overlap_1d(
                rect.bbox.left.0,
                rect.bbox.right.0,
                table_box.left.0,
                table_box.right.0,
            ) >= min_cov
    })
}

fn has_vertical_visual_at(
    features: &PageFeatures<'_>,
    table_box: BBox,
    table_h: f32,
    x: f32,
) -> bool {
    let min_line_cov = table_h * 0.30;
    let line_hit = features.filtered.lines.iter().any(|line| {
        if line.orientation != LineOrientation::Vertical {
            return false;
        }
        let b = line.bbox();
        (b.center().0.0 - x).abs() <= LINE_AXIS_TOL
            && overlap_1d(b.bottom.0, b.top.0, table_box.bottom.0, table_box.top.0) >= min_line_cov
    });
    if line_hit {
        return true;
    }
    let min_rect_cov = table_h * 0.20;
    features.coalesced_rects.iter().any(|rect| {
        !rect.fill_color.is_transparent()
            && !is_near_white(rect.fill_color)
            && ((rect.bbox.left.0 - x).abs() <= LINE_AXIS_TOL
                || (rect.bbox.right.0 - x).abs() <= LINE_AXIS_TOL)
            && overlap_1d(
                rect.bbox.bottom.0,
                rect.bbox.top.0,
                table_box.bottom.0,
                table_box.top.0,
            ) >= min_rect_cov
    })
}

fn overlap_1d(a0: f32, a1: f32, b0: f32, b1: f32) -> f32 {
    (a1.min(b1) - a0.max(b0)).max(0.0)
}

fn score_cleanliness(stats: &TableSpanStats) -> u16 {
    if stats.total_spans == 0 {
        return if stats.has_image { 160 } else { 0 };
    }
    let penalty_units = (stats.severe_cuts * 2 + stats.soft_cuts) as f32;
    let ratio = (1.0 - penalty_units / (stats.total_spans as f32 * 1.5)).clamp(0.0, 1.0);
    (ratio * 250.0).round() as u16
}

fn score_occupancy_and_structure(table: &Table, stats: &TableSpanStats) -> u16 {
    let total_cells = table.cells.len().max(1);
    let occ_ratio = (stats.filled_cells as f32 / total_cells as f32).min(1.0);
    let occ_score = (occ_ratio * 130.0).round() as u16;
    let mut structure = 0u16;
    if table.row_count() >= 2 && table.col_count() >= 2 {
        structure += 30;
    }
    let has_micro_col = table.x_coords.windows(2).any(|w| w[1] - w[0] < 8.0);
    if !has_micro_col {
        structure += 20;
    }
    let multi_ratio = stats.rows_with_multi_cells as f32 / table.row_count().max(1) as f32;
    structure += (multi_ratio * 20.0).round() as u16;
    let horiz_underseg_penalty = (stats.horiz_undersegmented_numeric_cells as u16 * 35).min(140);
    let vert_underseg_penalty = if stats.undersegmented_numeric_cells >= 2 {
        (stats.undersegmented_numeric_cells as u16 * 25).min(80)
    } else {
        0
    };
    let underseg_penalty = horiz_underseg_penalty
        .saturating_add(vert_underseg_penalty)
        .min(140);
    occ_score
        .saturating_add(structure)
        .saturating_sub(underseg_penalty)
        .min(200)
}

fn score_semantic_signal(
    features: &PageFeatures<'_>,
    table: &Table,
    stats: &TableSpanStats,
) -> u16 {
    let mut score = 0u16;
    if has_adjacent_table_caption(features, table.bbox) {
        score += 60;
    }
    let distinct_header = stats.header_filled >= 2
        && stats.header_sentence_end == 0
        && (stats.header_bold * 2 >= stats.header_filled
            || (stats.header_numeric == 0 && stats.body_numeric >= 2));
    if distinct_header {
        score += 55;
    }
    if stats.body_numeric >= 2 || (stats.body_filled >= 4 && stats.rows_with_multi_cells >= 2) {
        score += 35;
    }
    score.min(150)
}

fn score_prose_penalty(
    features: &PageFeatures<'_>,
    table: &Table,
    stats: &TableSpanStats,
    visual_support: u16,
) -> u16 {
    let mut penalty = 0u16;
    if stats.total_spans < 2 && !stats.has_image {
        penalty += 180;
    }
    if visual_support < 160
        && stats.body_numeric == 0
        && stats.filled_cells > 0
        && stats.sentence_cells >= 3
        && stats.sentence_cells * 3 >= stats.filled_cells
        && !has_adjacent_table_caption(features, table.bbox)
    {
        let ratio = (stats.sentence_cells as f32 / stats.filled_cells as f32).min(1.0);
        penalty += (ratio * 220.0).round() as u16;
    }
    penalty.min(250)
}

fn has_adjacent_table_caption(features: &PageFeatures<'_>, bbox: BBox) -> bool {
    features.caption_anchors.iter().any(|caption| {
        caption.kind == CaptionKind::Table
            && caption.bbox.horizontal_overlap(bbox) > 0.0
            && ((caption.bbox.bottom.0 >= bbox.top.0 - 4.0
                && caption.bbox.bottom.0 - bbox.top.0 <= CAPTION_MAX_GAP_PT)
                || (bbox.bottom.0 >= caption.bbox.top.0 - 4.0
                    && bbox.bottom.0 - caption.bbox.top.0 <= CAPTION_MAX_GAP_PT))
    })
}
