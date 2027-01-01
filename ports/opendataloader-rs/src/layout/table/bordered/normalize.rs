use super::{
    TableInputItem, TableProcessContext, cell_assign::process_table_cell_content,
    coarse_rows::normalize_undersegmented_coarse_rows,
};
use crate::layout::{
    line,
    table::{TableBordersCollection, TableRefinement, bordered_refine},
};
use crate::model::{
    BBox, CellId, LayoutConfig, LayoutNode, PageIndex, Table, TableCell, TableRow, TextLine,
};

const MAX_UNDERSEGMENTED_ROWS: usize = 2;
pub(super) const MIN_UNDERSEGMENTED_COLUMNS: usize = 2;
const MIN_UNDERSEGMENTED_TEXT_LINES: usize = 8;
const MIN_ROW_BAND_MISMATCH: usize = 2;
const OVERSIZED_CELL_LINE_COUNT: usize = 4;
const MIN_ROW_BAND_EPSILON: f32 = 3.0;
const ROW_BAND_EPSILON_RATIO: f32 = 0.6;
const ROW_BAND_ASSIGNMENT_EPSILON: f32 = 6.0;
const ROW_ORDER_EPSILON: f32 = 1.5;

pub fn normalize_table_structure(
    raw_page_items: &[TableInputItem],
    table: Table,
    config: &LayoutConfig,
) -> Table {
    let orig_rows = table.row_count();
    let orig_cols = table.col_count();
    let page = table.page;
    let buckets = table
        .cells
        .iter()
        .map(|cell| {
            cell.contents
                .iter()
                .filter_map(layout_node_to_input_item)
                .collect()
        })
        .collect();
    let refinement = if table.is_borderless {
        TableRefinement::Rows
    } else {
        TableRefinement::RowsAndColumns
    };
    let (mut rebuilt, rebuilt_buckets) =
        normalize_table_structure_with_buckets(raw_page_items, table, buckets, config, refinement);
    if rebuilt.row_count() != orig_rows || rebuilt.col_count() != orig_cols {
        let mut empty_col = TableBordersCollection::new();
        let mut consumed = Vec::new();
        let ctx = TableProcessContext {
            page,
            rects: &[],
            links: &[],
            config,
            demote_one_cell: false,
        };
        for (idx, items) in rebuilt_buckets.into_iter().enumerate() {
            if let Some(cell) = rebuilt.cells.get_mut(idx) {
                cell.contents =
                    process_table_cell_content(items, &mut empty_col, &ctx, 1, &mut consumed);
            }
        }
    }
    rebuilt
}

fn layout_node_to_input_item(node: &LayoutNode) -> Option<TableInputItem> {
    match node {
        LayoutNode::TextLine(line) => Some(TableInputItem::TextLine(line.clone())),
        LayoutNode::Image(img) => Some(TableInputItem::Image(img.clone())),
        LayoutNode::LineArt(art) => Some(TableInputItem::LineArt(art.bbox)),
        LayoutNode::Paragraph(para) => para.first_line().cloned().map(TableInputItem::TextLine),
        _ => None,
    }
}

