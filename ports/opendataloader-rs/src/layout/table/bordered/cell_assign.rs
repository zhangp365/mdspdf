use super::{
    TableInputItem, TableProcessContext, header_detect::detect_header_rows,
    normalize::normalize_table_structure_with_buckets, process_table_borders_with_depth,
};
use crate::layout::{
    heading, line, list, paragraph,
    table::{
        TableBorderEntry, TableBordersCollection, find_table_cells_for_bbox,
        is_diagonal_watermark_span,
    },
};
use crate::model::{
    BBox, Bounded, CellId, ImageBox, LayoutNode, LineArtNode, Paragraph, StyledSpan, Table,
    TableCellKind, TableInlineImagePolicy, TextLine, is_pdf_whitespace,
};
use std::collections::HashMap;

const LINE_ART_PERCENT: f32 = 0.9;

/// A multirow label can be centered just below a page's clipped table frame.
/// An explicit footer beside it and an empty label cell identify its owner.
pub(super) fn recover_continuation_labels(
    collection: &TableBordersCollection,
    remaining: &mut Vec<TableInputItem>,
    buckets: &mut [Vec<Vec<TableInputItem>>],
    raw_items: &mut [Vec<TableInputItem>],
) {
    for (index, entry) in collection.entries().iter().enumerate() {
        let table = &entry.table;
        if table.col_count() < 3 || table.row_count() < 2 || table.x_coords.len() < 2 {
            continue;
        }
        let last = table.row_count() - 1;
        let Some(cell) = table.cell_id_at(last, 0) else {
            continue;
        };
        if !buckets[index][cell.index()].is_empty()
            || !(1..table.col_count()).any(|col| {
                table.cell_id_at(last, col).is_some_and(|id| {
                    buckets[index][id.index()]
                        .iter()
                        .any(TableInputItem::is_meaningful)
                })
            })
        {
            continue;
        }
        let footer = remaining.iter().find_map(|item| {
            let TableInputItem::Span(span) = item else {
                return None;
            };
            let text = span.text.trim();
            ((text == "见下页" || text.eq_ignore_ascii_case("continued on next page"))
                && span.bbox.center().0.0 > table.bbox.left.0 + table.bbox.width().0 * 0.75
                && (span.bbox.center().1.0 - table.bbox.bottom.0).abs() < span.font_size.0 * 1.5)
                .then_some((span.baseline.0, span.font_size.0))
        });
        let Some((baseline, font)) = footer else {
            continue;
        };
        let label = remaining.iter().position(|item| {
            let TableInputItem::Span(span) = item else {
                return false;
            };
            span.text.chars().any(char::is_alphabetic)
                && span.text.chars().count() <= 32
                && span.bbox.left.0 >= table.x_coords[0]
                && span.bbox.right.0 <= table.x_coords[1]
                && span.bbox.top.0 < table.bbox.bottom.0 + font * 0.5
                && (span.baseline.0 - baseline).abs() < font * 0.75
        });
        if let Some(label) = label {
            let item = remaining.remove(label);
            raw_items[index].push(item.clone());
            buckets[index][cell.index()].push(item);
        }
    }
}

pub(crate) fn collect_table_span_buckets(
    table: &Table,
    spans: &[StyledSpan],
) -> (Vec<Vec<TableInputItem>>, Vec<TableInputItem>) {
    let mut buckets = vec![Vec::new(); table.cells.len()];
    let mut raw_items = Vec::new();
    let mut discarded = Vec::new();
    for span in spans {
        if span.is_empty() || span.is_whitespace_only() || is_diagonal_watermark_span(span) {
            continue;
        }
        let bbox = span.bbox;
        if bbox.intersection_percent(table.bbox)
            <= super::super::MIN_CELL_CONTENT_INTERSECTION_PERCENT
            && !table.bbox.contains_center_of(bbox)
        {
            continue;
        }
        let cell_ids = resolve_target_cells(table, bbox);
        if cell_ids.is_empty() {
            continue;
        }
        let item = TableInputItem::Span(span.clone());
        raw_items.push(item.clone());
        assign_item_to_cells(item, table, &cell_ids, &mut buckets, &mut discarded);
    }
    (buckets, raw_items)
}

pub(super) fn dispatch_item_to_tables(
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

pub(super) struct ExtractedTableData {
    pub(super) table: Table,
    pub(super) double_rule_ys: Vec<f32>,
    pub(super) used_line_indices: Vec<usize>,
    pub(super) refinement: super::super::TableRefinement,
    pub(super) buckets: Vec<Vec<TableInputItem>>,
    pub(super) raw_items: Vec<TableInputItem>,
}

pub(super) fn extract_touched_entries(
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
    let mut removed_by_idx: HashMap<usize, TableBorderEntry> =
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
                refinement: entry.refinement,
                buckets,
                raw_items,
            });
        }
    }
    ordered
}

#[allow(clippy::too_many_arguments)]
pub(super) fn finalize_single_table(
    mut table: Table,
    double_rule_ys: &[f32],
    refinement: super::super::TableRefinement,
    buckets: Vec<Vec<TableInputItem>>,
    raw_items: &[TableInputItem],
    collection: &mut TableBordersCollection,
    ctx: &TableProcessContext<'_>,
    depth: usize,
    consumed_line_indices: &mut Vec<usize>,
) -> Table {
    let (normalized, cell_items) =
        normalize_table_structure_with_buckets(raw_items, table, buckets, ctx.config, refinement);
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
    super::normalize::prune_empty_margin_column(&mut table);
    if (table.is_one_cell_table() && table.cell_at(0, 0).is_some_and(|c| !c.contents.is_empty()))
        || is_single_column_prose_frame(&table)
    {
        table.is_text_block = true;
    } else {
        detect_header_rows(&mut table, double_rule_ys, ctx.rects);
        super::normalize::prune_phantom_empty_rows(&mut table);
    }
    super::currency::compact_currency_columns(&mut table);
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

pub(super) fn emit_or_demote_table(table: Table, demote_one_cell: bool, out: &mut Vec<LayoutNode>) {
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

pub(super) fn process_table_cell_content(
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
    strip_inline_dot_leaders(&mut items);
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

fn strip_inline_dot_leaders(items: &mut Vec<TableInputItem>) {
    if !items.iter().any(
        |item| matches!(item, TableInputItem::Span(s) if s.text.chars().any(char::is_alphabetic)),
    ) {
        return;
    }
    items.retain_mut(|item| {
        let TableInputItem::Span(span) = item else {
            return true;
        };
        let trimmed = span.text.trim();
        let dot_count = trimmed
            .chars()
            .filter(|&c| c == '.' || c == '·' || c == '…')
            .count();
        if dot_count >= 4
            && trimmed
                .chars()
                .all(|c| c == '.' || c == '·' || c == '…' || c.is_whitespace())
        {
            return false;
        }
        let trailing_dots = trimmed
            .chars()
            .rev()
            .take_while(|&c| c == '.' || c == '·' || c == '…' || c.is_whitespace())
            .filter(|&c| c == '.' || c == '·' || c == '…')
            .count();
        if trailing_dots >= 4 {
            let cleaned = trimmed
                .trim_end_matches(|c: char| c == '.' || c == '·' || c == '…' || c.is_whitespace());
            if !cleaned.is_empty() && cleaned.chars().any(char::is_alphabetic) {
                span.text = cleaned.to_string();
            }
        }
        true
    });
}

pub(super) fn build_cell_initial_nodes(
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

pub(super) fn should_keep_table_inline_image(
    img: &ImageBox,
    policy: TableInlineImagePolicy,
) -> bool {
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
