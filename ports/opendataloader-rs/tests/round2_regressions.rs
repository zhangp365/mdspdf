mod support;

use opendataloader_rs::{
    analyze_and_render,
    layout::{analyze_document, filter::split_spans_by_wide_whitespace},
    markdown::MarkdownConfig,
    model::{LayoutConfig, LayoutNode, Table},
};
use support::mock_page::{make_raw_document, make_raw_page, make_raw_span, make_styled_span};

fn tables(nodes: &[LayoutNode]) -> Vec<&Table> {
    nodes
        .iter()
        .filter_map(|n| {
            if let LayoutNode::Table(t) = n {
                Some(t)
            } else {
                None
            }
        })
        .collect()
}

#[test]
fn localized_amounts_survive_wide_spaces_with_sign_and_precision() {
    for text in [
        "5 118,00",
        "2 354 672,00",
        "-1 234.56",
        "1.234,56",
        "(1 234,56)",
    ] {
        let mut span = make_styled_span(text, 50.0, 700.0, 150.0, 710.0, 10.0, 700.0);
        span.symbol_ends = (0..=text.chars().count())
            .map(|i| 50.0 + i as f32 * 8.0)
            .collect();
        let result = split_spans_by_wide_whitespace(vec![span]);
        assert_eq!(result.len(), 1, "{text}");
        assert_eq!(result[0].text, text);
    }
    let mut separate = make_styled_span("12 345", 50.0, 700.0, 150.0, 710.0, 10.0, 700.0);
    separate.symbol_ends = vec![50.0, 55.0, 60.0, 110.0, 115.0, 120.0, 125.0];
    assert_eq!(split_spans_by_wide_whitespace(vec![separate]).len(), 2);
}

