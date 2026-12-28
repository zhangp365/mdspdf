mod support;

use opendataloader_rs::layout::table::TableBordersCollection;
use opendataloader_rs::layout::table::cluster::{self, BorderlessPrecision};
use opendataloader_rs::layout::{analyze_document, header_footer, reading_order};
use opendataloader_rs::markdown::{MarkdownConfig, render_document};
use opendataloader_rs::model::{BBox, ImageBox, LayoutConfig, LayoutNode, PageIndex, PaintOrder};
use opendataloader_rs::scan::{CharMetrics, evaluate_page_stats_with_vectors};
use support::mock_page::{
    make_bold_span, make_horizontal_line, make_line_node, make_line_node_sized, make_raw_document,
    make_raw_page, make_raw_span, make_styled_span, make_vertical_line,
};

fn find_tables(nodes: &[LayoutNode]) -> Vec<&opendataloader_rs::model::Table> {
    nodes
        .iter()
        .filter_map(|n| match n {
            LayoutNode::Table(t) => Some(t),
            _ => None,
        })
        .collect()
}

#[test]
fn smart_markdown_escaping_preserves_prose_and_escapes_html_strictly() {
    let spans = vec![
        make_raw_span(
            "R&D spending grew >50% when p < 0.05.",
            60.0,
            700.0,
            320.0,
            712.0,
            10.0,
            700.0,
        ),
        make_raw_span(
            "Literal tags like <span> & &nbsp; stay safe.",
            60.0,
            680.0,
            320.0,
            692.0,
            10.0,
            680.0,
        ),
    ];
    let doc = analyze_document(
        &make_raw_document(vec![make_raw_page(0, 595.0, 842.0, spans)]),
        &LayoutConfig::default(),
    );
    let md = &render_document(&doc, &MarkdownConfig::default()).pages[0].markdown;
    assert!(
        md.contains("R&D spending grew >50% when p < 0.05."),
        "unexpected md:\n{md}"
    );
    assert!(
        !md.contains("R&amp;D"),
        "ampersand in prose should not be HTML-escaped:\n{md}"
    );
    assert!(
        md.contains("&lt;span&gt;"),
        "HTML-like tag should be escaped:\n{md}"
    );
    assert!(
        md.contains("&amp;nbsp;"),
        "HTML entity-like token should be escaped:\n{md}"
    );
}

#[test]
fn scan_detects_vector_outlined_text_and_ocr_text_layer_warning() {
    let page = BBox::new(0.0, 0.0, 612.0, 792.0);
    // 220 glyph-sized vector paths spread across the page (outlined Illustrator text)
    let glyph_paths: Vec<BBox> = (0..220)
        .map(|i| {
            let col = (i % 22) as f32;
            let row = (i / 22) as f32;
            let x = 60.0 + col * 20.0;
            let y = 200.0 + row * 40.0;
            let width = 5.0 + (i % 5) as f32;
            BBox::new(x, y, x + width, y + 10.0)
        })
        .collect();
    let outlined =
        evaluate_page_stats_with_vectors(page, CharMetrics::default(), &[], &glyph_paths);
    assert!(outlined.needs_ocr);
    assert!(outlined.has_vector_outlined_text);
    assert!(!outlined.has_ocr_text_layer);

    // Small decorative logo cluster (< 150 glyph candidates) must not trigger vector-outlined OCR.
    let small_logo =
        evaluate_page_stats_with_vectors(page, CharMetrics::default(), &[], &glyph_paths[..40]);
    assert!(!small_logo.needs_ocr);
    assert!(!small_logo.has_vector_outlined_text);

    // Scanned PDF with invisible OCR text layer preserves needs_ocr = false and flags warning.
    let full_img = ImageBox {
        bbox: page,
        pixel_width: 1200,
        pixel_height: 1600,
        area_ratio: 1.0,
        has_transparency: false,
        paint_order: PaintOrder::default(),
        object_slot: None,
        fingerprint: None,
        origin: opendataloader_rs::model::ImageOrigin::Embedded,
    };
    let ocr_layered = evaluate_page_stats_with_vectors(
        page,
        CharMetrics {
            total_chars: 400,
            non_whitespace_chars: 350,
            invisible_non_whitespace_chars: 350,
            visible_non_whitespace_chars: 0,
            ..CharMetrics::default()
        },
        &[full_img],
        &[],
    );
    assert!(!ocr_layered.needs_ocr);
    assert!(ocr_layered.has_ocr_text_layer);
    assert!(!ocr_layered.has_vector_outlined_text);
}

