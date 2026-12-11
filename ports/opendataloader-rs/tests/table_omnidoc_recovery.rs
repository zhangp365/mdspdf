#![cfg(feature = "pdfium")]

mod support;

use opendataloader_rs::{
    layout::analyze_document,
    model::{LayoutConfig, LayoutNode, PdfPrimitiveSource, Table},
    pdfium::PdfiumExtractor,
};
use support::{
    mock_page::{make_raw_document, make_raw_page, make_raw_span},
    pdf_builder::{PageSpec, PdfBuilder},
};

fn tables(nodes: &[LayoutNode]) -> Vec<&Table> {
    nodes
        .iter()
        .filter_map(|node| match node {
            LayoutNode::Table(table) => Some(table),
            _ => None,
        })
        .collect()
}

#[test]
fn sidebar_register_is_separated_from_offset_narrative_lines() {
    let mut spans = Vec::new();
    for (i, (label, value)) in [
        ("Price (USD)", "16.55"),
        ("Capital (mn)", "38"),
        ("Shares (mn)", "232"),
        ("Float (mn)", "232"),
        ("Volume (mn)", "97.04"),
    ]
    .into_iter()
    .enumerate()
    {
        let y = 700.0 - i as f32 * 18.0;
        spans.push(make_raw_span(label, 40.0, y - 2.0, 125.0, y + 9.0, 9.0, y));
        spans.push(make_raw_span(value, 190.0, y - 2.0, 220.0, y + 9.0, 9.0, y));
        spans.push(make_raw_span(
            "The adjacent article discusses the outlook. Another sentence follows.",
            260.0,
            y - 5.0,
            575.0,
            y + 7.0,
            10.0,
            y - 3.0,
        ));
    }
    let raw = make_raw_document(vec![make_raw_page(0, 595.0, 842.0, spans)]);
    let doc = analyze_document(&raw, &LayoutConfig::default());
    let found = tables(&doc.pages[0].nodes);
    assert_eq!(found.len(), 1);
    assert_eq!((found[0].row_count(), found[0].col_count()), (5, 2));
    assert!(found[0].bbox.right.0 < 240.0);
    assert!(found[0].text().contains("232"));
    assert!(!found[0].text().contains("article"));
    assert!(
        doc.pages[0]
            .nodes
            .iter()
            .any(|n| !matches!(n, LayoutNode::Table(_)) && n.text().contains("article"))
    );
}

#[test]
fn unruled_contact_register_needs_only_one_numeric_column() {
    let mut spans = Vec::new();
    for (row, record) in [
        ["Role", "Name", "Phone", "Email"],
        ["Sales", "Alice", "5551201000", "alice@example.com"],
        ["Support", "Bob", "5551201001", "bob@example.com"],
        ["Research", "Carol", "5551201002", "carol@example.com"],
        ["Director", "Dora", "5551201003", "dora@example.com"],
    ]
    .into_iter()
    .enumerate()
    {
        let y = 700.0 - row as f32 * 20.0;
        for (col, text) in record.into_iter().enumerate() {
            let x = [50.0, 160.0, 260.0, 380.0][col];
            let width = [65.0, 50.0, 75.0, 150.0][col];
            let mut s = make_raw_span(text, x, y - 2.0, x + width, y + 10.0, 10.0, y);
            if row == 0 {
                s.is_bold = true;
                s.font_weight = Some(700);
            }
            spans.push(s);
        }
    }
    let doc = analyze_document(
        &make_raw_document(vec![make_raw_page(0, 595.0, 842.0, spans)]),
        &LayoutConfig::default(),
    );
    let found = tables(&doc.pages[0].nodes);
    assert_eq!(found.len(), 1);
    assert_eq!((found[0].row_count(), found[0].col_count()), (5, 4));
    assert_eq!(found[0].cell_at(3, 3).unwrap().text(), "carol@example.com");
}

