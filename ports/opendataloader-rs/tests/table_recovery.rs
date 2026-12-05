mod support;

use opendataloader_rs::{
    layout::{
        analyze_document,
        table::{
            TableBordersCollection,
            bordered::{self, TableInputItem, TableProcessContext},
            grid,
        },
    },
    model::{BBox, LayoutConfig, LayoutNode, PageIndex, StyledSpan, Table},
};
use support::mock_page::{
    make_horizontal_line, make_raw_document, make_raw_page, make_raw_span, make_vertical_line,
};

fn only_table(nodes: &[LayoutNode]) -> &Table {
    let tables: Vec<_> = nodes
        .iter()
        .filter_map(|n| match n {
            LayoutNode::Table(t) => Some(t),
            _ => None,
        })
        .collect();
    assert_eq!(tables.len(), 1, "expected one table: {nodes:?}");
    assert!(tables[0].verify_topology());
    tables[0]
}

#[test]
fn borderless_wrapped_header_is_one_logical_row() {
    let mut spans = vec![
        make_raw_span("Time t", 60.0, 700.0, 90.0, 710.0, 9.0, 700.0),
        make_raw_span(
            "Observed returns on portfolio",
            140.0,
            705.0,
            275.0,
            715.0,
            9.0,
            705.0,
        ),
        make_raw_span("over time", 175.0, 694.0, 220.0, 704.0, 9.0, 694.0),
        make_raw_span(
            "Observed returns on investment",
            320.0,
            705.0,
            470.0,
            715.0,
            9.0,
            705.0,
        ),
        make_raw_span("over time", 360.0, 694.0, 405.0, 704.0, 9.0, 694.0),
    ];
    for (i, row) in [
        ["2012", "10%", "7%"],
        ["2013", "6%", "8%"],
        ["2014", "7%", "5%"],
    ]
    .iter()
    .enumerate()
    {
        let y = 674.0 - i as f32 * 18.0;
        for (text, x) in row.iter().zip([60.0, 195.0, 380.0]) {
            spans.push(make_raw_span(text, x, y, x + 23.0, y + 10.0, 9.0, y));
        }
    }
    let doc = analyze_document(
        &make_raw_document(vec![make_raw_page(0, 612.0, 792.0, spans)]),
        &LayoutConfig::default(),
    );
    let table = only_table(&doc.pages[0].nodes);
    assert_eq!((table.row_count(), table.col_count()), (4, 3));
    assert_eq!(table.cell_at(0, 0).unwrap().text(), "Time t");
    assert!(table.cell_at(0, 1).unwrap().text().contains("over time"));
    assert_eq!(table.cell_at(1, 0).unwrap().text(), "2012");
    assert_eq!(table.cell_at(3, 2).unwrap().text(), "5%");
}

#[test]
fn borderless_multilevel_header_is_not_flattened_as_wrapped_text() {
    let mut spans = Vec::new();
    for (i, row) in [
        ["Port", "Ship", "Calls"],
        ["", "Foreign", "Domestic"],
        ["MANILA", "2454", "6125"],
        ["CEBU", "1138", "79500"],
        ["DAVAO", "750", "17807"],
    ]
    .iter()
    .enumerate()
    {
        let y = 700.0 - i as f32 * 16.0;
        for (text, x) in row.iter().zip([60.0, 200.0, 300.0]) {
            if text.is_empty() {
                continue;
            }
            let mut span = make_raw_span(text, x, y, x + 40.0, y + 11.0, 9.0, y);
            if i == 0 {
                span.is_bold = true;
                span.font_weight = Some(700);
            }
            spans.push(span);
        }
    }
    let doc = analyze_document(
        &make_raw_document(vec![make_raw_page(0, 612.0, 792.0, spans)]),
        &LayoutConfig::default(),
    );
    let table = only_table(&doc.pages[0].nodes);
    assert_eq!((table.row_count(), table.col_count()), (5, 3));
    assert_eq!(table.cell_at(1, 1).unwrap().text(), "Foreign");
    assert_eq!(table.cell_at(2, 0).unwrap().text(), "MANILA");
}

#[test]
fn ruled_table_keeps_staggered_wrapped_cells_in_their_rows() {
    let mut spans = vec![
        make_raw_span("Communication", 60.0, 710.0, 130.0, 720.0, 10.0, 710.0),
        make_raw_span("Channel", 60.0, 699.0, 100.0, 709.0, 10.0, 699.0),
        make_raw_span("Medium", 185.0, 704.0, 230.0, 714.0, 10.0, 704.0),
        make_raw_span("Examples", 300.0, 704.0, 345.0, 714.0, 10.0, 704.0),
    ];
    for (i, label) in ["Direct", "Indirect", "Public"].iter().enumerate() {
        let y = 677.0 - i as f32 * 34.0;
        for (text, x, bottom, width) in [
            (*label, 60.0, y, 35.0),
            ("communications", 60.0, y - 11.0, 75.0),
            ("Physical or digital", 185.0, y - 5.0, 90.0),
            ("websites, videos, news", 300.0, y, 110.0),
            ("articles, newsletters", 300.0, y - 11.0, 100.0),
        ] {
            spans.push(make_raw_span(
                text,
                x,
                bottom,
                x + width,
                bottom + 10.0,
                10.0,
                bottom,
            ));
        }
    }
    let mut page = make_raw_page(0, 612.0, 792.0, spans);
    page.lines = [694.0, 660.0, 626.0, 592.0]
        .into_iter()
        .map(|y| make_horizontal_line(50.0, 500.0, y, 0.8))
        .collect();
    let doc = analyze_document(&make_raw_document(vec![page]), &LayoutConfig::default());
    let table = only_table(&doc.pages[0].nodes);
    assert_eq!((table.row_count(), table.col_count()), (4, 3));
    assert_eq!(table.cell_at(0, 0).unwrap().text(), "Communication Channel");
    assert_eq!(
        table.cell_at(2, 0).unwrap().text(),
        "Indirect communications"
    );
    assert!(
        table
            .cell_at(2, 2)
            .unwrap()
            .text()
            .contains("articles, newsletters")
    );
}

