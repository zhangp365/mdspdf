use super::{TableBordersCollection, find_table_cells_for_bbox, is_diagonal_watermark_span, split};
use crate::layout::{color::is_near_white, heading, line, list, paragraph};
use crate::model::{
    BBox, Bounded, CellId, FilledRect, ImageBox, ImageNode, LayoutConfig, LayoutNode, LineArtNode,
    LinkAnnot, NodeId, PageIndex, Paragraph, Rgba, StyledSpan, Table, TableCell, TableCellKind,
    TableInlineImagePolicy, TablePageSegment, TableRow, TextLine, VectorLine, is_pdf_whitespace,
};
use std::collections::HashMap;

const LINE_ART_PERCENT: f32 = 0.9;
const MAX_NESTED_TABLE_DEPTH: usize = 10;
const NEIGHBOUR_TABLE_WIDTH_EPS: f32 = 6.0;
const NEIGHBOUR_TABLE_WIDTH_RATIO: f32 = 0.025;
const NEIGHBOUR_TABLE_COL_W_EPS: f32 = 8.0;
const NEIGHBOUR_TABLE_COL_W_RATIO: f32 = 0.16;
const NEIGHBOUR_TABLE_COL_X_EPS: f32 = 10.0;
const DOUBLE_RULE_Y_TOL: f32 = 2.5;
const HEADER_SHADE_MIN_COVERAGE: f32 = 0.5;
const MAX_HEADER_ROWS_SCAN: usize = 3;

const MAX_UNDERSEGMENTED_ROWS: usize = 2;
const MIN_UNDERSEGMENTED_COLUMNS: usize = 2;
const MIN_UNDERSEGMENTED_TEXT_LINES: usize = 8;
const MIN_ROW_BAND_MISMATCH: usize = 2;
const OVERSIZED_CELL_LINE_COUNT: usize = 4;
const MIN_ROW_BAND_EPSILON: f32 = 3.0;
const ROW_BAND_EPSILON_RATIO: f32 = 0.6;
const ROW_BAND_ASSIGNMENT_EPSILON: f32 = 6.0;
const ROW_ORDER_EPSILON: f32 = 1.5;

#[derive(Clone, Debug)]
pub enum TableInputItem {
    Span(StyledSpan),
    TextLine(TextLine),
    Image(ImageNode),
    LineArt(BBox),
    Line(VectorLine),
}

impl TableInputItem {
    pub fn bbox(&self) -> BBox {
        match self {
            Self::Span(span) => span.bbox,
            Self::TextLine(line) => line.bbox,
            Self::Image(img) => img.image.bbox,
            Self::LineArt(bbox) => *bbox,
            Self::Line(vl) => vl.bbox(),
        }
    }

    pub fn is_meaningful(&self) -> bool {
        match self {
            Self::Span(span) => !span.is_empty() && !span.is_whitespace_only(),
            Self::TextLine(line) => !line.is_empty() && !line.is_whitespace_only(),
            Self::Image(_) => true,
            Self::LineArt(_) | Self::Line(_) => false,
        }
    }

    fn is_text(&self) -> bool {
        matches!(self, Self::Span(_) | Self::TextLine(_))
    }
}

#[derive(Clone, Copy)]
pub struct TableProcessContext<'a> {
    pub page: PageIndex,
    pub rects: &'a [FilledRect],
    pub links: &'a [LinkAnnot],
    pub config: &'a LayoutConfig,
    pub demote_one_cell: bool,
}

#[derive(Clone, Debug)]
pub struct TableProcessOutput {
    pub emitted_nodes: Vec<LayoutNode>,
    pub remaining_items: Vec<TableInputItem>,
    pub consumed_line_indices: Vec<usize>,
}

pub fn process_table_borders(
    items: Vec<TableInputItem>,
    collection: &mut TableBordersCollection,
    ctx: &TableProcessContext<'_>,
) -> TableProcessOutput {
    process_table_borders_with_depth(items, collection, ctx, 0)
}

fn process_table_borders_with_depth(
    items: Vec<TableInputItem>,
    collection: &mut TableBordersCollection,
    ctx: &TableProcessContext<'_>,
    depth: usize,
) -> TableProcessOutput {
    if collection.is_empty() || depth >= MAX_NESTED_TABLE_DEPTH {
        return TableProcessOutput {
            emitted_nodes: Vec::new(),
            remaining_items: items,
            consumed_line_indices: Vec::new(),
        };
    }
    let table_count = collection.len();
    let mut touched_order: Vec<usize> = Vec::new();
    let mut touched_flags = vec![false; table_count];
    let mut cell_buckets: Vec<Vec<Vec<TableInputItem>>> = collection
        .entries()
        .iter()
        .map(|entry| vec![Vec::new(); entry.table.cells.len()])
        .collect();
    let mut table_raw_items: Vec<Vec<TableInputItem>> = vec![Vec::new(); table_count];
    let mut remaining_items = Vec::with_capacity(items.len());

    for item in items {
        dispatch_item_to_tables(
            item,
            collection,
            &mut touched_flags,
            &mut touched_order,
            &mut cell_buckets,
            &mut table_raw_items,
            &mut remaining_items,
        );
    }
    if touched_order.is_empty() {
        return TableProcessOutput {
            emitted_nodes: Vec::new(),
            remaining_items,
            consumed_line_indices: Vec::new(),
        };
    }
    let extracted =
        extract_touched_entries(collection, &touched_order, cell_buckets, table_raw_items);
    let mut emitted_nodes = Vec::with_capacity(extracted.len());
    let mut consumed_line_indices = Vec::new();
    for entry in extracted {
        consumed_line_indices.extend(entry.used_line_indices);
        let finalized = finalize_single_table(
            entry.table,
            &entry.double_rule_ys,
            entry.allow_col_subdivide,
            entry.buckets,
            &entry.raw_items,
            collection,
            ctx,
            depth,
            &mut consumed_line_indices,
        );
        if depth == 0 && !finalized.is_one_cell_table() {
            for node in split::split_finalized_table(finalized) {
                match node {
                    LayoutNode::Table(sub) => {
                        emit_or_demote_table(sub, ctx.demote_one_cell, &mut emitted_nodes);
                    }
                    other => emitted_nodes.push(other),
                }
            }
        } else {
            emit_or_demote_table(finalized, ctx.demote_one_cell, &mut emitted_nodes);
        }
    }
    TableProcessOutput {
        emitted_nodes,
        remaining_items,
        consumed_line_indices,
    }
}

fn dispatch_item_to_tables(
    item: TableInputItem,
    collection: &TableBordersCollection,
    touched_flags: &mut [bool],
    touched_order: &mut Vec<usize>,
    cell_buckets: &mut [Vec<Vec<TableInputItem>>],
    table_raw_items: &mut [Vec<TableInputItem>],
    remaining_items: &mut Vec<TableInputItem>,
) {
    if let TableInputItem::Span(span) = &item
        && is_diagonal_watermark_span(span)
    {
        remaining_items.push(item);
        return;
    }
    let bbox = item.bbox();
    let Some(t_idx) = collection.find_table_index(bbox) else {
        remaining_items.push(item);
        return;
    };
    let table = &collection.entries()[t_idx].table;
    if matches!(item, TableInputItem::Line(_)) {
        if !table.is_one_cell_table() {
            mark_table_touched(t_idx, touched_flags, touched_order);
        }
        return;
    }
    if let TableInputItem::LineArt(art_box) = &item
        && art_box.is_close_to(table.bbox, 1e-4)
    {
        mark_table_touched(t_idx, touched_flags, touched_order);
        return;
    }
    let cell_ids = resolve_target_cells(table, bbox);
    if cell_ids.is_empty() {
        if matches!(item, TableInputItem::LineArt(_)) {
            mark_table_touched(t_idx, touched_flags, touched_order);
        } else {
            remaining_items.push(item);
        }
        return;
    }
    mark_table_touched(t_idx, touched_flags, touched_order);
    table_raw_items[t_idx].push(item.clone());
    assign_item_to_cells(
        item,
        table,
        &cell_ids,
        &mut cell_buckets[t_idx],
        remaining_items,
    );
}

fn mark_table_touched(t_idx: usize, flags: &mut [bool], order: &mut Vec<usize>) {
    if !flags[t_idx] {
        flags[t_idx] = true;
        order.push(t_idx);
    }
}

fn resolve_target_cells(table: &Table, bbox: BBox) -> Vec<CellId> {
    let cells = find_table_cells_for_bbox(table, bbox);
    if !cells.is_empty() {
        return cells;
    }
    if let Some((idx, _)) = table
        .cells
        .iter()
        .enumerate()
        .find(|(_, cell)| cell.bbox.contains_center_of(bbox))
    {
        return vec![CellId::new(idx)];
    }
    Vec::new()
}

fn select_borderless_atomic_cell(span: &StyledSpan, table: &Table, cell_ids: &[CellId]) -> CellId {
    let max_overlap = || {
        cell_ids
            .iter()
            .copied()
            .max_by(|a, b| {
                span.bbox
                    .overlap_area(table.cells[a.index()].bbox)
                    .total_cmp(&span.bbox.overlap_area(table.cells[b.index()].bbox))
            })
            .unwrap()
    };
    if crate::layout::numbers::is_atomic_number(span) {
        return max_overlap();
    }
    let first_cell = &table.cells[cell_ids[0].index()];
    let first_box = first_cell.bbox;
    let first_ov = (span.bbox.right.0.min(first_box.right.0)
        - span.bbox.left.0.max(first_box.left.0))
    .max(0.0);
    let tiny_left_graze = first_ov <= 2.0 && first_ov < span.bbox.width().0 * 0.12;
    let header_right_belong =
        first_cell.kind == TableCellKind::Header && first_ov < span.bbox.width().0 * 0.25;
    if tiny_left_graze || header_right_belong {
        max_overlap()
    } else {
        cell_ids[0]
    }
}

fn assign_item_to_cells(
    item: TableInputItem,
    table: &Table,
    cell_ids: &[CellId],
    buckets: &mut [Vec<TableInputItem>],
    remaining_items: &mut Vec<TableInputItem>,
) {
    match item {
        TableInputItem::Span(span) => {
            let before = span.slice_before_x(table.bbox.left.0);
            let after = span.slice_after_x(table.bbox.right.0);
            if table.is_borderless
                && cell_ids.len() > 1
                && before.is_none()
                && after.is_none()
                && (crate::layout::numbers::is_atomic_number(&span)
                    || (!span.text.chars().any(is_pdf_whitespace)
                        && span.text.chars().any(char::is_alphabetic)))
            {
                let cid = select_borderless_atomic_cell(&span, table, cell_ids);
                buckets[cid.index()].push(TableInputItem::Span(span));
                return;
            }
            if cell_ids.len() > 1 {
                for &cid in cell_ids {
                    let cell_box = table.cells[cid.index()].bbox;
                    if let Some(part) = span.slice_x_range(cell_box.left.0, cell_box.right.0, true)
                        && !part.is_empty()
                    {
                        buckets[cid.index()].push(TableInputItem::Span(part));
                    }
                }
            } else {
                let cid = cell_ids[0];
                let clipped = if before.is_some() || after.is_some() {
                    let cell_box = table.cells[cid.index()].bbox;
                    span.slice_x_range(cell_box.left.0, cell_box.right.0, true)
                        .unwrap_or(span)
                } else {
                    span
                };
                buckets[cid.index()].push(TableInputItem::Span(clipped));
            }
            if let Some(part) = before
                && !part.is_empty()
                && !part.is_whitespace_only()
            {
                remaining_items.push(TableInputItem::Span(part));
            }
            if let Some(part) = after
                && !part.is_empty()
                && !part.is_whitespace_only()
            {
                remaining_items.push(TableInputItem::Span(part));
            }
        }
        TableInputItem::LineArt(art_box) => {
            let cid = cell_ids[0];
            if table.cells[cid.index()].bbox.intersection_percent(art_box) <= LINE_ART_PERCENT {
                buckets[cid.index()].push(TableInputItem::LineArt(art_box));
            }
        }
        other => {
            buckets[cell_ids[0].index()].push(other);
        }
    }
}

struct ExtractedTableData {
    table: Table,
    double_rule_ys: Vec<f32>,
    used_line_indices: Vec<usize>,
    allow_col_subdivide: bool,
    buckets: Vec<Vec<TableInputItem>>,
    raw_items: Vec<TableInputItem>,
}

fn extract_touched_entries(
    collection: &mut TableBordersCollection,
    touched_order: &[usize],
    cell_buckets: Vec<Vec<Vec<TableInputItem>>>,
    table_raw_items: Vec<Vec<TableInputItem>>,
) -> Vec<ExtractedTableData> {
    let mut bucket_slots: Vec<Option<Vec<Vec<TableInputItem>>>> =
        cell_buckets.into_iter().map(Some).collect();
    let mut raw_slots: Vec<Option<Vec<TableInputItem>>> =
        table_raw_items.into_iter().map(Some).collect();
    let mut sorted_desc = touched_order.to_vec();
    sorted_desc.sort_unstable_by(|a, b| b.cmp(a));
    let mut removed_by_idx: HashMap<usize, super::TableBorderEntry> =
        HashMap::with_capacity(sorted_desc.len());
    for idx in sorted_desc {
        let entry = collection.remove(idx);
        removed_by_idx.insert(idx, entry);
    }
    let mut ordered = Vec::with_capacity(touched_order.len());
    for &idx in touched_order {
        if let Some(entry) = removed_by_idx.remove(&idx) {
            let buckets = bucket_slots[idx].take().unwrap_or_default();
            let raw_items = raw_slots[idx].take().unwrap_or_default();
            ordered.push(ExtractedTableData {
                table: entry.table,
                double_rule_ys: entry.double_rule_ys,
                used_line_indices: entry.used_line_indices,
                allow_col_subdivide: entry.allow_col_subdivide,
                buckets,
                raw_items,
            });
        }
    }
    ordered
}

