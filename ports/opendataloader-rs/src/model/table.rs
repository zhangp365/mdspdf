// SPDX-License-Identifier: MPL-2.0
// Derived in part from veraPDF-wcag-algs (https://github.com/veraPDF/veraPDF-wcag-algs),
// licensed under MPL-2.0 (see LICENSE-MPL-2.0).

use super::geometry::{
    BBox, Bounded, NodeId, PageIndex, coords_monotonic_non_decreasing,
    coords_monotonic_non_increasing,
};
use super::node::{LayoutNode, SemanticLevel};
use crate::layout::text_utils::HyphenationPolicy;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CellId(pub usize);

impl CellId {
    pub const fn new(index: usize) -> Self {
        Self(index)
    }

    pub const fn index(self) -> usize {
        self.0
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TableCellKind {
    Header,
    #[default]
    Data,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HeaderScope {
    Column,
    Row,
    Both,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TableMethod {
    #[default]
    Default,
    Cluster,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TableCell {
    pub id: Option<NodeId>,
    pub page: PageIndex,
    pub row: usize,
    pub col: usize,
    pub row_span: usize,
    pub col_span: usize,
    pub bbox: BBox,
    pub kind: TableCellKind,
    pub contents: Vec<LayoutNode>,
}

impl TableCell {
    pub fn new(
        page: PageIndex,
        row: usize,
        col: usize,
        row_span: usize,
        col_span: usize,
        bbox: BBox,
    ) -> Self {
        Self {
            id: None,
            page,
            row,
            col,
            row_span: row_span.max(1),
            col_span: col_span.max(1),
            bbox,
            kind: TableCellKind::Data,
            contents: Vec::new(),
        }
    }

    pub const fn is_header(&self) -> bool {
        matches!(self.kind, TableCellKind::Header)
    }

    pub fn is_empty(&self) -> bool {
        self.contents.is_empty()
    }

    pub fn text(&self) -> String {
        self.contents
            .iter()
            .map(LayoutNode::text)
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub fn text_with_policy(&self, policy: &dyn HyphenationPolicy) -> String {
        self.contents
            .iter()
            .map(|node| node.text_with_policy(policy))
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

impl Bounded for TableCell {
    fn bbox(&self) -> BBox {
        self.bbox
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TableRow {
    pub id: Option<NodeId>,
    pub row_index: usize,
    pub bbox: BBox,
    pub cell_ids: Vec<CellId>,
    pub is_header_row: bool,
}

impl Bounded for TableRow {
    fn bbox(&self) -> BBox {
        self.bbox
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TablePageSegment {
    pub page: PageIndex,
    pub bbox: BBox,
    pub start_row: usize,
    pub row_count: usize,
    pub x_coords: Vec<f32>,
    pub x_widths: Vec<f32>,
    pub y_coords: Vec<f32>,
    pub y_widths: Vec<f32>,
}

impl TablePageSegment {
    pub const fn end_row(&self) -> usize {
        self.start_row + self.row_count
    }

    pub fn local_row(&self, logical_row: usize) -> Option<usize> {
        (logical_row >= self.start_row && logical_row < self.end_row())
            .then_some(logical_row - self.start_row)
    }

    pub fn row_top(&self, local_row: usize) -> f32 {
        self.y_coords[local_row] + 0.5 * self.y_widths[local_row]
    }

    pub fn row_bottom(&self, local_row: usize) -> f32 {
        self.y_coords[local_row + 1] - 0.5 * self.y_widths[local_row + 1]
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Table {
    pub id: Option<NodeId>,
    pub page: PageIndex,
    pub end_page: PageIndex,
    pub bbox: BBox,
    pub col_count: usize,
    pub x_coords: Vec<f32>,
    pub x_widths: Vec<f32>,
    pub y_coords: Vec<f32>,
    pub y_widths: Vec<f32>,
    pub page_segments: Vec<TablePageSegment>,
    pub rows: Vec<TableRow>,
    pub cells: Vec<TableCell>,
    pub is_borderless: bool,
    pub is_text_block: bool,
    pub level: Option<SemanticLevel>,
    pub previous_table_id: Option<NodeId>,
    pub next_table_id: Option<NodeId>,
}

impl Table {
    pub fn row_count(&self) -> usize {
        self.rows.len()
    }

    pub const fn col_count(&self) -> usize {
        self.col_count
    }

    pub fn is_one_cell_table(&self) -> bool {
        self.rows.len() == 1 && self.col_count == 1
    }

    pub fn is_text_block(&self) -> bool {
        self.is_text_block
            || (self.is_one_cell_table()
                && self
                    .cell_at(0, 0)
                    .is_some_and(|cell| !cell.contents.is_empty()))
    }

    pub fn cell_id_at(&self, row: usize, col: usize) -> Option<CellId> {
        self.rows.get(row)?.cell_ids.get(col).copied()
    }

    pub fn cell_at(&self, row: usize, col: usize) -> Option<&TableCell> {
        let id = self.cell_id_at(row, col)?;
        self.cells.get(id.index())
    }

    pub fn cell_at_mut(&mut self, row: usize, col: usize) -> Option<&mut TableCell> {
        let id = self.cell_id_at(row, col)?;
        self.cells.get_mut(id.index())
    }

    pub fn is_cell_origin(&self, row: usize, col: usize) -> bool {
        self.cell_at(row, col)
            .is_some_and(|cell| cell.row == row && cell.col == col)
    }

    pub fn row_segment(&self, row: usize) -> Option<&TablePageSegment> {
        self.page_segments
            .iter()
            .find(|seg| row >= seg.start_row && row < seg.end_row())
    }

    pub fn row_page(&self, row: usize) -> Option<PageIndex> {
        if row >= self.rows.len() {
            return None;
        }
        Some(self.row_segment(row).map_or(self.page, |seg| seg.page))
    }

    pub fn to_single_page_segment(&self) -> TablePageSegment {
        TablePageSegment {
            page: self.page,
            bbox: self.bbox,
            start_row: 0,
            row_count: self.rows.len(),
            x_coords: self.x_coords.clone(),
            x_widths: self.x_widths.clone(),
            y_coords: self.y_coords.clone(),
            y_widths: self.y_widths.clone(),
        }
    }

    pub fn col_left(&self, col: usize) -> f32 {
        self.x_coords[col] - 0.5 * self.x_widths[col]
    }

    pub fn col_right(&self, col: usize) -> f32 {
        self.x_coords[col + 1] + 0.5 * self.x_widths[col + 1]
    }

    pub fn row_top(&self, row: usize) -> f32 {
        if let Some(seg) = self.row_segment(row)
            && let Some(local) = seg.local_row(row)
            && local + 1 < seg.y_coords.len()
            && local + 1 < seg.y_widths.len()
        {
            return seg.row_top(local);
        }
        self.y_coords[row] + 0.5 * self.y_widths[row]
    }

    pub fn row_bottom(&self, row: usize) -> f32 {
        if let Some(seg) = self.row_segment(row)
            && let Some(local) = seg.local_row(row)
            && local + 1 < seg.y_coords.len()
            && local + 1 < seg.y_widths.len()
        {
            return seg.row_bottom(local);
        }
        self.y_coords[row + 1] - 0.5 * self.y_widths[row + 1]
    }

    pub fn has_merged_cells(&self) -> bool {
        self.cells
            .iter()
            .any(|cell| cell.row_span > 1 || cell.col_span > 1)
    }

    pub fn is_simple_table(&self) -> bool {
        if self.has_merged_cells() || self.col_count <= 1 {
            return false;
        }
        let header_rows = self.rows.iter().take_while(|row| row.is_header_row).count();
        if header_rows > 1 {
            return false;
        }
        self.cells.iter().all(|cell| {
            !cell
                .contents
                .iter()
                .any(|n| matches!(n, LayoutNode::List(_) | LayoutNode::Table(_)))
        })
    }

    pub fn is_header_row_by_cells(&self, row: usize) -> bool {
        let Some(table_row) = self.rows.get(row) else {
            return false;
        };
        for col in 0..self.col_count {
            if let Some(cell) = table_row
                .cell_ids
                .get(col)
                .and_then(|id| self.cells.get(id.index()))
                && cell.row == row
                && cell.col == col
                && !cell.is_header()
            {
                return false;
            }
        }
        true
    }

    pub fn header_scope(&self, row: usize, col: usize) -> HeaderScope {
        if self.is_header_row_by_cells(row) {
            if row == 0 && col == 0 {
                HeaderScope::Both
            } else {
                HeaderScope::Column
            }
        } else if col == 0 {
            HeaderScope::Row
        } else {
            HeaderScope::Both
        }
    }

    pub fn verify_geometry(&self) -> bool {
        let row_count = self.rows.len();
        if self.x_coords.len() != self.col_count + 1
            || self.x_widths.len() != self.x_coords.len()
            || self.y_coords.len() != row_count + 1
            || self.y_widths.len() != self.y_coords.len()
            || !coords_monotonic_non_decreasing(&self.x_coords)
            || !coords_monotonic_non_increasing(&self.y_coords)
        {
            return false;
        }
        if !self.page_segments.is_empty() && !self.verify_page_segments(row_count) {
            return false;
        }
        (0..row_count).all(|r| {
            let top = self.row_top(r);
            let bottom = self.row_bottom(r);
            top.is_finite() && bottom.is_finite() && top >= bottom
        })
    }

    fn verify_page_segments(&self, row_count: usize) -> bool {
        let mut expected_row = 0usize;
        for seg in &self.page_segments {
            if seg.start_row != expected_row
                || seg.row_count == 0
                || seg.x_coords.len() != self.col_count + 1
                || seg.x_widths.len() != seg.x_coords.len()
                || seg.y_coords.len() != seg.row_count + 1
                || seg.y_widths.len() != seg.y_coords.len()
                || !coords_monotonic_non_decreasing(&seg.x_coords)
                || !coords_monotonic_non_increasing(&seg.y_coords)
                || !(0..seg.row_count).all(|r| seg.row_top(r) >= seg.row_bottom(r))
            {
                return false;
            }
            expected_row += seg.row_count;
        }
        expected_row == row_count
    }

    pub fn verify_topology(&self) -> bool {
        let row_count = self.rows.len();
        if row_count == 0 || self.col_count == 0 {
            return false;
        }
        let mut seen = vec![vec![None; self.col_count]; row_count];
        for (idx, cell) in self.cells.iter().enumerate() {
            if cell.row_span == 0
                || cell.col_span == 0
                || cell.row + cell.row_span > row_count
                || cell.col + cell.col_span > self.col_count
            {
                return false;
            }
            for seen_row in seen.iter_mut().skip(cell.row).take(cell.row_span) {
                for slot in seen_row.iter_mut().skip(cell.col).take(cell.col_span) {
                    if slot.is_some() {
                        return false;
                    }
                    *slot = Some(CellId::new(idx));
                }
            }
        }
        for (r, row) in self.rows.iter().enumerate() {
            if row.cell_ids.len() != self.col_count {
                return false;
            }
            for (c, &cell_id) in row.cell_ids.iter().enumerate() {
                if seen[r][c] != Some(cell_id) {
                    return false;
                }
            }
        }
        self.verify_geometry()
    }

    pub fn recalculate_coords_from_cells(&mut self) {
        let row_count = self.rows.len();
        let col_count = self.col_count;
        if row_count == 0 || col_count == 0 {
            return;
        }
        let mut y_coords = Vec::with_capacity(row_count + 1);
        y_coords.push(self.row_edge_top(0));
        for r in 0..row_count - 1 {
            y_coords.push(0.5 * (self.row_edge_bottom(r) + self.row_edge_top(r + 1)));
        }
        y_coords.push(self.row_edge_bottom(row_count - 1));
        let mut x_coords = Vec::with_capacity(col_count + 1);
        x_coords.push(self.col_edge_left(0));
        for c in 0..col_count - 1 {
            x_coords.push(0.5 * (self.col_edge_right(c) + self.col_edge_left(c + 1)));
        }
        x_coords.push(self.col_edge_right(col_count - 1));
        self.y_widths = vec![0.0; y_coords.len()];
        self.x_widths = vec![0.0; x_coords.len()];
        self.y_coords = y_coords;
        self.x_coords = x_coords;
    }

    pub fn check_column_separation(&self) -> bool {
        for col in 0..self.col_count.saturating_sub(1) {
            if self.col_edge_right(col) > self.col_edge_left(col + 1) {
                return false;
            }
        }
        true
    }

    pub fn rewrite_bboxes_from_coords(&mut self) {
        if self.x_coords.len() != self.col_count + 1 || self.y_coords.len() != self.rows.len() + 1 {
            return;
        }
        let table_box = BBox::new(
            self.x_coords[0],
            self.y_coords[self.rows.len()],
            self.x_coords[self.col_count],
            self.y_coords[0],
        );
        self.bbox = self.bbox.union(table_box);
        for cell in &mut self.cells {
            let left = self.x_coords[cell.col] - 0.5 * self.x_widths[cell.col];
            let right = self.x_coords[cell.col + cell.col_span]
                + 0.5 * self.x_widths[cell.col + cell.col_span];
            let top = self.y_coords[cell.row] + 0.5 * self.y_widths[cell.row];
            let bottom = self.y_coords[cell.row + cell.row_span]
                - 0.5 * self.y_widths[cell.row + cell.row_span];
            cell.bbox = BBox::new(left, bottom, right, top);
        }
        for r in 0..self.rows.len() {
            let top = self.row_top(r);
            let bottom = self.row_bottom(r);
            self.rows[r].bbox = BBox::new(self.bbox.left.0, bottom, self.bbox.right.0, top);
        }
    }

    pub fn from_cells(
        page: PageIndex,
        row_count: usize,
        col_count: usize,
        cells: Vec<TableCell>,
    ) -> Option<Self> {
        if row_count == 0 || col_count == 0 {
            return None;
        }
        let mut grid = vec![vec![None; col_count]; row_count];
        let mut bbox: Option<BBox> = None;
        for (idx, cell) in cells.iter().enumerate() {
            if cell.row_span == 0
                || cell.col_span == 0
                || cell.row + cell.row_span > row_count
                || cell.col + cell.col_span > col_count
            {
                return None;
            }
            bbox = Some(bbox.map_or(cell.bbox, |acc| acc.union(cell.bbox)));
            for grid_row in grid.iter_mut().skip(cell.row).take(cell.row_span) {
                for slot in grid_row.iter_mut().skip(cell.col).take(cell.col_span) {
                    if slot.is_some() {
                        return None;
                    }
                    *slot = Some(CellId::new(idx));
                }
            }
        }
        let table_bbox = bbox.unwrap_or_default();
        let mut rows = Vec::with_capacity(row_count);
        for (r, row_slots) in grid.into_iter().enumerate() {
            let cell_ids: Option<Vec<CellId>> = row_slots.into_iter().collect();
            let cell_ids = cell_ids?;
            let row_bbox = row_bbox_from_cells(table_bbox, r, &cell_ids, &cells);
            rows.push(TableRow {
                id: None,
                row_index: r,
                bbox: row_bbox,
                cell_ids,
                is_header_row: false,
            });
        }
        let mut table = Self {
            id: None,
            page,
            end_page: page,
            bbox: table_bbox,
            col_count,
            x_coords: Vec::new(),
            x_widths: Vec::new(),
            y_coords: Vec::new(),
            y_widths: Vec::new(),
            page_segments: Vec::new(),
            rows,
            cells,
            is_borderless: false,
            is_text_block: false,
            level: None,
            previous_table_id: None,
            next_table_id: None,
        };
        table.recalculate_coords_from_cells();
        Some(table)
    }

    pub fn text(&self) -> String {
        self.format_rows(|cell| cell.text())
    }

    pub fn text_with_policy(&self, policy: &dyn HyphenationPolicy) -> String {
        self.format_rows(|cell| cell.text_with_policy(policy))
    }

    fn format_rows<F>(&self, cell_text: F) -> String
    where
        F: Fn(&TableCell) -> String,
    {
        let mut row_lines = Vec::with_capacity(self.rows.len());
        for (r, row) in self.rows.iter().enumerate() {
            let mut cols = Vec::with_capacity(self.col_count);
            for (c, &cell_id) in row.cell_ids.iter().enumerate() {
                if let Some(cell) = self.cells.get(cell_id.index())
                    && cell.row == r
                    && cell.col == c
                {
                    cols.push(cell_text(cell).replace('\n', " "));
                }
            }
            if cols.iter().any(|s| !s.is_empty()) {
                row_lines.push(cols.join("\t"));
            }
        }
        row_lines.join("\n")
    }

    fn col_edge_left(&self, col: usize) -> f32 {
        let mut left = f32::INFINITY;
        for (r, row) in self.rows.iter().enumerate() {
            if let Some(cell) = row
                .cell_ids
                .get(col)
                .and_then(|id| self.cells.get(id.index()))
                && cell.row == r
                && cell.col == col
            {
                left = left.min(cell.bbox.left.0);
            }
        }
        if left.is_finite() {
            left
        } else {
            self.bbox.left.0
        }
    }

    fn col_edge_right(&self, col: usize) -> f32 {
        let mut right = f32::NEG_INFINITY;
        for (r, row) in self.rows.iter().enumerate() {
            if let Some(cell) = row
                .cell_ids
                .get(col)
                .and_then(|id| self.cells.get(id.index()))
                && cell.row == r
                && cell.col + cell.col_span == col + 1
            {
                right = right.max(cell.bbox.right.0);
            }
        }
        if right.is_finite() {
            right
        } else {
            self.bbox.right.0
        }
    }

    fn row_edge_top(&self, row_idx: usize) -> f32 {
        let mut top = f32::NEG_INFINITY;
        if let Some(row) = self.rows.get(row_idx) {
            for (c, &id) in row.cell_ids.iter().enumerate() {
                if let Some(cell) = self.cells.get(id.index())
                    && cell.row == row_idx
                    && cell.col == c
                {
                    top = top.max(cell.bbox.top.0);
                }
            }
        }
        if top.is_finite() {
            top
        } else {
            self.bbox.top.0
        }
    }

    fn row_edge_bottom(&self, row_idx: usize) -> f32 {
        let mut bottom = f32::INFINITY;
        if let Some(row) = self.rows.get(row_idx) {
            for (c, &id) in row.cell_ids.iter().enumerate() {
                if let Some(cell) = self.cells.get(id.index())
                    && cell.row + cell.row_span == row_idx + 1
                    && cell.col == c
                {
                    bottom = bottom.min(cell.bbox.bottom.0);
                }
            }
        }
        if bottom.is_finite() {
            bottom
        } else {
            self.bbox.bottom.0
        }
    }
}

fn row_bbox_from_cells(
    table_bbox: BBox,
    row_idx: usize,
    cell_ids: &[CellId],
    cells: &[TableCell],
) -> BBox {
    let mut merged: Option<BBox> = None;
    for (c, &id) in cell_ids.iter().enumerate() {
        if let Some(cell) = cells.get(id.index())
            && cell.row == row_idx
            && cell.col == c
        {
            merged = Some(merged.map_or(cell.bbox, |acc| acc.union(cell.bbox)));
        }
    }
    match merged {
        Some(b) => BBox::new(table_bbox.left.0, b.bottom.0, table_bbox.right.0, b.top.0),
        None => table_bbox,
    }
}

impl Bounded for Table {
    fn bbox(&self) -> BBox {
        self.bbox
    }
}
