use super::DetectedGrid;
use crate::layout::filter::FilteredPage;
use crate::{
    layout::{color::is_near_white, table::TableRefinement},
    model::{BBox, FilledRect, StyledSpan, Table, TableCell, TableCellKind},
};

pub(crate) fn complete_shaded_grids(
    filtered: &FilteredPage,
    rects: &[FilledRect],
    grids: &mut Vec<DetectedGrid>,
) {
    let mut groups: Vec<Vec<&FilledRect>> = Vec::new();
    for rect in rects.iter().filter(|r| {
        r.is_exact_rect
            && !r.color_uncertain
            && !r.fill_color.is_transparent()
            && !is_near_white(r.fill_color)
            && r.bbox.height().0 >= 40.0
            && r.bbox.width().0 >= 8.0
            && r.bbox.width().0 < filtered.page_box.width().0 * 0.4
    }) {
        if let Some(group) = groups.iter_mut().find(|g| {
            (g[0].bbox.bottom.0 - rect.bbox.bottom.0).abs() < 2.0
                && (g[0].bbox.top.0 - rect.bbox.top.0).abs() < 2.0
        }) {
            group.push(rect);
        } else {
            groups.push(vec![rect]);
        }
    }
    if !groups.iter().any(|g| g.len() >= 2) {
        return;
    }
    let (horizontal, _) = super::collect_axis_segments(&filtered.lines, &[]);
    let horizontal = super::merge_collinear_segments(horizontal);
    for group in groups.into_iter().filter(|g| g.len() >= 2) {
        let left = group
            .iter()
            .map(|r| r.bbox.left.0)
            .fold(f32::INFINITY, f32::min);
        let right = group
            .iter()
            .map(|r| r.bbox.right.0)
            .fold(f32::NEG_INFINITY, f32::max);
        let stripes = group[0].bbox;
        let outer: Vec<_> = horizontal
            .iter()
            .filter(|l| {
                let b = l.bbox();
                l.thickness <= 2.0
                    && b.left.0 <= left + 1.5
                    && b.right.0 >= right - 1.5
                    && ((b.center().1.0 - stripes.top.0).abs() < 2.0
                        || (b.center().1.0 - stripes.bottom.0).abs() < 2.0)
            })
            .collect();
        let Some(top) = outer
            .iter()
            .filter(|l| (l.axis - stripes.top.0).abs() < 2.0)
            .max_by(|a, b| a.bbox().center().1.0.total_cmp(&b.bbox().center().1.0))
        else {
            continue;
        };
        // A page break may omit the final horizontal stroke. The aligned fills
        // still give its extent; column occupancy below validates that last row.
        let bottom = outer
            .iter()
            .filter(|l| (l.axis - stripes.bottom.0).abs() < 2.0)
            .min_by(|a, b| a.bbox().center().1.0.total_cmp(&b.bbox().center().1.0))
            .map_or(stripes.bottom.0, |l| l.axis);
        let bounds = BBox::new(
            top.bbox().left.0,
            bottom,
            top.bbox().right.0,
            top.bbox().center().1.0,
        );
        if bounds.height().0 < 40.0
            || grids.iter().any(|g| {
                g.table.bbox.is_close_to(bounds, 2.0) && g.refinement == TableRefinement::Preserve
            })
        {
            continue;
        }
        let rules: Vec<_> = horizontal
            .iter()
            .filter(|l| {
                let b = l.bbox();
                l.thickness <= 2.0
                    && (b.left.0 - bounds.left.0).abs() < 1.5
                    && (b.right.0 - bounds.right.0).abs() < 1.5
                    && b.center().1.0 >= bounds.bottom.0 - 1.0
                    && b.center().1.0 <= bounds.top.0 + 1.0
            })
            .collect();
        let mut ys: Vec<_> = rules.iter().map(|l| l.axis).collect();
        ys.extend([bounds.top.0, bounds.bottom.0]);
        ys.sort_by(|a, b| b.total_cmp(a));
        ys.dedup_by(|a, b| (*a - *b).abs() < 1.5);
        if ys.len() < 4 {
            continue;
        }
        let cells = (0..ys.len() - 1)
            .map(|row| {
                TableCell::new(
                    filtered.page,
                    row,
                    0,
                    1,
                    1,
                    BBox::new(bounds.left.0, ys[row + 1], bounds.right.0, ys[row]),
                )
            })
            .collect();
        let Some(mut coarse) = Table::from_cells(filtered.page, ys.len() - 1, 1, cells) else {
            continue;
        };
        coarse.y_coords = ys;
        let Some(table) = from_column_shading(&coarse, rects, &filtered.spans) else {
            continue;
        };
        grids.retain(|g| g.table.bbox.intersection_percent(table.bbox) < 0.95);
        grids.push(DetectedGrid {
            table,
            double_rule_ys: Vec::new(),
            used_line_indices: rules
                .iter()
                .flat_map(|l| l.source_indices.iter().copied())
                .collect(),
            refinement: TableRefinement::Preserve,
        });
    }
}
pub(crate) fn refine_cell_geometry(
    grids: &mut [DetectedGrid],
    rects: &[FilledRect],
    spans: &[StyledSpan],
) {
    for grid in grids {
        if let Some(table) = from_column_shading(&grid.table, rects, spans) {
            grid.table = table;
            grid.refinement = TableRefinement::Preserve;
        } else if grid.table.row_count() >= 3
            && grid.table.col_count() >= 3
            && grid
                .table
                .cells
                .iter()
                .all(|c| c.row_span == 1 && c.col_span == 1)
        {
            grid.refinement = TableRefinement::Columns;
        }
    }
}