#[allow(clippy::too_many_arguments)]
fn finalize_single_table(
    mut table: Table,
    double_rule_ys: &[f32],
    allow_col_subdivide: bool,
    buckets: Vec<Vec<TableInputItem>>,
    raw_items: &[TableInputItem],
    collection: &mut TableBordersCollection,
    ctx: &TableProcessContext<'_>,
    depth: usize,
    consumed_line_indices: &mut Vec<usize>,
) -> Table {
    let (normalized, cell_items) = normalize_table_structure_with_buckets(
        raw_items,
        table,
        buckets,
        ctx.config,
        allow_col_subdivide,
    );
    table = normalized;
    if depth == 0
        && table.is_one_cell_table()
        && !table.is_borderless
        && cell_items.len() == 1
        && let Some(code_para) = try_build_framed_code_block(&cell_items[0], table.bbox, ctx)
    {
        if let Some(cell) = table.cells.get_mut(0) {
            cell.contents = vec![LayoutNode::Paragraph(code_para)];
        }
        table.is_text_block = true;
        return table;
    }
    for (cell_idx, items) in cell_items.into_iter().enumerate() {
        if let Some(cell) = table.cells.get_mut(cell_idx) {
            cell.contents = process_table_cell_content(
                items,
                collection,
                ctx,
                depth + 1,
                consumed_line_indices,
            );
        }
    }
    if (table.is_one_cell_table() && table.cell_at(0, 0).is_some_and(|c| !c.contents.is_empty()))
        || is_single_column_prose_frame(&table)
    {
        table.is_text_block = true;
    } else {
        detect_header_rows(&mut table, double_rule_ys, ctx.rects);
    }
    table
}

fn try_build_framed_code_block(
    items: &[TableInputItem],
    frame_bbox: BBox,
    ctx: &TableProcessContext<'_>,
) -> Option<Paragraph> {
    if items
        .iter()
        .any(|item| matches!(item, TableInputItem::Image(_)))
    {
        return None;
    }
    let mut spans = Vec::new();
    let mut lines = Vec::new();
    let mut line_arts = Vec::new();
    for item in items {
        match item {
            TableInputItem::Span(s) => spans.push(s.clone()),
            TableInputItem::TextLine(l) => lines.push(l.clone()),
            TableInputItem::LineArt(b) => line_arts.push(*b),
            TableInputItem::Image(_) | TableInputItem::Line(_) => {}
        }
    }
    if !spans.is_empty() {
        let mut built = line::process_text_lines(ctx.page, spans, &line_arts, &[], ctx.config);
        built.extend(lines);
        lines = built;
    }
    lines.retain(|l| !l.is_whitespace_only());
    if lines.len() < 3 {
        return None;
    }
    lines.sort_by(|a, b| {
        b.bbox
            .center()
            .1
            .0
            .total_cmp(&a.bbox.center().1.0)
            .then_with(|| a.bbox.left.0.total_cmp(&b.bbox.left.0))
    });
    if !looks_like_framed_code_lines(&lines, frame_bbox) {
        return None;
    }
    Paragraph::from_code_lines(lines)
}

fn looks_like_framed_code_lines(lines: &[TextLine], frame_bbox: BBox) -> bool {
    let total = lines.len();
    let mut code_lines = 0usize;
    let mut strong_code_lines = 0usize;
    let mut prose_lines = 0usize;
    let frame_w = frame_bbox.width().0.max(1.0);
    for line in lines {
        let raw = line.text();
        let trimmed = raw.trim();
        let (is_code, is_strong) = classify_code_line(line, trimmed);
        if is_code {
            code_lines += 1;
        }
        if is_strong {
            strong_code_lines += 1;
        }
        if !is_strong && is_prose_sentence_line(trimmed, line.bbox.width().0, frame_w) {
            prose_lines += 1;
        }
    }
    strong_code_lines >= 2 && code_lines * 100 >= total * 60 && prose_lines * 100 <= total * 20
}

fn classify_code_line(line: &TextLine, trimmed: &str) -> (bool, bool) {
    if line.is_monospace()
        || has_function_call_syntax(trimmed)
        || has_hex_literal(trimmed)
        || has_code_operator_or_punct(trimmed)
        || has_underscore_ident(trimmed)
        || has_assignment_syntax(trimmed)
    {
        return (true, true);
    }
    if is_pseudocode_control_line(trimmed) {
        return (true, false);
    }
    (false, false)
}

fn has_function_call_syntax(text: &str) -> bool {
    let bytes = text.as_bytes();
    for (idx, &b) in bytes.iter().enumerate() {
        if b == b'(' && idx > 0 {
            let prev = bytes[idx - 1];
            if (prev.is_ascii_alphanumeric() || prev == b'_')
                && (bytes[idx + 1..].contains(&b')') || bytes[idx + 1..].contains(&b','))
            {
                return true;
            }
        }
    }
    false
}

fn has_hex_literal(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes
        .windows(3)
        .any(|w| w[0] == b'0' && matches!(w[1], b'x' | b'X') && w[2].is_ascii_hexdigit())
}

fn has_code_operator_or_punct(text: &str) -> bool {
    ["==", "!=", "<=", ">=", ":=", "->", "=>", "::", "//", "/*"]
        .iter()
        .any(|op| text.contains(op))
        || text.ends_with([';', '{', '}'])
}

fn has_underscore_ident(text: &str) -> bool {
    text.split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .any(|tok| {
            tok.len() >= 3
                && tok.contains('_')
                && tok.chars().any(|c| c.is_ascii_alphabetic())
                && !tok.starts_with('_')
                && !tok.ends_with('_')
        })
}

fn has_assignment_syntax(text: &str) -> bool {
    let Some((lhs, rhs)) = text.split_once('=') else {
        return false;
    };
    let lhs = lhs.trim();
    let rhs = rhs.trim();
    !lhs.is_empty()
        && !rhs.is_empty()
        && !rhs.starts_with('=')
        && lhs.split_whitespace().count() == 1
        && lhs.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && lhs.chars().any(|c| c.is_ascii_alphabetic())
}

fn is_pseudocode_control_line(text: &str) -> bool {
    let upper = text.to_ascii_uppercase();
    if matches!(
        upper.as_str(),
        "START" | "BEGIN" | "END" | "ELSE" | "ENDIF" | "END IF" | "LOOP" | "STOP"
    ) {
        return true;
    }
    let first_word = upper.split_whitespace().next().unwrap_or("");
    matches!(
        first_word,
        "IF" | "ELSE" | "ELIF" | "WHILE" | "FOR" | "RETURN" | "STEP"
    )
}

fn is_prose_sentence_line(trimmed: &str, line_w: f32, frame_w: f32) -> bool {
    let words = trimmed.split_whitespace().count();
    let chars = trimmed.chars().count();
    if words >= 8 && chars >= 45 && line_w >= frame_w * 0.72 {
        return true;
    }
    trimmed.ends_with(['.', '?', '!', '。', '？', '！'])
        && words >= 6
        && !trimmed.to_ascii_lowercase().starts_with("step ")
}

fn is_single_column_prose_frame(table: &Table) -> bool {
    if table.col_count() != 1 || table.row_count() != 2 || table.is_borderless {
        return false;
    }
    let Some(body) = table.cell_at(1, 0) else {
        return false;
    };
    let text = body.text();
    let text = text.trim();
    (text.split_whitespace().count() >= 6
        || text
            .chars()
            .filter(|c| matches!(c, '\u{3400}'..='\u{9fff}'))
            .count()
            >= 18)
        && (count_sentence_punctuation(text) > 0
            || text.ends_with(['.', '?', '!', '。', '？', '！']))
}

fn emit_or_demote_table(table: Table, demote_one_cell: bool, out: &mut Vec<LayoutNode>) {
    if demote_one_cell && table.is_one_cell_table() {
        if let Some(cell) = table.cells.into_iter().next() {
            out.extend(cell.contents);
        }
        return;
    }
    if demote_one_cell && is_double_column_prose_layout_frame(&table) {
        demote_table_column_major(table, out);
        return;
    }
    if table.cells.iter().all(|c| {
        c.text().trim().is_empty()
            && !c.contents.iter().any(|n| {
                matches!(
                    n,
                    LayoutNode::Image(_) | LayoutNode::Figure(_) | LayoutNode::Table(_)
                )
            })
    }) {
        return;
    }
    out.push(LayoutNode::Table(table));
}
fn count_sentence_punctuation(text: &str) -> usize {
    let mut count = 0usize;
    let chars: Vec<char> = text.chars().collect();
    for (i, &ch) in chars.iter().enumerate() {
        if matches!(ch, '。' | '；' | '？' | '！')
            || (matches!(ch, '.' | ';' | '?' | '!')
                && chars.get(i + 1).is_some_and(|next| next.is_whitespace())
                && i >= 2
                && chars[i - 1].is_alphabetic())
        {
            count += 1;
        }
    }
    count
}

fn looks_like_numeric_cell_str(text: &str) -> bool {
    let trimmed = text.trim();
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
    digits > 0 && alpha == 0
}

fn is_double_column_prose_layout_frame(table: &Table) -> bool {
    if table.col_count != 2 || table.row_count() < 2 {
        return false;
    }
    let mut col_chars = [0usize; 2];
    let mut col_cells = [0usize; 2];
    let mut col_punct = [0usize; 2];
    let mut col_num = [0usize; 2];
    let mut max_cell_chars = 0usize;

    for cell in &table.cells {
        if cell.col_span > 1 || cell.col >= 2 {
            continue;
        }
        let text = cell.text();
        let trimmed = text.trim();
        if trimmed.is_empty() {
            continue;
        }
        let len = trimmed.chars().count();
        let c = cell.col;
        col_chars[c] += len;
        col_cells[c] += 1;
        col_punct[c] += count_sentence_punctuation(trimmed);
        if looks_like_numeric_cell_str(trimmed) {
            col_num[c] += 1;
        }
        max_cell_chars = max_cell_chars.max(len);
    }

    if col_cells[0] == 0 || col_cells[1] == 0 {
        return false;
    }
    // Reject if either column is numeric-heavy.
    if col_num[0] * 3 >= col_cells[0] || col_num[1] * 3 >= col_cells[1] {
        return false;
    }
    let total_chars = col_chars[0] + col_chars[1];
    let total_punct = col_punct[0] + col_punct[1];
    let avg0 = col_chars[0] as f32 / col_cells[0] as f32;
    let avg1 = col_chars[1] as f32 / col_cells[1] as f32;

    total_chars >= 400
        && max_cell_chars >= 120
        && col_chars[0] >= 150
        && col_chars[1] >= 150
        && avg0 >= 25.0
        && avg1 >= 25.0
        && col_punct[0] >= 3
        && col_punct[1] >= 3
        && total_punct >= 8
}

fn demote_table_column_major(table: Table, out: &mut Vec<LayoutNode>) {
    let mut cols: Vec<Vec<(usize, Vec<LayoutNode>)>> =
        (0..table.col_count).map(|_| Vec::new()).collect();
    let mut spanning: Vec<(usize, Vec<LayoutNode>)> = Vec::new();
    for cell in table.cells {
        if cell.contents.is_empty() {
            continue;
        }
        if cell.col_span > 1 || cell.col >= table.col_count {
            spanning.push((cell.row, cell.contents));
        } else {
            cols[cell.col].push((cell.row, cell.contents));
        }
    }
    spanning.sort_by_key(|(r, _)| *r);
    for (_, contents) in spanning {
        out.extend(contents);
    }
    for mut col_cells in cols {
        col_cells.sort_by_key(|(r, _)| *r);
        for (_, contents) in col_cells {
            out.extend(contents);
        }
    }
}

fn process_table_cell_content(
    mut items: Vec<TableInputItem>,
    collection: &mut TableBordersCollection,
    ctx: &TableProcessContext<'_>,
    depth: usize,
    consumed_line_indices: &mut Vec<usize>,
) -> Vec<LayoutNode> {
    if items.is_empty() {
        return Vec::new();
    }
    remove_spaced_dot_leaders(&mut items);
    let nested = process_table_borders_with_depth(items, collection, ctx, depth);
    consumed_line_indices.extend(nested.consumed_line_indices);
    let mut nodes = build_cell_initial_nodes(nested.remaining_items, nested.emitted_nodes, ctx);
    let mut single_page = vec![nodes];
    list::process_lists(&mut single_page, true);
    nodes = single_page.pop().unwrap_or_default();
    nodes = paragraph::process_paragraphs(nodes);
    nodes = list::process_lists_from_text_nodes(nodes);
    heading::process_headings(&mut nodes, true);
    nodes
}

