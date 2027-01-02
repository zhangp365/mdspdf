use super::header_detect::is_numeric_value;
use crate::layout::caption::{self, CaptionKind};
use crate::model::{
    BBox, Bounded, CellId, LayoutNode, LineArtNode, NodeId, PageIndex, Table, TableCell,
    TableCellKind, TablePageSegment,
};
use std::collections::HashMap;

mod glossary;

#[derive(PartialEq, Eq)]
struct TableNumber(String);

fn linked_table_numbers(pages: &[Vec<LayoutNode>]) -> HashMap<NodeId, TableNumber> {
    pages
        .iter()
        .flatten()
        .filter_map(|node| {
            let LayoutNode::Caption(caption) = node else {
                return None;
            };
            let id = caption.linked_content_id?;
            let text = caption.paragraph.text();
            let label = caption::parse_caption_label(&text)?;
            (label.kind == CaptionKind::Table).then(|| (id, TableNumber(label.number.to_owned())))
        })
        .collect()
}

const NEIGHBOUR_TABLE_WIDTH_EPS: f32 = 6.0;
const NEIGHBOUR_TABLE_WIDTH_RATIO: f32 = 0.025;
const NEIGHBOUR_TABLE_COL_W_EPS: f32 = 8.0;
const NEIGHBOUR_TABLE_COL_W_RATIO: f32 = 0.16;
const NEIGHBOUR_TABLE_COL_X_EPS: f32 = 10.0;

#[derive(Clone, Copy)]
struct TableNoteBand {
    page: PageIndex,
    bbox: BBox,
}

impl TableNoteBand {
    fn below_separator(art: &LineArtNode, table: &Table, page_box: BBox) -> Option<Self> {
        let rule = art.bbox;
        (art.page == table.end_page
            && rule.height().0 <= 2.0
            && rule.width().0 >= page_box.width().0 * 0.08
            && rule.width().0 <= page_box.width().0 * 0.4
            && rule.top.0 < table.bbox.bottom.0
            && rule.top.0 <= page_box.bottom.0 + page_box.height().0 * 0.2
            && (rule.left.0 - table.bbox.left.0).abs() <= 10.0)
            .then_some(Self {
                page: art.page,
                bbox: BBox::new(
                    page_box.left.0,
                    page_box.bottom.0,
                    page_box.right.0,
                    rule.bottom.0,
                ),
            })
    }

    fn contains(self, node: &LayoutNode) -> bool {
        matches!(
            node,
            LayoutNode::Paragraph(_) | LayoutNode::TextLine(_) | LayoutNode::List(_)
        ) && node.page() == self.page
            && node.bbox().top.0 <= self.bbox.top.0 + 1.0
            && node.bbox().bottom.0 >= self.bbox.bottom.0
            && node.font_size().is_some_and(|size| size.0 <= 12.0)
    }
}

pub fn check_neighbor_tables(pages: &mut [Vec<LayoutNode>]) {
    check_neighbor_tables_with_page_boxes(pages, &[]);
}

