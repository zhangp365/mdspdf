use super::projection::ColumnProjector;
use crate::layout::caption;
use crate::model::{BBox, Bounded, LayoutNode, Paragraph, Table, TableCell, TableCellKind};
use std::collections::HashSet;

const MAX_SPLIT_DEPTH: usize = 4;
const MIN_SIDE_BY_SIDE_COLS: usize = 4;
const MIN_SIDE_BY_SIDE_ROWS: usize = 3;
const MIN_SIDE_BY_SIDE_WIDTH: f32 = 160.0;
const MIN_WIDE_SPLIT_GAP_PT: f32 = 14.0;
const MIN_SPLIT_GAP_MEDIAN_RATIO: f32 = 1.8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SplitColumnIndex(pub usize);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SplitRowIndex(pub usize);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableSplitPlan {
    VerticalCol(SplitColumnIndex),
    HorizontalRow {
        header_row: SplitRowIndex,
        caption_row: Option<SplitRowIndex>,
        header_depth: usize,
    },
}

pub trait TableSplitDetector {
    fn detect(&self, table: &Table) -> Option<TableSplitPlan>;
}

pub struct SideBySideTableSplitter;
pub struct RepeatedHeaderRowSplitter;

pub fn split_finalized_table(table: Table) -> Vec<LayoutNode> {
    let mut out = Vec::new();
    split_recursive(table, 0, &mut out);
    out
}

pub(crate) fn split_table_geometries(table: Table) -> Vec<Table> {
    let mut nodes = Vec::new();
    split_recursive(table, 0, &mut nodes);
    let mut tables = Vec::new();
    for node in nodes {
        if let LayoutNode::Table(mut sub) = node {
            for cell in &mut sub.cells {
                cell.contents.clear();
            }
            tables.push(sub);
        }
    }
    tables
}

fn split_recursive(table: Table, depth: usize, out: &mut Vec<LayoutNode>) {
    if depth >= MAX_SPLIT_DEPTH || table.is_text_block() || !table.page_segments.is_empty() {
        out.push(LayoutNode::Table(table));
        return;
    }
    let col_detector = SideBySideTableSplitter;
    if let Some(TableSplitPlan::VerticalCol(split_col)) = col_detector.detect(&table)
        && let Some((left, right)) = apply_column_split(&table, split_col)
    {
        split_recursive(left, depth + 1, out);
        split_recursive(right, depth + 1, out);
        return;
    }
    let row_detector = RepeatedHeaderRowSplitter;
    if let Some(TableSplitPlan::HorizontalRow {
        header_row,
        caption_row,
        header_depth,
    }) = row_detector.detect(&table)
        && let Some((top, middle, bottom)) =
            apply_row_split(&table, header_row, caption_row, header_depth)
    {
        split_recursive(top, depth + 1, out);
        out.extend(middle);
        split_recursive(bottom, depth + 1, out);
        return;
    }
    out.push(LayoutNode::Table(table));
}

impl TableSplitDetector for SideBySideTableSplitter {
    fn detect(&self, table: &Table) -> Option<TableSplitPlan> {
        if table.col_count < MIN_SIDE_BY_SIDE_COLS
            || table.row_count() < MIN_SIDE_BY_SIDE_ROWS
            || table.bbox.width().0 < MIN_SIDE_BY_SIDE_WIDTH
            || table.x_coords.len() != table.col_count + 1
        {
            return None;
        }
        let table_w = table.bbox.width().0;
        let median_gap = median_adjacent_col_gap(table);
        let hdr_rows = detected_header_row_count(table);
        let scan_hdr_rows = hdr_rows.clamp(3, 4).min(table.row_count());
        let data_start = hdr_rows.min(table.row_count().saturating_sub(2));
        let mut best: Option<(usize, f32)> = None;
        for c in 2..=table.col_count - 2 {
            let rel_x = (table.x_coords[c] - table.bbox.left.0) / table_w;
            if !(0.25..=0.75).contains(&rel_x) || has_excessive_col_crossing(table, c) {
                continue;
            }
            if !is_row_label_column(table, 0, data_start)
                || !is_row_label_column(table, c, data_start)
            {
                continue;
            }
            let gap_x = column_content_gap(table, c - 1, c);
            if is_folded_bordered_lookup_table(table, c) {
                continue;
            }
            let shared_hdrs = shared_header_label_count(table, c, scan_hdr_rows);
            let strong_header_dup = shared_hdrs >= 3;
            let both_numeric = has_numeric_value_column(table, 1..c, data_start)
                && has_numeric_value_column(table, (c + 1)..table.col_count, data_start);
            let min_gap = if strong_header_dup && both_numeric {
                4.0
            } else {
                MIN_WIDE_SPLIT_GAP_PT.max(median_gap * MIN_SPLIT_GAP_MEDIAN_RATIO)
            };
            if gap_x < min_gap {
                continue;
            }
            let wide_symmetric = both_numeric
                && side_has_independent_header_in_rows(table, 0..c, scan_hdr_rows)
                && side_has_independent_header_in_rows(table, c..table.col_count, scan_hdr_rows);
            if strong_header_dup || wide_symmetric {
                let score = gap_x + (shared_hdrs as f32) * 12.0;
                if best.is_none_or(|(_, best_score)| score > best_score) {
                    best = Some((c, score));
                }
            }
        }
        best.map(|(c, _)| TableSplitPlan::VerticalCol(SplitColumnIndex(c)))
    }
}