pub(super) fn normalize_table_structure_with_buckets(
    raw_items: &[TableInputItem],
    table: Table,
    orig_buckets: Vec<Vec<TableInputItem>>,
    config: &LayoutConfig,
    refinement: TableRefinement,
) -> (Table, Vec<Vec<TableInputItem>>) {
    if raw_items.is_empty()
        || table.is_text_block()
        || table.is_one_cell_table()
        || refinement == TableRefinement::Preserve
    {
        return (table, orig_buckets);
    }
    let allow_col_subdivide = matches!(
        refinement,
        TableRefinement::Columns | TableRefinement::RowsAndColumns
    );
    let (table, orig_buckets) =
        bordered_refine::subdivide_coarse_columns(table, orig_buckets, allow_col_subdivide);
    if refinement == TableRefinement::Columns
        && !has_undersegmented_record_band(&table, &orig_buckets)
    {
        return (table, orig_buckets);
    }
    if table.col_count() < MIN_UNDERSEGMENTED_COLUMNS {
        return (table, orig_buckets);
    }
    let orig_rows = table.row_count();
    let has_wide_body_cell = table
        .cells
        .iter()
        .any(|c| c.col_span >= 2 && !table.rows.get(c.row).is_some_and(|row| row.is_header_row));
    let (table, orig_buckets) = normalize_undersegmented_coarse_rows(table, orig_buckets, config);
    if table.row_count() > orig_rows {
        if has_wide_body_cell {
            return bordered_refine::subdivide_coarse_columns(
                table,
                orig_buckets,
                allow_col_subdivide,
            );
        }
        return (table, orig_buckets);
    }
    if table.row_count() > MAX_UNDERSEGMENTED_ROWS {
        return (table, orig_buckets);
    }
    let snapshots = collect_column_snapshots(raw_items, &table, config);
    let dense_cols = snapshots
        .iter()
        .filter(|snap| snap.meaningful_line_count >= MIN_UNDERSEGMENTED_TEXT_LINES)
        .count();
    if dense_cols < 2 {
        return (table, orig_buckets);
    }
    let row_bands = collect_row_bands(&table, &snapshots);
    if row_bands.len() < table.row_count() + MIN_ROW_BAND_MISMATCH {
        return (table, orig_buckets);
    }
    let Some((rebuilt, rebuilt_buckets)) = rebuild_table_from_bands(&table, row_bands) else {
        return (table, orig_buckets);
    };
    if !is_replacement_quality_better(&table, &orig_buckets, &rebuilt, &rebuilt_buckets, config) {
        return (table, orig_buckets);
    }
    (rebuilt, rebuilt_buckets)
}

pub(super) fn build_rows_from_grid(
    original: &Table,
    y_coords: &[f32],
    y_widths: &[f32],
    grid: &[Vec<Option<CellId>>],
) -> Option<Vec<TableRow>> {
    let mut rows = Vec::with_capacity(grid.len());
    for (r, slots) in grid.iter().enumerate() {
        let cell_ids: Option<Vec<CellId>> = slots.iter().copied().collect();
        let top = y_coords[r] + 0.5 * y_widths[r];
        let bottom = y_coords[r + 1] - 0.5 * y_widths[r + 1];
        rows.push(TableRow {
            id: None,
            row_index: r,
            bbox: BBox::new(original.bbox.left.0, bottom, original.bbox.right.0, top),
            cell_ids: cell_ids?,
            is_header_row: false,
        });
    }
    Some(rows)
}

struct ColumnSnapshot {
    contents: Vec<TableInputItem>,
    text_lines: Vec<TextLine>,
    meaningful_line_count: usize,
}

fn collect_column_snapshots(
    raw_items: &[TableInputItem],
    table: &Table,
    config: &LayoutConfig,
) -> Vec<ColumnSnapshot> {
    let mut snapshots: Vec<ColumnSnapshot> = (0..table.col_count())
        .map(|_| ColumnSnapshot {
            contents: Vec::new(),
            text_lines: Vec::new(),
            meaningful_line_count: 0,
        })
        .collect();
    for item in raw_items {
        if !table.bbox.contains_center_of(item.bbox()) {
            continue;
        }
        match item {
            TableInputItem::Span(span) => {
                for (col, snap) in snapshots.iter_mut().enumerate() {
                    if let Some(part) =
                        span.slice_x_range(table.col_left(col), table.col_right(col), true)
                        && !part.is_empty()
                        && !part.is_whitespace_only()
                    {
                        snap.contents.push(TableInputItem::Span(part));
                    }
                }
            }
            TableInputItem::TextLine(_) | TableInputItem::Image(_) | TableInputItem::LineArt(_) => {
                if let Some(col) = find_best_column(item.bbox(), table) {
                    snapshots[col].contents.push(item.clone());
                }
            }
            TableInputItem::Line(_) => {}
        }
    }
    for snap in &mut snapshots {
        finalize_column_snapshot(snap, table.page, config);
    }
    snapshots
}