#[test]
fn vertical_rules_recover_numeric_columns_and_multiline_header_topology() {
    use support::mock_page::{make_horizontal_line, make_vertical_line};
    let mut spans = vec![
        make_raw_span("Label", 70.0, 675.0, 100.0, 685.0, 10.0, 675.0),
        make_raw_span("Period", 235.0, 687.0, 270.0, 697.0, 10.0, 687.0),
        make_raw_span("summary", 235.0, 675.0, 275.0, 685.0, 10.0, 675.0),
        make_raw_span("Estimate", 208.0, 650.0, 250.0, 660.0, 10.0, 650.0),
        make_raw_span("Error", 290.0, 650.0, 320.0, 660.0, 10.0, 650.0),
        make_raw_span("Change", 370.0, 675.0, 410.0, 685.0, 10.0, 675.0),
    ];
    let mut section = make_raw_span("GROUP", 60.0, 627.0, 100.0, 637.0, 10.0, 627.0);
    section.is_bold = true;
    spans.push(section);
    for (r, name) in ["North", "South", "East"].iter().enumerate() {
        let y = 607.0 - r as f32 * 24.0;
        spans.push(make_raw_span(name, 60.0, y, 90.0, y + 10.0, 10.0, y));
        for x in [110.0, 115.0, 120.0, 125.0] {
            spans.push(make_raw_span(".", x, y, x + 1.0, y + 1.0, 10.0, y));
        }
        for (x, value) in [(220.0, "123.45"), (300.0, "0.12"), (380.0, "0.03")] {
            spans.push(make_raw_span(value, x, y, x + 35.0, y + 10.0, 10.0, y));
        }
    }
    let mut page = make_raw_page(0, 612.0, 792.0, spans);
    page.lines = vec![
        make_horizontal_line(50.0, 440.0, 700.0, 0.5),
        make_horizontal_line(200.0, 360.0, 667.0, 0.5),
        make_horizontal_line(50.0, 440.0, 640.0, 0.5),
        make_horizontal_line(50.0, 440.0, 540.0, 0.5),
        make_vertical_line(200.0, 540.0, 700.0, 0.5),
        make_vertical_line(280.0, 540.0, 667.0, 0.5),
        make_vertical_line(360.0, 540.0, 700.0, 0.5),
    ];
    let doc = analyze_document(
        &make_raw_document(vec![page.clone()]),
        &LayoutConfig::default(),
    );
    let found = tables(&doc.pages[0].nodes);
    assert_eq!(found.len(), 1);
    let t = found[0];
    assert_eq!(
        (t.row_count(), t.col_count()),
        (6, 4),
        "{}",
        opendataloader_rs::markdown::render_html_table(t)
    );
    assert_eq!(t.cell_at(0, 0).unwrap().row_span, 2);
    assert_eq!(t.cell_at(0, 1).unwrap().col_span, 2);
    assert_eq!(t.cell_at(2, 0).unwrap().col_span, 4);
    assert_eq!(t.cell_at(3, 0).unwrap().text(), "North");
    assert_eq!(t.cell_at(3, 1).unwrap().text(), "123.45");
    assert!(t.verify_topology());

    // A body-only candidate must not replace the enclosing, measured grid.
    page.texts.push(make_raw_span(
        "Whole table title",
        70.0,
        720.0,
        190.0,
        730.0,
        10.0,
        720.0,
    ));
    page.lines.extend([
        make_horizontal_line(50.0, 440.0, 740.0, 0.5),
        make_vertical_line(50.0, 540.0, 740.0, 0.5),
        make_vertical_line(440.0, 540.0, 740.0, 0.5),
    ]);
    let doc = analyze_document(&make_raw_document(vec![page]), &LayoutConfig::default());
    let found = tables(&doc.pages[0].nodes);
    assert_eq!(found.len(), 1);
    assert!(found[0].text().contains("Whole table title"));
    assert!((found[0].bbox.top.0 - 740.0).abs() < 1.0);

    let mut body = make_raw_page(0, 612.0, 792.0, Vec::new());
    for r in 0..4 {
        let y = 600.0 - r as f32 * 15.0;
        for (x, text) in [
            (60.0, "North"),
            (220.0, "123.45"),
            (300.0, "0.12"),
            (380.0, "0.03"),
        ] {
            body.texts
                .push(make_raw_span(text, x, y, x + 30.0, y + 10.0, 10.0, y));
        }
    }
    body.lines = vec![
        make_horizontal_line(50.0, 440.0, 620.0, 0.5),
        make_horizontal_line(50.0, 440.0, 540.0, 0.5),
    ];
    for x in [200.0, 280.0, 360.0] {
        body.lines.push(make_vertical_line(x, 540.0, 620.0, 0.5));
    }
    let filtered = opendataloader_rs::layout::filter::filter_page(&body, &LayoutConfig::default());
    assert!(
        opendataloader_rs::layout::table::cluster::detect_vertical_rule_tables(
            body.index,
            &filtered.spans,
            &filtered.lines,
            &filtered.rects,
            &[],
            &opendataloader_rs::layout::table::TableBordersCollection::new(),
        )
        .is_empty()
    );
}

#[test]
fn inferred_gutter_keeps_complete_word_in_its_starting_column() {
    use opendataloader_rs::{
        layout::table::{
            TableBordersCollection,
            bordered::{self, TableInputItem, TableProcessContext},
        },
        model::{BBox, PageIndex, TableCell},
    };
    let page = PageIndex::from_zero_based(0);
    let table = Table::from_cells(
        page,
        1,
        2,
        vec![
            TableCell::new(page, 0, 0, 1, 1, BBox::new(50.0, 590.0, 160.0, 620.0)),
            TableCell::new(page, 0, 1, 1, 1, BBox::new(160.0, 590.0, 250.0, 620.0)),
        ],
    )
    .unwrap();
    let mut table = table;
    table.is_borderless = true;
    let mut collection = TableBordersCollection::new();
    collection.push_table(table);
    let config = LayoutConfig::default();
    let result = bordered::process_table_borders(
        vec![
            TableInputItem::Span(make_styled_span(
                "Election", 140.0, 600.0, 190.0, 610.0, 10.0, 600.0,
            )),
            TableInputItem::Span(make_styled_span(
                "18", 220.0, 600.0, 230.0, 610.0, 10.0, 600.0,
            )),
        ],
        &mut collection,
        &TableProcessContext {
            page,
            rects: &[],
            links: &[],
            config: &config,
            demote_one_cell: false,
        },
    );
    let found = tables(&result.emitted_nodes);
    assert_eq!(found[0].cell_at(0, 0).unwrap().text(), "Election");
    assert_eq!(found[0].cell_at(0, 1).unwrap().text(), "18");
}