struct RepeatedHeaderCandidate {
    row: usize,
    labels: Vec<(usize, String)>,
    years: usize,
}

impl TableSplitDetector for RepeatedHeaderRowSplitter {
    fn detect(&self, table: &Table) -> Option<TableSplitPlan> {
        let rows = table.row_count();
        if rows < 5 || table.col_count < 2 {
            return None;
        }
        let max_base = detected_header_row_count(table)
            .clamp(3, 4)
            .min(rows.saturating_sub(3));
        let mut chosen: Option<RepeatedHeaderCandidate> = None;
        for cand_r in 0..max_base {
            let labels = row_origin_labels(table, cand_r);
            if labels.len() < 2 || !has_header_token(&labels) {
                continue;
            }
            let year_toks = labels
                .iter()
                .filter(|(_, text)| looks_like_year_header(text))
                .count();
            let better = chosen
                .as_ref()
                .is_none_or(|previous| year_toks >= 3 && previous.years < 3);
            if better {
                chosen = Some(RepeatedHeaderCandidate {
                    row: cand_r,
                    labels,
                    years: year_toks,
                });
            }
        }
        let RepeatedHeaderCandidate {
            row: base_row,
            labels: h0,
            ..
        } = chosen?;
        let h1 = if base_row + 1 < rows {
            row_origin_labels(table, base_row + 1)
        } else {
            Vec::new()
        };
        let hdr_count = detected_header_row_count(table).max(base_row + 1);
        let min_r = (hdr_count + 1).max(base_row + 2);
        for r in min_r..rows.saturating_sub(1) {
            if let Some(matched_depth) = matches_repeated_header(table, r, &h0, &h1) {
                let caption_row =
                    is_subtable_caption_row(table, r - 1).then_some(SplitRowIndex(r - 1));
                let upper_rows = caption_row.map_or(r, |idx| idx.0);
                if upper_rows <= base_row + matched_depth || rows - r <= matched_depth {
                    continue;
                }
                if is_multi_panel_single_table(table, base_row, r) {
                    continue;
                }
                if h0.len() <= 2 && caption_row.is_none() && !row_is_empty(table, r - 1) {
                    continue;
                }
                return Some(TableSplitPlan::HorizontalRow {
                    header_row: SplitRowIndex(r),
                    caption_row,
                    header_depth: matched_depth
                        .max(hdr_count.saturating_sub(base_row))
                        .min(rows - r - 1),
                });
            }
        }
        None
    }
}

fn is_folded_bordered_lookup_table(table: &Table, split_col: usize) -> bool {
    if split_col * 2 != table.col_count {
        return false;
    }
    if table.is_borderless {
        let gap = column_content_gap(table, split_col - 1, split_col);
        if split_col != 2 || gap >= 28.0 || gap >= table.bbox.width().0 * 0.08 {
            return false;
        }
    }
    let left_key = table
        .cell_at(0, 0)
        .map(|c| normalize_label(&c.text()))
        .unwrap_or_default();
    let right_key = table
        .cell_at(0, split_col)
        .map(|c| normalize_label(&c.text()))
        .unwrap_or_default();
    if left_key.is_empty() || left_key != right_key {
        return false;
    }
    (0..split_col).all(|i| {
        let l = table
            .cell_at(0, i)
            .map(|c| normalize_label(&c.text()))
            .unwrap_or_default();
        let r = table
            .cell_at(0, split_col + i)
            .map(|c| normalize_label(&c.text()))
            .unwrap_or_default();
        l == r
    })
}