fn find_best_column(bbox: BBox, table: &Table) -> Option<usize> {
    let cx = bbox.center().0.0;
    for col in 0..table.col_count() {
        if cx >= table.col_left(col) && cx <= table.col_right(col) {
            return Some(col);
        }
    }
    (0..table.col_count()).min_by(|&a, &b| {
        let ca = 0.5 * (table.col_left(a) + table.col_right(a));
        let cb = 0.5 * (table.col_left(b) + table.col_right(b));
        (cx - ca).abs().total_cmp(&(cx - cb).abs())
    })
}

fn finalize_column_snapshot(snap: &mut ColumnSnapshot, page: PageIndex, config: &LayoutConfig) {
    sort_input_items(&mut snap.contents);
    let mut spans = Vec::new();
    let mut existing_lines = Vec::new();
    for item in &snap.contents {
        match item {
            TableInputItem::Span(s) => spans.push(s.clone()),
            TableInputItem::TextLine(l) => existing_lines.push(l.clone()),
            _ => {}
        }
    }
    let mut lines = line::process_text_lines(page, spans, &[], &[], config);
    lines.extend(existing_lines);
    for text_line in lines {
        if !text_line.is_empty() && !text_line.is_whitespace_only() {
            snap.text_lines.push(text_line);
            snap.meaningful_line_count += 1;
        }
    }
}

struct RowBand {
    contents_by_col: Vec<Vec<TableInputItem>>,
    top_y: f32,
    bottom_y: f32,
    center_y: f32,
    avg_height: f32,
    count: usize,
}

impl RowBand {
    fn new(col_count: usize) -> Self {
        Self {
            contents_by_col: vec![Vec::new(); col_count],
            top_y: f32::NEG_INFINITY,
            bottom_y: f32::INFINITY,
            center_y: 0.0,
            avg_height: 0.0,
            count: 0,
        }
    }

    fn update_bounds(&mut self, bbox: BBox) {
        self.top_y = self.top_y.max(bbox.top.0);
        self.bottom_y = self.bottom_y.min(bbox.bottom.0);
        let c = self.count as f32;
        self.center_y = (self.center_y * c + bbox.center().1.0) / (c + 1.0);
        self.avg_height = (self.avg_height * c + bbox.height().0) / (c + 1.0);
        self.count += 1;
    }

    fn has_vertical_overlap(&self, bbox: BBox) -> bool {
        bbox.bottom.0 <= self.top_y + ROW_ORDER_EPSILON
            && bbox.top.0 >= self.bottom_y - ROW_ORDER_EPSILON
    }

    fn is_empty(&self) -> bool {
        self.contents_by_col.iter().all(Vec::is_empty)
    }
}

fn collect_row_bands(table: &Table, snapshots: &[ColumnSnapshot]) -> Vec<RowBand> {
    let mut lines: Vec<&TextLine> = snapshots
        .iter()
        .flat_map(|snap| snap.text_lines.iter())
        .collect();
    lines.sort_by(|a, b| {
        b.bbox
            .center()
            .1
            .0
            .total_cmp(&a.bbox.center().1.0)
            .then_with(|| a.bbox.left.0.total_cmp(&b.bbox.left.0))
    });
    let mut bands: Vec<RowBand> = Vec::new();
    for text_line in lines {
        if let Some(band_idx) = find_matching_row_band(&bands, text_line.bbox) {
            bands[band_idx].update_bounds(text_line.bbox);
        } else {
            let mut band = RowBand::new(table.col_count());
            band.update_bounds(text_line.bbox);
            bands.push(band);
        }
    }
    for (col, snap) in snapshots.iter().enumerate() {
        for item in &snap.contents {
            if let Some(band_idx) = find_best_row_band(&bands, item.bbox()) {
                bands[band_idx].contents_by_col[col].push(item.clone());
                bands[band_idx].update_bounds(item.bbox());
            }
        }
    }
    bands.retain(|b| !b.is_empty());
    bands.sort_by(|a, b| b.center_y.total_cmp(&a.center_y));
    for band in &mut bands {
        for col_items in &mut band.contents_by_col {
            sort_input_items(col_items);
        }
    }
    bands
}

