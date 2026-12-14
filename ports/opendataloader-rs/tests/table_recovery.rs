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
    model::{
        BBox, FillGeometry, FillRule, FilledRect, LayoutConfig, LayoutNode, PageIndex, PaintOrder,
        PolygonPath, Pt, Rgba, StyledSpan, Table,
    },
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

fn bold_raw(
    text: &str,
    x: f32,
    y: f32,
    width: f32,
    size: f32,
) -> opendataloader_rs::model::TextSpan {
    let mut span = make_raw_span(text, x, y, x + width, y + size, size, y);
    span.is_bold = true;
    span.font_weight = Some(700);
    span
}

#[test]
fn ruled_text_table_recovers_compact_gutter_and_spanning_title() {
    let mut spans = vec![bold_raw(
        "Fish species on the Red List",
        60.0,
        710.0,
        125.0,
        10.0,
    )];
    for (i, (left, right)) in [
        ("Potosi Pupfish", "Cyprinodon alvarezi"),
        ("La Palma Pupfish", "Cyprinodon longidorsalis"),
        ("Butterfly Splitfin", "Ameca splendens"),
        ("Golden Skiffia", "Skiffia francesae"),
    ]
    .iter()
    .enumerate()
    {
        let y = 690.0 - i as f32 * 18.0;
        spans.push(make_raw_span(left, 60.0, y, 124.0, y + 10.0, 10.0, y));
        spans.push(make_raw_span(right, 132.0, y, 225.0, y + 10.0, 10.0, y));
    }
    let mut page = make_raw_page(0, 612.0, 792.0, spans);
    page.lines = vec![
        make_horizontal_line(55.0, 230.0, 724.0, 0.8),
        make_horizontal_line(55.0, 230.0, 630.0, 0.8),
    ];
    let doc = analyze_document(&make_raw_document(vec![page]), &LayoutConfig::default());
    let table = only_table(&doc.pages[0].nodes);
    assert_eq!((table.row_count(), table.col_count()), (5, 2));
    assert_eq!(table.cell_at(0, 0).unwrap().col_span, 2);
    assert_eq!(
        table.cell_at(2, 1).unwrap().text(),
        "Cyprinodon longidorsalis"
    );
    assert!(!table.rows[1].is_header_row);
}

#[test]
fn ruled_form_preserves_an_entirely_empty_answer_column() {
    let mut spans = vec![
        bold_raw("Added cation", 60.0, 700.0, 50.0, 10.0),
        bold_raw("Relative settling rate", 118.0, 700.0, 135.0, 10.0),
    ];
    for (i, text) in ["K+", "Na+", "Ca2+", "Al3+", "Check"].iter().enumerate() {
        let y = 680.0 - i as f32 * 18.0;
        spans.push(make_raw_span(text, 60.0, y, 85.0, y + 10.0, 10.0, y));
    }
    let mut page = make_raw_page(0, 612.0, 792.0, spans);
    page.lines = vec![
        make_horizontal_line(55.0, 260.0, 714.0, 0.8),
        make_horizontal_line(55.0, 260.0, 604.0, 0.8),
    ];
    let doc = analyze_document(&make_raw_document(vec![page]), &LayoutConfig::default());
    let table = only_table(&doc.pages[0].nodes);
    assert_eq!((table.row_count(), table.col_count()), (6, 2));
    for row in 1..6 {
        assert_eq!(table.cell_at(row, 1).unwrap().text(), "");
    }
}

