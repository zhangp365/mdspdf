// SPDX-License-Identifier: MPL-2.0
// Derived in part from veraPDF-wcag-algs (https://github.com/veraPDF/veraPDF-wcag-algs),
// licensed under MPL-2.0 (see LICENSE-MPL-2.0).

pub mod bordered;
mod bordered_refine;
pub(crate) mod chart_guard;
pub mod cluster;
pub(crate) mod column_labels;
pub mod grid;
pub(crate) mod pre_arbiter;
pub(crate) mod projection;
pub(crate) mod proposers;
mod rotated;
pub(crate) mod row_segment;
pub(crate) mod scoring;
pub mod split;

use crate::layout::{features, filter::FilteredPage};
pub use crate::markdown::{render_gfm_table, render_html_table};
use crate::model::{
    BBox, CellId, ImageNode, LayoutConfig, LayoutNode, RotationDeg, StyledSpan, Table, TableMethod,
    VectorLine,
};

pub const TABLE_BORDER_EPSILON: f32 = 0.6;
pub const MIN_CELL_CONTENT_INTERSECTION_PERCENT: f32 = 0.6;
pub const TABLE_OVERLAP_THRESHOLD: f32 = 0.01;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableRefinement {
    /// The proposer has established explicit row and column boundaries.
    Preserve,
    /// Keep ruled rows while inferring columns inside coarse cells.
    Columns,
    /// Infer wrapped records while retaining the proposed columns.
    Rows,
    /// Infer both records and additional columns inside coarse cells.
    RowsAndColumns,
}

pub(crate) fn is_diagonal_text_rotation(rotation: RotationDeg) -> bool {
    let rem = rotation.value() % 90.0;
    rem > 10.0 && rem < 80.0
}

pub(crate) fn is_diagonal_watermark_span(span: &StyledSpan) -> bool {
    if !is_diagonal_text_rotation(span.rotation) {
        return false;
    }
    let h = span.bbox.height().0;
    h >= 28.0 && (span.font_size.0 >= 36.0 || h > span.font_size.0 * 1.4)
}

pub(crate) fn is_background_overlay_span(
    span: &StyledSpan,
    all_spans: &[StyledSpan],
    median_height: f32,
) -> bool {
    if is_diagonal_watermark_span(span) {
        return true;
    }
    let h = span.bbox.height().0;
    let tall_limit = (median_height * 4.0).max(48.0);
    if h < tall_limit {
        return false;
    }
    if span.rotation.value() > 10.0 && span.font_size.0 < h * 0.4 {
        return true;
    }
    let mut covered_baselines: Vec<f32> = Vec::new();
    for other in all_spans {
        if other.is_empty()
            || other.is_whitespace_only()
            || other.bbox.height().0 >= h * 0.5
            || !span.bbox.overlaps(other.bbox)
        {
            continue;
        }
        let base = other.baseline.0;
        if !covered_baselines.iter().any(|&b| (b - base).abs() <= 4.0) {
            covered_baselines.push(base);
            if covered_baselines.len() >= 3 {
                return true;
            }
        }
    }
    false
}

pub(crate) fn median_span_height(spans: &[StyledSpan]) -> f32 {
    let mut heights: Vec<f32> = spans
        .iter()
        .filter(|s| !s.is_empty() && !s.is_whitespace_only() && !is_diagonal_watermark_span(s))
        .map(|s| s.bbox.height().0)
        .filter(|&h| h > 0.0)
        .collect();
    if heights.is_empty() {
        return 10.0;
    }
    heights.sort_by(f32::total_cmp);
    heights[heights.len() / 2]
}

#[derive(Clone, Debug, Default)]
pub struct TableBordersCollection {
    entries: Vec<TableBorderEntry>,
}

#[derive(Clone, Debug)]
pub struct TableBorderEntry {
    pub table: Table,
    pub double_rule_ys: Vec<f32>,
    pub used_line_indices: Vec<usize>,
    pub refinement: TableRefinement,
}

impl TableBordersCollection {
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    pub fn from_grids(grids: Vec<grid::DetectedGrid>) -> Self {
        let mut col = Self::new();
        for g in grids {
            col.push_entry(TableBorderEntry {
                table: g.table,
                double_rule_ys: g.double_rule_ys,
                used_line_indices: g.used_line_indices,
                refinement: TableRefinement::RowsAndColumns,
            });
        }
        col
    }