#[test]
fn two_rules_recover_empty_body_column_and_wrapped_last_row() {
    let mut spans = vec![];
    for (text, x, width) in [
        ("Version", 60.0, 40.0),
        ("Date", 140.0, 25.0),
        ("Change", 220.0, 40.0),
        ("Affected Sections", 400.0, 90.0),
    ] {
        spans.push(make_raw_span(text, x, 710.0, x + width, 720.0, 10.0, 710.0));
    }
    for (text, x, y, width) in [
        ("1.0", 60.0, 681.0, 15.0),
        ("April 30,", 140.0, 686.0, 40.0),
        ("2022", 140.0, 675.0, 23.0),
        ("Original", 220.0, 681.0, 40.0),
        ("1.1", 60.0, 647.0, 15.0),
        ("June 3,", 140.0, 652.0, 35.0),
        ("2022", 140.0, 641.0, 23.0),
        ("Small edits for clarity", 220.0, 652.0, 110.0),
        ("on licensing.", 220.0, 641.0, 65.0),
        ("1. Introduction", 400.0, 652.0, 75.0),
        ("to Resources", 400.0, 641.0, 65.0),
    ] {
        spans.push(make_raw_span(text, x, y, x + width, y + 10.0, 10.0, y));
    }
    let mut page = make_raw_page(0, 612.0, 792.0, spans);
    page.lines = [704.0, 670.0]
        .into_iter()
        .map(|y| make_horizontal_line(50.0, 520.0, y, 0.8))
        .collect();
    let doc = analyze_document(&make_raw_document(vec![page]), &LayoutConfig::default());
    let table = only_table(&doc.pages[0].nodes);
    assert_eq!((table.row_count(), table.col_count()), (3, 4));
    assert_eq!(table.cell_at(0, 3).unwrap().text(), "Affected Sections");
    assert_eq!(table.cell_at(1, 3).unwrap().text(), "");
    assert_eq!(table.cell_at(1, 1).unwrap().text(), "April 30, 2022");
    assert_eq!(
        table.cell_at(2, 3).unwrap().text(),
        "1. Introduction to Resources"
    );
}

#[test]
fn wide_cell_split_uses_glyph_positions_and_keeps_decimal_values() {
    for leader in ["...", "···", "………"] {
        let mut spans = Vec::new();
        for y in [726.0, 706.0] {
            for (text, x) in [("Item", 60.0), ("Current", 220.0), ("Previous", 320.0)] {
                spans.push(make_raw_span(text, x, y, x + 40.0, y + 9.0, 8.0, y));
            }
        }
        for i in 0..4 {
            let y = 682.0 - i as f32 * 18.0;
            let mut span = make_raw_span(
                &format!("WWW{leader}12.50  7.25"),
                60.0,
                y,
                340.0,
                y + 9.0,
                8.0,
                y,
            );
            span.symbol_ends = vec![
                60.0, 70.0, 80.0, 90.0, 120.0, 150.0, 220.0, 225.0, 230.0, 235.0, 240.0, 245.0,
                280.0, 320.0, 325.0, 330.0, 335.0, 340.0,
            ];
            spans.push(span);
        }
        let mut page = make_raw_page(0, 612.0, 792.0, spans);
        page.lines = [740.0, 720.0, 700.0, 600.0]
            .into_iter()
            .map(|y| make_horizontal_line(50.0, 400.0, y, 0.8))
            .collect();
        for x in [50.0, 400.0] {
            page.lines.push(make_vertical_line(x, 600.0, 740.0, 0.8));
        }
        for x in [200.0, 300.0] {
            page.lines.push(make_vertical_line(x, 700.0, 740.0, 0.8));
        }
        // Bypass text filtering, which can split wide spaces before this stage.
        // Exercise the recovery path on the original glyph-positioned span.
        let config = LayoutConfig::default();
        let page_index = PageIndex::from_zero_based(0);
        let detected = grid::detect_page_grids(
            page_index,
            BBox::new(0.0, 0.0, 612.0, 792.0),
            &page.lines,
            &vec![false; page.lines.len()],
        );
        let mut borders = TableBordersCollection::from_grids(detected.grids);
        let items = page
            .texts
            .iter()
            .map(|s| TableInputItem::Span(StyledSpan::from_raw(s)))
            .collect();
        let output = bordered::process_table_borders(
            items,
            &mut borders,
            &TableProcessContext {
                page: page_index,
                rects: &[],
                links: &[],
                config: &config,
                demote_one_cell: true,
            },
        );
        let table = only_table(&output.emitted_nodes);
        assert_eq!(
            (table.row_count(), table.col_count()),
            (6, 3),
            "leader {leader}"
        );
        for r in 2..6 {
            assert_eq!(table.cell_at(r, 0).unwrap().text(), "WWW");
            assert_eq!(table.cell_at(r, 1).unwrap().text(), "12.50");
            assert_eq!(table.cell_at(r, 2).unwrap().text(), "7.25");
        }
    }
}