fn is_multi_panel_single_table(table: &Table, base_row: usize, repeat_row: usize) -> bool {
    if base_row == 0 || repeat_row == 0 || row_is_empty(table, repeat_row - 1) {
        return false;
    }
    let Some(top_banner) = non_caption_panel_banner_text(table, base_row - 1) else {
        return false;
    };
    let Some(sub_banner) = non_caption_panel_banner_text(table, repeat_row - 1) else {
        return false;
    };
    if top_banner.is_empty() || sub_banner.is_empty() {
        return false;
    }
    let prev_gap = if repeat_row >= 2 && table.y_coords.len() > repeat_row {
        (table.y_coords[repeat_row - 2] - table.y_coords[repeat_row - 1]).abs()
    } else {
        0.0
    };
    prev_gap < 36.0
}

fn non_caption_panel_banner_text(table: &Table, row: usize) -> Option<String> {
    let mut parts = Vec::new();
    let mut origin_cells = 0usize;
    let mut numeric_cells = 0usize;
    for c in 0..table.col_count {
        let Some(cell) = table.cell_at(row, c) else {
            continue;
        };
        if cell.row != row || cell.col != c {
            continue;
        }
        let text = cell.text();
        let trimmed = text.trim();
        if trimmed.is_empty() {
            continue;
        }
        origin_cells += 1;
        if looks_like_numeric_value(trimmed) {
            numeric_cells += 1;
        }
        parts.push(trimmed.to_string());
    }
    if origin_cells != 1 || numeric_cells > 0 {
        return None;
    }
    let joined = parts.join(" ");
    if caption::is_caption_or_note_text(&joined) || joined.chars().count() > 64 {
        return None;
    }
    Some(joined)
}

fn matches_repeated_header(
    table: &Table,
    row: usize,
    h0: &[(usize, String)],
    h1: &[(usize, String)],
) -> Option<usize> {
    let r0 = row_origin_labels(table, row);
    if r0.len() < 2 {
        return None;
    }
    let (m0, hdr_sig0) = count_aligned_label_matches(h0, &r0);
    if h0.len() >= 3 && m0 >= 3 && hdr_sig0 >= 2 && m0 * 100 >= h0.len() * 50 {
        return Some(1);
    }
    if row + 1 < table.row_count() && h1.len() >= 2 && has_non_numeric_label(h1) {
        let r1 = row_origin_labels(table, row + 1);
        let (m1, hdr_sig1) = count_aligned_label_matches(h1, &r1);
        let total = h0.len() + h1.len();
        let matched = m0 + m1;
        if m0 >= 2
            && m1 >= 2
            && matched >= 4
            && hdr_sig0 + hdr_sig1 >= 3
            && matched * 100 >= total * 55
        {
            return Some(2);
        }
    }
    if h0.len() == 2 && m0 == 2 && hdr_sig0 >= 2 && r0.len() == 2 {
        return Some(1);
    }
    None
}

fn detected_header_row_count(table: &Table) -> usize {
    let flagged = table
        .rows
        .iter()
        .take_while(|row| row.is_header_row)
        .count();
    flagged.clamp(1, 3.min(table.row_count().saturating_sub(1).max(1)))
}

fn has_excessive_col_crossing(table: &Table, split_col: usize) -> bool {
    let mut crossing_rows = 0usize;
    for r in 0..table.row_count() {
        let crosses = table
            .cell_at(r, split_col)
            .is_some_and(|cell| cell.col < split_col && cell.col + cell.col_span > split_col);
        if crosses {
            crossing_rows += 1;
        }
    }
    crossing_rows * 10 >= table.row_count()
}

fn column_content_gap(table: &Table, left_col: usize, right_col: usize) -> f32 {
    let mut left_max = f32::NEG_INFINITY;
    let mut right_min = f32::INFINITY;
    for cell in &table.cells {
        if cell.col == left_col && cell.col_span == 1 {
            if let Some(b) = cell_content_bbox(cell) {
                left_max = left_max.max(b.right.0);
            }
        } else if cell.col == right_col
            && cell.col_span == 1
            && let Some(b) = cell_content_bbox(cell)
        {
            right_min = right_min.min(b.left.0);
        }
    }
    if left_max.is_finite() && right_min.is_finite() {
        (right_min - left_max).max(0.0)
    } else {
        0.0
    }
}