#[test]
fn single_page_header_footer_strips_running_meta_and_preserves_footnotes() {
    let page_box = BBox::new(0.0, 0.0, 600.0, 800.0);
    let mut pages = vec![vec![
        // Top running header metadata + page number
        make_line_node_sized(
            "Journal of Testing, Vol. 12",
            60.0,
            768.0,
            220.0,
            777.0,
            8.0,
        ),
        make_line_node_sized("42", 520.0, 768.0, 535.0, 777.0, 8.0),
        // Body lines (>= 320 chars total)
        make_line_node(
            "This research examines document layout recovery across multi-column pages and tables.",
            60.0,
            680.0,
            540.0,
            692.0,
        ),
        make_line_node(
            "Our empirical evaluation measures text fidelity, table structure, and heading accuracy.",
            60.0,
            658.0,
            540.0,
            670.0,
        ),
        make_line_node(
            "Single-page excerpts frequently include running citations and standalone page numbers.",
            60.0,
            636.0,
            540.0,
            648.0,
        ),
        make_line_node(
            "However, numbered academic footnotes at the bottom of the page belong to document prose.",
            60.0,
            614.0,
            540.0,
            626.0,
        ),
        make_line_node(
            "Additional experimental details are summarized in the appendix and accompanying tables.",
            60.0,
            592.0,
            540.0,
            604.0,
        ),
        // Numbered footnote near bottom margin: MUST be preserved, NOT stripped!
        make_line_node_sized(
            "10. A negative effect associated with this parameter suggests the baseline model requires calibration.",
            60.0,
            48.0,
            540.0,
            56.0,
            8.0,
        ),
        // Citation/DOI running footer at very bottom: MUST be stripped!
        make_line_node_sized(
            "Please cite this article as: Doe et al., http://dx.doi.org/10.1000/test.2026",
            60.0,
            18.0,
            480.0,
            26.0,
            8.0,
        ),
    ]];
    header_footer::process_headers_and_footers(&mut pages, &[Some(page_box)]);
    let body_text: String = pages[0]
        .iter()
        .filter(|n| !matches!(n, LayoutNode::HeaderFooter(_)))
        .map(LayoutNode::text)
        .collect::<Vec<_>>()
        .join("\n");
    let hf_text: String = pages[0]
        .iter()
        .filter(|n| matches!(n, LayoutNode::HeaderFooter(_)))
        .map(LayoutNode::text)
        .collect::<Vec<_>>()
        .join("\n");

    assert!(
        hf_text.contains("42"),
        "page number should be in HF: {hf_text}"
    );
    assert!(
        hf_text.contains("dx.doi.org"),
        "DOI citation footer should be in HF: {hf_text}"
    );
    assert!(
        body_text.contains("10. A negative effect"),
        "numbered footnote must stay in body, not HF!\nbody:\n{body_text}\nhf:\n{hf_text}"
    );
}

