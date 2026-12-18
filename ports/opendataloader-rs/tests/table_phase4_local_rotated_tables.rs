mod support;

use opendataloader_rs::{
    layout::{analyze_document, collect_page_text},
    model::{
        BBox, LayoutConfig, LayoutNode, Pt, RawPage, RotationDeg, Table, TextSpan, VectorLine,
    },
};
use support::mock_page::{
    make_horizontal_line, make_raw_document, make_raw_page, make_raw_span, make_vertical_line,
};

fn extract_tables(nodes: &[LayoutNode]) -> Vec<&Table> {
    nodes
        .iter()
        .filter_map(|n| match n {
            LayoutNode::Table(t) => Some(t),
            _ => None,
        })
        .collect()
}

fn upright_span(text: &str, left: f32, y: f32, width: f32, fs: f32) -> TextSpan {
    make_raw_span(text, left, y, left + width, y + fs, fs, y)
}

fn rot90_span(
    text: &str,
    upright_x: f32,
    upright_y: f32,
    width: f32,
    fs: f32,
    page_w: f32,
    bold: bool,
) -> TextSpan {
    let left = page_w - (upright_y + fs);
    let right = page_w - upright_y;
    let bottom = upright_x;
    let top = upright_x + width;
    let mut span = make_raw_span(text, left, bottom, right, top, fs, bottom);
    span.bbox = BBox::new(left, bottom, right, top);
    span.loose_bbox = span.bbox;
    span.origin = (Pt(right), Pt(bottom));
    span.rotation = RotationDeg::normalized(90.0);
    if bold {
        span.font_name = "Helvetica-Bold".to_string();
        span.font_weight = Some(700);
        span.is_bold = true;
    }
    span
}

fn rot270_span(
    text: &str,
    upright_x: f32,
    upright_y: f32,
    width: f32,
    fs: f32,
    page_h: f32,
    bold: bool,
) -> TextSpan {
    let left = upright_y;
    let right = upright_y + fs;
    let top = page_h - upright_x;
    let bottom = page_h - (upright_x + width);
    let mut span = make_raw_span(text, left, bottom, right, top, fs, top);
    span.bbox = BBox::new(left, bottom, right, top);
    span.loose_bbox = span.bbox;
    span.origin = (Pt(left), Pt(top));
    span.rotation = RotationDeg::normalized(270.0);
    if bold {
        span.font_name = "Helvetica-Bold".to_string();
        span.font_weight = Some(700);
        span.is_bold = true;
    }
    span
}

fn add_upright_prose_column(spans: &mut Vec<TextSpan>, left: f32) {
    let lines = [
        "Evaluation of anticonvulsant potency in preclinical seizure models.",
        "Intraperitoneal administration produced consistent dose-dependent protection.",
        "All comparator compounds were assayed under identical laboratory protocols.",
        "Median effective doses were calculated using standard probit regression.",
        "Behavioral toxicity was evaluated independently on the rotorod apparatus.",
        "Protective indices summarize the therapeutic margin across seizure tests.",
        "These narrative paragraphs keep the dominant page orientation upright.",
        "Additional experimental observations confirm the wide safety window.",
        "No unexpected adverse events were observed at therapeutic dose levels.",
        "Further pharmacokinetic studies will clarify oral bioavailability profiles.",
    ];
    for (idx, text) in lines.iter().enumerate() {
        let y = 700.0 - idx as f32 * 18.0;
        spans.push(upright_span(text, left, y, 220.0, 9.5));
    }
}

fn make_page(width: f32, height: f32, texts: Vec<TextSpan>, lines: Vec<VectorLine>) -> RawPage {
    let mut page = make_raw_page(0, width, height, texts);
    page.lines = lines;
    page
}