fn median_adjacent_col_gap(table: &Table) -> f32 {
    ColumnProjector::median_positive_f32(
        (0..table.col_count.saturating_sub(1)).map(|c| column_content_gap(table, c, c + 1)),
        0.0,
    )
}

fn cell_content_bbox(cell: &TableCell) -> Option<BBox> {
    cell.contents.iter().map(Bounded::bbox).reduce(BBox::union)
}

fn is_row_label_column(table: &Table, col: usize, data_start: usize) -> bool {
    let mut non_empty = 0usize;
    let mut text_labels = 0usize;
    for r in data_start..table.row_count() {
        let Some(cell) = table.cell_at(r, col) else {
            continue;
        };
        if cell.row != r || cell.col != col {
            continue;
        }
        let text = cell.text();
        let trimmed = text.trim();
        if trimmed.is_empty() {
            continue;
        }
        non_empty += 1;
        if looks_like_text_label(trimmed) {
            text_labels += 1;
        }
    }
    non_empty >= 2 && text_labels * 100 >= non_empty * 60
}

fn has_numeric_value_column(
    table: &Table,
    col_range: std::ops::Range<usize>,
    data_start: usize,
) -> bool {
    for col in col_range {
        let mut non_empty = 0usize;
        let mut numeric = 0usize;
        for r in data_start..table.row_count() {
            let Some(cell) = table.cell_at(r, col) else {
                continue;
            };
            if cell.row != r || cell.col != col {
                continue;
            }
            let text = cell.text();
            let trimmed = text.trim();
            if trimmed.is_empty() {
                continue;
            }
            non_empty += 1;
            if looks_like_numeric_value(trimmed) {
                numeric += 1;
            }
        }
        if non_empty >= 2 && numeric * 100 >= non_empty * 60 {
            return true;
        }
    }
    false
}

fn side_has_independent_header_in_rows(
    table: &Table,
    col_range: std::ops::Range<usize>,
    scan_rows: usize,
) -> bool {
    for r in 0..scan_rows.min(table.row_count()) {
        let mut non_empty = 0usize;
        let mut text_like = 0usize;
        for col in col_range.clone() {
            let Some(cell) = table.cell_at(r, col) else {
                continue;
            };
            if cell.row != r || cell.col != col {
                continue;
            }
            let text = cell.text();
            let trimmed = text.trim();
            if trimmed.is_empty() {
                continue;
            }
            non_empty += 1;
            if !looks_like_numeric_value(trimmed) || trimmed.chars().any(char::is_alphabetic) {
                text_like += 1;
            }
        }
        if non_empty >= 1 && text_like >= 1 {
            return true;
        }
    }
    false
}

fn shared_header_label_count(table: &Table, split_col: usize, header_rows: usize) -> usize {
    let mut left_set: HashSet<String> = HashSet::new();
    let mut right_set: HashSet<String> = HashSet::new();
    for r in 0..header_rows.min(table.row_count()) {
        for c in 0..table.col_count {
            let Some(cell) = table.cell_at(r, c) else {
                continue;
            };
            if cell.row != r || cell.col != c {
                continue;
            }
            let norm = normalize_label(&cell.text());
            if norm.is_empty() {
                continue;
            }
            if c < split_col {
                left_set.insert(norm);
            } else {
                right_set.insert(norm);
            }
        }
    }
    left_set.intersection(&right_set).count()
}

fn row_origin_labels(table: &Table, row: usize) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    for c in 0..table.col_count {
        let Some(cell) = table.cell_at(row, c) else {
            continue;
        };
        if cell.row != row || cell.col != c {
            continue;
        }
        let norm = normalize_label(&cell.text());
        if !norm.is_empty() {
            out.push((c, norm));
        }
    }
    out
}

fn count_aligned_label_matches(
    base: &[(usize, String)],
    cand: &[(usize, String)],
) -> (usize, usize) {
    let mut matched = 0usize;
    let mut header_sig = 0usize;
    for (col, label) in base {
        if cand.iter().any(|(c2, l2)| *c2 == *col && l2 == label) {
            matched += 1;
            if looks_like_header_token(label) {
                header_sig += 1;
            }
        }
    }
    (matched, header_sig)
}

fn looks_like_header_token(norm: &str) -> bool {
    if looks_like_year_header(norm) {
        return true;
    }
    looks_like_text_label(norm)
}

