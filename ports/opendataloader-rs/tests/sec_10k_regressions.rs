mod support;

use opendataloader_rs::{
    layout::analyze_document,
    model::{FigureDetectionMode, LayoutConfig, LayoutNode, Rgba, Table},
};
use support::mock_page::{
    make_filled_rect, make_horizontal_line, make_raw_document, make_raw_page, make_raw_span,
    make_vertical_line,
};

fn span(text: &str, left: f32, bottom: f32, width: f32) -> opendataloader_rs::model::TextSpan {
    make_raw_span(text, left, bottom, left + width, bottom + 9.0, 9.0, bottom)
}

fn isolate_config() -> LayoutConfig {
    LayoutConfig {
        figure_detection: FigureDetectionMode::DetectAndIsolate,
        ..LayoutConfig::default()
    }
}

fn collect_tables(nodes: &[LayoutNode]) -> Vec<&Table> {
    nodes
        .iter()
        .filter_map(|n| match n {
            LayoutNode::Table(t) => Some(t),
            _ => None,
        })
        .collect()
}

fn count_figures(nodes: &[LayoutNode]) -> usize {
    nodes
        .iter()
        .filter(|n| matches!(n, LayoutNode::Figure(_)))
        .count()
}

#[test]
fn pastel_zebra_financial_statement_is_not_swallowed_as_vector_figure() {
    let mut spans = vec![
        span("(Millions)", 40.0, 682.0, 48.0),
        span("2024", 320.0, 682.0, 24.0),
        span("2023", 410.0, 682.0, 24.0),
        span("2022", 500.0, 682.0, 24.0),
    ];
    let rows = [
        (658.0, 14.0, "Net sales", "24,575", "23,604", "24,012"),
        (642.0, 14.0, "Cost of sales", "14,680", "14,199", "14,450"),
        (
            614.0,
            24.0,
            "Selling, general and administrative",
            "5,120",
            "5,010",
            "4,890",
        ),
        (
            598.0,
            14.0,
            "Research and development",
            "1,085",
            "1,062",
            "1,034",
        ),
        (582.0, 14.0, "Operating income", "4,173", "3,333", "3,638"),
        (566.0, 14.0, "Net income", "3,992", "3,115", "3,410"),
    ];
    let pastel_blue = Rgba::new(204, 238, 255, 255);
    let pastel_cream = Rgba::new(244, 239, 231, 255);
    let mut rects = Vec::new();
    let col_bounds = [
        (36.0, 290.0),
        (290.0, 380.0),
        (380.0, 470.0),
        (470.0, 560.0),
    ];

    for (idx, (bottom, height, label, v24, v23, v22)) in rows.into_iter().enumerate() {
        let text_y = bottom + 3.0;
        spans.push(span(label, 40.0, text_y, 175.0));
        spans.push(span(v24, 315.0, text_y, 35.0));
        spans.push(span(v23, 405.0, text_y, 35.0));
        spans.push(span(v22, 495.0, text_y, 35.0));
        if idx % 2 == 0 {
            let color = if idx == 4 { pastel_cream } else { pastel_blue };
            for (l, r) in col_bounds {
                rects.push(make_filled_rect(l, bottom, r, bottom + height, color));
            }
        }
    }

    let mut page = make_raw_page(0, 612.0, 792.0, spans);
    page.rects = rects;
    page.lines = vec![
        make_horizontal_line(36.0, 560.0, 678.0, 0.75),
        make_horizontal_line(36.0, 560.0, 597.0, 0.5),
        make_horizontal_line(36.0, 560.0, 564.0, 1.0),
    ];

    let doc = analyze_document(&make_raw_document(vec![page]), &isolate_config());
    let nodes = &doc.pages[0].nodes;
    assert_eq!(
        count_figures(nodes),
        0,
        "pastel zebra table misclassified as figure"
    );
    let tables = collect_tables(nodes);
    assert!(
        !tables.is_empty(),
        "expected financial statement table to be recovered"
    );
    let combined: String = tables
        .iter()
        .map(|t| t.text())
        .collect::<Vec<_>>()
        .join("\n");
    for expected in ["24,575", "23,604", "14,680", "14,199", "4,173", "3,992"] {
        assert!(
            combined.contains(expected),
            "missing {expected} in:\n{combined}"
        );
    }
}