#[test]
fn local_rotated_90_table_with_upright_prose_recovers_structured_table() {
    let page_w = 612.0;
    let page_h = 792.0;
    let mut spans = Vec::new();
    add_upright_prose_column(&mut spans, 320.0);

    spans.push(rot90_span(
        "Table 1. Anticonvulsant activity of intraperitoneal AEDs in mice",
        80.0,
        525.0,
        360.0,
        9.0,
        page_w,
        true,
    ));
    let headers = [
        ("AED", 60.0, 50.0),
        ("Rotorod", 170.0, 55.0),
        ("MES", 280.0, 45.0),
        ("PTZ", 390.0, 45.0),
    ];
    for &(label, x, w) in &headers {
        spans.push(rot90_span(label, x, 500.0, w, 8.5, page_w, true));
    }
    let rows = [
        ("Rufinamide", "500", "15.5", "54.0"),
        ("Phenytoin", "65.5", "9.5", "300"),
        ("Phenobarbital", "69.0", "21.8", "13.2"),
        ("Valproate", "425.8", "272", "148.6"),
    ];
    for (r, &(drug, c1, c2, c3)) in rows.iter().enumerate() {
        let y = 478.0 - r as f32 * 18.0;
        spans.push(rot90_span(drug, 60.0, y, 75.0, 8.5, page_w, false));
        spans.push(rot90_span(c1, 170.0, y, 36.0, 8.5, page_w, false));
        spans.push(rot90_span(c2, 280.0, y, 32.0, 8.5, page_w, false));
        spans.push(rot90_span(c3, 390.0, y, 36.0, 8.5, page_w, false));
    }
    spans.push(rot90_span(
        "AED, antiepileptic drug; MES, maximal electroshock.",
        60.0,
        396.0,
        290.0,
        8.0,
        page_w,
        false,
    ));

    let lines = vec![
        make_vertical_line(page_w - 513.0, 55.0, 460.0, 0.8),
        make_vertical_line(page_w - 494.0, 55.0, 460.0, 0.8),
        make_vertical_line(page_w - 416.0, 55.0, 460.0, 0.8),
    ];

    let doc = make_raw_document(vec![make_page(page_w, page_h, spans, lines)]);
    let layout = analyze_document(&doc, &LayoutConfig::default());
    let nodes = &layout.pages[0].nodes;
    let tables = extract_tables(nodes);
    assert_eq!(tables.len(), 1, "expected one recovered rotated 90 table");
    let table = tables[0];
    assert_eq!(table.row_count(), 5);
    assert_eq!(table.col_count(), 4);
    assert_eq!(table.cell_at(0, 0).unwrap().text().trim(), "AED");
    assert_eq!(table.cell_at(1, 0).unwrap().text().trim(), "Rufinamide");
    assert_eq!(table.cell_at(1, 2).unwrap().text().trim(), "15.5");
    assert_eq!(table.cell_at(4, 0).unwrap().text().trim(), "Valproate");
    assert_eq!(table.cell_at(4, 3).unwrap().text().trim(), "148.6");

    let page_text = collect_page_text(nodes);
    assert!(page_text.contains("Evaluation of anticonvulsant potency"));
    assert!(page_text.contains("Anticonvulsant activity of intraperitoneal AEDs"));
}

#[test]
fn local_rotated_270_table_with_upright_prose_recovers_structured_table() {
    let page_w = 612.0;
    let page_h = 792.0;
    let mut spans = Vec::new();
    add_upright_prose_column(&mut spans, 50.0);

    let headers = [
        ("Region", 60.0, 55.0),
        ("Q1", 170.0, 30.0),
        ("Q2", 260.0, 30.0),
        ("Q3", 350.0, 30.0),
    ];
    for &(label, x, w) in &headers {
        spans.push(rot270_span(label, x, 500.0, w, 8.5, page_h, true));
    }
    let rows = [
        ("North", "12.4", "14.1", "15.8"),
        ("South", "10.2", "11.5", "12.9"),
        ("East", "18.6", "19.2", "20.4"),
        ("West", "9.8", "10.3", "11.1"),
    ];
    for (r, &(region, q1, q2, q3)) in rows.iter().enumerate() {
        let y = 478.0 - r as f32 * 18.0;
        spans.push(rot270_span(region, 60.0, y, 50.0, 8.5, page_h, false));
        spans.push(rot270_span(q1, 170.0, y, 32.0, 8.5, page_h, false));
        spans.push(rot270_span(q2, 260.0, y, 32.0, 8.5, page_h, false));
        spans.push(rot270_span(q3, 350.0, y, 32.0, 8.5, page_h, false));
    }

    let lines = vec![
        make_vertical_line(513.0, page_h - 420.0, page_h - 55.0, 0.8),
        make_vertical_line(494.0, page_h - 420.0, page_h - 55.0, 0.8),
        make_vertical_line(416.0, page_h - 420.0, page_h - 55.0, 0.8),
    ];

    let doc = make_raw_document(vec![make_page(page_w, page_h, spans, lines)]);
    let layout = analyze_document(&doc, &LayoutConfig::default());
    let tables = extract_tables(&layout.pages[0].nodes);
    assert_eq!(tables.len(), 1, "expected one recovered rotated 270 table");
    let table = tables[0];
    assert_eq!(table.row_count(), 5);
    assert_eq!(table.col_count(), 4);
    assert_eq!(table.cell_at(0, 0).unwrap().text().trim(), "Region");
    assert_eq!(table.cell_at(1, 0).unwrap().text().trim(), "North");
    assert_eq!(table.cell_at(1, 3).unwrap().text().trim(), "15.8");
    assert_eq!(table.cell_at(4, 0).unwrap().text().trim(), "West");
    assert_eq!(table.cell_at(4, 2).unwrap().text().trim(), "10.3");
}