fn remove_spaced_dot_leaders(items: &mut Vec<TableInputItem>) {
    if !items.iter().any(
        |item| matches!(item, TableInputItem::Span(s) if s.text.chars().any(char::is_alphabetic)),
    ) {
        return;
    }
    let dots: Vec<_> = items
        .iter()
        .enumerate()
        .filter_map(|(i, item)| {
            if let TableInputItem::Span(s) = item
                && s.text.trim() == "."
            {
                Some((i, s))
            } else {
                None
            }
        })
        .collect();
    if dots.len() < 3 {
        return;
    }
    let mut remove = vec![false; items.len()];
    for trio in dots.windows(3) {
        let fs = trio[0].1.font_size.0;
        let dx0 = trio[1].1.bbox.left.0 - trio[0].1.bbox.left.0;
        let dx1 = trio[2].1.bbox.left.0 - trio[1].1.bbox.left.0;
        if (fs * 0.35..=fs * 2.0).contains(&dx0)
            && (dx0 - dx1).abs() <= fs * 0.2
            && trio
                .iter()
                .all(|(_, s)| (s.baseline.0 - trio[0].1.baseline.0).abs() <= fs * 0.2)
        {
            for &(i, _) in trio {
                remove[i] = true;
            }
        }
    }
    let mut index = 0;
    items.retain(|_| {
        let keep = !remove[index];
        index += 1;
        keep
    });
}

fn build_cell_initial_nodes(
    remaining: Vec<TableInputItem>,
    nested_nodes: Vec<LayoutNode>,
    ctx: &TableProcessContext<'_>,
) -> Vec<LayoutNode> {
    let mut spans = Vec::new();
    let mut prebuilt_lines = Vec::new();
    let mut images = Vec::new();
    let mut line_arts = Vec::new();
    for item in remaining {
        match item {
            TableInputItem::Span(s) => spans.push(s),
            TableInputItem::TextLine(l) => prebuilt_lines.push(l),
            TableInputItem::Image(img) => images.push(img),
            TableInputItem::LineArt(b) => line_arts.push(b),
            TableInputItem::Line(_) => {}
        }
    }
    let mut lines = if spans.is_empty() {
        prebuilt_lines
    } else {
        let mut built = line::process_text_lines(ctx.page, spans, &line_arts, &[], ctx.config);
        built.extend(prebuilt_lines);
        built
    };
    if ctx.config.include_links && !ctx.links.is_empty() {
        line::bind_uri_links(&mut lines, ctx.links);
    }
    let mut nodes: Vec<LayoutNode> = lines.into_iter().map(LayoutNode::TextLine).collect();
    for img in images {
        if should_keep_table_inline_image(&img.image, ctx.config.table_inline_images) {
            insert_by_vertical_center(&mut nodes, LayoutNode::Image(img));
        }
    }
    for bbox in line_arts {
        insert_by_vertical_center(
            &mut nodes,
            LayoutNode::LineArt(LineArtNode {
                id: None,
                page: ctx.page,
                bbox,
                rules: Vec::new(),
            }),
        );
    }
    for nested in nested_nodes {
        insert_by_vertical_center(&mut nodes, nested);
    }
    nodes
}

fn should_keep_table_inline_image(img: &ImageBox, policy: TableInlineImagePolicy) -> bool {
    match policy {
        TableInlineImagePolicy::KeepAll => true,
        TableInlineImagePolicy::OmitInCells => false,
        TableInlineImagePolicy::KeepMeaningfulOnly => {
            let w = img.bbox.width().0.abs();
            let h = img.bbox.height().0.abs();
            let min_side = w.min(h);
            let max_side = w.max(h);
            min_side >= 36.0
                && w * h >= 1800.0
                && max_side <= min_side * 12.0
                && img.pixel_width >= 40
                && img.pixel_height >= 40
        }
    }
}

pub(crate) fn insert_by_vertical_center(nodes: &mut Vec<LayoutNode>, item: LayoutNode) {
    let item_box = item.bbox();
    let mid = item_box.center().1.0;
    let last_above_overlapping = nodes.iter().rposition(|existing| {
        let eb = existing.bbox();
        eb.center().1.0 >= mid && eb.right.0 > item_box.left.0 && item_box.right.0 > eb.left.0
    });
    let pos = match last_above_overlapping {
        Some(idx) => idx + 1,
        None => nodes
            .iter()
            .rposition(|existing| existing.bbox().center().1.0 >= mid)
            .map_or(0, |idx| idx + 1),
    };
    nodes.insert(pos, item);
}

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
    let allow_col_subdivide = !table.is_borderless;
    let (mut rebuilt, rebuilt_buckets) = normalize_table_structure_with_buckets(
        raw_page_items,
        table,
        buckets,
        config,
        allow_col_subdivide,
    );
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