#[test]
fn single_page_footer_preserves_wrapped_numbered_reference_with_url() {
    let page_box = BBox::new(0.0, 0.0, 600.0, 800.0);
    let mut nodes: Vec<_> = (0..6)
        .map(|row| {
            let bottom = 680.0 - row as f32 * 24.0;
            make_line_node_sized(
                "Document body explains the assumptions used to project revenues over the next decade.",
                54.0,
                bottom,
                550.0,
                bottom + 12.0,
                11.0,
            )
        })
        .collect();
    nodes.extend([
        make_line_node_sized(
            "4. Budget Office, How the agency projects tariff",
            54.0,
            62.0,
            270.0,
            73.0,
            9.0,
        ),
        make_line_node_sized(
            "revenues (October 2024), www.example.org/publication/60692.",
            69.0,
            51.0,
            285.0,
            62.0,
            9.0,
        ),
        make_line_node_sized(
            "Please cite this article as: Doe et al., http://dx.doi.org/10.1000/test.2026",
            54.0,
            18.0,
            480.0,
            26.0,
            8.0,
        ),
    ]);
    let mut pages = vec![nodes];
    header_footer::process_headers_and_footers(&mut pages, &[Some(page_box)]);
    let body = pages[0]
        .iter()
        .filter(|node| !matches!(node, LayoutNode::HeaderFooter(_)))
        .map(LayoutNode::text)
        .collect::<Vec<_>>()
        .join("\n");
    let footer = pages[0]
        .iter()
        .filter(|node| matches!(node, LayoutNode::HeaderFooter(_)))
        .map(LayoutNode::text)
        .collect::<Vec<_>>()
        .join("\n");
    assert!(body.contains("www.example.org/publication/60692"), "{body}");
    assert!(
        !footer.contains("www.example.org/publication/60692"),
        "{footer}"
    );
    assert!(footer.contains("dx.doi.org"), "{footer}");
}

#[test]
fn borderless_high_precision_detects_quantitative_table_and_rejects_toc() {
    let page = PageIndex::from_zero_based(0);
    let page_box = BBox::new(0.0, 0.0, 600.0, 800.0);
    let empty = TableBordersCollection::new();

    // 1. Quantitative borderless table (like ODL 01030000000127)
    let quant_spans = vec![
        make_bold_span("Year", 60.0, 700.0, 90.0, 710.0, 10.0, 700.0),
        make_bold_span("3-Year", 160.0, 700.0, 200.0, 710.0, 10.0, 700.0),
        make_bold_span("5-Year", 260.0, 700.0, 300.0, 710.0, 10.0, 700.0),
        make_bold_span("7-Year", 360.0, 700.0, 400.0, 710.0, 10.0, 700.0),
        make_styled_span("1", 60.0, 682.0, 70.0, 692.0, 10.0, 682.0),
        make_styled_span("33.0%", 160.0, 682.0, 195.0, 692.0, 10.0, 682.0),
        make_styled_span("20.0%", 260.0, 682.0, 295.0, 692.0, 10.0, 682.0),
        make_styled_span("14.3%", 360.0, 682.0, 395.0, 692.0, 10.0, 682.0),
        make_styled_span("2", 60.0, 664.0, 70.0, 674.0, 10.0, 664.0),
        make_styled_span("44.5%", 160.0, 664.0, 195.0, 674.0, 10.0, 664.0),
        make_styled_span("32.0%", 260.0, 664.0, 295.0, 674.0, 10.0, 664.0),
        make_styled_span("24.5%", 360.0, 664.0, 395.0, 674.0, 10.0, 664.0),
        make_styled_span("3", 60.0, 646.0, 70.0, 656.0, 10.0, 646.0),
        make_styled_span("14.8%", 160.0, 646.0, 195.0, 656.0, 10.0, 646.0),
        make_styled_span("19.2%", 260.0, 646.0, 295.0, 656.0, 10.0, 646.0),
        make_styled_span("17.5%", 360.0, 646.0, 395.0, 656.0, 10.0, 646.0),
    ];
    let quant_tables = cluster::detect_cluster_tables_with_precision(
        page,
        page_box,
        &quant_spans,
        &[],
        &empty,
        BorderlessPrecision::HighPrecision,
    );
    assert_eq!(quant_tables.len(), 1);
    assert_eq!(quant_tables[0].table.col_count(), 4);
    assert_eq!(quant_tables[0].table.row_count(), 4);

    // 2. Table of Contents MUST be rejected in both HighPrecision and Broad modes.
    let toc_spans = vec![
        make_styled_span("1. Front Matter", 60.0, 700.0, 160.0, 710.0, 10.0, 700.0),
        make_styled_span("1", 500.0, 700.0, 510.0, 710.0, 10.0, 700.0),
        make_styled_span(
            "2. Introduction to Research",
            60.0,
            682.0,
            230.0,
            692.0,
            10.0,
            682.0,
        ),
        make_styled_span("3", 500.0, 682.0, 510.0, 692.0, 10.0, 682.0),
        make_styled_span(
            "3. Our Mental Shortcuts",
            60.0,
            664.0,
            210.0,
            674.0,
            10.0,
            664.0,
        ),
        make_styled_span("13", 495.0, 664.0, 510.0, 674.0, 10.0, 664.0),
        make_styled_span(
            "4. Identifying a Topic",
            60.0,
            646.0,
            200.0,
            656.0,
            10.0,
            646.0,
        ),
        make_styled_span("25", 495.0, 646.0, 510.0, 656.0, 10.0, 646.0),
    ];
    assert!(
        cluster::detect_cluster_tables_with_precision(
            page,
            page_box,
            &toc_spans,
            &[],
            &empty,
            BorderlessPrecision::HighPrecision,
        )
        .is_empty(),
        "ToC must not be classified as a borderless table"
    );
    assert!(
        cluster::detect_cluster_tables_with_precision(
            page,
            page_box,
            &toc_spans,
            &[],
            &empty,
            BorderlessPrecision::Broad,
        )
        .is_empty(),
        "ToC must also be rejected in Broad cluster mode"
    );
}

