mod support;

use opendataloader_rs::{
    layout::table::{
        TableBordersCollection,
        cluster::{detect_horizontal_rule_tables_with_rects, detect_shaded_header_tables},
        split::split_finalized_table,
    },
    model::{
        BBox, LayoutNode, PageIndex, Paragraph, Rgba, Table, TableCell, TableCellKind, TextLine,
    },
};
use support::mock_page::{
    make_bold_span, make_filled_rect, make_horizontal_line, make_styled_span,
};

fn build_synthetic_table(x_coords: &[f32], y_coords: &[f32], rows: &[&[&str]]) -> Table {
    let page = PageIndex::from_zero_based(0);
    let row_count = rows.len();
    let col_count = x_coords.len() - 1;
    let mut cells = Vec::with_capacity(row_count * col_count);
    for (r, row_vals) in rows.iter().enumerate() {
        for (c, &text) in row_vals.iter().enumerate() {
            let cell_box = BBox::new(x_coords[c], y_coords[r + 1], x_coords[c + 1], y_coords[r]);
            let mut cell = TableCell::new(page, r, c, 1, 1, cell_box);
            cell.kind = if r == 0 {
                TableCellKind::Header
            } else {
                TableCellKind::Data
            };
            if !text.is_empty() {
                let left = x_coords[c] + 3.0;
                let right = (left + (text.chars().count() as f32) * 4.2).min(x_coords[c + 1] - 3.0);
                let span = if r == 0 {
                    make_bold_span(
                        text,
                        left,
                        y_coords[r + 1] + 2.0,
                        right.max(left + 4.0),
                        y_coords[r] - 2.0,
                        9.0,
                        y_coords[r + 1] + 3.0,
                    )
                } else {
                    make_styled_span(
                        text,
                        left,
                        y_coords[r + 1] + 2.0,
                        right.max(left + 4.0),
                        y_coords[r] - 2.0,
                        9.0,
                        y_coords[r + 1] + 3.0,
                    )
                };
                let line = TextLine::from_span(page, span);
                cell.contents
                    .push(LayoutNode::Paragraph(Paragraph::from_line(line)));
            }
            cells.push(cell);
        }
    }
    let mut table = Table::from_cells(page, row_count, col_count, cells).unwrap();
    table.x_coords = x_coords.to_vec();
    table.x_widths = vec![0.0; x_coords.len()];
    table.y_coords = y_coords.to_vec();
    table.y_widths = vec![0.0; y_coords.len()];
    table.rows[0].is_header_row = true;
    table.rewrite_bboxes_from_coords();
    table
}

#[test]
fn side_by_side_quad_financial_tables_split_into_four_tables() {
    let xs = [
        40.0, 110.0, 155.0, 200.0, 245.0, 315.0, 385.0, 430.0, 475.0, 520.0, 565.0,
    ];
    let ys = [700.0, 684.0, 668.0, 652.0, 636.0, 620.0, 604.0, 588.0];
    let rows: [&[&str]; 7] = [
        &[
            "利润表",
            "2021A",
            "2022A",
            "2023E",
            "2024E",
            "资产负债表",
            "2021A",
            "2022A",
            "2023E",
            "2024E",
        ],
        &[
            "营业收入",
            "100.2",
            "120.5",
            "145.0",
            "168.3",
            "货币资金",
            "50.1",
            "62.4",
            "75.0",
            "88.2",
        ],
        &[
            "归母净利润",
            "18.4",
            "22.1",
            "27.5",
            "33.0",
            "总资产",
            "320.0",
            "380.5",
            "440.0",
            "510.2",
        ],
        &[
            "现金流量表",
            "2021A",
            "2022A",
            "2023E",
            "2024E",
            "主要财务比率",
            "2021A",
            "2022A",
            "2023E",
            "2024E",
        ],
        &[
            "经营现金流",
            "21.0",
            "25.4",
            "30.1",
            "36.2",
            "毛利率",
            "42.1%",
            "43.5%",
            "44.2%",
            "45.0%",
        ],
        &[
            "投资现金流",
            "-12.0",
            "-14.5",
            "-10.0",
            "-9.5",
            "净利率",
            "18.4%",
            "18.3%",
            "19.0%",
            "19.6%",
        ],
        &[
            "筹资现金流",
            "-5.0",
            "-6.2",
            "-8.0",
            "-7.0",
            "ROE",
            "15.2%",
            "16.1%",
            "17.4%",
            "18.2%",
        ],
    ];
    let table = build_synthetic_table(&xs, &ys, &rows);
    let nodes = split_finalized_table(table);
    let tables: Vec<&Table> = nodes
        .iter()
        .filter_map(|n| match n {
            LayoutNode::Table(t) => Some(t),
            _ => None,
        })
        .collect();
    assert_eq!(tables.len(), 4);
    assert!(tables.iter().all(|t| t.col_count == 5));
    assert_eq!(tables[0].row_count(), 3);
    assert_eq!(tables[1].row_count(), 4);
    assert_eq!(tables[2].row_count(), 3);
    assert_eq!(tables[3].row_count(), 4);
}