fn normalize_table_structure_with_buckets(
    raw_items: &[TableInputItem],
    table: Table,
    orig_buckets: Vec<Vec<TableInputItem>>,
    config: &LayoutConfig,
    allow_col_subdivide: bool,
) -> (Table, Vec<Vec<TableInputItem>>) {
    if raw_items.is_empty() || table.is_text_block() || table.is_one_cell_table() {
        return (table, orig_buckets);
    }
    let (table, orig_buckets) =
        super::bordered_refine::subdivide_coarse_columns(table, orig_buckets, allow_col_subdivide);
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
            return super::bordered_refine::subdivide_coarse_columns(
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

struct CoarseSubBand {
    contents_by_col: Vec<Vec<TableInputItem>>,
    top_y: f32,
    bottom_y: f32,
    baseline: f32,
    font_size: f32,
    line_count: usize,
    occupied_cols: usize,
    has_numeric: bool,
}

struct RowGroupSplit {
    orig_start: usize,
    orig_end: usize,
    bands: Option<Vec<CoarseSubBand>>,
}

fn normalize_undersegmented_coarse_rows(
    table: Table,
    orig_buckets: Vec<Vec<TableInputItem>>,
    config: &LayoutConfig,
) -> (Table, Vec<Vec<TableInputItem>>) {
    let mut groups: Vec<RowGroupSplit> = Vec::with_capacity(table.row_count());
    let mut any_split = false;
    let mut r = 0usize;
    while r < table.row_count() {
        let group_end = closed_row_span_group_end(&table, r);
        let bands = if table.rows[r].is_header_row {
            None
        } else if group_end == r + 1 {
            if is_splittable_coarse_row(&table, r) {
                detect_coarse_row_sub_bands(&table, r, &orig_buckets, config)
            } else if is_splittable_wide_coarse_row(&table, r) {
                detect_wide_coarse_row_sub_bands(&table, r, &orig_buckets, config)
            } else {
                None
            }
        } else if is_splittable_row_span_group(&table, r, group_end) {
            detect_row_span_group_sub_bands(&table, r, group_end, &orig_buckets, config)
        } else {
            None
        };
        any_split |= bands.is_some();
        groups.push(RowGroupSplit {
            orig_start: r,
            orig_end: group_end,
            bands,
        });
        r = group_end;
    }
    if !any_split {
        return (table, orig_buckets);
    }
    let Some((rebuilt, rebuilt_buckets)) =
        rebuild_table_with_split_groups(&table, &orig_buckets, groups)
    else {
        return (table, orig_buckets);
    };
    if !rebuilt.verify_topology()
        || !is_replacement_quality_better(&table, &orig_buckets, &rebuilt, &rebuilt_buckets, config)
    {
        return (table, orig_buckets);
    }
    (rebuilt, rebuilt_buckets)
}

fn closed_row_span_group_end(table: &Table, start: usize) -> usize {
    let mut end = start + 1;
    let mut cur = start;
    while cur < end && cur < table.row_count() {
        for &cid in &table.rows[cur].cell_ids {
            if let Some(c) = table.cells.get(cid.index()) {
                end = end.max((c.row + c.row_span).min(table.row_count()));
            }
        }
        cur += 1;
    }
    end
}

fn is_splittable_row_span_group(table: &Table, start: usize, end: usize) -> bool {
    if start == 0 || end <= start + 1 || end > table.row_count() {
        return false;
    }
    (start..end).all(|r| {
        !table.rows[r].is_header_row
            && table.rows[r].cell_ids.iter().all(|&cid| {
                table
                    .cells
                    .get(cid.index())
                    .is_some_and(|c| c.col_span == 1 && c.row >= start && c.row + c.row_span <= end)
            })
    })
}

fn detect_row_span_group_sub_bands(
    table: &Table,
    start: usize,
    end: usize,
    orig_buckets: &[Vec<TableInputItem>],
    config: &LayoutConfig,
) -> Option<Vec<CoarseSubBand>> {
    let col_count = table.col_count();
    let group_rows = end - start;
    let mut col_lines: Vec<Vec<TextLine>> = Vec::with_capacity(col_count);
    let mut col_non_text: Vec<Vec<TableInputItem>> = Vec::with_capacity(col_count);
    let mut col_counts: Vec<usize> = Vec::with_capacity(col_count);
    let mut spanned_col_overpacked = false;
    for c in 0..col_count {
        let mut seen = Vec::new();
        let mut combined = Vec::new();
        let mut has_row_span = false;
        for r in start..end {
            let cid = table.cell_id_at(r, c)?;
            if seen.contains(&cid) {
                continue;
            }
            seen.push(cid);
            if table
                .cells
                .get(cid.index())
                .is_some_and(|cell| cell.row_span > 1)
            {
                has_row_span = true;
            }
            if let Some(items) = orig_buckets.get(cid.index()) {
                combined.extend(items.iter().cloned());
            }
        }
        let (lines, non_text) = extract_coarse_cell_lines(table.page, &combined, config);
        if has_row_span && lines.len() > group_rows {
            spanned_col_overpacked = true;
        }
        col_counts.push(lines.len());
        col_lines.push(lines);
        col_non_text.push(non_text);
    }
    let overpacked_cols = col_counts.iter().filter(|&&n| n > group_rows).count();
    if overpacked_cols < 2 || !spanned_col_overpacked {
        return None;
    }
    let bands = cluster_coarse_row_lines(col_lines, col_non_text, col_count);
    if bands.len() <= group_rows {
        return None;
    }
    coarse_sub_bands_are_records(start, &bands, &col_counts).then_some(bands)
}

fn is_splittable_coarse_row(table: &Table, row_idx: usize) -> bool {
    let Some(row) = table.rows.get(row_idx) else {
        return false;
    };
    row.cell_ids.iter().all(|&cid| {
        table
            .cells
            .get(cid.index())
            .is_some_and(|c| c.row == row_idx && c.row_span == 1 && c.col_span == 1)
    })
}

fn is_splittable_wide_coarse_row(table: &Table, row_idx: usize) -> bool {
    let Some(row) = table.rows.get(row_idx) else {
        return false;
    };
    if table.x_coords.len() != table.col_count() + 1
        || table.col_count() < MIN_UNDERSEGMENTED_COLUMNS
    {
        return false;
    }
    let mut has_wide = false;
    for &cid in &row.cell_ids {
        let Some(c) = table.cells.get(cid.index()) else {
            return false;
        };
        if c.row != row_idx || c.row_span != 1 {
            return false;
        }
        if c.col_span >= 2 {
            has_wide = true;
        }
    }
    has_wide
}

fn detect_wide_coarse_row_sub_bands(
    table: &Table,
    row_idx: usize,
    orig_buckets: &[Vec<TableInputItem>],
    config: &LayoutConfig,
) -> Option<Vec<CoarseSubBand>> {
    let col_count = table.col_count();
    let row = table.rows.get(row_idx)?;
    let mut col_spans: Vec<Vec<StyledSpan>> = vec![Vec::new(); col_count];
    let mut col_non_text: Vec<Vec<TableInputItem>> = vec![Vec::new(); col_count];
    let mut visited_cells = Vec::new();

    for &cid in &row.cell_ids {
        if visited_cells.contains(&cid) {
            continue;
        }
        visited_cells.push(cid);
        let cell = table.cells.get(cid.index())?;
        let items = orig_buckets
            .get(cid.index())
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        if cell.col_span == 1 {
            for item in items {
                match item {
                    TableInputItem::Span(s) if !s.is_empty() && !s.is_whitespace_only() => {
                        col_spans[cell.col].push(s.clone());
                    }
                    TableInputItem::TextLine(l) => {
                        for s in &l.spans {
                            if !s.is_empty() && !s.is_whitespace_only() {
                                col_spans[cell.col].push(s.clone());
                            }
                        }
                    }
                    TableInputItem::Image(_) | TableInputItem::LineArt(_) => {
                        col_non_text[cell.col].push(item.clone());
                    }
                    _ => {}
                }
            }
            continue;
        }
        let col_start = cell.col;
        let col_end = (cell.col + cell.col_span).min(col_count);
        for item in items {
            match item {
                TableInputItem::Span(s) if !s.is_empty() && !s.is_whitespace_only() => {
                    for piece in
                        split_span_for_wide_table_cell(s, &table.x_coords, col_start, col_end)
                    {
                        if let Some(target_col) =
                            assign_span_to_grid_col(&piece, &table.x_coords, col_start, col_end)
                        {
                            col_spans[target_col].push(piece);
                        }
                    }
                }
                TableInputItem::TextLine(l) => {
                    for s in &l.spans {
                        if !s.is_empty() && !s.is_whitespace_only() {
                            for piece in split_span_for_wide_table_cell(
                                s,
                                &table.x_coords,
                                col_start,
                                col_end,
                            ) {
                                if let Some(target_col) = assign_span_to_grid_col(
                                    &piece,
                                    &table.x_coords,
                                    col_start,
                                    col_end,
                                ) {
                                    col_spans[target_col].push(piece);
                                }
                            }
                        }
                    }
                }
                TableInputItem::Image(_) | TableInputItem::LineArt(_) => {
                    let cx = item.bbox().center().0.0;
                    let target = closest_grid_col_for_x(cx, &table.x_coords, col_start, col_end);
                    col_non_text[target].push(item.clone());
                }
                _ => {}
            }
        }
    }

    let mut col_lines: Vec<Vec<TextLine>> = Vec::with_capacity(col_count);
    let mut col_counts: Vec<usize> = Vec::with_capacity(col_count);
    for spans in col_spans {
        let mut lines = if spans.is_empty() {
            Vec::new()
        } else {
            line::process_text_lines(table.page, spans, &[], &[], config)
        };
        lines.retain(|l| !l.is_empty() && !l.is_whitespace_only());
        col_counts.push(lines.len());
        col_lines.push(lines);
    }

    let dense_cols = col_counts.iter().filter(|&&n| n >= 3).count();
    if dense_cols < 3 {
        return None;
    }
    let mut bands = cluster_coarse_row_lines(col_lines, col_non_text, col_count);
    merge_wrapped_label_sub_bands(&mut bands);
    let multi_col = bands.iter().filter(|b| b.occupied_cols >= 3).count();
    let numeric_multi = bands
        .iter()
        .filter(|b| b.occupied_cols >= 3 && b.has_numeric)
        .count();
    let valid = bands.len() >= 4
        && multi_col >= 3
        && numeric_multi * 2 >= multi_col
        && multi_col * 10 >= bands.len() * 4;
    valid.then_some(bands)
}

fn split_span_for_wide_table_cell(
    span: &StyledSpan,
    x_coords: &[f32],
    col_start: usize,
    col_end: usize,
) -> Vec<StyledSpan> {
    let text = span.text.as_str();
    let total_chars = text.chars().count();
    if total_chars <= 1 || crate::layout::numbers::is_atomic_number(span) {
        return vec![span.clone()];
    }
    // Check if the span actually crosses a column boundary inside [col_start, col_end).
    let crosses_col = (col_start + 1..col_end).any(|c| {
        let x = x_coords[c];
        span.bbox.left.0 < x - 2.0 && span.bbox.right.0 > x + 2.0
    });
    if !crosses_col {
        return vec![span.clone()];
    }

    // Split on runs of >=2 spaces or dot leaders (3+ dots like "..." or ". . .").
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    let mut seg_start: Option<usize> = None;
    let mut i = 0usize;
    while i < chars.len() {
        let ch = chars[i].1;
        // Detect dot-leader run (3+ dots possibly interspersed with single spaces).
        if matches!(ch, '.' | '·' | '…') {
            let mut j = i;
            let mut dot_count = 0usize;
            while j < chars.len()
                && (matches!(chars[j].1, '.' | '·' | '…') || is_pdf_whitespace(chars[j].1))
            {
                if matches!(chars[j].1, '.' | '·' | '…') {
                    dot_count += if chars[j].1 == '…' { 3 } else { 1 };
                }
                j += 1;
            }
            if dot_count >= 3 {
                if let Some(s) = seg_start.take() {
                    ranges.push((s, i));
                }
                i = j;
                continue;
            }
        }
        // Detect whitespace gap (>=2 spaces, or single space separating tokens when span crosses column).
        if is_pdf_whitespace(ch) {
            let mut j = i;
            while j < chars.len() && is_pdf_whitespace(chars[j].1) {
                j += 1;
            }
            let gap_len = j - i;
            let gap_left = span.symbol_boundary_x(i).unwrap_or(span.bbox.left.0);
            let gap_right = span.symbol_boundary_x(j).unwrap_or(gap_left);
            let near_boundary = (col_start + 1..col_end)
                .any(|c| gap_left <= x_coords[c] + 2.0 && gap_right >= x_coords[c] - 2.0);
            if gap_len >= 2 || near_boundary {
                if let Some(s) = seg_start.take() {
                    ranges.push((s, i));
                }
                i = j;
                continue;
            }
        }
        if seg_start.is_none() {
            seg_start = Some(i);
        }
        i += 1;
    }
    if let Some(s) = seg_start {
        ranges.push((s, chars.len()));
    }
    if ranges.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(ranges.len());
    for (ci_start, ci_end) in ranges {
        // Preserve glyph bounds and slice their metadata with the text. Character
        // counts are not proportional to widths in ordinary PDF fonts.
        if let Some(piece) = span.slice_chars(ci_start, ci_end).and_then(|s| s.trimmed())
            && !is_dot_leader_only(&piece.text)
        {
            out.push(piece);
        }
    }
    out
}

fn is_dot_leader_only(text: &str) -> bool {
    let mut dots = 0usize;
    for ch in text.chars() {
        if ch == '.' || ch == '·' || ch == '…' {
            dots += 1;
        } else if !is_pdf_whitespace(ch) {
            return false;
        }
    }
    dots >= 2
}

fn assign_span_to_grid_col(
    span: &StyledSpan,
    x_coords: &[f32],
    col_start: usize,
    col_end: usize,
) -> Option<usize> {
    let trimmed = span.text.trim();
    if trimmed.is_empty() || is_dot_leader_only(trimmed) {
        return None;
    }
    // Keep non-numeric descriptive row labels that start in the leftmost column anchored to col_start.
    if col_start == 0
        && col_end > 1
        && span.bbox.left.0 < x_coords[1] - 2.0
        && !is_numeric_value(trimmed)
        && trimmed.chars().any(char::is_alphabetic)
    {
        return Some(0);
    }
    Some(closest_grid_col_for_x(
        span.bbox.center().0.0,
        x_coords,
        col_start,
        col_end,
    ))
}

fn closest_grid_col_for_x(x: f32, x_coords: &[f32], col_start: usize, col_end: usize) -> usize {
    for c in col_start..col_end {
        if x >= x_coords[c] - 1.0 && x <= x_coords[c + 1] + 1.0 {
            return c;
        }
    }
    if x < x_coords[col_start] {
        col_start
    } else {
        col_end.saturating_sub(1)
    }
}

fn merge_wrapped_label_sub_bands(bands: &mut Vec<CoarseSubBand>) {
    if bands.len() < 2 {
        return;
    }
    let mut merged: Vec<CoarseSubBand> = Vec::with_capacity(bands.len());
    let mut i = 0usize;
    while i < bands.len() {
        if i + 1 < bands.len()
            && bands[i].occupied_cols == 1
            && !bands[i].contents_by_col[0].is_empty()
            && !bands[i].has_numeric
            && bands[i + 1].occupied_cols >= 3
            && bands[i + 1].has_numeric
            && !bands[i + 1].contents_by_col[0].is_empty()
        {
            let gap = (bands[i].bottom_y - bands[i + 1].top_y).max(0.0);
            let max_gap = (bands[i].font_size.max(bands[i + 1].font_size) * 1.4).max(8.0);
            let next_first_char =
                bands[i + 1].contents_by_col[0]
                    .first()
                    .and_then(|item| match item {
                        TableInputItem::TextLine(l) => l.text().trim_start().chars().next(),
                        _ => None,
                    });
            let looks_like_unit_or_cont = matches!(next_first_char, Some('(' | '['))
                || next_first_char.is_some_and(char::is_lowercase);
            if gap <= max_gap && looks_like_unit_or_cont {
                let mut head = std::mem::take(&mut bands[i].contents_by_col[0]);
                head.extend(std::mem::take(&mut bands[i + 1].contents_by_col[0]));
                bands[i + 1].contents_by_col[0] = head;
                bands[i + 1].top_y = bands[i + 1].top_y.max(bands[i].top_y);
                i += 1;
                continue;
            }
        }
        merged.push(std::mem::replace(
            &mut bands[i],
            CoarseSubBand {
                contents_by_col: Vec::new(),
                top_y: 0.0,
                bottom_y: 0.0,
                baseline: 0.0,
                font_size: 1.0,
                line_count: 0,
                occupied_cols: 0,
                has_numeric: false,
            },
        ));
        i += 1;
    }
    *bands = merged;
}

fn detect_coarse_row_sub_bands(
    table: &Table,
    row_idx: usize,
    orig_buckets: &[Vec<TableInputItem>],
    config: &LayoutConfig,
) -> Option<Vec<CoarseSubBand>> {
    let col_count = table.col_count();
    let mut col_lines: Vec<Vec<TextLine>> = Vec::with_capacity(col_count);
    let mut col_non_text: Vec<Vec<TableInputItem>> = Vec::with_capacity(col_count);
    let mut col_counts: Vec<usize> = Vec::with_capacity(col_count);
    for c in 0..col_count {
        let cid = table.cell_id_at(row_idx, c)?;
        let items = orig_buckets
            .get(cid.index())
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let (lines, non_text) = extract_coarse_cell_lines(table.page, items, config);
        col_counts.push(lines.len());
        col_lines.push(lines);
        col_non_text.push(non_text);
    }
    let dense_cols = col_counts.iter().filter(|&&n| n >= 2).count();
    if dense_cols < 2 {
        return None;
    }
    let bands = cluster_coarse_row_lines(col_lines, col_non_text, col_count);
    coarse_sub_bands_are_records(row_idx, &bands, &col_counts).then_some(bands)
}

fn extract_coarse_cell_lines(
    page: PageIndex,
    items: &[TableInputItem],
    config: &LayoutConfig,
) -> (Vec<TextLine>, Vec<TableInputItem>) {
    let mut spans = Vec::new();
    let mut existing_lines = Vec::new();
    let mut non_text = Vec::new();
    for item in items {
        match item {
            TableInputItem::Span(s) if !s.is_empty() && !s.is_whitespace_only() => {
                spans.push(s.clone());
            }
            TableInputItem::TextLine(l) if !l.is_empty() && !l.is_whitespace_only() => {
                existing_lines.push(l.clone());
            }
            TableInputItem::Image(_) | TableInputItem::LineArt(_) => non_text.push(item.clone()),
            _ => {}
        }
    }
    let mut lines = if spans.is_empty() {
        existing_lines
    } else {
        let mut built = line::process_text_lines(page, spans, &[], &[], config);
        built.extend(existing_lines);
        built
    };
    lines.retain(|l| !l.is_empty() && !l.is_whitespace_only());
    (lines, non_text)
}

fn cluster_coarse_row_lines(
    col_lines: Vec<Vec<TextLine>>,
    col_non_text: Vec<Vec<TableInputItem>>,
    col_count: usize,
) -> Vec<CoarseSubBand> {
    let mut tagged: Vec<(usize, TextLine)> = col_lines
        .into_iter()
        .enumerate()
        .flat_map(|(c, lines)| lines.into_iter().map(move |l| (c, l)))
        .collect();
    tagged.sort_by(|a, b| {
        b.1.baseline
            .0
            .total_cmp(&a.1.baseline.0)
            .then_with(|| a.0.cmp(&b.0))
    });
    let mut bands: Vec<CoarseSubBand> = Vec::new();
    for (col, text_line) in tagged {
        let target = bands.iter().position(|band| {
            let min_fs = band.font_size.min(text_line.font_size.0).max(4.0);
            let max_fs = band.font_size.max(text_line.font_size.0).max(4.0);
            let dy = (band.baseline - text_line.baseline.0).abs();
            let tol = (min_fs * 0.45).min(3.5);
            if dy <= tol {
                return true;
            }
            let is_script = text_line.font_size.0 <= band.font_size * 0.78
                || band.font_size <= text_line.font_size.0 * 0.78;
            is_script && dy <= max_fs * 0.72 && text_line.text().trim().chars().count() <= 6
        });
        let idx = match target {
            Some(i) => i,
            None => {
                bands.push(CoarseSubBand {
                    contents_by_col: vec![Vec::new(); col_count],
                    top_y: text_line.bbox.top.0,
                    bottom_y: text_line.bbox.bottom.0,
                    baseline: text_line.baseline.0,
                    font_size: text_line.font_size.0.max(1.0),
                    line_count: 0,
                    occupied_cols: 0,
                    has_numeric: false,
                });
                bands.len() - 1
            }
        };
        push_line_to_coarse_band(&mut bands[idx], col, text_line);
    }
    attach_non_text_to_coarse_bands(&mut bands, col_non_text);
    bands.sort_by(|a, b| b.baseline.total_cmp(&a.baseline));
    merge_coarse_script_sub_bands(&mut bands);
    merge_indented_continuation_sub_bands(&mut bands);
    bands
}

fn merge_indented_continuation_sub_bands(bands: &mut Vec<CoarseSubBand>) {
    if bands.len() < 2 {
        return;
    }
    let mut i = 1usize;
    while i < bands.len() {
        if is_indented_col_continuation(&bands[i - 1], &bands[i]) {
            let cont = bands.remove(i);
            absorb_coarse_script_band(&mut bands[i - 1], cont);
            continue;
        }
        i += 1;
    }
}

fn is_indented_col_continuation(prev: &CoarseSubBand, curr: &CoarseSubBand) -> bool {
    if curr.occupied_cols != 1
        || !curr.contents_by_col[0].is_empty()
        || prev.contents_by_col[0].is_empty()
    {
        return false;
    }
    let Some(col_idx) = curr.contents_by_col.iter().position(|c| !c.is_empty()) else {
        return false;
    };
    if prev.contents_by_col[col_idx].is_empty() {
        return false;
    }
    let gap = (prev.bottom_y - curr.top_y).max(0.0);
    let max_gap = prev.font_size.max(curr.font_size).max(6.0) * 1.15;
    if gap > max_gap {
        return false;
    }
    let txt = collect_bucket_plain_text(&curr.contents_by_col[col_idx]);
    let trimmed = txt.trim();
    if trimmed.is_empty() || is_numeric_value(trimmed) {
        return false;
    }
    let prev_txt = collect_bucket_plain_text(&prev.contents_by_col[col_idx]);
    let prev_trim = prev_txt.trim_end();
    let has_cjk = trimmed
        .chars()
        .chain(prev_trim.chars())
        .any(|c| (0x4E00..=0x9FFF).contains(&(c as u32)));
    trimmed.chars().next().is_some_and(char::is_lowercase)
        || prev_trim.ends_with(['-', ',', '('])
        || (!has_cjk && !curr.has_numeric && prev_trim.split_whitespace().count() >= 4)
}

fn merge_coarse_script_sub_bands(bands: &mut Vec<CoarseSubBand>) {
    if bands.len() < 2 {
        return;
    }
    let mut i = 0usize;
    while i < bands.len() {
        let down = i + 1 < bands.len() && is_coarse_script_band_for(&bands[i], &bands[i + 1], true);
        if down {
            let script = bands.remove(i);
            absorb_coarse_script_band(&mut bands[i], script);
            continue;
        }
        let up = i > 0 && is_coarse_script_band_for(&bands[i], &bands[i - 1], false);
        if up {
            let script = bands.remove(i);
            absorb_coarse_script_band(&mut bands[i - 1], script);
            continue;
        }
        i += 1;
    }
}

fn is_coarse_script_band_for(cand: &CoarseSubBand, host: &CoarseSubBand, is_above: bool) -> bool {
    if cand.occupied_cols == 0 || host.occupied_cols == 0 {
        return false;
    }
    if cand.font_size > host.font_size * 0.82 {
        return false;
    }
    let dy = if is_above {
        cand.baseline - host.baseline
    } else {
        host.baseline - cand.baseline
    };
    let max_dy = if is_above {
        host.font_size * 0.92
    } else {
        host.font_size * 0.68
    };
    if dy <= 0.0 || dy > max_dy {
        return false;
    }
    cand.contents_by_col.iter().enumerate().all(|(c, items)| {
        if items.is_empty() {
            return true;
        }
        let txt = collect_bucket_plain_text(items);
        let non_ws = txt.chars().filter(|&ch| !is_pdf_whitespace(ch)).count();
        non_ws <= 6 && !host.contents_by_col[c].is_empty()
    })
}

fn absorb_coarse_script_band(host: &mut CoarseSubBand, script: CoarseSubBand) {
    host.top_y = host.top_y.max(script.top_y);
    host.bottom_y = host.bottom_y.min(script.bottom_y);
    host.has_numeric |= script.has_numeric;
    for (c, items) in script.contents_by_col.into_iter().enumerate() {
        if items.is_empty() {
            continue;
        }
        if host.contents_by_col[c].is_empty() {
            host.occupied_cols += 1;
        }
        host.contents_by_col[c].extend(items);
    }
}

fn push_line_to_coarse_band(band: &mut CoarseSubBand, col: usize, text_line: TextLine) {
    let was_empty = band.contents_by_col[col].is_empty();
    let trimmed = text_line.text();
    let t = trimmed.trim();
    if is_numeric_value(t) || super::cluster::looks_numeric_or_quantity_cell(t) {
        band.has_numeric = true;
    }
    let n = band.line_count as f32;
    band.baseline = (band.baseline * n + text_line.baseline.0) / (n + 1.0);
    band.font_size = (band.font_size * n + text_line.font_size.0.max(1.0)) / (n + 1.0);
    band.top_y = band.top_y.max(text_line.bbox.top.0);
    band.bottom_y = band.bottom_y.min(text_line.bbox.bottom.0);
    band.line_count += 1;
    if was_empty {
        band.occupied_cols += 1;
    }
    band.contents_by_col[col].push(TableInputItem::TextLine(text_line));
}

fn attach_non_text_to_coarse_bands(
    bands: &mut [CoarseSubBand],
    col_non_text: Vec<Vec<TableInputItem>>,
) {
    if bands.is_empty() {
        return;
    }
    for (col, items) in col_non_text.into_iter().enumerate() {
        for item in items {
            let cy = item.bbox().center().1.0;
            if let Some((idx, _)) = bands.iter().enumerate().min_by(|(_, a), (_, b)| {
                (a.baseline - cy).abs().total_cmp(&(b.baseline - cy).abs())
            }) {
                bands[idx].contents_by_col[col].push(item);
            }
        }
    }
}

fn coarse_sub_bands_are_records(
    row_idx: usize,
    bands: &[CoarseSubBand],
    col_counts: &[usize],
) -> bool {
    if bands.len() == 2 {
        return two_sub_bands_are_distinct_records(row_idx, bands);
    }
    if bands.len() < 3
        || is_centered_sandwich_sub_bands(bands)
        || sub_bands_look_like_multiline_wrap(bands)
    {
        return false;
    }
    let multi_col = bands.iter().filter(|b| b.occupied_cols >= 2).count();
    if multi_col < 3 || multi_col * 10 < bands.len() * 6 {
        return false;
    }
    let numeric_multi = bands
        .iter()
        .filter(|b| b.occupied_cols >= 2 && b.has_numeric)
        .count();
    if numeric_multi * 2 >= multi_col {
        return true;
    }
    if bands
        .windows(2)
        .all(|w| w[0].baseline - w[1].baseline <= w[0].font_size.max(w[1].font_size) * 1.6)
        && !bands_look_like_compact_short_records(row_idx, bands)
        && !bands_look_like_key_value_records(row_idx, bands)
    {
        return false;
    }
    let non_empty_cols = col_counts.iter().filter(|&&n| n > 0).count();
    let aligned_cols = col_counts
        .iter()
        .filter(|&&n| n * 10 >= bands.len() * 7)
        .count();
    row_idx > 0
        && bands.len() >= 3
        && non_empty_cols >= 2
        && aligned_cols * 10 >= non_empty_cols * 7
        && !bands_look_like_hyphenated_header(bands)
        && !bands_look_like_wrapped_prose(bands)
}

fn is_centered_sandwich_sub_bands(bands: &[CoarseSubBand]) -> bool {
    if bands.len() != 3 {
        return false;
    }
    let col_count = bands[0].contents_by_col.len();
    let mid_disjoint = (0..col_count).all(|c| {
        bands[1].contents_by_col[c].is_empty()
            || (bands[0].contents_by_col[c].is_empty() && bands[2].contents_by_col[c].is_empty())
    });
    let top_bot_shared = (0..col_count).any(|c| {
        !bands[0].contents_by_col[c].is_empty() && !bands[2].contents_by_col[c].is_empty()
    });
    mid_disjoint && top_bot_shared
}

fn sub_bands_look_like_multiline_wrap(bands: &[CoarseSubBand]) -> bool {
    let cont_rows = bands
        .iter()
        .skip(1)
        .filter(|b| {
            !b.has_numeric
                && b.contents_by_col.first().is_some_and(Vec::is_empty)
                && b.contents_by_col.iter().skip(1).any(|bucket| {
                    let txt = collect_bucket_plain_text(bucket);
                    txt.trim()
                        .chars()
                        .next()
                        .is_some_and(|c| c.is_ascii_lowercase() || matches!(c, '•' | '·'))
                })
        })
        .count();
    cont_rows >= 2 && cont_rows * 2 >= bands.len().saturating_sub(1)
}

fn bands_look_like_key_value_records(row_idx: usize, bands: &[CoarseSubBand]) -> bool {
    if row_idx == 0 || bands.len() < 3 {
        return false;
    }
    let mut keyed = 0usize;
    for band in bands {
        if band.occupied_cols < 2 || band.contents_by_col[0].is_empty() {
            continue;
        }
        let key_txt = collect_bucket_plain_text(&band.contents_by_col[0]);
        let key = key_txt.trim();
        let has_long_prose_val = band.contents_by_col.iter().skip(1).any(|bucket| {
            let v = collect_bucket_plain_text(bucket);
            let vt = v.trim();
            vt.contains('。') || vt.chars().count() > 55
        });
        if has_long_prose_val {
            return false;
        }
        let key_ok = !key.is_empty()
            && key.chars().count() <= 28
            && !key.ends_with(['.', ',', ';', '-'])
            && key.split_whitespace().count() <= 5;
        if key_ok {
            keyed += 1;
        }
    }
    keyed >= 3 && keyed * 10 >= bands.len() * 8
}

fn two_sub_bands_are_distinct_records(row_idx: usize, bands: &[CoarseSubBand]) -> bool {
    if row_idx == 0 || bands.len() != 2 {
        return false;
    }
    if bands[0].occupied_cols < 2 || bands[1].occupied_cols < 2 {
        return false;
    }
    if !bands[0].has_numeric || !bands[1].has_numeric {
        return false;
    }
    !bands_look_like_hyphenated_header(bands) && !bands_look_like_wrapped_prose(bands)
}

fn bands_look_like_compact_short_records(row_idx: usize, bands: &[CoarseSubBand]) -> bool {
    if row_idx == 0 || bands.len() < 3 {
        return false;
    }
    let mut cell_count = 0usize;
    let mut short_cells = 0usize;
    for band in bands {
        for col_items in &band.contents_by_col {
            if col_items.is_empty() {
                continue;
            }
            let text = collect_bucket_plain_text(col_items);
            let trimmed = text.trim();
            if trimmed.is_empty() {
                continue;
            }
            cell_count += 1;
            if trimmed.chars().count() <= 32 && !trimmed.ends_with(['.', ';', ',']) {
                short_cells += 1;
            }
        }
    }
    cell_count >= 6 && short_cells * 10 >= cell_count * 8
}

fn bands_look_like_wrapped_prose(bands: &[CoarseSubBand]) -> bool {
    for pair in bands.windows(2) {
        let mut continuations = 0usize;
        let mut shared_cols = 0usize;
        for (upper, lower) in pair[0].contents_by_col.iter().zip(&pair[1].contents_by_col) {
            if upper.is_empty() || lower.is_empty() {
                continue;
            }
            let u_txt = collect_bucket_plain_text(upper);
            let l_txt = collect_bucket_plain_text(lower);
            let ut = u_txt.trim();
            let lt = l_txt.trim();
            if ut.is_empty() || lt.is_empty() {
                continue;
            }
            shared_cols += 1;
            let starts_lower = lt.chars().next().is_some_and(char::is_lowercase);
            let ends_cont = ut.ends_with(['-', ','])
                || ut.split_whitespace().last().is_some_and(|w| {
                    matches!(
                        w.to_ascii_lowercase().as_str(),
                        "the" | "of" | "and" | "in" | "to" | "for" | "with" | "a" | "an" | "or"
                    )
                });
            if ends_cont || (starts_lower && ut.split_whitespace().count() >= 4) {
                continuations += 1;
            }
        }
        if shared_cols > 0 && continuations >= 1 && continuations * 2 >= shared_cols {
            return true;
        }
    }
    false
}

fn collect_bucket_plain_text(items: &[TableInputItem]) -> String {
    let mut out = String::new();
    for item in items {
        let s = match item {
            TableInputItem::TextLine(l) => l.text(),
            TableInputItem::Span(s) => s.text.clone(),
            _ => continue,
        };
        let t = s.trim();
        if !t.is_empty() {
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(t);
        }
    }
    out
}

fn bands_look_like_hyphenated_header(bands: &[CoarseSubBand]) -> bool {
    let hyphen_lines: usize = bands
        .iter()
        .flat_map(|b| b.contents_by_col.iter().flatten())
        .filter(|item| match item {
            TableInputItem::TextLine(l) => l.text().trim_end().ends_with('-'),
            _ => false,
        })
        .count();
    hyphen_lines >= 2
}

fn rebuild_table_with_split_groups(
    original: &Table,
    orig_buckets: &[Vec<TableInputItem>],
    groups: Vec<RowGroupSplit>,
) -> Option<(Table, Vec<Vec<TableInputItem>>)> {
    let col_count = original.col_count();
    let total_rows: usize = groups
        .iter()
        .map(|g| g.bands.as_ref().map_or(g.orig_end - g.orig_start, Vec::len))
        .sum();
    let (y_coords, y_widths) = build_split_group_y_coords(original, &groups)?;
    let mut cells: Vec<TableCell> = Vec::with_capacity(total_rows * col_count);
    let mut buckets: Vec<Vec<TableInputItem>> = Vec::with_capacity(total_rows * col_count);
    let mut grid: Vec<Vec<Option<CellId>>> = vec![vec![None; col_count]; total_rows];

    let mut new_r = 0usize;
    for group in groups {
        match group.bands {
            None => {
                for orig_r in group.orig_start..group.orig_end {
                    copy_unsplit_coarse_row(
                        original,
                        orig_buckets,
                        orig_r,
                        new_r,
                        &y_coords,
                        &y_widths,
                        &mut cells,
                        &mut buckets,
                        &mut grid,
                    );
                    new_r += 1;
                }
            }
            Some(bands) => {
                let count = bands.len();
                emit_split_coarse_row(
                    original,
                    new_r,
                    bands,
                    &y_coords,
                    &y_widths,
                    &mut cells,
                    &mut buckets,
                    &mut grid,
                );
                new_r += count;
            }
        }
    }
    let rows = build_rows_from_grid(original, &y_coords, &y_widths, &grid)?;
    let rebuilt = clone_table_shell_with_rows(original, y_coords, y_widths, rows, cells);
    Some((rebuilt, buckets))
}

fn clone_table_shell_with_rows(
    original: &Table,
    y_coords: Vec<f32>,
    y_widths: Vec<f32>,
    rows: Vec<TableRow>,
    cells: Vec<TableCell>,
) -> Table {
    Table {
        id: original.id,
        page: original.page,
        end_page: original.end_page,
        bbox: original.bbox,
        col_count: original.col_count(),
        x_coords: original.x_coords.clone(),
        x_widths: original.x_widths.clone(),
        y_coords,
        y_widths,
        page_segments: Vec::new(),
        rows,
        cells,
        is_borderless: original.is_borderless,
        is_text_block: false,
        level: original.level,
        previous_table_id: original.previous_table_id,
        next_table_id: original.next_table_id,
    }
}

fn build_split_group_y_coords(
    original: &Table,
    groups: &[RowGroupSplit],
) -> Option<(Vec<f32>, Vec<f32>)> {
    if original.y_coords.len() != original.row_count() + 1 {
        return None;
    }
    let mut ys = vec![original.y_coords[0]];
    let mut yw = vec![original.y_widths[0]];
    for group in groups {
        match &group.bands {
            None => {
                for r in group.orig_start..group.orig_end {
                    ys.push(original.y_coords[r + 1]);
                    yw.push(original.y_widths[r + 1]);
                }
            }
            Some(bands) => {
                let upper = original.y_coords[group.orig_start];
                let lower = original.y_coords[group.orig_end];
                let mut prev = upper;
                for i in 0..bands.len().saturating_sub(1) {
                    let raw_mid = 0.5 * (bands[i].bottom_y + bands[i + 1].top_y);
                    let base_mid = 0.5 * (bands[i].baseline + bands[i + 1].baseline);
                    let candidate = if raw_mid < prev - 0.05 && raw_mid > lower + 0.05 {
                        raw_mid
                    } else {
                        base_mid
                    };
                    let clamped = candidate.clamp(lower + 0.05, (prev - 0.05).max(lower + 0.05));
                    ys.push(clamped);
                    yw.push(0.0);
                    prev = clamped;
                }
                ys.push(lower);
                yw.push(original.y_widths[group.orig_end]);
            }
        }
    }
    Some((ys, yw))
}

#[allow(clippy::too_many_arguments)]
fn copy_unsplit_coarse_row(
    original: &Table,
    orig_buckets: &[Vec<TableInputItem>],
    orig_r: usize,
    new_r: usize,
    y_coords: &[f32],
    y_widths: &[f32],
    cells: &mut Vec<TableCell>,
    buckets: &mut Vec<Vec<TableInputItem>>,
    grid: &mut [Vec<Option<CellId>>],
) {
    let row = &original.rows[orig_r];
    for c in 0..original.col_count() {
        let old_cid = row.cell_ids[c];
        let old_cell = &original.cells[old_cid.index()];
        if old_cell.row != orig_r || old_cell.col != c {
            continue;
        }
        let cid = CellId::new(cells.len());
        let top = y_coords[new_r] + 0.5 * y_widths[new_r];
        let bottom =
            y_coords[new_r + old_cell.row_span] - 0.5 * y_widths[new_r + old_cell.row_span];
        let bbox = BBox::new(
            original.col_left(c),
            bottom,
            original.col_right(c + old_cell.col_span - 1),
            top,
        );
        let mut cell = TableCell::new(
            original.page,
            new_r,
            c,
            old_cell.row_span,
            old_cell.col_span,
            bbox,
        );
        cell.kind = old_cell.kind;
        cells.push(cell);
        buckets.push(
            orig_buckets
                .get(old_cid.index())
                .cloned()
                .unwrap_or_default(),
        );
        for grid_row in grid.iter_mut().skip(new_r).take(old_cell.row_span) {
            for slot in grid_row.iter_mut().skip(c).take(old_cell.col_span) {
                *slot = Some(cid);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_split_coarse_row(
    original: &Table,
    start_row: usize,
    bands: Vec<CoarseSubBand>,
    y_coords: &[f32],
    y_widths: &[f32],
    cells: &mut Vec<TableCell>,
    buckets: &mut Vec<Vec<TableInputItem>>,
    grid: &mut [Vec<Option<CellId>>],
) {
    for (offset, band) in bands.into_iter().enumerate() {
        let r = start_row + offset;
        let top = y_coords[r] + 0.5 * y_widths[r];
        let bottom = y_coords[r + 1] - 0.5 * y_widths[r + 1];
        for (c, col_items) in band.contents_by_col.into_iter().enumerate() {
            let cid = CellId::new(cells.len());
            let bbox = BBox::new(original.col_left(c), bottom, original.col_right(c), top);
            cells.push(TableCell::new(original.page, r, c, 1, 1, bbox));
            buckets.push(col_items);
            grid[r][c] = Some(cid);
        }
    }
}

fn build_rows_from_grid(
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

fn is_replacement_quality_better(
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

pub fn detect_header_rows(table: &mut Table, double_rule_ys: &[f32], rects: &[FilledRect]) {
    let row_count = table.row_count();
    if row_count == 0 {
        return;
    }
    if row_count == 1 {
        apply_header_range(table, 0);
        return;
    }
    let max_scan = MAX_HEADER_ROWS_SCAN.min(row_count - 1);
    let mut header_end = 0usize;

    if let Some(by_rule) = header_rows_from_double_rules(table, double_rule_ys, max_scan) {
        header_end = header_end.max(by_rule);
    }
    if let Some(by_shade) = header_rows_from_shading(table, rects, max_scan) {
        header_end = header_end.max(by_shade);
    }
    if let Some(by_bold) = header_rows_from_bold(table, max_scan) {
        header_end = header_end.max(by_bold);
    }
    if let Some(by_spans) = header_rows_from_spanning_structure(table, max_scan) {
        header_end = header_end.max(by_spans);
    }
    if header_end == 0
        && let Some(by_contrast) = header_rows_from_type_contrast(table)
    {
        header_end = by_contrast;
    }
    if header_end > 0 {
        header_end = expand_header_for_spans(table, header_end, max_scan);
        header_end = close_spanning_header_boundary(table, header_end);
    }
    if header_end >= row_count {
        header_end = 0;
    }
    apply_header_range(table, header_end);
}

fn header_rows_from_spanning_structure(table: &Table, max_scan: usize) -> Option<usize> {
    let row0_has_group_colspan = table
        .cells
        .iter()
        .any(|cell| cell.row == 0 && cell.col_span > 1 && cell.col_span < table.col_count);
    let row0_has_rowspan = table
        .cells
        .iter()
        .any(|cell| cell.row == 0 && cell.row_span > 1 && cell.row_span < table.row_count());
    if !row0_has_group_colspan && !row0_has_rowspan {
        return None;
    }
    if !row_looks_like_subheader(table, 0) {
        return None;
    }
    let end = expand_header_for_spans(table, 1, max_scan);
    (end > 0 && end < table.row_count()).then_some(end)
}

fn header_rows_from_type_contrast(table: &Table) -> Option<usize> {
    if table.row_count() < 2 || !row_has_non_numeric_labels(table, 0) {
        return None;
    }
    let body_rows = table.row_count() - 1;
    let numeric_body_rows = (1..table.row_count())
        .filter(|&r| row_has_numeric_cell(table, r))
        .count();
    (numeric_body_rows * 2 >= body_rows && numeric_body_rows > 0).then_some(1)
}

fn header_rows_from_double_rules(
    table: &Table,
    double_rule_ys: &[f32],
    max_scan: usize,
) -> Option<usize> {
    let mut found: Option<usize> = None;
    for &dy in double_rule_ys {
        for r in 1..=max_scan {
            if let Some(&y_coord) = table.y_coords.get(r)
                && (y_coord - dy).abs() <= DOUBLE_RULE_Y_TOL
            {
                let has_numeric_before = (1..r).any(|prev_r| row_has_numeric_cell(table, prev_r));
                if !has_numeric_before {
                    found = Some(found.map_or(r, |prev| prev.min(r)));
                }
            }
        }
    }
    found
}

fn expand_header_for_spans(table: &Table, mut header_end: usize, max_scan: usize) -> usize {
    header_end = close_spanning_header_boundary(table, header_end);
    let row0_has_group_colspan = table
        .cells
        .iter()
        .any(|cell| cell.row == 0 && cell.col_span > 1 && cell.col_span < table.col_count);
    let row0_is_banner_span = table
        .cells
        .iter()
        .any(|cell| cell.row == 0 && cell.col_span == table.col_count);
    if (row0_has_group_colspan || row0_is_banner_span)
        && header_end < 2
        && max_scan >= 2
        && row_looks_like_subheader(table, 1)
        && (row_is_predominantly_bold(table, 1)
            || (2..table.row_count()).any(|r| row_has_numeric_cell(table, r)))
    {
        header_end = 2;
        header_end = close_spanning_header_boundary(table, header_end);
    }
    header_end
}

fn close_spanning_header_boundary(table: &Table, mut header_end: usize) -> usize {
    loop {
        let mut next_end = header_end;
        for cell in &table.cells {
            if cell.row < header_end && cell.row + cell.row_span > next_end {
                next_end = cell.row + cell.row_span;
            }
        }
        if next_end == header_end || next_end >= table.row_count() {
            return next_end;
        }
        header_end = next_end;
    }
}

fn row_looks_like_subheader(table: &Table, row_idx: usize) -> bool {
    let mut non_empty = 0usize;
    let mut numeric = 0usize;
    for cell in &table.cells {
        if cell.row != row_idx {
            continue;
        }
        let text = cell.text();
        let trimmed = text.trim();
        if trimmed.is_empty() {
            continue;
        }
        non_empty += 1;
        if is_numeric_value(trimmed) {
            numeric += 1;
        }
    }
    non_empty > 0 && numeric * 2 < non_empty
}

pub(super) fn is_numeric_value(text: &str) -> bool {
    let mut has_digit = false;
    for ch in text.chars() {
        if ch.is_ascii_digit() || ('\u{FF10}'..='\u{FF19}').contains(&ch) {
            has_digit = true;
        } else if !matches!(
            ch,
            '.' | ',' | '-' | '+' | '%' | '¥' | '$' | '€' | ' ' | '(' | ')'
        ) {
            return false;
        }
    }
    has_digit
}

fn header_rows_from_shading(table: &Table, rects: &[FilledRect], max_scan: usize) -> Option<usize> {
    if rects.is_empty() {
        return None;
    }
    let sample_rows = table.row_count().min(5);
    let colors: Vec<Option<Rgba>> = (0..sample_rows)
        .map(|r| dominant_row_fill_color(table.rows[r].bbox, rects))
        .collect();
    let header_color = colors[0]?;
    if colors.len() >= 3 && colors[1] != Some(header_color) && colors[2] == Some(header_color) {
        return None;
    }
    let mut count = 1usize;
    while count < max_scan && colors.get(count) == Some(&Some(header_color)) {
        count += 1;
    }
    let body_differs = (count..colors.len()).any(|r| colors[r] != Some(header_color));
    body_differs.then_some(count)
}

fn dominant_row_fill_color(row_bbox: BBox, rects: &[FilledRect]) -> Option<Rgba> {
    let row_area = row_bbox.area();
    if row_area <= 0.0 {
        return None;
    }
    let mut best: Option<(Rgba, f32)> = None;
    for rect in rects {
        if rect.color_uncertain
            || rect.fill_color.is_transparent()
            || is_near_white(rect.fill_color)
        {
            continue;
        }
        let cov = row_bbox.overlap_area(rect.bbox) / row_area;
        if cov >= HEADER_SHADE_MIN_COVERAGE && best.is_none_or(|(_, b)| cov > b) {
            best = Some((rect.fill_color, cov));
        }
    }
    best.map(|(color, _)| color)
}

fn header_rows_from_bold(table: &Table, max_scan: usize) -> Option<usize> {
    let flags: Vec<bool> = (0..table.row_count())
        .map(|r| row_is_predominantly_bold(table, r))
        .collect();
    if !flags[0] {
        return None;
    }
    let mut count = 1usize;
    while count < max_scan && flags[count] {
        count += 1;
    }
    let body_non_bold = flags[count..].iter().filter(|&&b| !b).count();
    let body_len = flags.len() - count;
    (body_len > 0 && body_non_bold * 2 >= body_len).then_some(count)
}

fn row_is_predominantly_bold(table: &Table, row_idx: usize) -> bool {
    let mut bold_chars = 0usize;
    let mut total_chars = 0usize;
    for cell in &table.cells {
        if cell.row == row_idx {
            count_bold_chars_in_nodes(&cell.contents, &mut bold_chars, &mut total_chars);
        }
    }
    total_chars > 0 && bold_chars * 10 >= total_chars * 7
}

fn count_bold_chars_in_nodes(nodes: &[LayoutNode], bold: &mut usize, total: &mut usize) {
    for node in nodes {
        match node {
            LayoutNode::TextLine(line) => count_bold_in_line(line, bold, total),
            LayoutNode::Paragraph(para) => {
                for line in &para.lines {
                    count_bold_in_line(line, bold, total);
                }
            }
            LayoutNode::Heading(h) => {
                for line in &h.paragraph.lines {
                    count_bold_in_line(line, bold, total);
                }
            }
            _ => {}
        }
    }
}

fn count_bold_in_line(line: &TextLine, bold: &mut usize, total: &mut usize) {
    for span in &line.spans {
        let count = span.text.chars().filter(|&c| !is_pdf_whitespace(c)).count();
        *total += count;
        if span.is_bold || span.font_weight >= 600.0 {
            *bold += count;
        }
    }
}

fn apply_header_range(table: &mut Table, header_end: usize) {
    for (r, row) in table.rows.iter_mut().enumerate() {
        row.is_header_row = r < header_end;
    }
    for cell in &mut table.cells {
        cell.kind = if cell.row < header_end {
            TableCellKind::Header
        } else {
            TableCellKind::Data
        };
    }
}

pub fn detect_special_tables(nodes: Vec<LayoutNode>, config: &LayoutConfig) -> Vec<LayoutNode> {
    let mut result = Vec::with_capacity(nodes.len());
    let mut run: Vec<TextLine> = Vec::new();
    for node in nodes {
        match node {
            LayoutNode::TextLine(line) if matches_korean_special_table_line(&line) => {
                run.push(line);
            }
            other => {
                if !run.is_empty() {
                    let lines = std::mem::take(&mut run);
                    if let Some(table) = build_korean_special_table(lines, config) {
                        result.push(LayoutNode::Table(table));
                    }
                }
                result.push(other);
            }
        }
    }
    if !run.is_empty()
        && let Some(table) = build_korean_special_table(run, config)
    {
        result.push(LayoutNode::Table(table));
    }
    result
}

fn matches_korean_special_table_line(line: &TextLine) -> bool {
    let text = line.text();
    let trimmed = text.trim_start();
    let rest = trimmed.strip_prefix('(').unwrap_or(trimmed);
    rest.starts_with("수신") || rest.starts_with("경유") || rest.starts_with("제목")
}

fn build_korean_special_table(lines: Vec<TextLine>, config: &LayoutConfig) -> Option<Table> {
    let page = lines.first()?.page;
    let row_count = lines.len();
    let mut cells = Vec::new();
    let mut empty_col = TableBordersCollection::new();
    let mut consumed = Vec::new();
    let ctx = TableProcessContext {
        page,
        rects: &[],
        links: &[],
        config,
        demote_one_cell: false,
    };
    for (r, line) in lines.into_iter().enumerate() {
        let text = line.text();
        if let Some(colon_pos) = text.find(':') {
            let char_colon = text[..colon_pos].chars().count();
            let total_chars = text.chars().count();
            let left_line =
                slice_text_line_chars(&line, 0, char_colon).unwrap_or_else(|| line.clone());
            let right_line = slice_text_line_chars(&line, char_colon + 1, total_chars)
                .unwrap_or_else(|| line.clone());
            let mut c0 = TableCell::new(page, r, 0, 1, 1, left_line.bbox);
            c0.contents = process_table_cell_content(
                vec![TableInputItem::TextLine(left_line)],
                &mut empty_col,
                &ctx,
                1,
                &mut consumed,
            );
            let mut c1 = TableCell::new(page, r, 1, 1, 1, right_line.bbox);
            c1.contents = process_table_cell_content(
                vec![TableInputItem::TextLine(right_line)],
                &mut empty_col,
                &ctx,
                1,
                &mut consumed,
            );
            cells.push(c0);
            cells.push(c1);
        } else {
            let mut merged = TableCell::new(page, r, 0, 1, 2, line.bbox);
            merged.contents = process_table_cell_content(
                vec![TableInputItem::TextLine(line)],
                &mut empty_col,
                &ctx,
                1,
                &mut consumed,
            );
            cells.push(merged);
        }
    }
    Table::from_cells(page, row_count, 2, cells)
}

fn slice_text_line_chars(line: &TextLine, start: usize, end: usize) -> Option<TextLine> {
    if start >= end {
        return None;
    }
    let mut offset = 0usize;
    let mut spans = Vec::new();
    for span in &line.spans {
        let len = span.char_len();
        let seg_start = start.saturating_sub(offset).min(len);
        let seg_end = end.saturating_sub(offset).min(len);
        if seg_start < seg_end
            && let Some(part) = span.slice_chars(seg_start, seg_end)
            && let Some(trimmed) = part.trimmed()
        {
            spans.push(trimmed);
        }
        offset += len;
    }
    TextLine::from_spans(line.page, spans)
}

pub fn check_neighbor_tables(pages: &mut [Vec<LayoutNode>]) {
    check_neighbor_tables_with_page_boxes(pages, &[]);
}

pub fn check_neighbor_tables_with_page_boxes(
    pages: &mut [Vec<LayoutNode>],
    page_boxes: &[Option<BBox>],
) {
    clear_table_neighbor_links(pages);
    let mut prev_pos: Option<(usize, usize)> = None;
    let mut saw_continuation_marker = false;
    for page_idx in 0..pages.len() {
        for node_idx in 0..pages[page_idx].len() {
            match &pages[page_idx][node_idx] {
                LayoutNode::Table(curr) if !curr.is_text_block() => {
                    if let Some((pp, pi)) = prev_pos
                        && pp < page_idx
                        && let LayoutNode::Table(prev) = &pages[pp][pi]
                    {
                        let prev_box = page_boxes.get(pp).copied().flatten();
                        let curr_box = page_boxes.get(page_idx).copied().flatten();
                        if is_continuation_table_pair(
                            prev,
                            curr,
                            prev_box,
                            curr_box,
                            saw_continuation_marker,
                        ) {
                            let prev_id = prev.id;
                            let curr_id = curr.id;
                            if let LayoutNode::Table(prev_mut) = &mut pages[pp][pi] {
                                prev_mut.next_table_id = curr_id;
                            }
                            if let LayoutNode::Table(curr_mut) = &mut pages[page_idx][node_idx] {
                                curr_mut.previous_table_id = prev_id;
                            }
                        }
                    }
                    prev_pos = Some((page_idx, node_idx));
                    saw_continuation_marker = false;
                }
                LayoutNode::HeaderFooter(_) | LayoutNode::LineArt(_) | LayoutNode::Figure(_) => {}
                other if is_continuation_table_marker(other) => {
                    saw_continuation_marker = true;
                }
                _ => {
                    prev_pos = None;
                    saw_continuation_marker = false;
                }
            }
        }
    }
}

fn clear_table_neighbor_links(pages: &mut [Vec<LayoutNode>]) {
    for page in pages.iter_mut() {
        for node in page.iter_mut() {
            if let LayoutNode::Table(table) = node {
                table.previous_table_id = None;
                table.next_table_id = None;
            }
        }
    }
}

fn is_continuation_table_pair(
    prev: &Table,
    curr: &Table,
    prev_page_box: Option<BBox>,
    curr_page_box: Option<BBox>,
    has_marker: bool,
) -> bool {
    if curr.page.zero_based() != prev.end_page.zero_based().saturating_add(1) {
        return false;
    }
    if !tables_match_column_geometry(prev, curr) {
        return false;
    }
    if !table_has_any_text(prev) && !table_has_any_text(curr) {
        return has_marker || curr.bbox.top.0 >= prev.bbox.bottom.0 - 1.0;
    }
    let prev_is_header = table_first_row_is_schema_header(prev);
    let curr_is_header = table_first_row_is_schema_header(curr);
    let first_rows_match = rows_match_header_block(prev, 0, curr, 0, 1);
    let has_repeated_header = first_rows_match && (prev_is_header || curr_is_header);
    let pos_ok = is_cross_page_continuation_position(prev, curr, prev_page_box, curr_page_box);
    if curr_is_header
        && !first_rows_match
        && !(pos_ok && is_likely_continuation_first_row(prev, curr))
    {
        return false;
    }
    if has_marker {
        return true;
    }
    if has_repeated_header {
        if prev_page_box.is_some() && curr_page_box.is_some() {
            return pos_ok;
        }
        return pos_ok || curr.bbox.top.0 >= prev.bbox.top.0 - 1.0;
    }
    pos_ok
}

fn is_likely_continuation_first_row(prev: &Table, curr: &Table) -> bool {
    if curr.row_count() == 0 || prev.row_count() < 2 {
        return false;
    }
    let first_col_empty = curr
        .cell_at(0, 0)
        .is_some_and(|cell| cell.text().trim().is_empty());
    let row_has_text = (0..curr.col_count()).any(|col| {
        curr.cell_at(0, col)
            .is_some_and(|cell| !cell.text().trim().is_empty())
    });
    if first_col_empty && row_has_text {
        return true;
    }
    if row_has_numeric_cell(curr, 0) && !row_has_numeric_cell(prev, 0) {
        return true;
    }
    if curr.rows.first().is_some_and(|row| row.is_header_row) {
        return false;
    }
    (0..curr.col_count()).any(|col| {
        curr.cell_at(0, col).is_some_and(|cell| {
            let text = cell.text();
            is_continuation_data_token(text.trim())
        })
    })
}

fn is_continuation_data_token(text: &str) -> bool {
    if text.is_empty() {
        return false;
    }
    let lower = text.to_ascii_lowercase();
    lower.starts_with("0x")
        || is_numeric_value(text)
        || matches!(text, "√" | "✓" | "×" | "✔")
        || text.chars().any(|c| c.is_ascii_digit())
            && (text.contains('*') || text.contains('×') || text.contains('.'))
}

fn table_has_any_text(table: &Table) -> bool {
    table
        .cells
        .iter()
        .any(|cell| !normalize_cell_text(&cell.text()).is_empty())
}

fn table_first_row_is_schema_header(table: &Table) -> bool {
    let Some(first_row) = table.rows.first() else {
        return false;
    };
    if first_row.is_header_row {
        return true;
    }
    if table.row_count() < 2 {
        return false;
    }
    row_has_non_numeric_labels(table, 0) && row_has_numeric_cell(table, 1)
}

fn row_has_non_numeric_labels(table: &Table, row_idx: usize) -> bool {
    let mut non_empty = 0usize;
    for cell in &table.cells {
        if cell.row != row_idx {
            continue;
        }
        let text = cell.text();
        let trimmed = text.trim();
        if trimmed.is_empty() {
            continue;
        }
        if is_numeric_value(trimmed) || trimmed.chars().count() > 40 {
            return false;
        }
        non_empty += 1;
    }
    non_empty >= 2
}

fn row_has_numeric_cell(table: &Table, row_idx: usize) -> bool {
    table.cells.iter().any(|cell| {
        if cell.row != row_idx {
            return false;
        }
        let text = cell.text();
        let trimmed = text.trim();
        !trimmed.is_empty() && is_numeric_value(trimmed)
    })
}

fn is_cross_page_continuation_position(
    prev: &Table,
    curr: &Table,
    prev_page_box: Option<BBox>,
    curr_page_box: Option<BBox>,
) -> bool {
    if let (Some(pb), Some(cb)) = (prev_page_box, curr_page_box) {
        let prev_lower = prev.bbox.bottom.0 < pb.bottom.0 + pb.height().0 * 0.55;
        let curr_upper = curr.bbox.top.0 > cb.bottom.0 + cb.height().0 * 0.45;
        return prev_lower && curr_upper;
    }
    curr.bbox.top.0 > prev.bbox.top.0 + 10.0 || prev.bbox.bottom.0 < 350.0
}

fn tables_match_column_geometry(prev: &Table, curr: &Table) -> bool {
    if prev.col_count() == 0 || prev.col_count() != curr.col_count() {
        return false;
    }
    let prev_w = prev.bbox.width().0;
    let total_tol = NEIGHBOUR_TABLE_WIDTH_EPS.max(prev_w * NEIGHBOUR_TABLE_WIDTH_RATIO);
    if (prev_w - curr.bbox.width().0).abs() > total_tol {
        return false;
    }
    let col_x_tol = NEIGHBOUR_TABLE_COL_X_EPS.max(prev_w * NEIGHBOUR_TABLE_WIDTH_RATIO);
    if prev.x_coords.len() == prev.col_count() + 1 && curr.x_coords.len() == curr.col_count() + 1 {
        let base1 = prev.x_coords[0];
        let base2 = curr.x_coords[0];
        for col in 0..prev.col_count() {
            let w1 = prev.x_coords[col + 1] - prev.x_coords[col];
            let w2 = curr.x_coords[col + 1] - curr.x_coords[col];
            let col_w_tol = NEIGHBOUR_TABLE_COL_W_EPS.max(w1.min(w2) * NEIGHBOUR_TABLE_COL_W_RATIO);
            if (w1 - w2).abs() > col_w_tol {
                return false;
            }
            let rel1 = prev.x_coords[col] - base1;
            let rel2 = curr.x_coords[col] - base2;
            if (rel1 - rel2).abs() > col_x_tol {
                return false;
            }
        }
        return true;
    }
    for col in 0..prev.col_count() {
        let (Some(c1), Some(c2)) = (prev.cell_at(0, col), curr.cell_at(0, col)) else {
            return false;
        };
        let w1 = c1.bbox.width().0;
        let w2 = c2.bbox.width().0;
        let col_w_tol = NEIGHBOUR_TABLE_COL_W_EPS.max(w1.min(w2) * NEIGHBOUR_TABLE_COL_W_RATIO);
        if (w1 - w2).abs() > col_w_tol {
            return false;
        }
    }
    true
}

fn is_continuation_table_marker(node: &LayoutNode) -> bool {
    let text = match node {
        LayoutNode::Paragraph(p) => p.text(),
        LayoutNode::TextLine(l) => l.text(),
        LayoutNode::Caption(c) => c.paragraph.text(),
        LayoutNode::Heading(h) => h.paragraph.text(),
        _ => return false,
    };
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.chars().count() > 40 {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    trimmed.starts_with("续表")
        || trimmed.starts_with("接上表")
        || trimmed.contains("（续）")
        || trimmed.contains("(续)")
        || lower.contains("(continued)")
        || lower.contains("(cont.)")
        || lower == "continued"
}

pub fn merge_neighbor_tables(pages: &mut [Vec<LayoutNode>]) {
    let mut head_locations: HashMap<NodeId, (usize, usize, NodeId)> = HashMap::new();
    let mut to_remove: Vec<Vec<usize>> = vec![Vec::new(); pages.len()];
    for page_idx in 0..pages.len() {
        for node_idx in 0..pages[page_idx].len() {
            let info = match &pages[page_idx][node_idx] {
                LayoutNode::Table(t) if !t.is_text_block() => {
                    Some((t.id, t.previous_table_id, t.page))
                }
                _ => None,
            };
            let Some((curr_id, prev_id, curr_page)) = info else {
                continue;
            };
            if let Some(pid) = prev_id
                && let Some(&(head_page, head_idx, head_id)) = head_locations.get(&pid)
                && head_page < page_idx
                && is_valid_merge_head(&pages[head_page], head_idx, head_id, curr_page)
            {
                let LayoutNode::Table(curr_table) =
                    std::mem::replace(&mut pages[page_idx][node_idx], dummy_empty_node(curr_page))
                else {
                    unreachable!();
                };
                if let LayoutNode::Table(head_table) = &mut pages[head_page][head_idx] {
                    append_continuation_table(head_table, curr_table);
                }
                if let Some(cid) = curr_id {
                    head_locations.insert(cid, (head_page, head_idx, head_id));
                }
                to_remove[page_idx].push(node_idx);
            } else if let Some(cid) = curr_id {
                head_locations.insert(cid, (page_idx, node_idx, cid));
            }
        }
    }
    for (page_nodes, indices) in pages.iter_mut().zip(to_remove) {
        for idx in indices.into_iter().rev() {
            page_nodes.remove(idx);
        }
    }
}

fn is_valid_merge_head(
    page_nodes: &[LayoutNode],
    head_idx: usize,
    head_id: NodeId,
    curr_page: PageIndex,
) -> bool {
    matches!(
        page_nodes.get(head_idx),
        Some(LayoutNode::Table(head))
            if head.id == Some(head_id) && head.end_page < curr_page
    )
}

fn dummy_empty_node(page: PageIndex) -> LayoutNode {
    LayoutNode::LineArt(LineArtNode {
        id: None,
        page,
        bbox: BBox::default(),
        rules: Vec::new(),
    })
}

fn append_continuation_table(head: &mut Table, mut curr: Table) {
    ensure_table_coords(head);
    ensure_table_coords(&mut curr);
    if head.page_segments.is_empty() {
        head.page_segments.push(head.to_single_page_segment());
    }
    let mut skip_rows = repeated_header_prefix_rows(head, &curr);
    if skip_rows == 0 && try_merge_split_first_row(head, &mut curr) {
        skip_rows = 1;
    }
    let body_has_row_headers = head_body_has_row_headers(head);
    let row_offset = head.row_count();
    let curr_segments = extract_kept_segments(&curr, skip_rows, row_offset);
    let mut old_to_new_cell: HashMap<usize, CellId> = HashMap::new();

    for (old_idx, mut cell) in curr.cells.into_iter().enumerate() {
        if cell.row < skip_rows {
            continue;
        }
        cell.row = cell.row - skip_rows + row_offset;
        cell.kind = if body_has_row_headers && cell.col == 0 && cell.is_header() {
            TableCellKind::Header
        } else {
            TableCellKind::Data
        };
        let new_id = CellId::new(head.cells.len());
        head.cells.push(cell);
        old_to_new_cell.insert(old_idx, new_id);
    }
    let mut appended_rows = 0usize;
    for mut row in curr.rows.into_iter().skip(skip_rows) {
        row.row_index = row.row_index - skip_rows + row_offset;
        row.is_header_row = false;
        row.cell_ids = row
            .cell_ids
            .into_iter()
            .filter_map(|cid| old_to_new_cell.get(&cid.index()).copied())
            .collect();
        if row.cell_ids.len() == head.col_count {
            head.rows.push(row);
            appended_rows += 1;
        }
    }
    if appended_rows > 0 {
        extend_head_geometry_with_segments(head, curr_segments);
    }
    head.end_page = curr.end_page;
    head.next_table_id = curr.next_table_id;
}

fn ensure_table_coords(table: &mut Table) {
    if table.x_coords.len() != table.col_count + 1
        || table.x_widths.len() != table.x_coords.len()
        || table.y_coords.len() != table.rows.len() + 1
        || table.y_widths.len() != table.y_coords.len()
    {
        table.recalculate_coords_from_cells();
    }
}

fn try_merge_split_first_row(head: &mut Table, curr: &mut Table) -> bool {
    if !can_merge_split_first_row(head, curr) {
        return false;
    }
    let last_row = head.row_count() - 1;
    let col_count = head.col_count();
    for col in 0..col_count {
        let Some(curr_cell_id) = curr.rows[0].cell_ids.get(col).copied() else {
            continue;
        };
        let curr_contents = std::mem::take(&mut curr.cells[curr_cell_id.index()].contents);
        if curr_contents.is_empty() {
            continue;
        }
        let Some(head_cell_id) = head.rows[last_row].cell_ids.get(col).copied() else {
            continue;
        };
        append_cell_contents(
            &mut head.cells[head_cell_id.index()].contents,
            curr_contents,
        );
    }
    true
}

fn can_merge_split_first_row(head: &Table, curr: &Table) -> bool {
    let col_count = head.col_count();
    if col_count < 3 || head.row_count() == 0 || curr.row_count() == 0 {
        return false;
    }
    let last_row = head.row_count() - 1;
    if head.rows[last_row].is_header_row {
        return false;
    }
    let Some(first_col_cell) = curr.cell_at(0, 0) else {
        return false;
    };
    if !first_col_cell.text().trim().is_empty() {
        return false;
    }
    let mut non_empty_cols = 0usize;
    let mut has_prose_continuation = false;
    for col in 0..col_count {
        let Some(c_cell) = curr.cell_at(0, col) else {
            return false;
        };
        if c_cell.row != 0 || c_cell.row_span > 1 || c_cell.col_span > 1 {
            return false;
        }
        let c_text = c_cell.text();
        let c_trimmed = c_text.trim();
        if c_trimmed.is_empty() {
            continue;
        }
        non_empty_cols += 1;
        if is_atomic_row_marker(c_trimmed) {
            return false;
        }
        let Some(h_cell) = head.cell_at(last_row, col) else {
            return false;
        };
        if h_cell.row != last_row || h_cell.row_span > 1 || h_cell.col_span > 1 {
            return false;
        }
        let h_text = h_cell.text();
        let h_trimmed = h_text.trim();
        if h_trimmed.is_empty() {
            return false;
        }
        if is_continuation_text_pair(h_trimmed, c_trimmed) {
            has_prose_continuation = true;
        }
    }
    non_empty_cols >= 1 && non_empty_cols <= col_count / 2 && has_prose_continuation
}

fn is_atomic_row_marker(text: &str) -> bool {
    matches!(text, "√" | "✓" | "✔" | "×" | "-" | "—")
        || text.eq_ignore_ascii_case("yes")
        || text.eq_ignore_ascii_case("no")
        || text.eq_ignore_ascii_case("n/a")
}

fn is_continuation_text_pair(head_text: &str, curr_text: &str) -> bool {
    if curr_text.chars().count() >= 16 {
        return true;
    }
    if curr_text
        .chars()
        .next()
        .is_some_and(|ch| ch.is_lowercase() || matches!(ch, ',' | ';' | ')' | '，' | '；' | '）'))
    {
        return true;
    }
    head_text.chars().count() >= 20 && !head_text.ends_with('.') && !head_text.ends_with('。')
}

fn append_cell_contents(target: &mut Vec<LayoutNode>, incoming: Vec<LayoutNode>) {
    let mut iter = incoming.into_iter();
    if let Some(first) = iter.next() {
        match (target.last_mut(), first) {
            (Some(LayoutNode::Paragraph(dst)), LayoutNode::Paragraph(src)) => {
                dst.bbox = dst.bbox.union(src.bbox);
                dst.lines.extend(src.lines);
            }
            (_, other) => target.push(other),
        }
    }
    target.extend(iter);
}

fn extract_kept_segments(
    curr: &Table,
    skip_rows: usize,
    row_offset: usize,
) -> Vec<TablePageSegment> {
    let source = if curr.page_segments.is_empty() {
        vec![curr.to_single_page_segment()]
    } else {
        curr.page_segments.clone()
    };
    let mut kept = Vec::new();
    let mut next_start = row_offset;
    for seg in source {
        let seg_end = seg.end_row();
        if seg_end <= skip_rows {
            continue;
        }
        let local_skip = skip_rows.saturating_sub(seg.start_row);
        let row_count = seg.row_count.saturating_sub(local_skip);
        if row_count == 0 {
            continue;
        }
        let y_coords = seg.y_coords[local_skip..=local_skip + row_count].to_vec();
        let y_widths = seg.y_widths[local_skip..=local_skip + row_count].to_vec();
        let seg_bbox = BBox::new(
            seg.bbox.left.0,
            *y_coords.last().unwrap_or(&seg.bbox.bottom.0),
            seg.bbox.right.0,
            *y_coords.first().unwrap_or(&seg.bbox.top.0),
        );
        kept.push(TablePageSegment {
            page: seg.page,
            bbox: seg_bbox,
            start_row: next_start,
            row_count,
            x_coords: seg.x_coords,
            x_widths: seg.x_widths,
            y_coords,
            y_widths,
        });
        next_start += row_count;
    }
    kept
}

fn extend_head_geometry_with_segments(head: &mut Table, segments: Vec<TablePageSegment>) {
    let mut cursor_y = *head.y_coords.last().unwrap_or(&head.bbox.bottom.0);
    for seg in segments {
        for r in 0..seg.row_count {
            let row_h = (seg.y_coords[r] - seg.y_coords[r + 1]).max(0.0);
            cursor_y -= row_h;
            head.y_coords.push(cursor_y);
            head.y_widths.push(seg.y_widths[r + 1]);
        }
        head.page_segments.push(seg);
    }
}

fn repeated_header_prefix_rows(head: &Table, curr: &Table) -> usize {
    let head_header_rows = head.rows.iter().take_while(|r| r.is_header_row).count();
    if head_header_rows == 0 {
        return 0;
    }
    if curr.row_count() > head_header_rows
        && rows_match_header_block(head, 0, curr, 0, head_header_rows)
        && !any_rowspan_crosses(curr, head_header_rows)
    {
        return head_header_rows;
    }
    if head_header_rows > 1
        && curr.row_count() > 1
        && rows_match_header_block(head, head_header_rows - 1, curr, 0, 1)
        && !any_rowspan_crosses(curr, 1)
    {
        return 1;
    }
    0
}

pub(crate) fn repeated_margin_header_rows(previous: &Table, current: &Table) -> usize {
    if current.page.zero_based() != previous.end_page.zero_based().saturating_add(1)
        || !tables_match_column_geometry(previous, current)
    {
        return 0;
    }
    let prefix = repeated_header_prefix_rows(previous, current);
    if current
        .rows
        .iter()
        .take(prefix)
        .all(|row| row.is_header_row)
    {
        prefix
    } else {
        0
    }
}

fn rows_match_header_block(
    head: &Table,
    head_start: usize,
    curr: &Table,
    curr_start: usize,
    count: usize,
) -> bool {
    if head_start + count > head.row_count() || curr_start + count > curr.row_count() {
        return false;
    }
    let mut matched_non_empty = false;
    for offset in 0..count {
        let hr = head_start + offset;
        let cr = curr_start + offset;
        for c in 0..head.col_count {
            let (Some(hc), Some(cc)) = (head.cell_at(hr, c), curr.cell_at(cr, c)) else {
                return false;
            };
            let h_origin = hc.row == hr && hc.col == c;
            let c_origin = cc.row == cr && cc.col == c;
            if h_origin != c_origin {
                return false;
            }
            if h_origin {
                if hc.col_span != cc.col_span || hc.row_span != cc.row_span {
                    return false;
                }
                let ht = normalize_cell_text(&hc.text());
                let ct = normalize_cell_text(&cc.text());
                if ht != ct {
                    return false;
                }
                if !ht.is_empty() {
                    matched_non_empty = true;
                }
            }
        }
    }
    matched_non_empty
}

fn any_rowspan_crosses(table: &Table, split_row: usize) -> bool {
    table
        .cells
        .iter()
        .any(|cell| cell.row < split_row && cell.row + cell.row_span > split_row)
}

fn head_body_has_row_headers(head: &Table) -> bool {
    let header_end = head.rows.iter().take_while(|r| r.is_header_row).count();
    let body_rows = head.row_count().saturating_sub(header_end);
    if body_rows == 0 {
        return false;
    }
    let col0_headers = (header_end..head.row_count())
        .filter(|&r| head.cell_at(r, 0).is_some_and(TableCell::is_header))
        .count();
    col0_headers * 2 >= body_rows
}

fn normalize_cell_text(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn remap_table_ids(pages: &mut [Vec<LayoutNode>], id_map: &HashMap<NodeId, NodeId>) {
    for page in pages.iter_mut() {
        remap_table_ids_in_slice(page, id_map);
    }
}

fn remap_table_ids_in_slice(nodes: &mut [LayoutNode], id_map: &HashMap<NodeId, NodeId>) {
    for node in nodes.iter_mut() {
        match node {
            LayoutNode::Table(table) => {
                table.previous_table_id = table
                    .previous_table_id
                    .and_then(|prev| id_map.get(&prev).copied());
                table.next_table_id = table
                    .next_table_id
                    .and_then(|next| id_map.get(&next).copied());
                for cell in &mut table.cells {
                    remap_table_ids_in_slice(&mut cell.contents, id_map);
                }
            }
            LayoutNode::List(list) => {
                for item in &mut list.items {
                    remap_table_ids_in_slice(&mut item.contents, id_map);
                }
            }
            LayoutNode::HeaderFooter(hf) => remap_table_ids_in_slice(&mut hf.contents, id_map),
            _ => {}
        }
    }
}