#[test]
fn vector_check_cross_matrix_is_preserved_as_table_cells() {
    let mut page = PageSpec::new(600.0, 800.0);
    for (c, label) in ["Area", "Read", "Write", "Delete"].into_iter().enumerate() {
        page = page.text("F2", 10.0, 50.0 + c as f32 * 100.0, 710.0, label);
    }
    for row in 0..3 {
        let y = 680.0 - row as f32 * 30.0;
        page = page.text("F1", 10.0, 50.0, y, ["North", "South", "West"][row]);
        for col in 0..3 {
            let x = 160.0 + col as f32 * 100.0;
            if (row + col) % 2 == 0 {
                page.content.push_str(&format!(
                    "0 0 0 RG 0.8 w {x} {} m {} {y} l {} {} l S\n",
                    y + 3.5,
                    x + 3.0,
                    x + 7.0,
                    y + 7.0
                ));
            } else {
                // Cross strokes are separate PDF objects, as in real reports.
                page.content.push_str(&format!(
                    "0 0 0 RG 0.8 w {x} {y} m {} {} l S\n{x} {} m {} {y} l S\n",
                    x + 7.0,
                    y + 7.0,
                    y + 7.0,
                    x + 7.0
                ));
            }
        }
    }
    for y in [730.0, 700.0, 670.0, 640.0, 610.0] {
        page = page.stroked_line(40.0, y, 440.0, y, 0.5, false);
    }
    let mut pdf = PdfBuilder::new();
    pdf.add_page(page);
    let raw = PdfiumExtractor.extract_bytes(&pdf.build(), None).unwrap();
    assert_eq!(
        raw.pages[0].texts.iter().filter(|s| s.text == "√").count(),
        5
    );
    assert_eq!(
        raw.pages[0].texts.iter().filter(|s| s.text == "X").count(),
        4
    );
    let doc = analyze_document(&raw, &LayoutConfig::default());
    let found = tables(&doc.pages[0].nodes);
    assert_eq!(found.len(), 1);
    assert_eq!(
        (found[0].row_count(), found[0].col_count()),
        (4, 4),
        "{}",
        opendataloader_rs::layout::table::render_html_table(found[0])
    );
    assert_eq!(found[0].cells.iter().filter(|c| c.text() == "X").count(), 4);
}

#[test]
fn isolated_vector_checklist_does_not_create_table_text() {
    let mut page = PageSpec::new(600.0, 800.0);
    for row in 0..12 {
        let y = 700.0 - row as f32 * 30.0;
        page = page.text("F1", 10.0, 80.0, y, "Checklist item");
        page.content.push_str(&format!(
            "0 0 0 RG 0.8 w 50 {} m 53 {y} l 57 {} l S\n",
            y + 3.5,
            y + 7.0
        ));
    }
    let mut pdf = PdfBuilder::new();
    pdf.add_page(page);
    let raw = PdfiumExtractor.extract_bytes(&pdf.build(), None).unwrap();
    assert!(
        !raw.pages[0]
            .texts
            .iter()
            .any(|s| s.font_name == "VectorTableMark")
    );
}

#[test]
fn filled_vector_checks_in_sparse_matrix_are_extracted() {
    let mut page = PageSpec::new(600.0, 800.0);
    for row in 0..5 {
        let y = 680.0 - row as f32 * 30.0;
        page = page.text("F1", 10.0, 50.0, y, "Region");
        for col in 0..3 {
            if row < 4 && col == row % 3 {
                continue;
            }
            let x = 150.0 + col as f32 * 70.0;
            page.content.push_str(&format!(
                "0 0 0 rg {x} {} m {} {} l {} {} l {} {} l {} {y} l {} {} l h f\n",
                y + 8.0,
                x + 3.0,
                y + 11.0,
                x + 7.0,
                y + 7.0,
                x + 16.0,
                y + 16.0,
                x + 6.0,
                x + 9.0,
                y + 10.0
            ));
        }
    }
    let mut pdf = PdfBuilder::new();
    pdf.add_page(page);
    let raw = PdfiumExtractor.extract_bytes(&pdf.build(), None).unwrap();
    assert_eq!(
        raw.pages[0].texts.iter().filter(|s| s.text == "√").count(),
        11
    );
}