fn find_matching_row_band(bands: &[RowBand], bbox: BBox) -> Option<usize> {
    bands.iter().position(|band| {
        let eps =
            MIN_ROW_BAND_EPSILON.max(band.avg_height.min(bbox.height().0) * ROW_BAND_EPSILON_RATIO);
        (band.center_y - bbox.center().1.0).abs() <= eps || band.has_vertical_overlap(bbox)
    })
}

fn find_best_row_band(bands: &[RowBand], bbox: BBox) -> Option<usize> {
    let overlapping = bands
        .iter()
        .enumerate()
        .filter(|(_, band)| band.has_vertical_overlap(bbox))
        .min_by(|(_, a), (_, b)| {
            (a.center_y - bbox.center().1.0)
                .abs()
                .total_cmp(&(b.center_y - bbox.center().1.0).abs())
        })
        .map(|(idx, _)| idx);
    if overlapping.is_some() {
        return overlapping;
    }
    bands
        .iter()
        .enumerate()
        .filter(|(_, band)| {
            (band.center_y - bbox.center().1.0).abs()
                <= ROW_BAND_ASSIGNMENT_EPSILON + band.avg_height
        })
        .min_by(|(_, a), (_, b)| {
            (a.center_y - bbox.center().1.0)
                .abs()
                .total_cmp(&(b.center_y - bbox.center().1.0).abs())
        })
        .map(|(idx, _)| idx)
}

fn rebuild_table_from_bands(
    original: &Table,
    bands: Vec<RowBand>,
) -> Option<(Table, Vec<Vec<TableInputItem>>)> {
    let row_count = bands.len();
    let col_count = original.col_count();
    let mut cells = Vec::with_capacity(row_count * col_count);
    let mut buckets = Vec::with_capacity(row_count * col_count);
    let mut rows = Vec::with_capacity(row_count);
    for (r, band) in bands.into_iter().enumerate() {
        let mut cell_ids = Vec::with_capacity(col_count);
        for (c, col_items) in band.contents_by_col.into_iter().enumerate() {
            let cid = CellId::new(cells.len());
            let cell = TableCell::new(
                original.page,
                r,
                c,
                1,
                1,
                BBox::new(
                    original.col_left(c),
                    band.bottom_y,
                    original.col_right(c),
                    band.top_y,
                ),
            );
            cells.push(cell);
            buckets.push(col_items);
            cell_ids.push(cid);
        }
        rows.push(TableRow {
            id: None,
            row_index: r,
            bbox: BBox::new(
                original.bbox.left.0,
                band.bottom_y,
                original.bbox.right.0,
                band.top_y,
            ),
            cell_ids,
            is_header_row: false,
        });
    }
    let mut rebuilt = Table {
        id: original.id,
        page: original.page,
        end_page: original.end_page,
        bbox: original.bbox,
        col_count,
        x_coords: Vec::new(),
        x_widths: Vec::new(),
        y_coords: Vec::new(),
        y_widths: Vec::new(),
        page_segments: Vec::new(),
        rows,
        cells,
        is_borderless: original.is_borderless,
        is_text_block: false,
        level: original.level,
        previous_table_id: original.previous_table_id,
        next_table_id: original.next_table_id,
    };
    rebuilt.recalculate_coords_from_cells();
    Some((rebuilt, buckets))
}