#[test]
fn multi_group_comparison_table_sharing_left_key_is_not_split() {
    let xs = [40.0, 150.0, 210.0, 270.0, 340.0, 410.0, 470.0, 540.0];
    let ys = [700.0, 684.0, 668.0, 652.0, 636.0];
    let rows: [&[&str]; 4] = [
        &["Exposure", "Cases", "OR", "95% CI", "Cases", "OR", "95% CI"],
        &["Never", "1823", "1.00", "Ref", "1823", "1.00", "Ref"],
        &["Low", "60", "1.26", "0.86-1.83", "71", "1.24", "0.88-1.75"],
        &["High", "15", "0.91", "0.35-2.40", "18", "1.22", "0.56-2.65"],
    ];
    let table = build_synthetic_table(&xs, &ys, &rows);
    let nodes = split_finalized_table(table);
    assert_eq!(nodes.len(), 1);
}

#[test]
fn stacked_tables_with_caption_and_repeated_header_split_cleanly() {
    let xs = [50.0, 120.0, 190.0, 280.0, 380.0];
    let ys = [700.0, 684.0, 668.0, 652.0, 636.0, 620.0, 604.0, 588.0];
    let rows: [&[&str]; 7] = [
        &["年", "凭证", "摘要", "应贷科目"],
        &["2023", "001", "销售收入", "主营业务"],
        &["2023", "002", "利息收入", "财务费用"],
        &["表 8-7 库存现金支出日记账", "", "", ""],
        &["年", "凭证", "摘要", "应借科目"],
        &["2023", "003", "采购付款", "应付账款"],
        &["2023", "004", "差旅报销", "管理费用"],
    ];
    let table = build_synthetic_table(&xs, &ys, &rows);
    let nodes = split_finalized_table(table);
    assert_eq!(nodes.len(), 3);
    assert!(matches!(nodes[0], LayoutNode::Table(ref t) if t.row_count() == 3));
    assert!(matches!(nodes[1], LayoutNode::Paragraph(ref p) if p.text().contains("表 8-7")));
    assert!(matches!(nodes[2], LayoutNode::Table(ref t) if t.row_count() == 3));
}