#[test]
fn schema_above_right_aligned_values_does_not_invent_columns() {
    let mut spans = Vec::new();
    for (row, values) in [
        ["Name", "Boarding", "Leaving", "Boarding", "Leaving"],
        ["Station North", "228", "0", "0", "194"],
        ["Station East", "10", "34", "31", "14"],
        ["Station West", "1", "12", "0", "0"],
    ]
    .iter()
    .enumerate()
    {
        let y = 700.0 - row as f32 * 18.0;
        for (col, text) in values.iter().enumerate() {
            let (left, right) = if col == 0 {
                (50.0, 130.0)
            } else if row == 0 {
                (
                    190.0 + (col - 1) as f32 * 70.0,
                    242.0 + (col - 1) as f32 * 70.0,
                )
            } else {
                let right = 255.0 + (col - 1) as f32 * 70.0;
                (right - text.len() as f32 * 5.0, right)
            };
            spans.push(make_raw_span(text, left, y, right, y + 10.0, 10.0, y));
        }
    }
    let doc = analyze_document(
        &make_raw_document(vec![make_raw_page(0, 612.0, 792.0, spans)]),
        &LayoutConfig::default(),
    );
    let found = tables(&doc.pages[0].nodes);
    assert_eq!(found.len(), 1);
    assert_eq!((found[0].row_count(), found[0].col_count()), (4, 5));
    assert_eq!(found[0].cell_at(1, 4).unwrap().text(), "194");
}

#[test]
fn two_column_amount_register_is_distinct_from_toc_and_lists() {
    for (values, expected) in [
        (["5445,15", "427,85", "9237,35", "2917,05"], 1),
        (["10", "12", "18", "24"], 0),
    ] {
        let mut spans = Vec::new();
        for (row, (label, value)) in ["Committee", "Council", "Chair", "Board"]
            .iter()
            .zip(values)
            .enumerate()
        {
            let y = 700.0 - row as f32 * 18.0;
            spans.push(make_raw_span(label, 50.0, y, 130.0, y + 10.0, 10.0, y));
            spans.push(make_raw_span(value, 320.0, y, 360.0, y + 10.0, 10.0, y));
        }
        let doc = analyze_document(
            &make_raw_document(vec![make_raw_page(0, 612.0, 792.0, spans)]),
            &LayoutConfig::default(),
        );
        assert_eq!(tables(&doc.pages[0].nodes).len(), expected, "{values:?}");
    }
}

#[test]
fn tiny_numeric_gutters_do_not_split_repeated_label_words() {
    let mut spans = Vec::new();
    for row in 0..4 {
        let y = 700.0 - row as f32 * 10.0;
        for (text, left, right) in [
            ("Department", 40.0, 57.0),
            ("of", 58.0, 61.0),
            ("Health", 62.0, 72.0),
            ("Regional office", 100.0, 140.0),
            ("00411260", 170.0, 185.0),
            ("123.45", 200.0, 215.0),
            ("GB742484426", 216.4, 240.0),
            ("27941", 255.0, 270.0),
        ] {
            spans.push(make_raw_span(text, left, y, right, y + 4.0, 3.6, y));
        }
    }
    let doc = analyze_document(
        &make_raw_document(vec![make_raw_page(0, 612.0, 792.0, spans)]),
        &LayoutConfig::default(),
    );
    let found = tables(&doc.pages[0].nodes);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].col_count(), 6);
    assert_eq!(
        found[0].cell_at(0, 0).unwrap().text(),
        "Department of Health"
    );
    assert_eq!(found[0].cell_at(0, 3).unwrap().text(), "123.45");
    assert_eq!(found[0].cell_at(0, 4).unwrap().text(), "GB742484426");
}

