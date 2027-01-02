mod support;

use opendataloader_rs::{
    layout::{
        analyze_document,
        header_footer::process_headers_and_footers,
        table::{
            bordered::{check_neighbor_tables_with_page_boxes, merge_neighbor_tables},
            grid,
        },
    },
    model::*,
};
use support::mock_page::{
    make_horizontal_line, make_raw_document, make_raw_page, make_raw_span, make_text_line,
    make_vertical_line,
};

fn sample_table(page: u32) -> Table {
    let index = PageIndex::from_zero_based(page);
    let mut cells = Vec::new();
    for row in 0..3 {
        for col in 0..2 {
            let top = [710.0, 680.0, 400.0][row];
            let bottom = [680.0, 400.0, 120.0][row];
            let left = 60.0 + col as f32 * 220.0;
            let mut cell = TableCell::new(
                index,
                row,
                col,
                1,
                1,
                BBox::new(left, bottom, left + 220.0, top),
            );
            let value = match (row, col) {
                (0, 0) => "Parameter".to_owned(),
                (0, _) => "Value".to_owned(),
                (_, 0) => format!("P{page}-{row}"),
                _ => format!("{}", 100 + page * 2 + row as u32),
            };
            cell.contents.push(LayoutNode::TextLine(make_text_line(
                page,
                &value,
                left + 5.0,
                bottom + 5.0,
                left + 90.0,
                bottom + 15.0,
                10.0,
                bottom + 5.0,
            )));
            if row == 0 {
                cell.kind = TableCellKind::Header;
            }
            cells.push(cell);
        }
    }
    let mut table = Table::from_cells(index, 3, 2, cells).unwrap();
    table.rows[0].is_header_row = true;
    table.id = Some(NodeId(page as usize + 1));
    table
}