#[test]
fn zebra_table_with_unshaded_column_headers_recovers_headers_and_trailing_rows() {
    let mut spans = vec![
        span("Year Ended December 31,", 320.0, 696.0, 130.0),
        span("(In millions)", 40.0, 682.0, 60.0),
        span("2024", 320.0, 682.0, 24.0),
        span("2023", 410.0, 682.0, 24.0),
        span("2022", 500.0, 682.0, 24.0),
    ];
    let rows = [
        (666.0, "Product sales", "272,311", "255,887", "242,901"),
        (654.0, "Service sales", "365,648", "318,898", "271,082"),
        (642.0, "Total net sales", "637,959", "574,785", "513,983"),
        (630.0, "Operating expenses", "569,366", "537,933", "501,735"),
        (618.0, "Operating income", "68,593", "36,852", "12,248"),
        (606.0, "Net income", "59,248", "30,425", "(2,722)"),
    ];
    let zebra = Rgba::new(204, 229, 255, 255);
    let mut rects = Vec::new();
    let col_bounds = [
        (36.0, 290.0),
        (290.0, 380.0),
        (380.0, 470.0),
        (470.0, 560.0),
    ];

    for (idx, (bottom, label, v24, v23, v22)) in rows.into_iter().enumerate() {
        let text_y = bottom + 0.5;
        spans.push(span(label, 40.0, text_y, 130.0));
        spans.push(span(v24, 315.0, text_y, 40.0));
        spans.push(span(v23, 405.0, text_y, 40.0));
        spans.push(span(v22, 495.0, text_y, 40.0));
        if idx % 2 == 0 {
            for (l, r) in col_bounds {
                rects.push(make_filled_rect(l, bottom, r, bottom + 9.5, zebra));
            }
        }
    }

    let mut page = make_raw_page(0, 612.0, 792.0, spans);
    page.rects = rects;

    let doc = analyze_document(&make_raw_document(vec![page]), &isolate_config());
    let nodes = &doc.pages[0].nodes;
    assert_eq!(count_figures(nodes), 0);
    let tables = collect_tables(nodes);
    assert_eq!(tables.len(), 1, "expected one unified zebra table");
    let text = tables[0].text();
    for expected in [
        "2024",
        "2023",
        "2022",
        "Product sales",
        "637,959",
        "Net income",
        "59,248",
    ] {
        assert!(text.contains(expected), "missing {expected} in:\n{text}");
    }
}

#[test]
fn gapped_light_gray_zebra_table_is_not_misclassified_as_vector_figure() {
    let mut spans = vec![
        span("Fiscal Year Ended", 40.0, 682.0, 95.0),
        span("Jan 26, 2025", 300.0, 682.0, 60.0),
        span("Jan 28, 2024", 395.0, 682.0, 60.0),
        span("Jan 29, 2023", 490.0, 682.0, 60.0),
    ];
    let rows = [
        (660.0, "Revenue", "130,497", "60,922", "26,974"),
        (644.0, "Cost of revenue", "32,639", "16,621", "11,618"),
        (628.0, "Gross profit", "97,858", "44,301", "15,356"),
        (
            612.0,
            "Research and development",
            "12,914",
            "8,675",
            "7,339",
        ),
        (596.0, "Operating income", "81,453", "32,972", "4,224"),
        (580.0, "Net income", "72,880", "29,760", "4,368"),
    ];
    let light_gray = Rgba::new(238, 238, 238, 255);
    let mut rects = Vec::new();
    // Horizontally gapped per-cell fills (6pt gutters between columns)
    let gapped_cols = [
        (36.0, 284.0),
        (290.0, 376.0),
        (382.0, 468.0),
        (474.0, 560.0),
    ];

    for (idx, (bottom, label, v25, v24, v23)) in rows.into_iter().enumerate() {
        let text_y = bottom + 3.0;
        spans.push(span(label, 40.0, text_y, 140.0));
        spans.push(span(v25, 315.0, text_y, 40.0));
        spans.push(span(v24, 410.0, text_y, 40.0));
        spans.push(span(v23, 505.0, text_y, 40.0));
        if idx % 2 == 0 {
            for (l, r) in gapped_cols {
                rects.push(make_filled_rect(l, bottom, r, bottom + 14.0, light_gray));
            }
        }
    }

    let mut page = make_raw_page(0, 612.0, 792.0, spans);
    page.rects = rects;
    page.lines = vec![
        make_horizontal_line(36.0, 560.0, 678.0, 0.75),
        make_horizontal_line(36.0, 560.0, 627.0, 0.5),
        make_horizontal_line(36.0, 560.0, 578.0, 1.0),
    ];

    let doc = analyze_document(&make_raw_document(vec![page]), &isolate_config());
    let nodes = &doc.pages[0].nodes;
    assert_eq!(
        count_figures(nodes),
        0,
        "gapped light-gray zebra table became figure"
    );
    let tables = collect_tables(nodes);
    assert!(
        !tables.is_empty(),
        "expected gapped zebra table to be recovered"
    );
    let combined: String = tables
        .iter()
        .map(|t| t.text())
        .collect::<Vec<_>>()
        .join("\n");
    for expected in ["130,497", "60,922", "26,974", "72,880"] {
        assert!(
            combined.contains(expected),
            "missing {expected} in:\n{combined}"
        );
    }
}