#[test]
fn rotated_margin_text_and_chart_axis_ticks_are_not_extracted_as_tables() {
    let page_w = 612.0;
    let page_h = 792.0;
    let mut spans = Vec::new();
    add_upright_prose_column(&mut spans, 120.0);

    for (idx, word) in [
        "Downloaded",
        "from",
        "journal",
        "archive",
        "licensed",
        "copy",
        "restricted",
        "distribution",
        "volume",
        "issue",
        "2024",
        "page",
        "12",
        "copyright",
        "notice",
        "reserved",
    ]
    .iter()
    .enumerate()
    {
        spans.push(rot90_span(
            word,
            60.0 + idx as f32 * 38.0,
            585.0,
            30.0,
            8.0,
            page_w,
            false,
        ));
    }

    for idx in 0..18 {
        let label = format!("Cat{:02}", idx + 1);
        spans.push(rot90_span(
            &label,
            180.0,
            450.0 - idx as f32 * 14.0,
            34.0,
            8.0,
            page_w,
            false,
        ));
    }
    let lines = vec![make_horizontal_line(140.0, 440.0, 220.0, 0.8)];

    let doc = make_raw_document(vec![make_page(page_w, page_h, spans, lines)]);
    let layout = analyze_document(&doc, &LayoutConfig::default());
    let tables = extract_tables(&layout.pages[0].nodes);
    assert!(
        tables.is_empty(),
        "rotated margin notice and chart x-axis ticks must not become tables"
    );
}

#[test]
fn upright_table_with_rotated_column_headers_stays_single_upright_table() {
    let page_w = 612.0;
    let page_h = 792.0;
    let mut spans = Vec::new();
    let cols = [80.0, 140.0, 200.0, 260.0, 320.0];
    let col_names = ["Sample", "Alpha", "Beta", "Gamma", "Delta"];
    for (idx, (&x, &name)) in cols.iter().zip(col_names.iter()).enumerate() {
        let mut hdr = make_raw_span(name, x + 10.0, 620.0, x + 19.0, 675.0, 8.5, 620.0);
        hdr.origin = (Pt(x + 19.0), Pt(620.0));
        hdr.rotation = RotationDeg::normalized(90.0);
        spans.push(hdr);
        for row in 0..4 {
            let y = 595.0 - row as f32 * 22.0;
            let val = if idx == 0 {
                format!("Item {}", row + 1)
            } else {
                format!("{}.{}", row + 1, idx)
            };
            spans.push(upright_span(&val, x + 6.0, y, 42.0, 9.0));
        }
    }
    let mut lines = Vec::new();
    for y in [682.0, 614.0, 590.0, 568.0, 546.0, 524.0] {
        lines.push(make_horizontal_line(75.0, 380.0, y, 0.8));
    }
    for x in [75.0, 135.0, 195.0, 255.0, 315.0, 380.0] {
        lines.push(make_vertical_line(x, 524.0, 682.0, 0.8));
    }

    let doc = make_raw_document(vec![make_page(page_w, page_h, spans, lines)]);
    let layout = analyze_document(&doc, &LayoutConfig::default());
    let tables = extract_tables(&layout.pages[0].nodes);
    assert_eq!(tables.len(), 1);
    assert_eq!(tables[0].row_count(), 5);
    assert_eq!(tables[0].col_count(), 5);
    assert_eq!(tables[0].cell_at(1, 0).unwrap().text().trim(), "Item 1");
    assert_eq!(tables[0].cell_at(4, 4).unwrap().text().trim(), "4.4");
}