/// Alternating full-height fills establish column walls even when a PDF draws
/// only horizontal rules. Repeated content in each strip rules out decorations.
fn from_column_shading(table: &Table, rects: &[FilledRect], spans: &[StyledSpan]) -> Option<Table> {
    if table.row_count() < 3 || table.y_coords.len() != table.row_count() + 1 {
        return None;
    }
    let bounds = table.bbox;
    let stripes: Vec<_> = rects
        .iter()
        .filter(|r| {
            r.is_exact_rect
                && !r.color_uncertain
                && !r.fill_color.is_transparent()
                && !is_near_white(r.fill_color)
                && r.bbox.height().0 >= bounds.height().0 * 0.9
                && r.bbox.width().0 >= 8.0
                && r.bbox.width().0 < bounds.width().0 * 0.4
                && r.bbox.left.0 >= bounds.left.0 - 1.0
                && r.bbox.right.0 <= bounds.right.0 + 1.0
                && r.bbox.bottom.0 <= bounds.bottom.0 + 2.0
                && r.bbox.top.0 >= bounds.top.0 - 2.0
        })
        .collect();
    if stripes.len() < 2 {
        return None;
    }
    let mut xs = vec![bounds.left.0, bounds.right.0];
    xs.extend(stripes.iter().flat_map(|r| [r.bbox.left.0, r.bbox.right.0]));
    xs.sort_by(f32::total_cmp);
    xs.dedup_by(|a, b| (*a - *b).abs() <= 1.5);
    let columns = xs.len() - 1;
    if !(3..=24).contains(&columns) || xs.windows(2).any(|w| w[1] - w[0] < 8.0) {
        return None;
    }
    let inside: Vec<_> = spans
        .iter()
        .filter(|s| !s.is_whitespace_only() && bounds.contains_center_of(s.bbox))
        .collect();
    if inside.iter().any(|s| {
        xs[1..columns]
            .iter()
            .any(|&x| s.bbox.left.0 < x - 1.5 && s.bbox.right.0 > x + 1.5)
    }) {
        return None;
    }
    let occupied = |row: usize, col: usize| {
        inside.iter().any(|s| {
            let (x, y) = s.bbox.center();
            x.0 >= xs[col]
                && x.0 <= xs[col + 1]
                && y.0 <= table.y_coords[row]
                && y.0 >= table.y_coords[row + 1]
        })
    };
    if !(0..columns).all(|col| occupied(0, col))
        || (1..table.row_count())
            .filter(|&row| (0..columns).filter(|&col| occupied(row, col)).count() >= columns - 1)
            .count()
            < 2
    {
        return None;
    }
    let mut cells = Vec::with_capacity(table.row_count() * columns);
    for row in 0..table.row_count() {
        for col in 0..columns {
            let mut cell = TableCell::new(
                table.page,
                row,
                col,
                1,
                1,
                BBox::new(
                    xs[col],
                    table.y_coords[row + 1],
                    xs[col + 1],
                    table.y_coords[row],
                ),
            );
            if row == 0 {
                cell.kind = TableCellKind::Header;
            }
            cells.push(cell);
        }
    }
    let mut rebuilt = Table::from_cells(table.page, table.row_count(), columns, cells)?;
    rebuilt.x_coords = xs;
    rebuilt.x_widths = vec![0.0; columns + 1];
    rebuilt.y_coords.clone_from(&table.y_coords);
    rebuilt.y_widths.clone_from(&table.y_widths);
    rebuilt.rows[0].is_header_row = true;
    Some(rebuilt)
}
