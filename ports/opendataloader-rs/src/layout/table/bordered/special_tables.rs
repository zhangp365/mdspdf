use super::{TableInputItem, TableProcessContext, cell_assign::process_table_cell_content};
use crate::layout::table::TableBordersCollection;
use crate::model::{LayoutConfig, LayoutNode, Table, TableCell, TextLine};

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