fn looks_like_year_header(norm: &str) -> bool {
    let bytes = norm.as_bytes();
    if bytes.len() < 4 || !bytes[..4].iter().all(u8::is_ascii_digit) {
        return false;
    }
    let year: u32 = norm[..4].parse().unwrap_or(0);
    if !(1900..=2100).contains(&year) {
        return false;
    }
    let rest = &norm[4..];
    rest.is_empty()
        || matches!(
            rest,
            "a" | "e" | "f" | "p" | "年" | "q1" | "q2" | "q3" | "q4"
        )
        || rest.starts_with('年')
}

fn has_header_token(labels: &[(usize, String)]) -> bool {
    labels.iter().any(|(_, text)| looks_like_header_token(text))
}

fn has_non_numeric_label(labels: &[(usize, String)]) -> bool {
    has_header_token(labels)
}

fn row_is_empty(table: &Table, row: usize) -> bool {
    (0..table.col_count).all(|c| {
        table
            .cell_at(row, c)
            .is_none_or(|cell| cell.text().trim().is_empty())
    })
}

fn is_subtable_caption_row(table: &Table, row: usize) -> bool {
    let mut parts = Vec::new();
    let mut origin_cells = 0usize;
    let mut numeric_cells = 0usize;
    let mut max_span = 1usize;
    for c in 0..table.col_count {
        let Some(cell) = table.cell_at(row, c) else {
            continue;
        };
        if cell.row != row || cell.col != c {
            continue;
        }
        let text = cell.text();
        let trimmed = text.trim();
        if trimmed.is_empty() {
            continue;
        }
        origin_cells += 1;
        max_span = max_span.max(cell.col_span);
        if looks_like_numeric_value(trimmed) {
            numeric_cells += 1;
        }
        parts.push(trimmed.to_string());
    }
    if parts.is_empty() {
        return false;
    }
    let joined = parts.join(" ");
    if caption::is_caption_or_note_text(&joined) {
        return true;
    }
    origin_cells <= 2
        && numeric_cells == 0
        && (max_span * 2 >= table.col_count || origin_cells == 1)
        && joined.chars().count() <= 48
}

fn apply_column_split(table: &Table, split_col: SplitColumnIndex) -> Option<(Table, Table)> {
    let left = slice_table(table, 0..table.row_count(), 0..split_col.0, None)?;
    let right = slice_table(
        table,
        0..table.row_count(),
        split_col.0..table.col_count,
        None,
    )?;
    let left = trim_empty_edge_rows(left)?;
    let right = trim_empty_edge_rows(right)?;
    Some((left, right))
}

fn apply_row_split(
    table: &Table,
    header_row: SplitRowIndex,
    caption_row: Option<SplitRowIndex>,
    header_depth: usize,
) -> Option<(Table, Vec<LayoutNode>, Table)> {
    let top_end = caption_row.map_or(header_row.0, |idx| idx.0);
    let top = slice_table(table, 0..top_end, 0..table.col_count, None)?;
    let bottom = slice_table(
        table,
        header_row.0..table.row_count(),
        0..table.col_count,
        Some(header_depth),
    )?;
    let middle = caption_row
        .map(|idx| extract_row_nodes(table, idx.0))
        .unwrap_or_default();
    Some((top, middle, bottom))
}

fn extract_row_nodes(table: &Table, row: usize) -> Vec<LayoutNode> {
    let mut nodes = Vec::new();
    let mut lines = Vec::new();
    for c in 0..table.col_count {
        let Some(cell) = table.cell_at(row, c) else {
            continue;
        };
        if cell.row != row || cell.col != c {
            continue;
        }
        for node in &cell.contents {
            match node {
                LayoutNode::Paragraph(p) => lines.extend(p.lines.iter().cloned()),
                LayoutNode::Heading(h) => lines.extend(h.paragraph.lines.iter().cloned()),
                other => nodes.push(other.clone()),
            }
        }
    }
    if !lines.is_empty() {
        let mut merged = lines.remove(0);
        for extra in lines {
            merged.spans.extend(extra.spans);
            merged.bbox = merged.bbox.union(extra.bbox);
        }
        nodes.insert(0, LayoutNode::Paragraph(Paragraph::from_line(merged)));
    }
    nodes
}