#[test]
fn pure_ruled_financial_table_without_curves_is_not_swallowed_as_vector_figure() {
    let mut spans = vec![
        span("Metric ($ millions)", 46.0, 676.0, 110.0),
        span("2025", 330.0, 676.0, 26.0),
        span("2024", 445.0, 676.0, 26.0),
    ];
    let rows = [
        (654.0, "Net interest income", "92,580", "89,267"),
        (634.0, "Noninterest revenue", "85,112", "68,837"),
        (614.0, "Total net revenue", "177,692", "158,104"),
        (594.0, "Noninterest expense", "91,797", "87,172"),
        (574.0, "Net income", "58,471", "49,552"),
    ];
    for (y, label, v25, v24) in rows {
        spans.push(span(label, 46.0, y, 130.0));
        spans.push(span(v25, 325.0, y, 42.0));
        spans.push(span(v24, 440.0, y, 42.0));
    }

    let mut page = make_raw_page(0, 612.0, 792.0, spans);
    for y in [692.0, 670.0, 650.0, 630.0, 610.0, 590.0, 570.0] {
        page.lines.push(make_horizontal_line(40.0, 540.0, y, 0.5));
    }
    for x in [40.0, 290.0, 415.0, 540.0] {
        page.lines.push(make_vertical_line(x, 570.0, 692.0, 0.5));
    }

    let doc = analyze_document(&make_raw_document(vec![page]), &isolate_config());
    let nodes = &doc.pages[0].nodes;
    assert_eq!(
        count_figures(nodes),
        0,
        "pure ruled financial table became figure"
    );
    let tables = collect_tables(nodes);
    assert_eq!(tables.len(), 1);
    let text = tables[0].text();
    for expected in [
        "Net interest income",
        "92,580",
        "89,267",
        "177,692",
        "58,471",
    ] {
        assert!(text.contains(expected), "missing {expected} in:\n{text}");
    }
}

#[test]
fn bordered_table_with_row_zero_rowspan_splits_unspanned_rows_cleanly() {
    // Column 0 spans rows 0..3 starting at row 0; columns 1..3 have 3 distinct horizontal rows.
    let spans = vec![
        span("Commercial Airplanes", 46.0, 632.0, 110.0),
        span("2024", 215.0, 660.0, 26.0),
        span("22,861", 340.0, 660.0, 38.0),
        span("(7,969)", 455.0, 660.0, 40.0),
        span("2023", 215.0, 636.0, 26.0),
        span("33,901", 340.0, 636.0, 38.0),
        span("(1,635)", 455.0, 636.0, 40.0),
        span("2022", 215.0, 612.0, 26.0),
        span("26,026", 340.0, 612.0, 38.0),
        span("(2,341)", 455.0, 612.0, 40.0),
    ];

    let mut page = make_raw_page(0, 612.0, 792.0, spans);
    // Outer top/bottom horizontal lines span all columns; inner row dividers start at col 1 (x=190).
    page.lines
        .push(make_horizontal_line(40.0, 540.0, 678.0, 0.75));
    page.lines
        .push(make_horizontal_line(190.0, 540.0, 654.0, 0.5));
    page.lines
        .push(make_horizontal_line(190.0, 540.0, 630.0, 0.5));
    page.lines
        .push(make_horizontal_line(40.0, 540.0, 606.0, 0.75));
    for x in [40.0, 190.0, 300.0, 420.0, 540.0] {
        page.lines.push(make_vertical_line(x, 606.0, 678.0, 0.5));
    }

    let doc = analyze_document(&make_raw_document(vec![page]), &isolate_config());
    let tables = collect_tables(&doc.pages[0].nodes);
    assert_eq!(tables.len(), 1);
    let table = tables[0];
    assert!(
        table.row_count() >= 3,
        "expected row-0 rowspan group to split into 3 rows, got {} rows:\n{}",
        table.row_count(),
        table.text()
    );
    let text = table.text();
    for expected in ["Commercial Airplanes", "22,861", "33,901", "26,026"] {
        assert!(text.contains(expected), "missing {expected} in:\n{text}");
    }
}
