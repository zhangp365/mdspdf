use super::continuation::{row_has_non_numeric_labels, row_has_numeric_cell};
use crate::layout::color::is_near_white;
use crate::model::{
    BBox, FilledRect, LayoutNode, Rgba, Table, TableCellKind, TextLine, is_pdf_whitespace,
};

const DOUBLE_RULE_Y_TOL: f32 = 2.5;
const HEADER_SHADE_MIN_COVERAGE: f32 = 0.5;
const MAX_HEADER_ROWS_SCAN: usize = 3;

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
        header_end = close_spanning_header_boundary(table, header_end, max_scan);
    }
    if header_end >= row_count {
        header_end = 0;
    }
    apply_header_range(table, header_end);
}

fn header_rows_from_spanning_structure(table: &Table, max_scan: usize) -> Option<usize> {
    let row0_has_group_colspan = row0_has_non_empty_group_colspan(table);
    let row0_has_rowspan = table
        .cells
        .iter()
        .any(|cell| cell.row == 0 && cell.row_span > 1 && cell.row_span <= max_scan);
    if !row0_has_group_colspan && !row0_has_rowspan {
        return None;
    }
    if !row_looks_like_subheader(table, 0) {
        return None;
    }
    let end = expand_header_for_spans(table, 1, max_scan);
    (end > 0 && end < table.row_count()).then_some(end)
}

fn row0_has_non_empty_group_colspan(table: &Table) -> bool {
    table.cells.iter().any(|cell| {
        cell.row == 0
            && cell.col_span > 1
            && cell.col_span < table.col_count
            && !cell.text().trim().is_empty()
    })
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
    header_end = close_spanning_header_boundary(table, header_end, max_scan);
    let row0_has_group_colspan = row0_has_non_empty_group_colspan(table);
    let row0_is_banner_span = table.cells.iter().any(|cell| {
        cell.row == 0 && cell.col_span == table.col_count && !cell.text().trim().is_empty()
    });
    let row1_over_spans = table
        .cells
        .iter()
        .any(|cell| cell.row == 1 && cell.row + cell.row_span > max_scan);
    if (row0_has_group_colspan || row0_is_banner_span)
        && header_end < 2
        && max_scan >= 2
        && !row1_over_spans
        && !row_has_numeric_cell(table, 1)
        && row_looks_like_subheader(table, 1)
        && (row_is_predominantly_bold(table, 1)
            || (2..table.row_count()).any(|r| row_has_numeric_cell(table, r)))
    {
        header_end = close_spanning_header_boundary(table, 2, max_scan);
    }
    header_end
}

fn close_spanning_header_boundary(table: &Table, mut header_end: usize, max_scan: usize) -> usize {
    let limit = max_scan.max(header_end).min(table.row_count());
    loop {
        let mut next_end = header_end;
        for cell in &table.cells {
            if cell.row < header_end && cell.row + cell.row_span > next_end {
                let candidate = cell.row + cell.row_span;
                if cell.row == 0 || candidate <= limit {
                    next_end = candidate;
                }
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

pub(crate) fn is_numeric_value(text: &str) -> bool {
    let mut has_digit = false;
    for ch in text.chars() {
        if ch.is_ascii_digit() || ('\u{FF10}'..='\u{FF19}').contains(&ch) {
            has_digit = true;
        } else if !matches!(
            ch,
            '.' | ',' | '-' | '–' | '−' | '—' | '+' | '%' | '¥' | '$' | '€' | ' ' | '(' | ')'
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