fn trim_empty_edge_rows(table: Table) -> Option<Table> {
    let mut start = 0usize;
    let mut end = table.row_count();
    while start < end && row_is_empty(&table, start) {
        start += 1;
    }
    while end > start && row_is_empty(&table, end - 1) {
        end -= 1;
    }
    if end - start < 2 {
        return None;
    }
    if start == 0 && end == table.row_count() {
        return Some(table);
    }
    slice_table(&table, start..end, 0..table.col_count, None)
}

fn slice_table(
    table: &Table,
    row_range: std::ops::Range<usize>,
    col_range: std::ops::Range<usize>,
    force_header_rows: Option<usize>,
) -> Option<Table> {
    let new_rows = row_range.end.checked_sub(row_range.start)?;
    let new_cols = col_range.end.checked_sub(col_range.start)?;
    if new_rows == 0 || new_cols == 0 {
        return None;
    }
    let mut covered = vec![vec![false; new_cols]; new_rows];
    let mut new_cells = Vec::new();
    for r in row_range.clone() {
        for c in col_range.clone() {
            let nr = r - row_range.start;
            let nc = c - col_range.start;
            if covered[nr][nc] {
                continue;
            }
            let src = table.cell_at(r, c)?;
            let r_end = (src.row + src.row_span).min(row_range.end);
            let c_end = (src.col + src.col_span).min(col_range.end);
            let rs = r_end.saturating_sub(r).max(1);
            let cs = c_end.saturating_sub(c).max(1);
            let mut cell = TableCell::new(
                table.page,
                nr,
                nc,
                rs,
                cs,
                sliced_cell_bbox(table, r, c, rs, cs),
            );
            cell.kind = if force_header_rows.is_some_and(|h| nr < h) {
                TableCellKind::Header
            } else {
                src.kind
            };
            if src.row == r && src.col == c {
                cell.contents = src.contents.clone();
            }
            for cov_row in covered.iter_mut().skip(nr).take(rs) {
                for slot in cov_row.iter_mut().skip(nc).take(cs) {
                    *slot = true;
                }
            }
            new_cells.push(cell);
        }
    }
    assemble_sliced_table(table, row_range, col_range, new_cells, force_header_rows)
}

fn assemble_sliced_table(
    src: &Table,
    row_range: std::ops::Range<usize>,
    col_range: std::ops::Range<usize>,
    cells: Vec<TableCell>,
    force_header_rows: Option<usize>,
) -> Option<Table> {
    let new_rows = row_range.end - row_range.start;
    let new_cols = col_range.end - col_range.start;
    let mut table = Table::from_cells(src.page, new_rows, new_cols, cells)?;
    table.is_borderless = src.is_borderless;
    table.x_coords = src.x_coords[col_range.start..=col_range.end].to_vec();
    table.x_widths = src.x_widths[col_range.start..=col_range.end].to_vec();
    table.y_coords = src.y_coords[row_range.start..=row_range.end].to_vec();
    table.y_widths = src.y_widths[row_range.start..=row_range.end].to_vec();
    table.bbox = BBox::new(
        table.x_coords[0],
        table.y_coords[new_rows],
        table.x_coords[new_cols],
        table.y_coords[0],
    );
    for (idx, row) in table.rows.iter_mut().enumerate() {
        let src_row = row_range.start + idx;
        row.is_header_row =
            force_header_rows.map_or_else(|| src.rows[src_row].is_header_row, |h| idx < h);
    }
    table.rewrite_bboxes_from_coords();
    (table.verify_topology() && table.verify_geometry()).then_some(table)
}

fn sliced_cell_bbox(table: &Table, r: usize, c: usize, rs: usize, cs: usize) -> BBox {
    BBox::new(
        table.x_coords[c],
        table.y_coords[r + rs],
        table.x_coords[c + cs],
        table.y_coords[r],
    )
}

fn normalize_label(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect()
}

fn looks_like_text_label(trimmed: &str) -> bool {
    !looks_like_numeric_value(trimmed) && trimmed.chars().any(char::is_alphabetic)
}

fn looks_like_numeric_value(trimmed: &str) -> bool {
    if trimmed.is_empty() {
        return false;
    }
    let mut digits = 0usize;
    let mut alpha = 0usize;
    for ch in trimmed.chars() {
        if ch.is_ascii_digit() {
            digits += 1;
        } else if ch.is_alphabetic() {
            alpha += 1;
        }
    }
    digits > 0 && alpha <= 1
}