    pub fn push_table(&mut self, table: Table) {
        let refinement = if table.is_borderless {
            TableRefinement::Rows
        } else {
            TableRefinement::RowsAndColumns
        };
        self.push_entry(TableBorderEntry {
            table,
            double_rule_ys: Vec::new(),
            used_line_indices: Vec::new(),
            refinement,
        });
    }

    pub fn push_non_overlapping(&mut self, table: Table, double_rule_ys: Vec<f32>) -> bool {
        let refinement = if table.is_borderless {
            TableRefinement::Rows
        } else {
            TableRefinement::RowsAndColumns
        };
        self.push_non_overlapping_entry(TableBorderEntry {
            table,
            double_rule_ys,
            used_line_indices: Vec::new(),
            refinement,
        })
    }

    pub fn push_non_overlapping_entry(&mut self, entry: TableBorderEntry) -> bool {
        let overlaps_existing = self.entries.iter().any(|existing| {
            existing.table.bbox.intersection_percent(entry.table.bbox) > TABLE_OVERLAP_THRESHOLD
                || entry.table.bbox.intersection_percent(existing.table.bbox)
                    > TABLE_OVERLAP_THRESHOLD
        });
        if overlaps_existing {
            return false;
        }
        self.push_entry(entry);
        true
    }

    pub fn push_entry(&mut self, entry: TableBorderEntry) {
        self.entries.push(entry);
        self.sort_entries();
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn entries(&self) -> &[TableBorderEntry] {
        &self.entries
    }

    pub fn entries_mut(&mut self) -> &mut [TableBorderEntry] {
        &mut self.entries
    }

    pub fn find_table_index(&self, bbox: BBox) -> Option<usize> {
        self.entries.iter().position(|entry| {
            bbox.intersection_percent(entry.table.bbox) > MIN_CELL_CONTENT_INTERSECTION_PERCENT
        })
    }

    pub fn remove(&mut self, index: usize) -> TableBorderEntry {
        self.entries.remove(index)
    }

    fn sort_entries(&mut self) {
        self.entries.sort_by(|a, b| {
            b.table
                .bbox
                .top
                .0
                .total_cmp(&a.table.bbox.top.0)
                .then_with(|| a.table.bbox.left.0.total_cmp(&b.table.bbox.left.0))
                .then_with(|| b.table.bbox.area().total_cmp(&a.table.bbox.area()))
        });
    }
}

pub fn find_table_cells_for_bbox(table: &Table, bbox: BBox) -> Vec<CellId> {
    let Some((x_left, x_right, y_top, y_bottom)) = locate_grid_span(table, bbox) else {
        return Vec::new();
    };
    let row_idx = best_row_for_bbox(table, y_top, y_bottom, bbox);
    let mut cell_ids = Vec::new();
    for x_idx in x_left..x_right {
        if let Some(id) = table.cell_id_at(row_idx, x_idx)
            && !cell_ids.contains(&id)
        {
            cell_ids.push(id);
        }
    }
    cell_ids
}

pub fn find_single_table_cell_for_bbox(table: &Table, bbox: BBox) -> Option<CellId> {
    let (x_left, x_right, y_top, y_bottom) = locate_grid_span(table, bbox)?;
    for x_idx in x_left..x_right {
        for y_idx in y_top..y_bottom {
            if let Some(id) = table.cell_id_at(y_idx, x_idx)
                && let Some(cell) = table.cells.get(id.index())
                && bbox.intersection_percent(cell.bbox) > MIN_CELL_CONTENT_INTERSECTION_PERCENT
            {
                return Some(id);
            }
        }
    }
    None
}

fn locate_grid_span(table: &Table, bbox: BBox) -> Option<(usize, usize, usize, usize)> {
    let x_len = table.x_coords.len();
    let y_len = table.y_coords.len();
    if x_len < 2 || y_len < 2 {
        return None;
    }
    let mut x_left = closest_left_x(table, bbox.left.0);
    let mut x_right = closest_right_x(table, bbox.right.0);
    let mut y_top = closest_top_y(table, bbox.top.0);
    let mut y_bottom = closest_bottom_y(table, bbox.bottom.0);
    if x_left == (x_len - 1) as isize
        || y_top == (y_len - 1) as isize
        || x_right == 0
        || y_bottom == 0
    {
        return None;
    }
    if x_left < 0 {
        x_left = 0;
    }
    if y_top < 0 {
        y_top = 0;
    }
    if x_right >= x_len as isize {
        x_right = (x_len - 1) as isize;
    }
    if y_bottom >= y_len as isize {
        y_bottom = (y_len - 1) as isize;
    }
    while x_left >= x_right {
        x_left = (x_left - 1).max(0);
        x_right = (x_right + 1).min((x_len - 1) as isize);
        if x_left == 0 && x_right == (x_len - 1) as isize {
            break;
        }
    }
    while y_top >= y_bottom {
        y_top = (y_top - 1).max(0);
        y_bottom = (y_bottom + 1).min((y_len - 1) as isize);
        if y_top == 0 && y_bottom == (y_len - 1) as isize {
            break;
        }
    }
    Some((
        x_left as usize,
        x_right as usize,
        y_top as usize,
        y_bottom as usize,
    ))
}

fn closest_left_x(table: &Table, x: f32) -> isize {
    for i in (0..table.x_coords.len()).rev() {
        let left = table.x_coords[i] - 0.5 * table.x_widths[i];
        if x >= left - TABLE_BORDER_EPSILON {
            return i as isize;
        }
    }
    -1
}

fn closest_right_x(table: &Table, x: f32) -> isize {
    for i in 0..table.x_coords.len() {
        let right = table.x_coords[i] + 0.5 * table.x_widths[i];
        if x <= right + TABLE_BORDER_EPSILON {
            return i as isize;
        }
    }
    table.x_coords.len() as isize
}

fn closest_top_y(table: &Table, y: f32) -> isize {
    for i in (0..table.y_coords.len()).rev() {
        let top = table.y_coords[i] + 0.5 * table.y_widths[i];
        if y <= top + TABLE_BORDER_EPSILON {
            return i as isize;
        }
    }
    -1
}

fn closest_bottom_y(table: &Table, y: f32) -> isize {
    for i in 0..table.y_coords.len() {
        let bottom = table.y_coords[i] - 0.5 * table.y_widths[i];
        if y >= bottom - TABLE_BORDER_EPSILON {
            return i as isize;
        }
    }
    table.y_coords.len() as isize
}

fn best_row_for_bbox(table: &Table, y_top: usize, y_bottom: usize, bbox: BBox) -> usize {
    if y_top + 1 >= y_bottom {
        return y_top.min(table.rows.len().saturating_sub(1));
    }
    let mut best_row = y_top;
    let mut best_pct = f32::NEG_INFINITY;
    for r in y_top..y_bottom.min(table.rows.len()) {
        let pct = bbox.vertical_intersection_percent(table.rows[r].bbox);
        if pct > best_pct {
            best_pct = pct;
            best_row = r;
        }
    }
    best_row
}

#[derive(Clone, Debug, Default)]
pub struct TableExtractionHints {
    pub rejected_chart_boxes: Vec<BBox>,
    pub one_cell_frames: Vec<BBox>,
}

pub fn extract_page_tables(
    filtered: &mut FilteredPage,
    used_lines: &mut [bool],
    config: &LayoutConfig,
) -> Vec<LayoutNode> {
    extract_page_tables_with_hints(filtered, used_lines, config).0
}

pub(crate) use features::is_cad_blueprint_page;

pub fn extract_page_tables_with_hints(
    filtered: &mut FilteredPage,
    used_lines: &mut [bool],
    config: &LayoutConfig,
) -> (Vec<LayoutNode>, TableExtractionHints) {
    if is_cad_blueprint_page(filtered) {
        return (Vec::new(), TableExtractionHints::default());
    }
    let (mut rotated_nodes, mut rotated_hints) =
        rotated::extract_local_rotated_tables(filtered, used_lines, config);
    let (upright_nodes, upright_hints) =
        extract_upright_page_tables_with_hints(filtered, used_lines, config);
    rotated_nodes.extend(upright_nodes);
    rotated_hints
        .rejected_chart_boxes
        .extend(upright_hints.rejected_chart_boxes);
    rotated_hints
        .one_cell_frames
        .extend(upright_hints.one_cell_frames);
    (rotated_nodes, rotated_hints)
}

pub(super) fn extract_upright_page_tables_with_hints(
    filtered: &mut FilteredPage,
    used_lines: &mut [bool],
    config: &LayoutConfig,
) -> (Vec<LayoutNode>, TableExtractionHints) {
    let (mut collection, hints) = build_table_collection_with_hints(filtered, used_lines, config);
    if collection.is_empty() {
        return (Vec::new(), hints);
    }
    let items = pack_filtered_items(filtered);
    let ctx = bordered::TableProcessContext {
        page: filtered.page,
        rects: &filtered.rects,
        links: &filtered.links,
        config,
        demote_one_cell: true,
    };
    let output = bordered::process_table_borders(items, &mut collection, &ctx);
    for idx in output.consumed_line_indices {
        if let Some(slot) = used_lines.get_mut(idx) {
            *slot = true;
        }
    }
    mark_table_interior_lines(&output.emitted_nodes, &filtered.lines, used_lines);
    unpack_remaining_items(output.remaining_items, filtered);
    (output.emitted_nodes, hints)
}

fn detect_filtered_page_grids_with_rejected(
    filtered: &FilteredPage,
    used_lines: &[bool],
) -> (Vec<grid::DetectedGrid>, Vec<BBox>) {
    let grid_result = grid::detect_page_grids_with_spans(
        filtered.page,
        filtered.page_box,
        &filtered.lines,
        used_lines,
        &filtered.spans,
    );
    let mut accepted = Vec::new();
    let mut rejected = Vec::new();
    for g in grid_result.grids {
        if chart_guard::looks_like_chart_plot_grid(
            &g.table,
            &filtered.spans,
            &filtered.rects,
            &filtered.chart_line_arts,
        ) {
            rejected.push(g.table.bbox);
        } else {
            accepted.push(g);
        }
    }
    (accepted, rejected)
}

fn push_detected_grid(collection: &mut TableBordersCollection, grid: grid::DetectedGrid) {
    collection.push_non_overlapping_entry(TableBorderEntry {
        table: grid.table,
        double_rule_ys: grid.double_rule_ys,
        used_line_indices: grid.used_line_indices,
        refinement: TableRefinement::RowsAndColumns,
    });
}

fn build_table_collection_with_hints(
    filtered: &FilteredPage,
    used_lines: &[bool],
    config: &LayoutConfig,
) -> (TableBordersCollection, TableExtractionHints) {
    let (filtered_grids, rejected_chart_boxes) =
        detect_filtered_page_grids_with_rejected(filtered, used_lines);
    let mut collection = TableBordersCollection::new();
    let mut vertical = cluster::detect_vertical_rule_tables(
        filtered.page,
        &filtered.spans,
        &filtered.lines,
        &filtered.rects,
        used_lines,
        &collection,
    );
    vertical.retain(|candidate| {
        !filtered_grids.iter().any(|grid| {
            candidate.table.bbox.intersection_percent(grid.table.bbox) > 0.95
                && candidate.table.bbox.area() < grid.table.bbox.area() * 0.9
        })
    });
    push_cluster_tables(&mut collection, vertical, true);
    let mut one_cell_grids = Vec::new();
    let mut one_cell_frames = Vec::new();
    for grid in filtered_grids {
        if grid.table.is_one_cell_table() {
            one_cell_frames.push(grid.table.bbox);
            one_cell_grids.push(grid);
        } else {
            push_detected_grid(&mut collection, grid);
        }
    }
    let framed_chart_boxes = collect_framed_chart_boxes(filtered, &one_cell_frames);
    let mut rejected_chart_boxes = rejected_chart_boxes;
    let guarded_count = collection.len();
    collect_ruled_and_shaded_tables(filtered, used_lines, &mut collection);
    collect_borderless_tables(filtered, config, &mut collection);
    prune_tables_inside_framed_charts(
        &mut collection,
        guarded_count,
        &framed_chart_boxes,
        &mut rejected_chart_boxes,
    );
    prune_chart_like_cluster_tables(
        filtered,
        guarded_count,
        &mut collection,
        &mut rejected_chart_boxes,
    );
    for grid in one_cell_grids {
        push_detected_grid(&mut collection, grid);
    }
    (
        collection,
        TableExtractionHints {
            rejected_chart_boxes,
            one_cell_frames,
        },
    )
}

fn collect_framed_chart_boxes(filtered: &FilteredPage, one_cell_frames: &[BBox]) -> Vec<BBox> {
    let mut candidates: Vec<BBox> = one_cell_frames.to_vec();
    for frame in features::detect_rect_frames(&filtered.lines) {
        if !candidates.iter().any(|b| b.is_close_to(frame, 3.0)) {
            candidates.push(frame);
        }
    }
    candidates
        .into_iter()
        .filter(|&frame| {
            chart_guard::is_framed_chart_region(
                frame,
                &filtered.spans,
                &filtered.rects,
                &filtered.chart_line_arts,
                &filtered.lines,
                &filtered.images,
            )
        })
        .collect()
}

fn prune_tables_inside_framed_charts(
    collection: &mut TableBordersCollection,
    start_idx: usize,
    framed_charts: &[BBox],
    rejected_chart_boxes: &mut Vec<BBox>,
) {
    if framed_charts.is_empty() || collection.len() <= start_idx {
        return;
    }
    let mut idx = collection.len();
    while idx > start_idx {
        idx -= 1;
        let tb = collection.entries()[idx].table.bbox;
        if let Some(&frame) = framed_charts
            .iter()
            .find(|&&f| tb.intersection_percent(f) > 0.55)
        {
            collection.remove(idx);
            if !rejected_chart_boxes
                .iter()
                .any(|b| b.is_close_to(frame, 3.0))
            {
                rejected_chart_boxes.push(frame);
            }
        }
    }
}

fn prune_chart_like_cluster_tables(
    filtered: &FilteredPage,
    start_idx: usize,
    collection: &mut TableBordersCollection,
    rejected_chart_boxes: &mut Vec<BBox>,
) {
    if collection.len() <= start_idx {
        return;
    }
    let mut idx = collection.len();
    while idx > start_idx {
        idx -= 1;
        let is_chart = chart_guard::looks_like_chart_plot_grid(
            &collection.entries()[idx].table,
            &filtered.spans,
            &filtered.rects,
            &filtered.chart_line_arts,
        );
        if is_chart {
            let bbox = collection.entries()[idx].table.bbox;
            collection.remove(idx);
            if !rejected_chart_boxes
                .iter()
                .any(|b| b.is_close_to(bbox, 3.0))
            {
                rejected_chart_boxes.push(bbox);
            }
        }
    }
}

pub(crate) struct ClusterTableCandidate {
    pub item: cluster::DetectedClusterTable,
    pub detector: scoring::TableDetectorKind,
    pub refinement: TableRefinement,
}

pub(crate) fn collect_ruled_and_shaded_candidates(
    filtered: &FilteredPage,
    used_lines: &[bool],
    occupied: &TableBordersCollection,
) -> Vec<ClusterTableCandidate> {
    let mut candidates = Vec::new();
    let ruled = cluster::detect_horizontal_rule_tables_with_rects(
        filtered.page,
        filtered.page_box,
        &filtered.spans,
        &filtered.lines,
        &filtered.rects,
        used_lines,
        occupied,
    );
    for item in ruled {
        let detector = if item.table.col_count() == 1 {
            scoring::TableDetectorKind::SingleColumnRule
        } else {
            scoring::TableDetectorKind::HorizontalRule
        };
        candidates.push(ClusterTableCandidate {
            item,
            detector,
            refinement: TableRefinement::Rows,
        });
    }
    extend_cluster_candidates(
        &mut candidates,
        cluster::detect_shaded_header_tables(
            filtered.page,
            &filtered.spans,
            &filtered.lines,
            &filtered.rects,
            used_lines,
            occupied,
        ),
        scoring::TableDetectorKind::ShadedHeader,
        TableRefinement::Rows,
    );
    extend_cluster_candidates(
        &mut candidates,
        cluster::detect_crossed_single_hrule_tables(
            filtered.page,
            &filtered.spans,
            &filtered.lines,
            &filtered.rects,
            used_lines,
            occupied,
        ),
        scoring::TableDetectorKind::CrossedSingleRule,
        TableRefinement::RowsAndColumns,
    );
    extend_cluster_candidates(
        &mut candidates,
        cluster::detect_single_hrule_tables(
            filtered.page,
            filtered.page_box,
            &filtered.spans,
            &filtered.lines,
            &filtered.rects,
            used_lines,
            occupied,
        ),
        scoring::TableDetectorKind::SingleHrule,
        TableRefinement::Rows,
    );
    candidates
}

fn collect_ruled_and_shaded_tables(
    filtered: &FilteredPage,
    used_lines: &[bool],
    collection: &mut TableBordersCollection,
) {
    let candidates = collect_ruled_and_shaded_candidates(filtered, used_lines, collection);
    push_cluster_candidates(collection, candidates);
}

pub(crate) fn collect_borderless_candidates(
    filtered: &FilteredPage,
    config: &LayoutConfig,
    occupied: &TableBordersCollection,
) -> Vec<ClusterTableCandidate> {
    let precision = match config.table_method {
        TableMethod::Cluster => cluster::BorderlessPrecision::Broad,
        TableMethod::Default => cluster::BorderlessPrecision::HighPrecision,
    };
    let Some(scratch) = cluster::prepare_borderless_scratch(&filtered.spans, occupied) else {
        return Vec::new();
    };
    let mut candidates = Vec::new();
    extend_cluster_candidates(
        &mut candidates,
        cluster::detect_cluster_tables_from_scratch(
            filtered.page,
            filtered.page_box,
            &scratch,
            &filtered.rects,
            occupied,
            precision,
        ),
        scoring::TableDetectorKind::BorderlessCluster,
        TableRefinement::Rows,
    );
    extend_cluster_candidates(
        &mut candidates,
        cluster::detect_compact_schema_tables_from_scratch(filtered.page, &scratch, occupied),
        scoring::TableDetectorKind::CompactSchema,
        TableRefinement::Rows,
    );
    extend_cluster_candidates(
        &mut candidates,
        cluster::detect_text_grid_tables_from_scratch(
            filtered.page,
            &filtered.spans,
            &scratch,
            occupied,
        ),
        scoring::TableDetectorKind::TextGrid,
        TableRefinement::Rows,
    );
    candidates
}

fn extend_cluster_candidates(
    out: &mut Vec<ClusterTableCandidate>,
    items: Vec<cluster::DetectedClusterTable>,
    detector: scoring::TableDetectorKind,
    refinement: TableRefinement,
) {
    out.extend(items.into_iter().map(|item| ClusterTableCandidate {
        item,
        detector,
        refinement,
    }));
}

fn collect_borderless_tables(
    filtered: &FilteredPage,
    config: &LayoutConfig,
    collection: &mut TableBordersCollection,
) {
    let candidates = collect_borderless_candidates(filtered, config, collection);
    push_cluster_candidates(collection, candidates);
}

fn push_cluster_candidates(
    collection: &mut TableBordersCollection,
    candidates: Vec<ClusterTableCandidate>,
) {
    for candidate in candidates {
        collection.push_non_overlapping_entry(TableBorderEntry {
            table: candidate.item.table,
            double_rule_ys: candidate.item.double_rule_ys,
            used_line_indices: candidate.item.used_line_indices,
            refinement: candidate.refinement,
        });
    }
}

fn push_cluster_tables(
    collection: &mut TableBordersCollection,
    items: Vec<cluster::DetectedClusterTable>,
    allow_col_subdivide: bool,
) {
    for item in items {
        collection.push_non_overlapping_entry(TableBorderEntry {
            table: item.table,
            double_rule_ys: item.double_rule_ys,
            used_line_indices: item.used_line_indices,
            refinement: if allow_col_subdivide {
                TableRefinement::RowsAndColumns
            } else {
                TableRefinement::Rows
            },
        });
    }
}

pub(crate) fn pack_filtered_items(filtered: &mut FilteredPage) -> Vec<bordered::TableInputItem> {
    let page = filtered.page;
    let spans = std::mem::take(&mut filtered.spans);
    let images = std::mem::take(&mut filtered.images);
    let line_arts = std::mem::take(&mut filtered.line_arts);
    let mut items = Vec::with_capacity(spans.len() + images.len() + line_arts.len());
    items.extend(spans.into_iter().map(bordered::TableInputItem::Span));
    items.extend(images.into_iter().map(|image| {
        bordered::TableInputItem::Image(ImageNode {
            id: None,
            page,
            image,
            alt_text: None,
            asset_file: None,
        })
    }));
    items.extend(line_arts.into_iter().map(bordered::TableInputItem::LineArt));
    items
}

pub(crate) fn unpack_remaining_items(
    items: Vec<bordered::TableInputItem>,
    filtered: &mut FilteredPage,
) {
    for item in items {
        match item {
            bordered::TableInputItem::Span(s) => filtered.spans.push(s),
            bordered::TableInputItem::Image(img) => filtered.images.push(img.image),
            bordered::TableInputItem::LineArt(b) => filtered.line_arts.push(b),
            bordered::TableInputItem::TextLine(_) | bordered::TableInputItem::Line(_) => {}
        }
    }
}

pub(crate) fn mark_table_interior_lines(
    nodes: &[LayoutNode],
    lines: &[VectorLine],
    used_lines: &mut [bool],
) {
    let table_boxes: Vec<BBox> = nodes
        .iter()
        .filter_map(|node| match node {
            LayoutNode::Table(t) if !t.is_text_block() => Some(t.bbox),
            _ => None,
        })
        .collect();
    if table_boxes.is_empty() {
        return;
    }
    for (idx, vl) in lines.iter().enumerate() {
        if used_lines[idx] {
            continue;
        }
        let bbox = vl.bbox();
        if table_boxes
            .iter()
            .any(|&tb| bbox.intersection_percent(tb) > MIN_CELL_CONTENT_INTERSECTION_PERCENT)
        {
            used_lines[idx] = true;
        }
    }
}

#[cfg(test)]
mod cad_guard_tests {
    use super::*;
    use crate::model::{LineOrientation, PageIndex, Pt, Rgba, VectorLine};