pub(super) fn is_replacement_quality_better(
    original: &Table,
    orig_buckets: &[Vec<TableInputItem>],
    rebuilt: &Table,
    rebuilt_buckets: &[Vec<TableInputItem>],
    config: &LayoutConfig,
) -> bool {
    if count_non_empty_rows(rebuilt, rebuilt_buckets)
        <= count_non_empty_rows(original, orig_buckets)
    {
        return false;
    }
    if count_non_empty_cols(rebuilt, rebuilt_buckets) < count_non_empty_cols(original, orig_buckets)
    {
        return false;
    }
    if !has_monotonic_row_order(rebuilt) {
        return false;
    }
    let (orig_oversized, orig_max, orig_excess) =
        collect_line_stats(original, orig_buckets, config);
    let (new_oversized, new_max, new_excess) = collect_line_stats(rebuilt, rebuilt_buckets, config);
    new_oversized < orig_oversized || new_max < orig_max || new_excess < orig_excess
}

fn count_non_empty_rows(table: &Table, buckets: &[Vec<TableInputItem>]) -> usize {
    table
        .rows
        .iter()
        .enumerate()
        .filter(|&(r, row)| {
            row.cell_ids.iter().enumerate().any(|(c, &cid)| {
                table.cells[cid.index()].row == r
                    && table.cells[cid.index()].col == c
                    && buckets
                        .get(cid.index())
                        .is_some_and(|items| items.iter().any(TableInputItem::is_meaningful))
            })
        })
        .count()
}

fn count_non_empty_cols(table: &Table, buckets: &[Vec<TableInputItem>]) -> usize {
    (0..table.col_count())
        .filter(|&c| {
            table.rows.iter().enumerate().any(|(r, row)| {
                let cid = row.cell_ids[c];
                table.cells[cid.index()].row == r
                    && table.cells[cid.index()].col == c
                    && buckets
                        .get(cid.index())
                        .is_some_and(|items| items.iter().any(TableInputItem::is_meaningful))
            })
        })
        .count()
}

fn has_monotonic_row_order(table: &Table) -> bool {
    let mut prev_center = f32::INFINITY;
    let mut prev_bottom = f32::INFINITY;
    for (r, row) in table.rows.iter().enumerate() {
        let cur_center = row.bbox.center().1.0;
        let shared_width = table.y_widths.get(r).copied().unwrap_or(0.0);
        if cur_center >= prev_center
            || row.bbox.top.0 > prev_bottom + shared_width + ROW_ORDER_EPSILON
        {
            return false;
        }
        prev_center = cur_center;
        prev_bottom = row.bbox.bottom.0;
    }
    true
}

fn collect_line_stats(
    table: &Table,
    buckets: &[Vec<TableInputItem>],
    config: &LayoutConfig,
) -> (usize, usize, usize) {
    let mut oversized = 0usize;
    let mut max_lines = 0usize;
    let mut excess_lines = 0usize;
    for items in buckets {
        let count = count_meaningful_lines(table.page, items, config);
        if count >= OVERSIZED_CELL_LINE_COUNT {
            oversized += 1;
        }
        max_lines = max_lines.max(count);
        excess_lines += count.saturating_sub(1);
    }
    (oversized, max_lines, excess_lines)
}

fn count_meaningful_lines(
    page: PageIndex,
    items: &[TableInputItem],
    config: &LayoutConfig,
) -> usize {
    let mut ordered: Vec<TableInputItem> = items
        .iter()
        .filter(|item| item.is_text())
        .cloned()
        .collect();
    if ordered.is_empty() {
        return 0;
    }
    sort_input_items(&mut ordered);
    let mut spans = Vec::new();
    let mut extra_lines = 0usize;
    for item in ordered {
        match item {
            TableInputItem::Span(s) => spans.push(s),
            TableInputItem::TextLine(l) if !l.is_empty() && !l.is_whitespace_only() => {
                extra_lines += 1;
            }
            _ => {}
        }
    }
    let built = line::process_text_lines(page, spans, &[], &[], config);
    built
        .iter()
        .filter(|l| !l.is_empty() && !l.is_whitespace_only())
        .count()
        + extra_lines
}