#[test]
fn shared_boundary_rule_splits_stacked_academic_three_line_tables() {
    let page = PageIndex::from_zero_based(0);
    let page_box = BBox::new(0.0, 0.0, 612.0, 792.0);
    let lines = vec![
        make_horizontal_line(60.0, 550.0, 503.0, 0.6),
        make_horizontal_line(175.0, 350.0, 490.0, 0.6),
        make_horizontal_line(370.0, 550.0, 490.0, 0.6),
        make_horizontal_line(60.0, 550.0, 479.0, 0.6),
        make_horizontal_line(60.0, 550.0, 410.0, 0.6),
        make_horizontal_line(185.0, 355.0, 397.0, 0.6),
        make_horizontal_line(380.0, 550.0, 397.0, 0.6),
        make_horizontal_line(60.0, 550.0, 386.0, 0.6),
        make_horizontal_line(60.0, 550.0, 320.0, 0.6),
    ];
    let spans = vec![
        make_styled_span("Beef", 240.0, 492.0, 270.0, 500.0, 7.0, 493.0),
        make_styled_span("Pork", 440.0, 492.0, 470.0, 500.0, 7.0, 493.0),
        make_styled_span("Cases", 180.0, 481.0, 210.0, 488.0, 7.0, 482.0),
        make_styled_span("OR", 250.0, 481.0, 270.0, 488.0, 7.0, 482.0),
        make_styled_span("Cases", 380.0, 481.0, 410.0, 488.0, 7.0, 482.0),
        make_styled_span("OR", 460.0, 481.0, 480.0, 488.0, 7.0, 482.0),
        make_styled_span("Low", 70.0, 456.0, 95.0, 464.0, 8.0, 457.0),
        make_styled_span("60", 185.0, 456.0, 200.0, 464.0, 8.0, 457.0),
        make_styled_span("1.26", 248.0, 456.0, 272.0, 464.0, 8.0, 457.0),
        make_styled_span("70", 385.0, 456.0, 400.0, 464.0, 8.0, 457.0),
        make_styled_span("1.15", 458.0, 456.0, 482.0, 464.0, 8.0, 457.0),
        make_styled_span("High", 70.0, 434.0, 98.0, 442.0, 8.0, 435.0),
        make_styled_span("15", 185.0, 434.0, 200.0, 442.0, 8.0, 435.0),
        make_styled_span("0.91", 248.0, 434.0, 272.0, 442.0, 8.0, 435.0),
        make_styled_span("20", 385.0, 434.0, 400.0, 442.0, 8.0, 435.0),
        make_styled_span("0.89", 458.0, 434.0, 482.0, 442.0, 8.0, 435.0),
        make_styled_span("Mutton", 245.0, 399.0, 285.0, 407.0, 7.0, 400.0),
        make_styled_span("Other", 445.0, 399.0, 480.0, 407.0, 7.0, 400.0),
        make_styled_span("Cases", 210.0, 388.0, 240.0, 395.0, 7.0, 389.0),
        make_styled_span("OR", 295.0, 388.0, 315.0, 395.0, 7.0, 389.0),
        make_styled_span("Cases", 410.0, 388.0, 440.0, 395.0, 7.0, 389.0),
        make_styled_span("OR", 495.0, 388.0, 515.0, 395.0, 7.0, 389.0),
        make_styled_span("Low", 70.0, 360.0, 95.0, 368.0, 8.0, 361.0),
        make_styled_span("31", 215.0, 360.0, 230.0, 368.0, 8.0, 361.0),
        make_styled_span("0.90", 292.0, 360.0, 316.0, 368.0, 8.0, 361.0),
        make_styled_span("24", 415.0, 360.0, 430.0, 368.0, 8.0, 361.0),
        make_styled_span("0.82", 492.0, 360.0, 516.0, 368.0, 8.0, 361.0),
        make_styled_span("High", 70.0, 338.0, 98.0, 346.0, 8.0, 339.0),
        make_styled_span("10", 215.0, 338.0, 230.0, 346.0, 8.0, 339.0),
        make_styled_span("1.29", 292.0, 338.0, 316.0, 346.0, 8.0, 339.0),
        make_styled_span("10", 415.0, 338.0, 430.0, 346.0, 8.0, 339.0),
        make_styled_span("1.09", 492.0, 338.0, 516.0, 346.0, 8.0, 339.0),
    ];
    let used = vec![false; lines.len()];
    let existing = TableBordersCollection::new();
    let tables = detect_horizontal_rule_tables_with_rects(
        page,
        page_box,
        &spans,
        &lines,
        &[],
        &used,
        &existing,
    );
    assert_eq!(tables.len(), 2);
}

#[test]
fn cross_boundary_two_column_prose_below_closed_table_is_rejected() {
    let page = PageIndex::from_zero_based(0);
    let page_box = BBox::new(0.0, 0.0, 595.0, 842.0);
    let lines = vec![
        make_horizontal_line(178.0, 544.0, 732.0, 0.6),
        make_horizontal_line(178.0, 544.0, 711.0, 0.6),
        make_horizontal_line(178.0, 544.0, 627.0, 0.6),
    ];
    let spans = vec![
        make_bold_span("Structure", 182.0, 716.0, 224.0, 725.0, 9.0, 717.0),
        make_bold_span("a", 290.0, 716.0, 300.0, 725.0, 9.0, 717.0),
        make_bold_span("b", 400.0, 716.0, 410.0, 725.0, 9.0, 717.0),
        make_styled_span("ZB", 182.0, 680.0, 198.0, 689.0, 9.0, 681.0),
        make_styled_span("6.4266", 285.0, 680.0, 315.0, 689.0, 9.0, 681.0),
        make_styled_span("6.4266", 395.0, 680.0, 425.0, 689.0, 9.0, 681.0),
        make_styled_span("WZ", 182.0, 650.0, 198.0, 659.0, 9.0, 651.0),
        make_styled_span("4.5443", 285.0, 650.0, 315.0, 659.0, 9.0, 651.0),
        make_styled_span("4.5443", 395.0, 650.0, 425.0, 659.0, 9.0, 651.0),
        make_styled_span(
            "performed total energy of",
            51.0,
            601.0,
            170.0,
            610.0,
            10.0,
            602.0,
        ),
        make_styled_span("these", 172.7, 601.0, 192.3, 610.0, 10.0, 602.0),
        make_styled_span(
            "phases as a function of",
            196.0,
            601.0,
            290.0,
            610.0,
            10.0,
            602.0,
        ),
        make_styled_span(
            "53.2 GPa, which is close to",
            306.0,
            601.0,
            540.0,
            610.0,
            10.0,
            602.0,
        ),
        make_styled_span(
            "relations were fit to the",
            178.0,
            588.0,
            288.0,
            597.0,
            10.0,
            589.0,
        ),
        make_styled_span(
            "46 GPa and 48.98 GPa values",
            306.0,
            588.0,
            540.0,
            597.0,
            10.0,
            589.0,
        ),
    ];
    let used = vec![false; lines.len()];
    let existing = TableBordersCollection::new();
    let tables = detect_horizontal_rule_tables_with_rects(
        page,
        page_box,
        &spans,
        &lines,
        &[],
        &used,
        &existing,
    );
    assert_eq!(tables.len(), 1);
    assert_eq!(tables[0].table.row_count(), 3);
    assert!(tables[0].table.bbox.bottom.0 >= 624.0);
}