#[test]
fn filled_rounded_frame_preserves_blank_form_rows() {
    let mut page = PageSpec::new(600.0, 800.0)
        .text("F2", 10.0, 65.0, 710.0, "Name")
        .text("F2", 10.0, 260.0, 710.0, "Address");
    // A filled outline with rounded corners, rather than a stroked rectangle.
    page.content.push_str("0 0 0 rg 50 600 m 50 728 l 50 730 52 732 54 732 c 450 732 l 450 730 l 54 730 l 52 730 52 728 52 726 c 52 600 l 50 600 l f\n");
    page = page
        .filled_rect(450.0, 600.0, 2.0, 132.0, [0.0, 0.0, 0.0])
        .filled_rect(50.0, 600.0, 402.0, 2.0, [0.0, 0.0, 0.0])
        .filled_rect(245.0, 600.0, 1.0, 130.0, [0.0, 0.0, 0.0]);
    for y in [700.0, 675.0, 650.0, 625.0] {
        page = page.filled_rect(50.0, y, 400.0, 1.0, [0.0, 0.0, 0.0]);
    }
    let mut pdf = PdfBuilder::new();
    pdf.add_page(page);
    let raw = PdfiumExtractor.extract_bytes(&pdf.build(), None).unwrap();
    assert!(
        raw.pages[0]
            .lines
            .iter()
            .any(|line| (line.start.0.0 - 51.0).abs() < 0.1 && line.length().0 > 100.0)
    );
    let doc = analyze_document(&raw, &LayoutConfig::default());
    let found = tables(&doc.pages[0].nodes);
    assert_eq!(found.len(), 1);
    assert_eq!((found[0].row_count(), found[0].col_count()), (5, 2));
    assert!(found[0].cell_at(4, 1).unwrap().text().is_empty());
}

#[test]
fn overlapping_filled_subpaths_preserve_thin_rules() {
    let mut page = PageSpec::new(600.0, 800.0);
    page.content
        .push_str("0 0 0 rg 50 700 80 1 re 100 700 80 1 re f\n");
    let mut pdf = PdfBuilder::new();
    pdf.add_page(page);
    let raw = PdfiumExtractor.extract_bytes(&pdf.build(), None).unwrap();
    assert!(raw.pages[0].lines.iter().any(|line| {
        (line.start.0.0 - 50.0).abs() < 0.1
            && (line.end.0.0 - 180.0).abs() < 0.1
            && (line.thickness.0 - 1.0).abs() < 0.1
    }));
}

fn raster_page_with_values() -> PageSpec {
    use std::fmt::Write;
    let mut page = PageSpec::new(600.0, 800.0);
    page.content
        .push_str("q 400 0 0 200 50 400 cm BI /W 160 /H 100 /CS /RGB /BPC 8 /F /AHx ID\n");
    for y in 0..100 {
        for x in 0..160 {
            let border = [0, 40, 80, 120, 159].contains(&x) || [0, 25, 50, 75, 99].contains(&y);
            let rgb = if border { "885588" } else { "FFFFFF" };
            write!(page.content, "{rgb}").unwrap();
        }
    }
    page.content.push_str(">\nEI Q\n");
    for (row, y) in [475.0, 425.0].into_iter().enumerate() {
        for col in 0..3 {
            page = page.text(
                "F1",
                10.0,
                170.0 + col as f32 * 100.0,
                y,
                &format!("{}.5", row * 3 + col + 1),
            );
        }
    }
    page
}

#[test]
fn raster_background_grid_with_text_values_retains_table_geometry() {
    let mut pdf = PdfBuilder::new();
    pdf.add_page(raster_page_with_values());
    let raw = PdfiumExtractor.extract_bytes(&pdf.build(), None).unwrap();
    let doc = analyze_document(&raw, &LayoutConfig::default());
    let found = tables(&doc.pages[0].nodes);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].col_count(), 4);
    assert!(found[0].cells.iter().any(|cell| cell.text() == "1.5"));
    assert!(found[0].cells.iter().any(|cell| cell.text() == "6.5"));
}

#[test]
fn raster_background_with_ocr_prose_is_not_a_table() {
    let page = raster_page_with_values().text(
        "F1",
        10.0,
        70.0,
        450.0,
        "These records describe a historical settlement.",
    );
    let mut pdf = PdfBuilder::new();
    pdf.add_page(page);
    let raw = PdfiumExtractor.extract_bytes(&pdf.build(), None).unwrap();
    assert!(raw.pages[0].lines.is_empty());
}

#[test]
fn vertically_flipped_raster_grid_keeps_numeric_cells() {
    let mut page = raster_page_with_values();
    page.content = page
        .content
        .replacen("400 0 0 200 50 400 cm", "400 0 0 -200 50 600 cm", 1);
    let mut pdf = PdfBuilder::new();
    pdf.add_page(page);
    let raw = PdfiumExtractor.extract_bytes(&pdf.build(), None).unwrap();
    let doc = analyze_document(&raw, &LayoutConfig::default());
    let found = tables(&doc.pages[0].nodes);
    assert_eq!(found.len(), 1);
    assert!(found[0].cells.iter().any(|cell| cell.text() == "6.5"));
}