#[test]
fn free_border_stub_does_not_create_a_phantom_row() {
    let mut page = make_raw_page(
        0,
        612.0,
        792.0,
        vec![
            bold_raw("Area", 60.0, 680.0, 40.0, 10.0),
            bold_raw("Competence", 160.0, 680.0, 80.0, 10.0),
            make_raw_span("Shared group", 60.0, 650.0, 130.0, 660.0, 10.0, 650.0),
            make_raw_span("First item", 160.0, 650.0, 230.0, 660.0, 10.0, 650.0),
            make_raw_span("Second item", 160.0, 620.0, 230.0, 630.0, 10.0, 620.0),
            make_raw_span("Other group", 60.0, 590.0, 130.0, 600.0, 10.0, 590.0),
            make_raw_span("Third item", 160.0, 590.0, 230.0, 600.0, 10.0, 590.0),
        ],
    );
    page.lines = [700.0, 670.0, 610.0, 580.0]
        .into_iter()
        .map(|y| make_horizontal_line(50.0, 350.0, y, 0.5))
        .collect();
    page.lines.extend([
        make_horizontal_line(150.0, 350.0, 640.0, 0.5),
        make_vertical_line(50.0, 580.0, 700.0, 0.5),
        make_vertical_line(350.0, 580.0, 700.0, 0.5),
        make_vertical_line(150.0, 580.0, 670.0, 0.5),
        make_vertical_line(150.0, 695.0, 700.0, 0.5),
    ]);
    let doc = analyze_document(&make_raw_document(vec![page]), &LayoutConfig::default());
    let table = only_table(&doc.pages[0].nodes);
    assert_eq!((table.row_count(), table.col_count()), (4, 2));
    assert_eq!(table.cell_at(0, 0).unwrap().col_span, 1);
    assert_eq!(table.cell_at(1, 0).unwrap().row_span, 2);
}

#[test]
fn open_grid_keeps_long_prose_cells_and_centered_row_labels() {
    let mut spans = Vec::new();
    for (label, x) in [("OCR", 170.0), ("Recommendation", 310.0), ("Search", 460.0)] {
        spans.push(make_raw_span(label, x, 720.0, x + 70.0, 730.0, 10.0, 720.0));
    }
    for (row, name) in ["Pack", "Application", "Highlight"].iter().enumerate() {
        let y = 690.0 - row as f32 * 60.0;
        spans.push(make_raw_span(
            name,
            60.0,
            y - 14.0,
            125.0,
            y - 4.0,
            10.0,
            y - 14.0,
        ));
        for x in [160.0, 300.0, 450.0] {
            for (i, text) in [
                "A description that wraps",
                "across several text lines",
                "inside one table cell",
            ]
            .iter()
            .enumerate()
            {
                let yy = y - i as f32 * 14.0;
                spans.push(make_raw_span(text, x, yy, x + 120.0, yy + 10.0, 10.0, yy));
            }
        }
    }
    let mut page = make_raw_page(0, 612.0, 792.0, spans);
    page.lines = [710.0, 650.0, 590.0]
        .into_iter()
        .map(|y| make_horizontal_line(50.0, 585.0, y, 0.7))
        .collect();
    page.lines.extend(
        [150.0, 290.0, 440.0]
            .into_iter()
            .map(|x| make_vertical_line(x, 515.0, 710.0, 0.7)),
    );
    let doc = analyze_document(&make_raw_document(vec![page]), &LayoutConfig::default());
    let table = only_table(&doc.pages[0].nodes);
    assert_eq!((table.row_count(), table.col_count()), (4, 4));
    assert_eq!(table.cell_at(2, 0).unwrap().text(), "Application");
    assert!(table.rows[0].is_header_row);
    assert!(!table.rows[1].is_header_row);
    assert!(
        table
            .cell_at(3, 3)
            .unwrap()
            .text()
            .contains("inside one table cell")
    );
}