fn sort_input_items(items: &mut [TableInputItem]) {
    items.sort_by(|a, b| {
        b.bbox()
            .center()
            .1
            .0
            .total_cmp(&a.bbox().center().1.0)
            .then_with(|| a.bbox().left.0.total_cmp(&b.bbox().left.0))
    });
}

pub(super) fn prune_phantom_empty_rows(table: &mut Table) {
    collapse_phantom_leading_header_row(table);
    let row_count = table.row_count();
    if row_count <= 2 || table.y_coords.len() != row_count + 1 {
        return;
    }
    let header_non_empty_rows = (0..row_count)
        .filter(|&r| table.rows[r].is_header_row && !row_starts_only_empty_cells(table, r))
        .count();
    let mut drop_rows = vec![false; row_count];
    let mut dropped = 0usize;
    for (r, slot) in drop_rows.iter_mut().enumerate() {
        if !row_starts_only_empty_cells(table, r) {
            continue;
        }
        let has_spanning_above = table
            .cells
            .iter()
            .any(|c| c.row < r && c.row + c.row_span > r);
        let is_phantom_header = table.rows[r].is_header_row && header_non_empty_rows >= 1;
        let stripped_leading_header = r == 0
            && table
                .cells
                .iter()
                .filter(|c| c.row == 0)
                .all(|c| c.row_span == 1);
        if is_phantom_header || has_spanning_above || stripped_leading_header {
            *slot = true;
            dropped += 1;
        }
    }
    if dropped == 0 || row_count - dropped < 2 {
        return;
    }
    if let Some(rebuilt) = rebuild_table_dropping_rows(table, &drop_rows)
        && rebuilt.verify_topology()
    {
        *table = rebuilt;
    }
}

pub(super) fn prune_empty_margin_column(table: &mut Table) {
    if table.col_count() < 3 || table.x_coords.len() != table.col_count() + 1 {
        return;
    }
    let width = table.x_coords[1] - table.x_coords[0];
    let font = table
        .cells
        .iter()
        .flat_map(|c| &c.contents)
        .filter_map(LayoutNode::font_size)
        .map(|s| s.0)
        .fold(0.0_f32, f32::max);
    if width > font * 1.5
        || width * 3.0 > table.x_coords[2] - table.x_coords[1]
        || table
            .cells
            .iter()
            .filter(|c| c.col == 0)
            .any(|c| c.col_span != 1 || !cell_is_empty(c))
    {
        return;
    }
    let cells = table
        .cells
        .iter()
        .filter(|c| c.col != 0)
        .cloned()
        .map(|mut c| {
            c.col -= 1;
            c
        })
        .collect();
    let Some(mut rebuilt) =
        Table::from_cells(table.page, table.row_count(), table.col_count() - 1, cells)
    else {
        return;
    };
    rebuilt.id = table.id;
    rebuilt.is_borderless = table.is_borderless;
    rebuilt.level = table.level;
    rebuilt.x_coords = table.x_coords[1..].to_vec();
    rebuilt.x_widths = table.x_widths[1..].to_vec();
    rebuilt.y_coords.clone_from(&table.y_coords);
    rebuilt.y_widths.clone_from(&table.y_widths);
    for (new, old) in rebuilt.rows.iter_mut().zip(&table.rows) {
        new.is_header_row = old.is_header_row;
    }
    *table = rebuilt;
}

fn collapse_phantom_leading_header_row(table: &mut Table) {
    if table.row_count() <= 2
        || table.y_coords.len() != table.row_count() + 1
        || !table.rows[0].is_header_row
        || !table.rows[1].is_header_row
    {
        return;
    }
    let mut has_spanning = false;
    let mut has_empty_single = false;
    for cell in table.cells.iter().filter(|c| c.row == 0) {
        if cell.row_span > 1 {
            has_spanning = true;
        } else if cell_is_empty(cell) {
            has_empty_single = true;
        } else {
            return;
        }
    }
    if !has_spanning || !has_empty_single {
        return;
    }
    let mut shifted = table.clone();
    for cell in &mut shifted.cells {
        if cell.row == 0 && cell.row_span > 1 {
            cell.row = 1;
            cell.row_span -= 1;
        }
    }
    let mut drop_rows = vec![false; shifted.row_count()];
    drop_rows[0] = true;
    if let Some(rebuilt) = rebuild_table_dropping_rows(&shifted, &drop_rows)
        && rebuilt.verify_topology()
    {
        *table = rebuilt;
    }
}

