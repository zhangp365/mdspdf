use crate::model::{BBox, CellId, PageIndex, Table, TableCell, TableCellKind, TableRow};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct HeaderRowCount(pub usize);

#[derive(Clone, Debug)]
pub(crate) struct UniformGridSpec {
    pub page: PageIndex,
    pub x_coords: Vec<f32>,
    pub y_coords: Vec<f32>,
    pub x_widths: Option<Vec<f32>>,
    pub y_widths: Option<Vec<f32>>,
    pub header_rows: HeaderRowCount,
    pub is_borderless: bool,
}

impl UniformGridSpec {
    pub(crate) fn new(
        page: PageIndex,
        x_coords: Vec<f32>,
        y_coords: Vec<f32>,
        header_rows: HeaderRowCount,
        is_borderless: bool,
    ) -> Self {
        Self {
            page,
            x_coords,
            y_coords,
            x_widths: None,
            y_widths: None,
            header_rows,
            is_borderless,
        }
    }

    pub(crate) fn with_y_widths(mut self, y_widths: Vec<f32>) -> Self {
        self.y_widths = Some(y_widths);
        self
    }
}

pub(crate) struct GridSolver;

impl GridSolver {
    pub(crate) fn build_uniform_grid(spec: UniformGridSpec) -> Option<Table> {
        let col_count = spec.x_coords.len().checked_sub(1)?;
        let row_count = spec.y_coords.len().checked_sub(1)?;
        if col_count == 0
            || row_count == 0
            || spec.x_coords.windows(2).any(|w| w[1] <= w[0])
            || spec.y_coords.windows(2).any(|w| w[0] <= w[1])
        {
            return None;
        }
        let mut cells = Vec::with_capacity(row_count * col_count);
        let mut grid = Vec::with_capacity(row_count);
        for row in 0..row_count {
            let mut row_ids = Vec::with_capacity(col_count);
            for col in 0..col_count {
                let cid = CellId::new(cells.len());
                let mut cell = TableCell::new(
                    spec.page,
                    row,
                    col,
                    1,
                    1,
                    BBox::new(
                        spec.x_coords[col],
                        spec.y_coords[row + 1],
                        spec.x_coords[col + 1],
                        spec.y_coords[row],
                    ),
                );
                cell.kind = if row < spec.header_rows.0 {
                    TableCellKind::Header
                } else {
                    TableCellKind::Data
                };
                cells.push(cell);
                row_ids.push(Some(cid));
            }
            grid.push(row_ids);
        }
        Self::assemble_grid_with_widths(
            spec.page,
            spec.x_coords,
            spec.y_coords,
            spec.x_widths,
            spec.y_widths,
            cells,
            &grid,
            spec.header_rows,
            spec.is_borderless,
        )
    }