#[test]
fn zebra_shaded_rows_below_header_are_not_truncated() {
    let page = PageIndex::from_zero_based(0);
    let blue = Rgba {
        r: 229,
        g: 245,
        b: 254,
        a: 255,
    };
    let gray = Rgba {
        r: 239,
        g: 239,
        b: 239,
        a: 255,
    };
    let rects = vec![
        make_filled_rect(61.5, 171.8, 550.5, 189.0, blue),
        make_filled_rect(61.5, 137.2, 550.5, 154.5, gray),
        make_filled_rect(61.5, 102.8, 550.5, 120.0, gray),
        make_filled_rect(61.5, 68.2, 550.5, 85.5, gray),
    ];
    let spans = vec![
        make_bold_span("Number of Atoms", 127.0, 176.7, 240.0, 185.8, 8.2, 178.0),
        make_bold_span("Prefix Name", 368.0, 176.7, 488.0, 185.8, 8.2, 178.0),
        make_styled_span("1", 182.0, 158.7, 186.0, 167.8, 8.2, 160.0),
        make_styled_span("mono-", 415.0, 158.7, 440.0, 167.8, 8.2, 160.0),
        make_styled_span("2", 182.0, 141.5, 186.0, 150.6, 8.2, 143.0),
        make_styled_span("di-", 424.0, 141.5, 433.0, 150.6, 8.2, 143.0),
        make_styled_span("3", 182.0, 124.2, 186.0, 133.3, 8.2, 126.0),
        make_styled_span("tri-", 423.0, 124.2, 433.0, 133.3, 8.2, 126.0),
        make_styled_span("4", 182.0, 107.0, 186.0, 116.1, 8.2, 109.0),
        make_styled_span("tetra-", 419.0, 107.0, 437.0, 116.1, 8.2, 109.0),
        make_styled_span("5", 182.0, 89.7, 186.0, 98.8, 8.2, 91.0),
        make_styled_span("penta-", 418.0, 89.7, 438.0, 98.8, 8.2, 91.0),
        make_styled_span("6", 182.0, 72.5, 186.0, 81.6, 8.2, 74.0),
        make_styled_span("hexa-", 419.0, 72.5, 437.0, 81.6, 8.2, 74.0),
    ];
    let existing = TableBordersCollection::new();
    let tables = detect_shaded_header_tables(page, &spans, &[], &rects, &[], &existing);
    assert_eq!(tables.len(), 1);
    assert_eq!(tables[0].table.row_count(), 7);
    assert_eq!(tables[0].table.col_count, 2);
}

#[test]
fn wrapped_lookup_table_with_identical_bordered_headers_is_not_split() {
    let xs = [40.0, 130.0, 185.0, 270.0, 360.0, 415.0, 470.0];
    let ys = [700.0, 684.0, 668.0, 652.0, 636.0];
    let rows: [&[&str]; 4] = [
        &["有机液体", "X", "Y", "有机液体", "X", "Y"],
        &["乙炔", "20.8", "10.1", "甲酸乙酯", "37.6", "68.4"],
        &["乙烷", "10.8", "4.4", "甲酸丙酯", "33.8", "66.7"],
        &["乙烯", "17.0", "3.5", "丙烷", "14.2", "12.2"],
    ];
    let table = build_synthetic_table(&xs, &ys, &rows);
    let nodes = split_finalized_table(table);
    assert_eq!(nodes.len(), 1);
}

#[test]
fn repeated_data_values_in_body_rows_do_not_trigger_header_split() {
    let xs = [40.0, 120.0, 170.0, 220.0, 280.0, 380.0];
    let ys = [700.0, 684.0, 668.0, 652.0, 636.0, 620.0, 604.0];
    let rows: [&[&str]; 6] = [
        &["PG-12", "6", "-", "20", "AP ammo"],
        &["PG-13", "7", "-", "20", "AP ammo"],
        &["PG-14", "8", "-", "20", "AP ammo"],
        &["FG-14", "9", "-", "20", "AP ammo"],
        &["FG-15", "10", "-", "20", "AP ammo"],
        &["Autocannon", "3", "+10", "20", "AP ammo"],
    ];
    let table = build_synthetic_table(&xs, &ys, &rows);
    let nodes = split_finalized_table(table);
    assert_eq!(nodes.len(), 1);
}