#[test]
fn bold_row_labels_recover_text_grid_without_ruling() {
    let mut spans = [
        ("Stage", 60.0, 50.0),
        ("Function", 160.0, 60.0),
        ("Description", 260.0, 100.0),
        ("Benefit", 420.0, 60.0),
    ]
    .into_iter()
    .map(|(t, x, w)| bold_raw(t, x, 700.0, w, 10.0))
    .collect::<Vec<_>>();
    for row in 0..3 {
        let y = 660.0 - row as f32 * 40.0;
        spans.push(bold_raw("Function name", 160.0, y, 80.0, 9.0));
        spans.push(make_raw_span("Stage name", 60.0, y, 120.0, y + 9.0, 9.0, y));
        for x in [260.0, 420.0] {
            spans.push(make_raw_span(
                "Description first line",
                x,
                y,
                x + 130.0,
                y + 8.0,
                8.0,
                y,
            ));
            spans.push(make_raw_span(
                "Description tail",
                x,
                y - 14.0,
                x + 110.0,
                y - 6.0,
                8.0,
                y - 14.0,
            ));
            if row == 0 {
                spans.push(make_raw_span(
                    "Last wrapped line",
                    x,
                    636.0,
                    x + 100.0,
                    644.0,
                    8.0,
                    636.0,
                ));
            }
        }
    }
    let doc = analyze_document(
        &make_raw_document(vec![make_raw_page(0, 612.0, 792.0, spans)]),
        &LayoutConfig::default(),
    );
    let table = only_table(&doc.pages[0].nodes);
    assert_eq!((table.row_count(), table.col_count()), (4, 4));
    assert!(
        table
            .cell_at(1, 2)
            .unwrap()
            .text()
            .contains("Last wrapped line")
    );
    assert!(
        !table
            .cell_at(2, 2)
            .unwrap()
            .text()
            .contains("Last wrapped line")
    );
}

#[test]
fn captioned_one_column_table_and_following_small_table_remain_independent() {
    let mut spans = vec![make_raw_span(
        "Filtered Task Name",
        60.0,
        680.0,
        165.0,
        690.0,
        10.0,
        680.0,
    )];
    for (i, t) in [
        "task_arc_easy",
        "task_arc_hard",
        "hellaswag",
        "gsm8k",
        "winogrande",
    ]
    .iter()
    .enumerate()
    {
        let y = 655.0 - i as f32 * 14.0;
        spans.push(make_raw_span(t, 60.0, y, 175.0, y + 10.0, 10.0, y));
    }
    spans.push(make_raw_span(
        "Table 8: Filtered tasks",
        55.0,
        565.0,
        220.0,
        575.0,
        10.0,
        565.0,
    ));
    for (row, texts) in [["ARC", "MMLU", "GSM8K"], ["0.06", "0.15", "0.70"]]
        .iter()
        .enumerate()
    {
        let y = 530.0 - row as f32 * 20.0;
        for (t, x) in texts.iter().zip([60.0, 130.0, 200.0]) {
            spans.push(make_raw_span(t, x, y, x + 40.0, y + 10.0, 10.0, y));
        }
    }
    spans.push(make_raw_span(
        "Table 9: Contamination results",
        55.0,
        480.0,
        245.0,
        490.0,
        10.0,
        480.0,
    ));
    let mut page = make_raw_page(0, 612.0, 792.0, spans);
    page.lines = [700.0, 675.0, 580.0]
        .into_iter()
        .map(|y| make_horizontal_line(50.0, 240.0, y, 0.8))
        .collect();
    page.lines.extend(
        [545.0, 525.0, 500.0]
            .into_iter()
            .map(|y| make_horizontal_line(50.0, 250.0, y, 0.8)),
    );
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
    assert_eq!(tables.len(), 2);
    assert_eq!((tables[0].row_count(), tables[0].col_count()), (2, 1));
    assert!(
        tables[0]
            .cell_at(1, 0)
            .unwrap()
            .text()
            .contains("winogrande")
    );
    assert!(
        doc.pages[0]
            .nodes
            .iter()
            .all(|n| !matches!(n, LayoutNode::List(_)))
    );
}

#[test]
fn single_column_callout_without_table_caption_is_not_a_table() {
    let mut spans = vec![bold_raw("Instructions", 60.0, 680.0, 100.0, 10.0)];
    for i in 0..5 {
        let y = 655.0 - i as f32 * 14.0;
        spans.push(make_raw_span(
            "A normal line in a callout",
            60.0,
            y,
            220.0,
            y + 10.0,
            10.0,
            y,
        ));
    }
    let mut page = make_raw_page(0, 612.0, 792.0, spans);
    page.lines = [700.0, 675.0, 580.0]
        .into_iter()
        .map(|y| make_horizontal_line(50.0, 240.0, y, 0.8))
        .collect();
    let doc = analyze_document(&make_raw_document(vec![page]), &LayoutConfig::default());
    assert!(
        doc.pages[0]
            .nodes
            .iter()
            .all(|n| !matches!(n, LayoutNode::Table(_)))
    );
}