#[test]
fn wide_coarse_bordered_table_splits_body_rows_into_columns() {
    // Models EIA STEO Table 1: bordered header with 2 year groups (4 quarters each)
    // and one tall bottom body box holding multiple dot-leader data rows.
    let mut lines = vec![
        make_horizontal_line(40.0, 540.0, 740.0, 1.0),
        make_horizontal_line(40.0, 540.0, 720.0, 1.0),
        make_horizontal_line(40.0, 540.0, 700.0, 1.0),
        make_horizontal_line(40.0, 540.0, 600.0, 1.0),
        make_vertical_line(40.0, 600.0, 740.0, 1.0),
        make_vertical_line(240.0, 600.0, 740.0, 1.0),
        make_vertical_line(390.0, 600.0, 740.0, 1.0),
        make_vertical_line(540.0, 600.0, 740.0, 1.0),
    ];
    // Sub-column dividers in header row 2 only
    for x in [277.5, 315.0, 352.5, 427.5, 465.0, 502.5] {
        lines.push(make_vertical_line(x, 700.0, 720.0, 0.5));
    }

    let mut spans = vec![
        make_raw_span("2025", 300.0, 726.0, 330.0, 735.0, 9.0, 726.0),
        make_raw_span("2026", 450.0, 726.0, 480.0, 735.0, 9.0, 726.0),
    ];
    let q_xs = [250.0, 287.5, 325.0, 362.5, 400.0, 437.5, 475.0, 512.5];
    let q_labels = ["Q1", "Q2", "Q3", "Q4", "Q1", "Q2", "Q3", "Q4"];
    for (&x, &lbl) in q_xs.iter().zip(q_labels.iter()) {
        spans.push(make_raw_span(lbl, x, 705.0, x + 16.0, 714.0, 8.5, 705.0));
    }

    let data_rows = [
        (
            "Crude Oil Production",
            [
                "13.32", "13.58", "13.82", "13.91", "13.58", "13.88", "13.95", "14.05",
            ],
        ),
        (
            "Dry Natural Gas",
            [
                "105.5", "106.9", "108.3", "109.7", "110.0", "111.3", "113.6", "113.8",
            ],
        ),
        (
            "Coal Production",
            ["132", "128", "136", "132", "132", "125", "131", "133"],
        ),
        (
            "Liquid Fuels",
            [
                "20.38", "20.68", "21.09", "20.78", "20.71", "20.53", "20.61", "20.54",
            ],
        ),
    ];
    for (idx, (label, vals)) in data_rows.iter().enumerate() {
        let y = 682.0 - idx as f32 * 18.0;
        spans.push(make_raw_span(label, 48.0, y, 220.0, y + 9.0, 8.5, y));
        for (&x, &val) in q_xs.iter().zip(vals.iter()) {
            spans.push(make_raw_span(val, x, y, x + 22.0, y + 9.0, 8.5, y));
        }
    }

    let mut page = make_raw_page(0, 595.0, 842.0, spans);
    page.lines = lines;
    let doc = analyze_document(&make_raw_document(vec![page]), &LayoutConfig::default());
    let tables = find_tables(&doc.pages[0].nodes);
    assert_eq!(tables.len(), 1);
    let tbl = tables[0];
    assert_eq!(tbl.col_count(), 9, "expected label + 8 quarter columns");
    assert!(
        tbl.row_count() >= 6,
        "expected 2 header + 4 data rows, got {}",
        tbl.row_count()
    );
    let md = &render_document(&doc, &MarkdownConfig::default()).pages[0].markdown;
    assert!(md.contains("Crude Oil Production") && md.contains("14.05"));
    assert!(md.contains("Liquid Fuels") && md.contains("20.54"));
}