    pub(crate) fn assemble_grid(
        page: PageIndex,
        x_coords: Vec<f32>,
        y_coords: Vec<f32>,
        cells: Vec<TableCell>,
        grid: &[Vec<Option<CellId>>],
        header_rows: HeaderRowCount,
        is_borderless: bool,
    ) -> Option<Table> {
        Self::assemble_grid_with_widths(
            page,
            x_coords,
            y_coords,
            None,
            None,
            cells,
            grid,
            header_rows,
            is_borderless,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn assemble_grid_with_widths(
        page: PageIndex,
        x_coords: Vec<f32>,
        y_coords: Vec<f32>,
        x_widths: Option<Vec<f32>>,
        y_widths: Option<Vec<f32>>,
        cells: Vec<TableCell>,
        grid: &[Vec<Option<CellId>>],
        header_rows: HeaderRowCount,
        is_borderless: bool,
    ) -> Option<Table> {
        let row_count = grid.len();
        let col_count = x_coords.len().checked_sub(1)?;
        if row_count == 0
            || col_count == 0
            || y_coords.len() != row_count + 1
            || grid.iter().any(|r| r.len() != col_count)
        {
            return None;
        }
        let mut rows = Vec::with_capacity(row_count);
        for (r, row_slots) in grid.iter().enumerate() {
            let cell_ids: Option<Vec<CellId>> = row_slots.iter().copied().collect();
            rows.push(TableRow {
                id: None,
                row_index: r,
                bbox: BBox::new(
                    x_coords[0],
                    y_coords[r + 1],
                    x_coords[col_count],
                    y_coords[r],
                ),
                cell_ids: cell_ids?,
                is_header_row: r < header_rows.0,
            });
        }
        let x_widths = x_widths
            .filter(|w| w.len() == x_coords.len())
            .unwrap_or_else(|| vec![0.0; x_coords.len()]);
        let y_widths = y_widths
            .filter(|w| w.len() == y_coords.len())
            .unwrap_or_else(|| vec![0.0; y_coords.len()]);
        let bbox = BBox::new(
            x_coords[0],
            y_coords[row_count],
            x_coords[col_count],
            y_coords[0],
        );
        let table = Table {
            id: None,
            page,
            end_page: page,
            bbox,
            col_count,
            x_widths,
            y_widths,
            x_coords,
            y_coords,
            page_segments: Vec::new(),
            rows,
            cells,
            is_borderless,
            is_text_block: false,
            level: None,
            previous_table_id: None,
            next_table_id: None,
        };
        table.verify_topology().then_some(table)
    }

    pub(crate) fn normalize_divider_y(
        table: &Table,
        header_rows: HeaderRowCount,
        rule_y: f32,
    ) -> f32 {
        table
            .y_coords
            .get(header_rows.0)
            .copied()
            .filter(|&bottom| bottom <= rule_y && rule_y <= table.bbox.top.0)
            .unwrap_or(rule_y)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uniform_grid_builds_valid_header_and_data_topology() {
        let page = PageIndex::from_zero_based(0);
        let table = GridSolver::build_uniform_grid(UniformGridSpec::new(
            page,
            vec![10.0, 110.0, 210.0],
            vec![300.0, 280.0, 260.0, 240.0],
            HeaderRowCount(1),
            true,
        ))
        .expect("valid uniform grid");
        assert_eq!(table.row_count(), 3);
        assert_eq!(table.col_count(), 2);
        assert!(table.is_borderless);
        assert!(table.rows[0].is_header_row);
        assert!(!table.rows[1].is_header_row);
        assert_eq!(table.cell_at(0, 1).unwrap().kind, TableCellKind::Header);
        assert_eq!(table.cell_at(1, 0).unwrap().kind, TableCellKind::Data);
        assert!(table.verify_topology());
    }

    #[test]
    fn uniform_grid_rejects_non_monotonic_axes() {
        let page = PageIndex::from_zero_based(0);
        assert!(
            GridSolver::build_uniform_grid(UniformGridSpec::new(
                page,
                vec![10.0, 10.0, 200.0],
                vec![300.0, 260.0],
                HeaderRowCount(0),
                false,
            ))
            .is_none()
        );
        assert!(
            GridSolver::build_uniform_grid(UniformGridSpec::new(
                page,
                vec![10.0, 200.0],
                vec![260.0, 300.0],
                HeaderRowCount(0),
                false,
            ))
            .is_none()
        );
    }

    #[test]
    fn assemble_grid_supports_merged_header_spans_and_normalizes_divider() {
        let page = PageIndex::from_zero_based(0);
        let xs = vec![0.0, 100.0, 200.0];
        let ys = vec![200.0, 180.0, 160.0];
        let mut header = TableCell::new(page, 0, 0, 1, 2, BBox::new(0.0, 180.0, 200.0, 200.0));
        header.kind = TableCellKind::Header;
        let left = TableCell::new(page, 1, 0, 1, 1, BBox::new(0.0, 160.0, 100.0, 180.0));
        let right = TableCell::new(page, 1, 1, 1, 1, BBox::new(100.0, 160.0, 200.0, 180.0));
        let grid = vec![
            vec![Some(CellId::new(0)), Some(CellId::new(0))],
            vec![Some(CellId::new(1)), Some(CellId::new(2))],
        ];
        let table = GridSolver::assemble_grid(
            page,
            xs,
            ys,
            vec![header, left, right],
            &grid,
            HeaderRowCount(1),
            true,
        )
        .expect("merged header grid");
        assert!(table.has_merged_cells());
        assert_eq!(
            GridSolver::normalize_divider_y(&table, HeaderRowCount(1), 182.0),
            180.0
        );
        assert_eq!(
            GridSolver::normalize_divider_y(&table, HeaderRowCount(1), 175.0),
            175.0
        );
    }

    #[test]
    fn uniform_grid_preserves_custom_y_widths() {
        let page = PageIndex::from_zero_based(0);
        let widths = vec![1.0, 0.5, 1.0];
        let table = GridSolver::build_uniform_grid(
            UniformGridSpec::new(
                page,
                vec![0.0, 80.0, 160.0],
                vec![200.0, 170.0, 140.0],
                HeaderRowCount(1),
                false,
            )
            .with_y_widths(widths.clone()),
        )
        .expect("grid with custom widths");
        assert_eq!(table.y_widths, widths);
        assert_eq!(table.x_widths, vec![0.0, 0.0, 0.0]);
        assert!(!table.is_borderless);
    }
}