fn row_starts_only_empty_cells(table: &Table, row_idx: usize) -> bool {
    table
        .cells
        .iter()
        .filter(|c| c.row == row_idx)
        .all(cell_is_empty)
}

fn cell_is_empty(cell: &TableCell) -> bool {
    cell.contents.iter().all(|node| match node {
        LayoutNode::Image(_) | LayoutNode::Figure(_) | LayoutNode::Table(_) => false,
        _ => node.text().trim().is_empty(),
    })
}

fn rebuild_table_dropping_rows(table: &Table, drop_rows: &[bool]) -> Option<Table> {
    let mut new_row_of: Vec<Option<usize>> = vec![None; table.row_count()];
    let mut new_row_count = 0usize;
    for (r, &dropped) in drop_rows.iter().enumerate() {
        if !dropped {
            new_row_of[r] = Some(new_row_count);
            new_row_count += 1;
        }
    }
    let first_kept = drop_rows.iter().position(|&d| !d)?;
    let mut new_y_coords = Vec::with_capacity(new_row_count + 1);
    let mut new_y_widths = Vec::with_capacity(new_row_count + 1);
    new_y_coords.push(table.y_coords[first_kept]);
    new_y_widths.push(table.y_widths.get(first_kept).copied().unwrap_or(0.0));
    for (r, &dropped) in drop_rows.iter().enumerate() {
        if !dropped {
            new_y_coords.push(table.y_coords[r + 1]);
            new_y_widths.push(table.y_widths.get(r + 1).copied().unwrap_or(0.0));
        }
    }
    let remapped =
        remap_cells_dropping_rows(table, drop_rows, &new_row_of, &new_y_coords, new_row_count)?;
    let new_rows =
        build_remapped_rows(table, drop_rows, &new_row_of, &new_y_coords, &remapped.grid)?;
    Some(Table {
        id: table.id,
        page: table.page,
        end_page: table.end_page,
        bbox: BBox::new(
            table.bbox.left.0,
            new_y_coords[new_row_count],
            table.bbox.right.0,
            new_y_coords[0],
        ),
        col_count: table.col_count(),
        x_coords: table.x_coords.clone(),
        y_coords: new_y_coords,
        x_widths: table.x_widths.clone(),
        y_widths: new_y_widths,
        page_segments: table.page_segments.clone(),
        rows: new_rows,
        cells: remapped.cells,
        is_borderless: table.is_borderless,
        is_text_block: table.is_text_block,
        level: table.level,
        previous_table_id: table.previous_table_id,
        next_table_id: table.next_table_id,
    })
}

struct RemappedGrid {
    cells: Vec<TableCell>,
    grid: Vec<Vec<Option<CellId>>>,
}

fn remap_cells_dropping_rows(
    table: &Table,
    drop_rows: &[bool],
    new_row_of: &[Option<usize>],
    new_y_coords: &[f32],
    new_row_count: usize,
) -> Option<RemappedGrid> {
    let col_count = table.col_count();
    let mut new_cells: Vec<TableCell> = Vec::with_capacity(table.cells.len());
    let mut grid: Vec<Vec<Option<CellId>>> = vec![vec![None; col_count]; new_row_count];
    for cell in &table.cells {
        if drop_rows[cell.row] {
            continue;
        }
        let nr = new_row_of[cell.row]?;
        let nspan = (cell.row..cell.row + cell.row_span)
            .filter(|&rr| !drop_rows[rr])
            .count()
            .max(1);
        let mut updated = cell.clone();
        updated.row = nr;
        updated.row_span = nspan;
        updated.bbox = BBox::new(
            cell.bbox.left.0,
            new_y_coords[nr + nspan],
            cell.bbox.right.0,
            new_y_coords[nr],
        );
        let cid = CellId::new(new_cells.len());
        new_cells.push(updated);
        for grid_row in grid.iter_mut().skip(nr).take(nspan) {
            for slot in grid_row.iter_mut().skip(cell.col).take(cell.col_span) {
                *slot = Some(cid);
            }
        }
    }
    Some(RemappedGrid {
        cells: new_cells,
        grid,
    })
}