pub fn check_neighbor_tables_with_page_boxes(
    pages: &mut [Vec<LayoutNode>],
    page_boxes: &[Option<BBox>],
) {
    clear_table_neighbor_links(pages);
    let table_numbers = linked_table_numbers(pages);
    let mut prev_pos: Option<(usize, usize)> = None;
    let mut saw_continuation_marker = false;
    let mut note_band = None;
    let mut crossed_notes = false;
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
                        let numbers_conflict = prev
                            .id
                            .and_then(|id| table_numbers.get(&id))
                            .zip(curr.id.and_then(|id| table_numbers.get(&id)))
                            .is_some_and(|(a, b)| a != b);
                        if !numbers_conflict
                            && (!crossed_notes
                                || saw_continuation_marker
                                || rows_match_header_block(prev, 0, curr, 0, 1))
                            && is_continuation_table_pair(
                                prev,
                                curr,
                                prev_box,
                                curr_box,
                                saw_continuation_marker,
                            )
                        {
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
                    note_band = None;
                    crossed_notes = false;
                }
                LayoutNode::LineArt(art) => {
                    if let Some((pp, pi)) = prev_pos
                        && pp == page_idx
                        && let LayoutNode::Table(table) = &pages[pp][pi]
                        && let Some(page_box) = page_boxes.get(pp).copied().flatten()
                        && let Some(band) = TableNoteBand::below_separator(art, table, page_box)
                    {
                        note_band = Some(band);
                    }
                }
                LayoutNode::HeaderFooter(_) | LayoutNode::Figure(_) => {}
                other if is_continuation_table_marker(other) => {
                    saw_continuation_marker = true;
                }
                other if note_band.is_some_and(|band| band.contains(other)) => {
                    crossed_notes = true;
                }
                _ => {
                    prev_pos = None;
                    saw_continuation_marker = false;
                    note_band = None;
                    crossed_notes = false;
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
    if header_refines_to(prev, curr) {
        return is_cross_page_continuation_position(prev, curr, prev_page_box, curr_page_box);
    }
    if !tables_match_column_geometry(prev, curr) {
        return is_cross_page_continuation_position(prev, curr, prev_page_box, curr_page_box)
            && glossary::is_aligned_acronym_continuation(prev, curr);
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

pub(super) fn row_has_non_numeric_labels(table: &Table, row_idx: usize) -> bool {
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

pub(super) fn row_has_numeric_cell(table: &Table, row_idx: usize) -> bool {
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
    if trimmed.is_empty() {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    let continued_caption = caption::parse_caption_label(trimmed)
        .is_some_and(|label| label.kind == CaptionKind::Table)
        && (lower.contains("(continued)") || lower.contains("(cont.)"));
    if trimmed.chars().count() > 40 {
        return continued_caption;
    }
    trimmed.starts_with("续表")
        || trimmed.starts_with("接上表")
        || trimmed.contains("接上页")
        || trimmed.ends_with("见下页")
        || trimmed.contains("（续）")
        || trimmed.contains("(续)")
        || lower.contains("(continued)")
        || lower.contains("(cont.)")
        || lower == "continued"
        || lower == "continued on next page"
}

pub fn merge_neighbor_tables(pages: &mut [Vec<LayoutNode>]) {
    let table_numbers = linked_table_numbers(pages);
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
                    let same_number = table_numbers
                        .get(&head_id)
                        .zip(curr_id.and_then(|id| table_numbers.get(&id)))
                        .is_some_and(|(a, b)| a == b);
                    append_continuation_table(head_table, curr_table, same_number);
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

fn append_continuation_table(head: &mut Table, mut curr: Table, same_number: bool) {
    let refines_header = header_refines_to(head, &curr);
    refine_continuation_header(head, &curr);
    ensure_table_coords(head);
    ensure_table_coords(&mut curr);
    if head.page_segments.is_empty() {
        head.page_segments.push(head.to_single_page_segment());
    }
    let mut skip_rows = repeated_header_prefix_rows(head, &curr);
    if (same_number && skip_rows > 0 && try_merge_captioned_text_row(head, &mut curr, skip_rows))
        || try_merge_split_first_row(head, &mut curr, skip_rows)
    {
        skip_rows += 1;
    }
    let body_has_row_headers = head_body_has_row_headers(head);
    let row_offset = head.row_count();
    let appended_header = refines_header
        && curr.row_count() >= 2
        && curr
            .cell_at(0, 0)
            .is_some_and(|c| c.text().trim().is_empty())
        && curr
            .cell_at(1, 0)
            .is_some_and(|c| !c.text().trim().is_empty());
    let carried_header = appended_header
        .then(|| head.cell_id_at(row_offset - 1, 0))
        .flatten();
    if let Some(id) = carried_header {
        head.cells[id.index()].row_span += 1;
    }
    let curr_segments = extract_kept_segments(&curr, skip_rows, row_offset);
    let mut old_to_new_cell: HashMap<usize, CellId> = HashMap::new();
    if skip_rows > 0 || (!curr.rows[0].is_header_row && head.cells.iter().any(|c| c.row_span > 1)) {
        carry_continuing_row_labels(head, &curr, skip_rows, same_number, &mut old_to_new_cell);
    }

    for (old_idx, mut cell) in curr.cells.into_iter().enumerate() {
        if cell.row < skip_rows {
            continue;
        }
        if old_to_new_cell.contains_key(&old_idx) {
            continue;
        }
        if cell.row == 0
            && cell.col == 0
            && let Some(id) = carried_header
        {
            old_to_new_cell.insert(old_idx, id);
            continue;
        }
        let is_header = appended_header && cell.row == 0;
        cell.row = cell.row - skip_rows + row_offset;
        cell.kind = if is_header || (body_has_row_headers && cell.col == 0 && cell.is_header()) {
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
        let is_header = appended_header && row.row_index == 0;
        row.row_index = row.row_index - skip_rows + row_offset;
        row.is_header_row = is_header;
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

fn carry_continuing_row_labels(
    head: &mut Table,
    curr: &Table,
    first_row: usize,
    same_number: bool,
    mapping: &mut HashMap<usize, CellId>,
) {
    if head.col_count() < 3 || first_row >= curr.row_count() || head.rows.is_empty() {
        return;
    }
    let last = head.row_count() - 1;
    for col in 0..head.col_count() - 1 {
        let (Some(before_id), Some(after_id)) =
            (head.cell_id_at(last, col), curr.cell_id_at(first_row, col))
        else {
            continue;
        };
        let before = &head.cells[before_id.index()];
        let after = &curr.cells[after_id.index()];
        if before.col != col
            || after.col != col
            || after.row != first_row
            || before.col_span != 1
            || after.col_span != 1
            || before.row + before.row_span != head.row_count()
        {
            continue;
        }
        let previous = before.text();
        let incoming = after.text();
        let previous = previous.trim();
        let incoming = incoming.trim();
        let continues = if incoming.is_empty() {
            (before.row_span >= 2 && after.row_span >= 2) || (same_number && col == 0)
        } else {
            incoming.chars().next().is_some_and(char::is_lowercase)
                && !previous.ends_with(['.', '。', ';', '；', ':', '：'])
        };
        let identified_label = same_number
            && col == 0
            && incoming.is_empty()
            && previous.chars().any(char::is_alphabetic);
        if !continues
            || (!identified_label && previous.chars().count() < 24)
            || is_numeric_value(previous)
        {
            continue;
        }
        head.cells[before_id.index()].row_span += after.row_span;
        append_cell_contents(
            &mut head.cells[before_id.index()].contents,
            after.contents.clone(),
        );
        mapping.insert(after_id.index(), before_id);
    }
}

fn header_refines_to(head: &Table, curr: &Table) -> bool {
    head.col_count() >= 2
        && head.col_count() < curr.col_count()
        && head.row_count() <= 3
        && head
            .cells
            .iter()
            .all(|cell| !is_numeric_value(cell.text().trim()))
        && head.x_coords.len() == head.col_count() + 1
        && curr.x_coords.len() == curr.col_count() + 1
        && (head.bbox.left.0 - curr.bbox.left.0).abs() <= 3.0
        && (head.bbox.right.0 - curr.bbox.right.0).abs() <= 3.0
        && head
            .x_coords
            .iter()
            .all(|&x| curr.x_coords.iter().any(|&other| (x - other).abs() <= 3.0))
        && head
            .cells
            .iter()
            .filter(|cell| !cell.text().trim().is_empty())
            .count()
            >= head.col_count()
}

fn refine_continuation_header(head: &mut Table, curr: &Table) {
    if !header_refines_to(head, curr) {
        return;
    }
    let boundary = |index: usize| {
        curr.x_coords
            .iter()
            .position(|&x| (x - head.x_coords[index]).abs() <= 3.0)
    };
    let mut cells = head.cells.clone();
    for cell in &mut cells {
        let (Some(start), Some(end)) = (boundary(cell.col), boundary(cell.col + cell.col_span))
        else {
            return;
        };
        cell.col = start;
        cell.col_span = end - start;
        cell.kind = TableCellKind::Header;
    }
    let Some(mut refined) = Table::from_cells(head.page, head.row_count(), curr.col_count(), cells)
    else {
        return;
    };
    refined.id = head.id;
    refined.previous_table_id = head.previous_table_id;
    refined.next_table_id = head.next_table_id;
    refined.is_borderless = head.is_borderless;
    refined.x_coords.clone_from(&curr.x_coords);
    refined.x_widths.clone_from(&curr.x_widths);
    for row in &mut refined.rows {
        row.is_header_row = true;
    }
    *head = refined;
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

fn try_merge_captioned_text_row(head: &mut Table, curr: &mut Table, row: usize) -> bool {
    if head.col_count() != 2 || curr.col_count() != 2 || row >= curr.row_count() {
        return false;
    }
    let last = head.row_count().saturating_sub(1);
    if head.rows.get(last).is_none_or(|r| r.is_header_row) {
        return false;
    }
    let Some(label) = curr.cell_at(row, 0) else {
        return false;
    };
    let label_text = label.text();
    if !label_text.trim().is_empty() {
        let previous = head
            .cell_at(last, 0)
            .map(TableCell::text)
            .unwrap_or_default();
        if !label_text
            .trim()
            .chars()
            .next()
            .is_some_and(char::is_lowercase)
            || previous.trim().is_empty()
            || previous.trim().ends_with(['.', '。', ';', '；', ':', '：'])
        {
            return false;
        }
    }
    for col in 0..2 {
        let (Some(before), Some(after)) = (head.cell_at(last, col), curr.cell_at(row, col)) else {
            return false;
        };
        if before.row != last
            || after.row != row
            || before.row_span != 1
            || after.row_span != 1
            || before.col_span != 1
            || after.col_span != 1
        {
            return false;
        }
    }
    let before_text = head
        .cell_at(last, 1)
        .map(TableCell::text)
        .unwrap_or_default();
    let after_text = curr
        .cell_at(row, 1)
        .map(TableCell::text)
        .unwrap_or_default();
    if before_text.chars().count() < 24
        || after_text.chars().count() < 24
        || is_numeric_value(before_text.trim())
        || is_numeric_value(after_text.trim())
    {
        return false;
    }
    for col in 0..2 {
        let from = curr.cell_id_at(row, col).unwrap();
        let to = head.cell_id_at(last, col).unwrap();
        let contents = std::mem::take(&mut curr.cells[from.index()].contents);
        append_cell_contents(&mut head.cells[to.index()].contents, contents);
    }
    true
}

fn try_merge_split_first_row(head: &mut Table, curr: &mut Table, first_row: usize) -> bool {
    if !can_merge_split_first_row(head, curr, first_row) {
        return false;
    }
    let last_row = head.row_count() - 1;
    let col_count = head.col_count();
    for col in 0..col_count {
        let Some(curr_cell_id) = curr.rows[first_row].cell_ids.get(col).copied() else {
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

fn can_merge_split_first_row(head: &Table, curr: &Table, first_row: usize) -> bool {
    let col_count = head.col_count();
    if col_count < 3 || head.row_count() == 0 || first_row >= curr.row_count() {
        return false;
    }
    let last_row = head.row_count() - 1;
    if head.rows[last_row].is_header_row {
        return false;
    }
    let Some(first_col_cell) = curr.cell_at(first_row, 0) else {
        return false;
    };
    let first_text = first_col_cell.text();
    let first_text = first_text.trim();
    if !first_text.is_empty() && !is_split_label_continuation(head, curr, first_row, first_text) {
        return false;
    }
    let mut non_empty_cols = 0usize;
    let mut has_prose_continuation = false;
    for col in 0..col_count {
        let Some(c_cell) = curr.cell_at(first_row, col) else {
            return false;
        };
        if c_cell.row != first_row || c_cell.row_span > 1 || c_cell.col_span > 1 {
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

fn is_split_label_continuation(head: &Table, curr: &Table, first_row: usize, text: &str) -> bool {
    let Some(last) = head.cell_at(head.row_count() - 1, 0) else {
        return false;
    };
    let previous = last.text();
    let previous = previous.trim();
    // Only an unfinished, long label at a page boundary, with no values on
    // the continuation fragment. A new keyed record must remain a new row.
    previous.chars().count() >= 24
        && !previous.ends_with(['。', '.', '；', ';', '：', ':', '）', ')'])
        && (2..=24).contains(&text.chars().count())
        && text.chars().any(|ch| matches!(ch, '\u{3400}'..='\u{9fff}'))
        && (1..curr.col_count()).all(|col| {
            curr.cell_at(first_row, col)
                .is_some_and(|cell| cell.text().trim().is_empty())
        })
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
    // A section band can be marked as a header immediately below the schema,
    // while subsequent pages repeat only the schema tiers. Keep the longest
    // matching prefix, without cutting a vertically merged header cell.
    let max_prefix = head_header_rows.min(curr.row_count().saturating_sub(1));
    for count in (1..=max_prefix).rev() {
        if rows_match_header_block(head, 0, curr, 0, count) && !any_rowspan_crosses(curr, count) {
            return count;
        }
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
    let prev_header_rows = previous.rows.iter().take_while(|r| r.is_header_row).count();
    let curr_header_rows = current.rows.iter().take_while(|r| r.is_header_row).count();
    if prev_header_rows == 0 || curr_header_rows != prev_header_rows {
        return 0;
    }
    let prefix = repeated_header_prefix_rows(previous, current);
    if prefix == curr_header_rows {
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
    let mut matched_non_empty = 0;
    let mut has_missing_header = false;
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
                    if (ht.is_empty() || ct.is_empty())
                        && head.rows[hr].is_header_row
                        && curr.rows[cr].is_header_row
                    {
                        has_missing_header = true;
                    } else {
                        return false;
                    }
                }
                if !ht.is_empty() && ht == ct {
                    matched_non_empty += 1;
                }
            }
        }
    }
    matched_non_empty >= if has_missing_header { 2 } else { 1 }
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