fn add_footer_prose_words(spans: &mut Vec<TextSpan>, y: f32, words: &[(&str, f32, f32)]) {
    for &(w, x, width) in words {
        spans.push(upright_span(w, x, y, width, 8.0));
    }
}

#[test]
fn bordered_coarse_column_splits_inequality_columns_despite_footer_prose() {
    let mut spans = vec![
        upright_span(
            "Table 2. Summary of assay metrics",
            160.0,
            680.0,
            240.0,
            9.0,
        ),
        upright_span("Drug", 60.0, 650.0, 35.0, 8.5),
        upright_span("ED50 (95% CI)", 150.0, 650.0, 75.0, 8.5),
        upright_span("PI", 270.0, 650.0, 15.0, 8.5),
        upright_span("Score", 330.0, 650.0, 32.0, 8.5),
    ];
    for (idx, &(name, val, ci, pi, score)) in [
        ("Alpha", "15.5", "(12.5-18.1)", ">32.2", "1.4"),
        ("Beta", "9.5", "(8.1-10.4)", "<0.4", "2.1"),
        ("Gamma", "21.8", "(15.0-25.5)", ">9.3", "3.0"),
        ("Delta", "42.0", "(36.0-48.0)", "<0.7", "4.2"),
    ]
    .iter()
    .enumerate()
    {
        let y = 626.0 - idx as f32 * 18.0;
        spans.push(upright_span(name, 60.0, y, 42.0, 8.5));
        spans.push(upright_span(val, 150.0, y, 22.0, 8.5));
        spans.push(upright_span(ci, 175.0, y, 52.0, 8.5));
        spans.push(upright_span(pi, 265.0, y, 26.0, 8.5));
        spans.push(upright_span(score, 330.0, y, 22.0, 8.5));
    }
    add_footer_prose_words(
        &mut spans,
        542.0,
        &[
            ("Note:", 60.0, 26.0),
            ("all", 90.0, 14.0),
            ("median", 108.0, 34.0),
            ("effective", 146.0, 40.0),
            ("doses", 190.0, 28.0),
            ("and", 222.0, 18.0),
            ("protective", 244.0, 44.0),
            ("indices", 292.0, 32.0),
            ("were", 328.0, 24.0),
            ("pooled.", 356.0, 34.0),
        ],
    );
    add_footer_prose_words(
        &mut spans,
        528.0,
        &[
            ("CI,", 60.0, 14.0),
            ("confidence", 78.0, 46.0),
            ("interval;", 128.0, 36.0),
            ("PI,", 168.0, 14.0),
            ("protective", 186.0, 44.0),
            ("index", 234.0, 24.0),
            ("ratio", 262.0, 22.0),
            ("across", 288.0, 28.0),
            ("all", 320.0, 14.0),
            ("assays.", 338.0, 32.0),
        ],
    );
    let lines = vec![
        make_horizontal_line(50.0, 400.0, 695.0, 0.8),
        make_horizontal_line(50.0, 400.0, 668.0, 0.8),
        make_horizontal_line(50.0, 400.0, 644.0, 0.8),
        make_horizontal_line(50.0, 400.0, 520.0, 0.8),
        make_vertical_line(50.0, 520.0, 695.0, 0.8),
        make_vertical_line(400.0, 520.0, 695.0, 0.8),
    ];
    let doc = make_raw_document(vec![make_page(612.0, 792.0, spans, lines)]);
    let layout = analyze_document(&doc, &LayoutConfig::default());
    let tables = extract_tables(&layout.pages[0].nodes);
    assert_eq!(tables.len(), 1);
    let table = tables[0];
    assert_eq!(table.col_count(), 4);
    let alpha_row = (0..table.row_count())
        .find(|&r| {
            table
                .cell_at(r, 0)
                .is_some_and(|c| c.text().contains("Alpha"))
        })
        .expect("expected Alpha row");
    assert_eq!(
        table.cell_at(alpha_row, 1).unwrap().text().trim(),
        "15.5 (12.5-18.1)"
    );
    assert_eq!(table.cell_at(alpha_row, 2).unwrap().text().trim(), ">32.2");
    assert_eq!(table.cell_at(alpha_row, 3).unwrap().text().trim(), "1.4");
}