    #[test]
    fn dense_regular_table_grid_is_not_classified_as_cad_blueprint() {
        let mut lines = Vec::new();
        for r in 0..30 {
            let y = 100.0 + r as f32 * 20.0;
            for c in 0..14 {
                let x0 = 40.0 + c as f32 * 36.0;
                let x1 = x0 + 35.0;
                for _ in 0..2 {
                    lines.push(VectorLine {
                        start: (Pt(x0), Pt(y)),
                        end: (Pt(x1), Pt(y)),
                        thickness: Pt(0.75),
                        orientation: LineOrientation::Horizontal,
                        is_dashed: false,
                        color: Rgba::BLACK,
                        is_stroked: true,
                    });
                }
            }
        }
        for c in 0..15 {
            let x = 40.0 + c as f32 * 36.0;
            for r in 0..29 {
                let y0 = 100.0 + r as f32 * 20.0;
                let y1 = y0 + 19.0;
                for _ in 0..2 {
                    lines.push(VectorLine {
                        start: (Pt(x), Pt(y0)),
                        end: (Pt(x), Pt(y1)),
                        thickness: Pt(0.75),
                        orientation: LineOrientation::Vertical,
                        is_dashed: false,
                        color: Rgba::BLACK,
                        is_stroked: true,
                    });
                }
            }
        }
        assert!(lines.len() >= 1500);
        let filtered = FilteredPage {
            page: PageIndex::from_zero_based(0),
            page_box: BBox::new(0.0, 0.0, 595.0, 842.0),
            spans: Vec::new(),
            lines,
            rects: Vec::new(),
            images: Vec::new(),
            raster_candidates: Vec::new(),
            line_arts: Vec::new(),
            chart_line_arts: Vec::new(),
            links: Vec::new(),
            replacement_char_ratio: 0.0,
            hidden_text: crate::model::HiddenTextAudit::default(),
            has_dense_math: false,
        };
        assert!(!is_cad_blueprint_page(&filtered));
    }
}