fn build_remapped_rows(
    table: &Table,
    drop_rows: &[bool],
    new_row_of: &[Option<usize>],
    new_y_coords: &[f32],
    grid: &[Vec<Option<CellId>>],
) -> Option<Vec<TableRow>> {
    let mut new_rows = Vec::with_capacity(grid.len());
    for (old_r, &dropped) in drop_rows.iter().enumerate() {
        if dropped {
            continue;
        }
        let nr = new_row_of[old_r]?;
        let cell_ids: Option<Vec<CellId>> = grid[nr].iter().copied().collect();
        new_rows.push(TableRow {
            id: table.rows[old_r].id,
            row_index: nr,
            bbox: BBox::new(
                table.bbox.left.0,
                new_y_coords[nr + 1],
                table.bbox.right.0,
                new_y_coords[nr],
            ),
            cell_ids: cell_ids?,
            is_header_row: table.rows[old_r].is_header_row,
        });
    }
    Some(new_rows)
}

/// A bordered physical row whose subdivided columns contain two or more
/// distinct baseline bands each occupying >= 3 columns (>= 2 numeric) holds
/// multiple unruled data records rather than wrapped prose, so row subdivision
/// must proceed.
fn has_undersegmented_record_band(table: &Table, buckets: &[Vec<TableInputItem>]) -> bool {
    let cols = table.col_count();
    if cols < 3 || table.row_count() < 2 {
        return false;
    }
    for row in 1..table.row_count() {
        let mut items: Vec<(f32, f32, usize, bool)> = Vec::new();
        for (cell_idx, cell) in table.cells.iter().enumerate() {
            if cell.row != row {
                continue;
            }
            let col = cell.col;
            let Some(bucket) = buckets.get(cell_idx) else {
                continue;
            };
            for item in bucket {
                match item {
                    TableInputItem::TextLine(line) => {
                        let text = line.text();
                        let trimmed = text.trim();
                        if !trimmed.is_empty() {
                            items.push((
                                line.baseline.0,
                                line.font_size.0,
                                col,
                                super::is_numeric_value(trimmed),
                            ));
                        }
                    }
                    TableInputItem::Span(span) => {
                        let trimmed = span.text.trim();
                        if !trimmed.is_empty() {
                            items.push((
                                span.baseline.0,
                                span.font_size.0,
                                col,
                                super::is_numeric_value(trimmed),
                            ));
                        }
                    }
                    _ => {}
                }
            }
        }
        if items.len() < cols {
            continue;
        }
        items.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut bands: Vec<(f32, Vec<(usize, bool)>)> = Vec::new();
        for (baseline, fs, col, is_num) in items {
            let tol = (fs * 0.45).max(2.5);
            if let Some(last) = bands.last_mut()
                && (last.0 - baseline).abs() <= tol
            {
                last.1.push((col, is_num));
            } else {
                bands.push((baseline, vec![(col, is_num)]));
            }
        }
        let record_bands = bands
            .iter()
            .filter(|(_, entries)| {
                let mut occupied = vec![false; cols];
                let mut numeric_cols = 0usize;
                for &(col, is_num) in entries {
                    if !occupied[col] {
                        occupied[col] = true;
                        if is_num {
                            numeric_cols += 1;
                        }
                    }
                }
                let occ_count = occupied.iter().filter(|&&b| b).count();
                occ_count >= 3 && numeric_cols >= 2
            })
            .count();
        if record_bands >= 2 {
            return true;
        }
    }
    false
}