#[test]
fn blank_pages_and_removed_running_furniture_do_not_request_ocr() {
    let mut pages = Vec::new();
    for p in 0..5 {
        let mut spans = vec![make_raw_span(
            "Handbook chapter",
            50.0,
            755.0,
            140.0,
            765.0,
            10.0,
            755.0,
        )];
        spans.push(make_raw_span(
            "Handbook footer",
            50.0,
            20.0,
            140.0,
            30.0,
            10.0,
            20.0,
        ));
        if p != 2 {
            spans.push(make_raw_span(
                "Readable body text on this page.",
                50.0,
                600.0,
                280.0,
                612.0,
                12.0,
                600.0,
            ));
        }
        pages.push(make_raw_page(p, 612.0, 792.0, spans));
    }
    pages.push(make_raw_page(5, 612.0, 792.0, vec![]));
    let output = analyze_and_render(
        &make_raw_document(pages),
        &LayoutConfig::default(),
        &MarkdownConfig::default(),
    );
    assert!(output.pages[2].markdown.is_empty());
    assert!(output.pages_needing_ocr().is_empty());
}

#[cfg(feature = "pdfium")]
#[test]
fn unmapped_dot_leaders_warn_but_unreadable_body_still_requires_ocr() {
    use opendataloader_rs::model::PdfPrimitiveSource;
    use opendataloader_rs::pdfium::PdfiumExtractor;
    use support::pdf_builder::{PageSpec, PdfBuilder};
    let mut pdf = PdfBuilder::new();
    pdf.add_tounicode_font("Bad", &[(b'.', 0xfffd), (b'X', 0xfffd)]);
    for glyph in ["....................", "XXXXXXXXXXXXXXXXXXXX"] {
        pdf.add_page(
            PageSpec::new(612.0, 792.0)
                .text("F1", 10.0, 50.0, 700.0, "Amount 123.45")
                .text("Bad", 10.0, 50.0, 680.0, glyph),
        );
    }
    let doc = PdfiumExtractor.extract_bytes(&pdf.build(), None).unwrap();
    assert!(doc.pages[0].stats.has_encoding_issues);
    assert!(!doc.pages[0].stats.needs_ocr);
    assert!(doc.pages[1].stats.needs_ocr);
}

#[cfg(feature = "pdfium")]
#[test]
fn page_and_content_quarter_turns_preserve_table_rows_and_values() {
    use support::pdf_builder::{PageSpec, PdfBuilder};
    for dictionary_angle in [0, 90, 180, 270] {
        for matrix in [
            "1 0 0 1 0 0",
            "0 1 -1 0 792 0",
            "-1 0 0 -1 612 792",
            "0 -1 1 0 0 612",
        ] {
            let mut page = PageSpec::new(612.0, 792.0).with_rotate(dictionary_angle);
            for (r, row) in [
                ["Region", "Revenue"],
                ["North", "123.45"],
                ["South", "678.90"],
            ]
            .iter()
            .enumerate()
            {
                for (c, text) in row.iter().enumerate() {
                    page = page.text(
                        "F1",
                        10.0,
                        60.0 + c as f32 * 180.0,
                        690.0 - r as f32 * 24.0,
                        text,
                    );
                }
            }
            for y in [710.0, 686.0, 662.0, 638.0] {
                page = page.stroked_line(50.0, y, 410.0, y, 0.7, false);
            }
            for x in [50.0, 230.0, 410.0] {
                page = page.stroked_line(x, 638.0, x, 710.0, 0.7, false);
            }
            if matrix.starts_with("0 ") {
                page.media_box = [0.0, 0.0, 792.0, 612.0];
            }
            page.content = format!("q {matrix} cm\n{}Q\n", page.content);
            let mut pdf = PdfBuilder::new();
            pdf.add_page(page);
            let output = opendataloader_rs::extract_bytes(&pdf.build(), None).unwrap();
            let md = output.combined_markdown();
            assert!(
                md.contains("|North|123.45|"),
                "rotation={dictionary_angle} matrix={matrix}: {md}"
            );
            assert!(md.contains("|South|678.90|"), "{md}");
            assert!(!output.pages[0].needs_ocr);
        }
    }
}