#[test]
fn open_top_and_bottom_horizontal_rule_table_captures_header_and_last_row() {
    let mut page = make_raw_page(
        0,
        595.0,
        842.0,
        vec![
            // Header sits ABOVE the top horizontal rule
            make_raw_span("Program", 60.0, 728.0, 120.0, 738.0, 10.0, 728.0),
            make_raw_span("Budget", 260.0, 728.0, 310.0, 738.0, 10.0, 728.0),
            make_raw_span("Status", 420.0, 728.0, 470.0, 738.0, 10.0, 728.0),
            // Body rows separated by horizontal rules
            make_raw_span("Alpha", 60.0, 704.0, 100.0, 714.0, 10.0, 704.0),
            make_raw_span("$12M", 260.0, 704.0, 295.0, 714.0, 10.0, 704.0),
            make_raw_span("Active", 420.0, 704.0, 460.0, 714.0, 10.0, 704.0),
            make_raw_span("Beta", 60.0, 680.0, 95.0, 690.0, 10.0, 680.0),
            make_raw_span("$8M", 260.0, 680.0, 290.0, 690.0, 10.0, 680.0),
            make_raw_span("Review", 420.0, 680.0, 465.0, 690.0, 10.0, 680.0),
            // Trailing row sits BELOW the bottom horizontal rule
            make_raw_span("Gamma", 60.0, 656.0, 105.0, 666.0, 10.0, 656.0),
            make_raw_span("$15M", 260.0, 656.0, 295.0, 666.0, 10.0, 656.0),
            make_raw_span("Done", 420.0, 656.0, 455.0, 666.0, 10.0, 656.0),
        ],
    );
    page.lines = vec![
        make_horizontal_line(50.0, 500.0, 722.0, 1.0),
        make_horizontal_line(50.0, 500.0, 698.0, 1.0),
        make_horizontal_line(50.0, 500.0, 674.0, 1.0),
    ];
    let doc = analyze_document(&make_raw_document(vec![page]), &LayoutConfig::default());
    let tables = find_tables(&doc.pages[0].nodes);
    assert_eq!(tables.len(), 1);
    assert_eq!(tables[0].row_count(), 4);
    assert_eq!(tables[0].cell_at(0, 0).unwrap().text(), "Program");
    assert_eq!(tables[0].cell_at(3, 0).unwrap().text(), "Gamma");
}

#[test]
fn empty_decorative_checkbox_table_is_dropped() {
    // 2-row empty checkbox grid with no text or images
    let mut page = make_raw_page(
        0,
        595.0,
        842.0,
        vec![make_raw_span(
            "Check the box if applicable.",
            60.0,
            700.0,
            240.0,
            710.0,
            10.0,
            700.0,
        )],
    );
    page.lines = vec![
        make_horizontal_line(450.0, 470.0, 712.0, 1.0),
        make_horizontal_line(450.0, 470.0, 700.0, 1.0),
        make_horizontal_line(450.0, 470.0, 688.0, 1.0),
        make_vertical_line(450.0, 688.0, 712.0, 1.0),
        make_vertical_line(470.0, 688.0, 712.0, 1.0),
    ];
    let doc = analyze_document(&make_raw_document(vec![page]), &LayoutConfig::default());
    assert!(
        find_tables(&doc.pages[0].nodes).is_empty(),
        "empty decorative checkbox grid should be dropped"
    );
}

