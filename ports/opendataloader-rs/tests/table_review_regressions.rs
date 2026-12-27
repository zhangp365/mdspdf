mod support;

use opendataloader_rs::{
    MarkdownConfig,
    layout::table::bordered::{check_neighbor_tables_with_page_boxes, merge_neighbor_tables},
    model::*,
    render_nodes,
};
use support::mock_page::make_text_line;

#[test]
fn cross_page_group_header_keeps_three_header_levels_and_source_geometry() {
    let head_page = PageIndex::from_zero_based(0);
    let mut cells = Vec::new();
    let mut label = TableCell::new(head_page, 0, 0, 2, 1, BBox::new(50.0, 100.0, 100.0, 200.0));
    label.kind = TableCellKind::Header;
    label
        .contents
        .push(LayoutNode::Paragraph(Paragraph::from_line(make_text_line(
            0, "Board", 55.0, 150.0, 95.0, 160.0, 10.0, 150.0,
        ))));
    cells.push(label);
    for row in 0..2 {
        for col in 1..3 {
            let mut cell = TableCell::new(
                head_page,
                row,
                col,
                1,
                1,
                BBox::new(
                    if col == 1 { 100.0 } else { 250.0 },
                    if row == 0 { 150.0 } else { 100.0 },
                    if col == 1 { 250.0 } else { 400.0 },
                    if row == 0 { 200.0 } else { 150.0 },
                ),
            );
            cell.kind = TableCellKind::Header;
            cell.contents
                .push(LayoutNode::Paragraph(Paragraph::from_line(make_text_line(
                    0,
                    if row == 0 { "Current" } else { "Temperature" },
                    cell.bbox.left.0 + 5.0,
                    cell.bbox.bottom.0 + 5.0,
                    cell.bbox.right.0 - 5.0,
                    cell.bbox.bottom.0 + 15.0,
                    10.0,
                    cell.bbox.bottom.0 + 5.0,
                ))));
            cells.push(cell);
        }
    }
    let mut head = Table::from_cells(head_page, 2, 3, cells).unwrap();
    head.id = Some(NodeId(1));
    let next_page = PageIndex::from_zero_based(1);
    let mut cells = Vec::new();
    for row in 0..2 {
        for col in 0..7 {
            let mut cell = TableCell::new(
                next_page,
                row,
                col,
                1,
                1,
                BBox::new(
                    50.0 + col as f32 * 50.0,
                    700.0 - row as f32 * 50.0,
                    100.0 + col as f32 * 50.0,
                    750.0 - row as f32 * 50.0,
                ),
            );
            if row != 0 || col != 0 {
                let value = if row == 0 { "25" } else { "1" };
                cell.contents
                    .push(LayoutNode::Paragraph(Paragraph::from_line(make_text_line(
                        1,
                        value,
                        55.0 + col as f32 * 50.0,
                        710.0 - row as f32 * 50.0,
                        95.0 + col as f32 * 50.0,
                        720.0 - row as f32 * 50.0,
                        10.0,
                        710.0 - row as f32 * 50.0,
                    ))));
            }
            cells.push(cell);
        }
    }
    let mut next = Table::from_cells(next_page, 2, 7, cells).unwrap();
    next.id = Some(NodeId(2));
    let mut pages = vec![vec![LayoutNode::Table(head)], vec![LayoutNode::Table(next)]];
    let page_boxes = [Some(BBox::new(0.0, 0.0, 600.0, 800.0)); 2];
    check_neighbor_tables_with_page_boxes(&mut pages, &page_boxes);
    merge_neighbor_tables(&mut pages);
    assert!(pages[1].is_empty());
    let LayoutNode::Table(table) = &pages[0][0] else {
        panic!("expected merged table")
    };
    assert_eq!((table.row_count(), table.col_count()), (4, 7));
    let board = table.cell_at(0, 0).unwrap();
    assert_eq!(board.row_span, 3);
    assert_eq!(board.bbox, BBox::new(50.0, 100.0, 100.0, 200.0));
    assert_eq!(table.cell_at(0, 1).unwrap().col_span, 3);
    assert!(table.rows[..3].iter().all(|row| row.is_header_row));
    assert!(!table.rows[3].is_header_row);
    assert_eq!(table.page_segments.len(), 2);
    let markdown = render_nodes(&pages[0], &MarkdownConfig::default());
    assert!(markdown.contains("rowspan=\"3\""));
    assert!(markdown.contains("<th>25</th>"));
}
