use super::header_detect::is_numeric_value;
use crate::model::Table;

pub(super) fn compact_currency_columns(table: &mut Table) {
    if table.row_count() < 2
        || table
            .cells
            .iter()
            .any(|c| c.row_span != 1 || c.col_span != 1)
    {
        return;
    }
    let mut pairs = Vec::new();
    let mut col = 1;
    while col + 1 < table.col_count() {
        let mut hits = 0;
        let valid = (0..table.row_count()).all(|row| {
            let Some(symbol) = table.cell_at(row, col) else {
                return false;
            };
            let Some(value) = table.cell_at(row, col + 1) else {
                return false;
            };
            let symbol = symbol.text();
            let value = value.text();
            if symbol.trim().is_empty() {
                return value.trim().is_empty();
            }
            if matches!(symbol.trim(), "$" | "€" | "£" | "¥" | "￥")
                && is_numeric_value(value.trim())
            {
                hits += 1;
                true
            } else {
                false
            }
        });
        if valid && hits >= 2 {
            pairs.push(col);
            col += 2;
        } else {
            col += 1;
        }
    }
    if pairs.is_empty() {
        return;
    }
    let count = table.col_count() - pairs.len();
    let mut cells = Vec::with_capacity(table.row_count() * count);
    for row in 0..table.row_count() {
        let mut old = 0;
        let mut new = 0;
        while old < table.col_count() {
            let Some(mut cell) = table.cell_at(row, old).cloned() else {
                return;
            };
            if pairs.contains(&old) {
                let next = table.cell_at(row, old + 1).unwrap();
                cell.bbox = cell.bbox.union(next.bbox);
                if let (
                    [crate::model::LayoutNode::Paragraph(left)],
                    [crate::model::LayoutNode::Paragraph(right)],
                ) = (cell.contents.as_mut_slice(), next.contents.as_slice())
                {
                    left.push_lines(right.lines.iter().cloned());
                } else {
                    cell.contents.extend(next.contents.iter().cloned());
                }
                old += 1;
            }
            cell.col = new;
            cell.id = None;
            cells.push(cell);
            old += 1;
            new += 1;
        }
    }
    if let Some(mut compact) = Table::from_cells(table.page, table.row_count(), count, cells) {
        compact.id = table.id;
        compact.is_borderless = table.is_borderless;
        for (new, old) in compact.rows.iter_mut().zip(&table.rows) {
            new.is_header_row = old.is_header_row;
        }
        *table = compact;
    }
}