#[test]
fn top_banner_above_narrow_sidebar_preserves_reading_order() {
    // Models IRS Form W-4: top title banner sits above a narrow left sidebar ("Step 1" .. "Step 4").
    let nodes = vec![
        make_line_node("Form W-4", 40.0, 760.0, 120.0, 775.0),
        make_line_node(
            "Employee's Withholding Certificate",
            180.0,
            755.0,
            450.0,
            775.0,
        ),
        make_line_node("OMB No. 1545-0074", 490.0, 760.0, 560.0, 772.0),
        make_line_node("Step 1: Personal Info", 40.0, 660.0, 115.0, 685.0),
        make_line_node("First name and middle initial", 135.0, 670.0, 320.0, 682.0),
        make_line_node("Step 2: Multiple Jobs", 40.0, 520.0, 115.0, 550.0),
        make_line_node(
            "Complete this step if you hold more than one job.",
            135.0,
            530.0,
            520.0,
            542.0,
        ),
        make_line_node("Step 4: Adjustments", 40.0, 380.0, 115.0, 410.0),
        make_line_node("Other income not from jobs.", 135.0, 390.0, 420.0, 402.0),
    ];
    let ordered = reading_order::sort(nodes);
    let texts: Vec<String> = ordered.iter().map(LayoutNode::text).collect();
    let title_pos = texts
        .iter()
        .position(|t| t.contains("Withholding Certificate"))
        .unwrap();
    let step1_pos = texts.iter().position(|t| t.contains("Step 1")).unwrap();
    assert!(
        title_pos < step1_pos,
        "top banner title must appear before Step 1, got order: {texts:?}"
    );
}

#[test]
fn long_cjk_narrative_sentence_is_not_promoted_to_heading() {
    let mut heading_span =
        make_raw_span("一、行业发展趋势", 60.0, 720.0, 220.0, 736.0, 14.0, 720.0);
    heading_span.font_name = "SimHei-Bold".to_string();
    heading_span.font_weight = Some(700);

    let mut long_lead = make_raw_span(
        "随着人工智能和大数据技术在金融、制造与医疗行业的持续渗透，企业数字化转型正进入深度协同阶段，整体效率显著提升。",
        60.0,
        680.0,
        540.0,
        694.0,
        13.0,
        680.0,
    );
    long_lead.font_name = "SimHei-Bold".to_string();
    long_lead.font_weight = Some(700);

    let page = make_raw_page(
        0,
        595.0,
        842.0,
        vec![
            heading_span,
            long_lead,
            make_raw_span(
                "本文结合公开调研数据，对核心指标进行了系统对比分析。",
                60.0,
                640.0,
                480.0,
                650.0,
                10.0,
                640.0,
            ),
            make_raw_span(
                "研究结果显示，头部企业已建立完善的数据治理体系。",
                60.0,
                620.0,
                460.0,
                630.0,
                10.0,
                620.0,
            ),
        ],
    );
    let doc = analyze_document(&make_raw_document(vec![page]), &LayoutConfig::default());
    let headings: Vec<String> = doc.pages[0]
        .nodes
        .iter()
        .filter_map(|n| match n {
            LayoutNode::Heading(h) => Some(h.paragraph.text()),
            _ => None,
        })
        .collect();
    assert!(
        headings.iter().any(|h| h.contains("一、行业发展趋势")),
        "concise CJK section title should become Heading, got: {headings:?}"
    );
    assert!(
        !headings
            .iter()
            .any(|h| h.contains("随着人工智能和大数据技术")),
        "long multi-clause CJK narrative sentence must NOT become Heading, got: {headings:?}"
    );
}