#[test]
fn bold_column_headings_over_prose_do_not_supply_row_labels() {
    let mut spans = [60.0, 200.0, 340.0, 480.0]
        .into_iter()
        .map(|x| bold_raw("Heading", x, 700.0, 65.0, 10.0))
        .collect::<Vec<_>>();
    for i in 0..6 {
        let y = 670.0 - i as f32 * 14.0;
        for x in [60.0, 200.0, 340.0, 480.0] {
            spans.push(make_raw_span(
                "Continuous narrative text",
                x,
                y,
                x + 110.0,
                y + 9.0,
                9.0,
                y,
            ));
        }
    }
    let doc = analyze_document(
        &make_raw_document(vec![make_raw_page(0, 650.0, 792.0, spans)]),
        &LayoutConfig::default(),
    );
    assert!(
        doc.pages[0]
            .nodes
            .iter()
            .all(|n| !matches!(n, LayoutNode::Table(_)))
    );
}

#[test]
fn compact_two_row_table_splits_header_labels_using_record_anchors() {
    let mut spans = vec![
        bold_raw("Instrument", 60.0, 700.0, 50.0, 12.0),
        bold_raw("DI Water", 118.0, 700.0, 55.0, 12.0),
        bold_raw("Glucose solution", 180.0, 700.0, 72.0, 12.0),
        bold_raw("Yeast suspension", 260.0, 700.0, 90.0, 12.0),
    ];
    for (text, x) in [
        ("1", 60.0),
        ("16 ml", 118.0),
        ("12 ml", 180.0),
        ("0 ml", 260.0),
    ] {
        spans.push(make_raw_span(text, x, 680.0, x + 26.0, 692.0, 12.0, 680.0));
    }
    let doc = analyze_document(
        &make_raw_document(vec![make_raw_page(0, 612.0, 792.0, spans.clone())]),
        &LayoutConfig::default(),
    );
    let table = only_table(&doc.pages[0].nodes);
    assert_eq!((table.row_count(), table.col_count()), (2, 4));
    assert_eq!(table.cell_at(0, 0).unwrap().text(), "Instrument");
    assert_eq!(table.cell_at(0, 2).unwrap().text(), "Glucose solution");
    assert_eq!(table.cell_at(1, 3).unwrap().text(), "0 ml");

    // The same two lines with incompatible label/value anchors are not enough
    // to establish an unruled table.
    for span in &mut spans[4..] {
        span.bbox.left.0 += 20.0;
        span.bbox.right.0 += 20.0;
        span.loose_bbox = span.bbox;
        span.origin.0.0 += 20.0;
    }
    let doc = analyze_document(
        &make_raw_document(vec![make_raw_page(0, 612.0, 792.0, spans)]),
        &LayoutConfig::default(),
    );
    assert!(
        doc.pages[0]
            .nodes
            .iter()
            .all(|n| !matches!(n, LayoutNode::Table(_)))
    );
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

#[test]
fn collinear_segmented_table_rules_are_not_consumed_as_underlines() {
    let spans = vec![
        make_raw_span(
            "Current forecast: Oct 6",
            92.0,
            696.0,
            260.0,
            709.0,
            10.0,
            698.0,
        ),
        bold_raw("2026", 451.0, 696.0, 20.0, 10.0),
        bold_raw("2027", 500.0, 696.0, 20.0, 10.0),
        bold_raw("Brent crude oil spot price", 92.0, 679.0, 120.0, 10.0),
        make_raw_span(
            "(dollars per gallon)",
            216.0,
            679.0,
            295.0,
            689.0,
            10.0,
            681.0,
        ),
        bold_raw("$96", 456.0, 679.0, 15.0, 10.0),
        bold_raw("$84", 505.0, 679.0, 15.0, 10.0),
        make_raw_span("Previous forecast", 106.0, 663.0, 175.0, 676.0, 10.0, 665.0),
        make_raw_span("$91", 456.0, 663.0, 471.0, 676.0, 10.0, 665.0),
        make_raw_span("$74", 505.0, 663.0, 520.0, 676.0, 10.0, 665.0),
        make_raw_span("Percentage change", 113.0, 647.0, 189.0, 660.0, 10.0, 649.0),
        make_raw_span("6%", 459.0, 647.0, 471.0, 660.0, 10.0, 649.0),
        make_raw_span("14%", 503.0, 647.0, 519.0, 660.0, 10.0, 649.0),
    ];
    let mut page = make_raw_page(0, 612.0, 792.0, spans);
    for y in [695.6, 679.0, 662.9, 646.8] {
        page.lines.push(make_horizontal_line(86.4, 406.9, y, 1.0));
        page.lines.push(make_horizontal_line(408.0, 476.3, y, 1.0));
        page.lines.push(make_horizontal_line(477.5, 524.9, y, 1.0));
    }
    let doc = analyze_document(&make_raw_document(vec![page]), &LayoutConfig::default());
    let table = only_table(&doc.pages[0].nodes);
    assert_eq!(table.col_count(), 3);
    assert_eq!(table.row_count(), 4);
    assert!(table.cell_at(1, 0).unwrap().text().contains("Brent"));
    assert_eq!(table.cell_at(1, 1).unwrap().text(), "$96");
    assert_eq!(table.cell_at(3, 2).unwrap().text(), "14%");
}

#[test]
fn near_bottom_rule_attaches_truncated_vertical_divider() {
    let mut spans = vec![
        bold_raw("2025", 200.0, 745.0, 30.0, 8.0),
        bold_raw("Year", 520.0, 745.0, 30.0, 8.0),
        bold_raw("Q1", 160.0, 737.0, 18.0, 8.0),
        bold_raw("Q2", 240.0, 737.0, 18.0, 8.0),
        bold_raw("2025", 520.0, 737.0, 22.0, 8.0),
    ];
    for i in 0..8 {
        let y = 720.0 - i as f32 * 10.0;
        let label = if i == 7 {
            "Net energy for load"
        } else {
            "Natural gas"
        };
        spans.push(make_raw_span(label, 28.0, y, 120.0, y + 7.0, 7.0, y));
        spans.push(make_raw_span("41.0", 160.0, y, 180.0, y + 7.0, 7.0, y));
        spans.push(make_raw_span("47.9", 240.0, y, 260.0, y + 7.0, 7.0, y));
        spans.push(make_raw_span("203.7", 520.0, y, 545.0, y + 7.0, 7.0, y));
    }
    let mut page = make_raw_page(0, 612.0, 792.0, spans);
    page.lines = vec![
        make_horizontal_line(18.5, 592.2, 754.2, 0.8),
        make_horizontal_line(140.7, 592.2, 744.4, 0.8),
        make_horizontal_line(18.5, 592.2, 736.4, 0.8),
        make_horizontal_line(18.1, 592.6, 646.0, 0.8),
        make_vertical_line(140.0, 736.0, 754.0, 0.8),
        make_vertical_line(501.3, 655.0, 754.0, 0.8),
    ];
    let doc = analyze_document(&make_raw_document(vec![page]), &LayoutConfig::default());
    let table = only_table(&doc.pages[0].nodes);
    assert!(table.row_count() >= 10, "rows={}", table.row_count());
    assert!(table.text().contains("Net energy for load"));
}

#[test]
fn white_rules_on_white_background_are_filtered_while_dark_header_rules_remain() {
    let spans = vec![
        make_raw_span(
            "(a) Footnote line one.",
            20.0,
            160.0,
            260.0,
            170.0,
            8.0,
            162.0,
        ),
        make_raw_span(
            "(b) Footnote line two.",
            20.0,
            145.0,
            260.0,
            155.0,
            8.0,
            147.0,
        ),
        make_raw_span(
            "(c) Footnote line three.",
            20.0,
            130.0,
            260.0,
            140.0,
            8.0,
            132.0,
        ),
    ];
    let mut page = make_raw_page(0, 612.0, 792.0, spans);
    for y in [174.0, 158.0, 143.0, 126.0] {
        let mut line = make_horizontal_line(18.0, 592.0, y, 0.8);
        line.color = Rgba::WHITE;
        page.lines.push(line);
    }
    for x in [18.0, 592.0] {
        let mut line = make_vertical_line(x, 126.0, 174.0, 0.8);
        line.color = Rgba::WHITE;
        page.lines.push(line);
    }
    let doc = analyze_document(&make_raw_document(vec![page]), &LayoutConfig::default());
    assert!(
        doc.pages[0]
            .nodes
            .iter()
            .all(|n| !matches!(n, LayoutNode::Table(_)))
    );
}

#[test]
fn stacked_bar_and_area_polygon_charts_with_currency_ticks_are_not_tables() {
    let mut spans = vec![
        make_raw_span("$1.20", 300.0, 200.0, 326.0, 208.0, 8.0, 201.0),
        make_raw_span("$0.80", 300.0, 180.0, 326.0, 188.0, 8.0, 181.0),
        make_raw_span("$0.40", 300.0, 160.0, 326.0, 168.0, 8.0, 161.0),
        make_raw_span("$0.00", 300.0, 140.0, 326.0, 148.0, 8.0, 141.0),
        make_raw_span("-$0.40", 296.0, 120.0, 326.0, 128.0, 8.0, 121.0),
        make_raw_span("0.81", 390.0, 192.0, 412.0, 200.0, 8.0, 193.0),
        make_raw_span("-0.35", 418.0, 120.0, 438.0, 128.0, 8.0, 121.0),
        make_raw_span("2024", 340.0, 102.0, 360.0, 110.0, 8.0, 103.0),
        make_raw_span("2025", 365.0, 102.0, 385.0, 110.0, 8.0, 103.0),
        make_raw_span("2026", 390.0, 102.0, 410.0, 110.0, 8.0, 103.0),
        make_raw_span("2027", 418.0, 102.0, 438.0, 110.0, 8.0, 103.0),
    ];
    let mut page = make_raw_page(0, 612.0, 792.0, std::mem::take(&mut spans));
    for y in [204.0, 184.0, 164.0, 144.0, 124.0, 114.0] {
        page.lines.push(make_horizontal_line(332.0, 442.0, y, 0.5));
    }
    for x in [332.0, 387.0, 442.0] {
        page.lines.push(make_vertical_line(x, 114.0, 204.0, 0.5));
    }
    for (idx, x) in [342.0, 368.0, 394.0, 420.0].into_iter().enumerate() {
        let bbox = BBox::new(x, 130.0, x + 11.0, 144.0 + idx as f32 * 4.0);
        page.rects.push(FilledRect {
            bbox,
            fill_color: Rgba::new(1, 56, 82, 255),
            paint_order: PaintOrder(idx as u32),
            is_exact_rect: false,
            color_uncertain: false,
            geometry: FillGeometry::Polygon(PolygonPath {
                subpaths: vec![vec![
                    (Pt(bbox.left.0), Pt(bbox.bottom.0)),
                    (Pt(bbox.right.0), Pt(bbox.bottom.0)),
                    (Pt(bbox.right.0), Pt(bbox.top.0)),
                ]],
                fill_rule: FillRule::Winding,
            }),
            is_clipped_non_rect: false,
        });
    }
    let doc = analyze_document(&make_raw_document(vec![page]), &LayoutConfig::default());
    assert!(
        doc.pages[0]
            .nodes
            .iter()
            .all(|n| !matches!(n, LayoutNode::Table(_)))
    );
}