#[test]
fn alternating_fraction_folios_do_not_interrupt_six_page_table() {
    let mut pages: Vec<_> = (0..6)
        .map(|p| {
            let footer = if p % 2 == 0 {
                format!("DS9773 Rev 5 {}/93", p + 1)
            } else {
                format!("{}/93 DS9773 Rev 5", p + 1)
            };
            vec![
                LayoutNode::Table(sample_table(p)),
                LayoutNode::TextLine(make_text_line(
                    p, &footer, 60.0, 88.0, 500.0, 98.0, 9.0, 88.0,
                )),
            ]
        })
        .collect();
    let boxes = [Some(BBox::new(0.0, 0.0, 600.0, 800.0)); 6];
    process_headers_and_footers(&mut pages, &boxes);
    assert!(pages.iter().all(|page| {
        page.iter()
            .any(|node| matches!(node, LayoutNode::HeaderFooter(_)))
    }));
    check_neighbor_tables_with_page_boxes(&mut pages, &boxes);
    merge_neighbor_tables(&mut pages);
    let tables: Vec<_> = pages
        .iter()
        .flatten()
        .filter_map(|node| {
            if let LayoutNode::Table(table) = node {
                Some(table)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(tables.len(), 1);
    let table = tables[0];
    assert_eq!(
        (
            table.row_count(),
            table.col_count(),
            table.end_page.one_based()
        ),
        (13, 2, 6)
    );
    assert_eq!(table.page_segments.len(), 6);
    assert_eq!(table.cell_at(12, 0).unwrap().text(), "P5-2");
    assert!(table.verify_topology());
}

#[test]
fn separate_total_page_counts_are_not_normalized_to_one_footer() {
    let mut pages: Vec<_> = (0..3)
        .map(|p| {
            vec![
                LayoutNode::TextLine(make_text_line(
                    p,
                    "Body text",
                    60.0,
                    400.0,
                    300.0,
                    412.0,
                    12.0,
                    400.0,
                )),
                LayoutNode::TextLine(make_text_line(
                    p,
                    &format!("DS9773 Rev 5 {}/{}", p + 1, 90 + p),
                    60.0,
                    108.0,
                    500.0,
                    118.0,
                    12.0,
                    108.0,
                )),
            ]
        })
        .collect();
    process_headers_and_footers(&mut pages, &[Some(BBox::new(0.0, 0.0, 600.0, 900.0)); 3]);
    assert!(pages.iter().all(|page| {
        page.iter().any(
            |node| matches!(node, LayoutNode::TextLine(line) if line.text().contains("DS9773")),
        )
    }));
}

#[test]
fn distant_collinear_groups_cannot_bridge_a_diagram_and_a_closed_grid() {
    let mut lines = Vec::new();
    for y in [100.0, 140.0, 180.0, 220.0, 260.0] {
        lines.push(make_horizontal_line(50.0, 500.0, y, 0.48));
    }
    for x in [50.0, 150.0, 309.48, 500.0] {
        lines.push(make_vertical_line(x, 100.0, 260.0, 0.48));
    }
    lines.extend([
        make_vertical_line(308.4, 708.0, 710.0, 0.762),
        make_vertical_line(309.17, 652.0, 720.0, 0.763),
        make_horizontal_line(290.0, 350.0, 652.0, 0.76),
    ]);
    let grids = grid::detect_page_grids(
        PageIndex::from_zero_based(0),
        BBox::new(0.0, 0.0, 600.0, 842.0),
        &lines,
        &[],
    );
    let table = grids
        .grids
        .iter()
        .find(|grid| grid.table.row_count() == 4 && grid.table.col_count() == 3)
        .expect("the lower closed table must survive");
    assert!(table.table.bbox.top.0 < 261.0);
    assert!(table.table.verify_topology());
}

fn span(text: &str, x: f32, y: f32, width: f32) -> TextSpan {
    make_raw_span(text, x, y, x + width, y + 10.0, 10.0, y)
}

#[test]
fn sparse_result_rows_with_long_method_names_keep_their_values() {
    let mut texts = vec![span("Method", 80.0, 704.0, 40.0)];
    for (i, label) in ["Dev", "Test", "Dev A", "Dev B"].iter().enumerate() {
        texts.push(span(label, 300.0 + i as f32 * 60.0, 704.0, 25.0));
    }
    for row in 0..7 {
        let y = 680.0 - row as f32 * 14.0;
        texts.push(span(
            &format!("Descriptive method with author reference {row}"),
            80.0,
            y,
            180.0,
        ));
        for col in 0..4 {
            texts.push(span(
                if col == row % 4 { "69.4" } else { "-" },
                300.0 + col as f32 * 60.0,
                y,
                20.0,
            ));
        }
    }
    let mut page = make_raw_page(0, 600.0, 842.0, texts);
    page.lines = [724.0, 697.0, 586.0]
        .into_iter()
        .map(|y| make_horizontal_line(75.0, 525.0, y, 0.6))
        .collect();
    let doc = analyze_document(&make_raw_document(vec![page]), &LayoutConfig::default());
    let tables: Vec<_> = doc.pages[0]
        .nodes
        .iter()
        .filter_map(|n| {
            if let LayoutNode::Table(t) = n {
                Some(t)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(tables.len(), 1);
    let table = tables[0];
    assert_eq!((table.row_count(), table.col_count()), (8, 5));
    for row in 0..7 {
        assert_eq!(table.cell_at(row + 1, row % 4 + 1).unwrap().text(), "69.4");
    }
    assert!(table.verify_topology());
}

#[test]
fn prose_above_a_callout_is_not_invented_as_a_multicolumn_header() {
    let texts = vec![
        span("context. Ideally, this", 90.0, 404.0, 95.0),
        span("evaluation should be performed", 197.0, 404.0, 145.0),
        span("together with other", 353.0, 404.0, 87.0),
        span("stakeholders to", 454.0, 404.0, 66.0),
        span(
            "ensure all previously identified problems are resolved to everyone's satisfaction.",
            90.0,
            390.0,
            430.0,
        ),
        span(
            "The most accurate model is not necessarily the one with the",
            197.0,
            350.0,
            322.0,
        ),
        span("least harmful impact.", 197.0, 336.0, 110.0),
    ];
    let mut page = make_raw_page(0, 612.0, 792.0, texts);
    page.lines = vec![
        make_horizontal_line(90.0, 522.0, 373.0, 0.5),
        make_horizontal_line(90.0, 522.0, 306.0, 0.5),
        make_vertical_line(90.0, 306.0, 373.0, 0.5),
        make_vertical_line(522.0, 306.0, 373.0, 0.5),
    ];
    let doc = analyze_document(&make_raw_document(vec![page]), &LayoutConfig::default());
    assert!(
        !doc.pages[0]
            .nodes
            .iter()
            .any(|n| matches!(n, LayoutNode::Table(t) if t.col_count() > 1))
    );
    assert!(
        opendataloader_rs::layout::collect_page_text(&doc.pages[0].nodes)
            .contains("evaluation should be performed")
    );
}

#[test]
fn ruled_subgroup_splits_settings_from_a_wrapped_shared_model_label() {
    let mut texts = vec![span("Method", 80.0, 704.0, 40.0)];
    for (i, label) in ["Dev", "Test", "Dev A", "Dev B"].iter().enumerate() {
        texts.push(span(label, 300.0 + i as f32 * 60.0, 704.0, 25.0));
    }
    for row in 0..7 {
        let y = 680.0 - row as f32 * 14.0;
        texts.push(span(
            &format!("Descriptive method with author reference {row}"),
            80.0,
            y,
            180.0,
        ));
        for col in 0..4 {
            texts.push(span("69.4", 300.0 + col as f32 * 60.0, y, 20.0));
        }
    }
    texts.push(span("Group-X", 80.0, 568.0, 60.0));
    texts.push(span("(generator)", 80.0, 554.0, 75.0));
    for row in 0..3 {
        let y = 574.0 - row as f32 * 14.0;
        texts.push(span(&format!("Setting {row}"), 180.0, y, 80.0));
        for col in 0..4 {
            texts.push(span("77.2", 300.0 + col as f32 * 60.0, y, 20.0));
        }
    }
    let mut page = make_raw_page(0, 600.0, 842.0, texts);
    page.lines = [724.0, 697.0, 586.0, 530.0]
        .into_iter()
        .map(|y| make_horizontal_line(75.0, 525.0, y, 0.6))
        .collect();
    let doc = analyze_document(&make_raw_document(vec![page]), &LayoutConfig::default());
    let table = doc.pages[0]
        .nodes
        .iter()
        .find_map(|node| {
            if let LayoutNode::Table(table) = node {
                Some(table)
            } else {
                None
            }
        })
        .expect("one structured results table");
    assert_eq!((table.row_count(), table.col_count()), (11, 6));
    let group = table.cell_at(8, 0).unwrap();
    assert_eq!(group.row_span, 3);
    assert!(group.text().contains("Group-X"));
    assert!(group.text().contains("generator"));
    assert_eq!(table.cell_at(1, 0).unwrap().col_span, 2);
    for row in 0..3 {
        assert_eq!(
            table.cell_at(8 + row, 1).unwrap().text(),
            format!("Setting {row}")
        );
        assert_eq!(table.cell_at(8 + row, 2).unwrap().text(), "77.2");
    }
    assert!(table.verify_topology());
}

#[test]
fn top_captioned_pin_diagram_remains_whole_above_a_real_table() {
    let mut texts = vec![
        span("Figure 6. Controller pinout", 200.0, 738.0, 160.0),
        span("Table 11. Pin symbol definitions", 180.0, 478.0, 200.0),
    ];
    let mut lines = vec![
        make_horizontal_line(110.0, 520.0, 730.0, 0.5),
        make_horizontal_line(110.0, 520.0, 500.0, 0.5),
        make_vertical_line(110.0, 500.0, 730.0, 0.5),
        make_vertical_line(520.0, 500.0, 730.0, 0.5),
    ];
    for row in 0..12 {
        let y = 700.0 - row as f32 * 14.0;
        texts.extend([
            span(&format!("PC{row}"), 125.0, y, 55.0),
            span(&format!("{}", row + 1), 200.0, y, 12.0),
            span(&format!("{}", 36 - row), 405.0, y, 12.0),
            span(&format!("PA{}", 14 - row), 440.0, y, 55.0),
        ]);
        lines.push(make_horizontal_line(215.0, 230.0, y + 4.0, 0.5));
        lines.push(make_horizontal_line(385.0, 400.0, y + 4.0, 0.5));
    }
    texts.push(span("LQFP48", 290.0, 620.0, 45.0));
    for (row, values) in [
        ["Symbol", "Description"],
        ["VDD", "Supply"],
        ["VSS", "Ground"],
    ]
    .iter()
    .enumerate()
    {
        let y = 448.0 - row as f32 * 25.0;
        texts.push(span(values[0], 125.0, y, 40.0));
        texts.push(span(values[1], 285.0, y, 70.0));
    }
    for y in [470.0, 440.0, 415.0, 390.0] {
        lines.push(make_horizontal_line(110.0, 520.0, y, 0.5));
    }
    for x in [110.0, 270.0, 520.0] {
        lines.push(make_vertical_line(x, 390.0, 470.0, 0.5));
    }
    let mut page = make_raw_page(0, 612.0, 842.0, texts);
    page.lines = lines;
    let config = LayoutConfig {
        figure_detection: FigureDetectionMode::DetectAndIsolate,
        ..LayoutConfig::default()
    };
    let doc = analyze_document(&make_raw_document(vec![page]), &config);
    let nodes = &doc.pages[0].nodes;
    let figures: Vec<_> = nodes
        .iter()
        .filter_map(|n| {
            if let LayoutNode::Figure(f) = n {
                Some(f)
            } else {
                None
            }
        })
        .collect();
    assert!(
        figures
            .iter()
            .any(|f| f.bbox.top.0 >= 729.0 && f.bbox.bottom.0 <= 501.0)
    );
    let tables: Vec<_> = nodes
        .iter()
        .filter_map(|n| {
            if let LayoutNode::Table(t) = n {
                Some(t)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(tables.len(), 1);
    assert_eq!((tables[0].row_count(), tables[0].col_count()), (3, 2));
    assert_eq!(tables[0].cell_at(1, 0).unwrap().text(), "VDD");
    assert!(tables[0].verify_topology());
}

#[test]
fn chinese_revision_headers_protect_version_numbers_from_axis_detection() {
    let mut texts = vec![
        span("日期", 70.0, 680.0, 20.0),
        span("版本", 175.0, 680.0, 20.0),
        span("发布说明", 230.0, 680.0, 40.0),
    ];
    let mut page = make_raw_page(0, 600.0, 842.0, Vec::new());
    for (row, (date, version)) in [
        ("2022-11-15", "V1.3"),
        ("2022-04-13", "V1.2"),
        ("2021-10-26", "V1.1"),
        ("2021-05-28", "V1.0"),
        ("2021-02-23", "V0.8"),
    ]
    .iter()
    .enumerate()
    {
        let y = 620.0 - row as f32 * 110.0;
        texts.extend([
            span(date, 70.0, y, 65.0),
            span(version, 175.0, y, 30.0),
            span("更新图", 235.0, y, 30.0),
            span("ESP32-C3功能框图", 270.0, y, 120.0),
        ]);
        page.line_arts.push(BBox::new(230.0, y, 233.0, y + 3.0));
    }
    page.texts = texts;
    for y in [700.0, 670.0, 560.0, 450.0, 340.0, 230.0, 120.0] {
        page.lines.push(make_horizontal_line(60.0, 540.0, y, 0.5));
    }
    for x in [60.0, 160.0, 220.0, 540.0] {
        page.lines.push(make_vertical_line(x, 120.0, 700.0, 0.5));
    }
    let config = LayoutConfig {
        figure_detection: FigureDetectionMode::DetectAndIsolate,
        ..LayoutConfig::default()
    };
    let doc = analyze_document(&make_raw_document(vec![page]), &config);
    let tables: Vec<_> = doc.pages[0]
        .nodes
        .iter()
        .filter_map(|n| {
            if let LayoutNode::Table(t) = n {
                Some(t)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(tables.len(), 1);
    assert_eq!((tables[0].row_count(), tables[0].col_count()), (6, 3));
    assert_eq!(tables[0].cell_at(1, 1).unwrap().text(), "V1.3");
    assert_eq!(tables[0].cell_at(5, 0).unwrap().text(), "2021-02-23");
    assert!(tables[0].verify_topology());
}

#[test]
fn nibble_spacing_does_not_split_a_declared_binary_word_into_columns() {
    let mut texts = vec![
        span("Input", 60.0, 680.0, 40.0),
        span("Code (D15:D0)", 190.0, 680.0, 100.0),
    ];
    let words = [
        ["0111", "1101", "0000", "0000"],
        ["0000", "0000", "0000", "0001"],
        ["1111", "1111", "1111", "1110"],
    ];
    for (row, word) in words.iter().enumerate() {
        let y = 650.0 - row as f32 * 25.0;
        texts.push(span(&format!("Record {row}"), 60.0, y, 60.0));
        for (chunk, bits) in word.iter().enumerate() {
            texts.push(span(bits, 170.0 + chunk as f32 * 35.0, y, 25.0));
        }
    }
    let mut page = make_raw_page(0, 600.0, 842.0, texts);
    for y in [700.0, 670.0, 645.0, 620.0, 595.0] {
        page.lines.push(make_horizontal_line(50.0, 450.0, y, 0.5));
    }
    for x in [50.0, 150.0, 450.0] {
        page.lines.push(make_vertical_line(x, 595.0, 700.0, 0.5));
    }
    let doc = analyze_document(&make_raw_document(vec![page]), &LayoutConfig::default());
    let table = doc.pages[0]
        .nodes
        .iter()
        .find_map(|n| {
            if let LayoutNode::Table(t) = n {
                Some(t)
            } else {
                None
            }
        })
        .unwrap();
    assert_eq!((table.row_count(), table.col_count()), (4, 2));
    for (row, word) in words.iter().enumerate() {
        assert_eq!(
            table
                .cell_at(row + 1, 1)
                .unwrap()
                .text()
                .split_whitespace()
                .collect::<String>(),
            word.concat()
        );
    }
    assert!(table.verify_topology());
}

#[test]
fn a_word_width_hint_does_not_hide_two_complete_binary_fields() {
    let mut texts = vec![
        span("Input", 60.0, 680.0, 40.0),
        span("Code (15:0)", 190.0, 680.0, 90.0),
    ];
    for row in 0..3 {
        let y = 650.0 - row as f32 * 25.0;
        texts.extend([
            span(&format!("Record {row}"), 60.0, y, 60.0),
            span("0111110100000000", 170.0, y, 80.0),
            span("0000000000000001", 300.0, y, 80.0),
        ]);
    }
    let mut page = make_raw_page(0, 600.0, 842.0, texts);
    for y in [700.0, 670.0, 645.0, 620.0, 595.0] {
        page.lines.push(make_horizontal_line(50.0, 450.0, y, 0.5));
    }
    for x in [50.0, 150.0, 450.0] {
        page.lines.push(make_vertical_line(x, 595.0, 700.0, 0.5));
    }
    let doc = analyze_document(&make_raw_document(vec![page]), &LayoutConfig::default());
    let table = doc.pages[0]
        .nodes
        .iter()
        .find_map(|n| {
            if let LayoutNode::Table(t) = n {
                Some(t)
            } else {
                None
            }
        })
        .unwrap();
    assert_eq!(table.col_count(), 3);
    assert_eq!(table.cell_at(1, 1).unwrap().text(), "0111110100000000");
    assert_eq!(table.cell_at(1, 2).unwrap().text(), "0000000000000001");
    assert!(table.verify_topology());
}

fn two_record_group(second_label: &str) -> Table {
    let mut texts = vec![
        span("Method", 80.0, 704.0, 40.0),
        span("Setting", 220.0, 704.0, 40.0),
        span("Score", 370.0, 704.0, 40.0),
    ];
    for (row, label) in ["Model-A", second_label].iter().enumerate() {
        let y = 680.0 - row as f32 * 14.0;
        texts.extend([
            span(label, 80.0, y, 70.0),
            span(&format!("Setting {row}"), 220.0, y, 75.0),
            span("78.2", 370.0, y, 25.0),
        ]);
    }
    for row in 0..2 {
        let y = 630.0 - row as f32 * 14.0;
        texts.extend([
            span(&format!("Baseline {row}"), 80.0, y, 70.0),
            span("Default", 220.0, y, 75.0),
            span("69.4", 370.0, y, 25.0),
        ]);
    }
    let mut page = make_raw_page(0, 600.0, 842.0, texts);
    page.lines = [724.0, 697.0, 650.0, 600.0]
        .into_iter()
        .map(|y| make_horizontal_line(75.0, 425.0, y, 0.6))
        .collect();
    let doc = analyze_document(&make_raw_document(vec![page]), &LayoutConfig::default());
    doc.pages[0]
        .nodes
        .iter()
        .find_map(|node| match node {
            LayoutNode::Table(t) => Some(t.clone()),
            _ => None,
        })
        .expect("one results table")
}

#[test]
fn parenthetical_group_suffix_spans_two_quantitative_records() {
    let table = two_record_group("(variant)");
    assert_eq!((table.row_count(), table.col_count()), (5, 3));
    let group = table.cell_at(1, 0).unwrap();
    assert_eq!(group.row_span, 2);
    assert!(group.text().contains("Model-A"));
    assert!(group.text().contains("(variant)"));
    assert_eq!(table.cell_at(2, 1).unwrap().text(), "Setting 1");
    assert!(table.verify_topology());
}

#[test]
fn distinct_record_labels_in_one_ruled_slot_stay_separate() {
    let table = two_record_group("Model-B");
    assert_eq!(table.cell_at(1, 0).unwrap().row_span, 1);
    assert_eq!(table.cell_at(2, 0).unwrap().text(), "Model-B");
    assert!(table.verify_topology());
}
