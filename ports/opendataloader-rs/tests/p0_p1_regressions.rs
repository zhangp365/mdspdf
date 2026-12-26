mod support;

use opendataloader_rs::{
    analyze_and_render,
    layout::analyze_document,
    markdown::MarkdownConfig,
    model::{BBox, ImageBox, LayoutConfig, LayoutNode, PaintOrder, Rgba, TextRenderMode},
    scan::{CharMetrics, evaluate_page_stats},
};
use support::mock_page::{
    make_filled_rect, make_horizontal_line, make_raw_document, make_raw_page, make_raw_span,
    make_vertical_line,
};
#[cfg(feature = "pdfium")]
use support::pdf_builder::{PageSpec, PdfBuilder};

#[cfg(feature = "pdfium")]
#[test]
fn negative_font_size_with_mirrored_ctm_extracts_upright_text() {
    let mut page = PageSpec::new(595.3, 841.9);
    page.content = concat!(
        "1 0 0 -1 0 841.9 cm\n",
        "0.12 0 0 0.12 0 0 cm\n",
        "q 1 0 0 1 750 1480 cm\n",
        "BT /F1 -100 Tf -100 Tz 0 0 Td (Hello Mirrored PDF) Tj ET\n",
        "Q\n",
        "q 1 0 0 1 750 1740 cm\n",
        "BT /F1 -100 Tf -100 Tz 0 0 Td (Second Upright Line) Tj ET\n",
        "Q\n",
    )
    .to_string();
    let mut pdf = PdfBuilder::new();
    pdf.add_page(page);
    let output = opendataloader_rs::extract_bytes(&pdf.build(), None).unwrap();
    let md = output.combined_markdown();
    assert!(md.contains("Hello Mirrored PDF"), "{md}");
    assert!(md.contains("Second Upright Line"), "{md}");
    assert!(!output.pages[0].needs_ocr);
    assert!(!output.pages[0].has_filtered_empty_output);
}

#[test]
fn filtered_empty_guardrail_flags_dropped_visible_text_but_allows_blank_and_hf_only() {
    let tiny = make_raw_span(
        "This visible sentence is mistakenly dropped by tiny filter.",
        50.0,
        500.0,
        320.0,
        500.5,
        0.5,
        500.0,
    );
    let mut dropped_page = make_raw_page(0, 612.0, 792.0, vec![tiny]);
    dropped_page.stats.visible_non_whitespace_chars = 52;
    dropped_page.stats.non_whitespace_chars = 52;

    let blank_page = make_raw_page(1, 612.0, 792.0, Vec::new());

    let output = analyze_and_render(
        &make_raw_document(vec![dropped_page, blank_page]),
        &LayoutConfig::default(),
        &MarkdownConfig::default(),
    );
    assert!(output.pages[0].markdown.trim().is_empty());
    assert!(output.pages[0].has_filtered_empty_output);
    assert!(!output.pages[0].needs_ocr);
    assert!(output.pages[1].markdown.trim().is_empty());
    assert!(!output.pages[1].has_filtered_empty_output);
}

#[test]
fn single_page_hf_strips_running_furniture_over_full_page_scan_and_preserves_body() {
    let mut spans = vec![
        make_raw_span(
            "xxiv   Research handbook on freshwater law",
            60.0,
            742.0,
            340.0,
            751.0,
            9.0,
            742.0,
        ),
        make_raw_span("US 6,592,066 B1", 240.0, 760.0, 350.0, 773.0, 13.5, 760.0),
        make_raw_span(
            "Comunicar, v. XVII, 2009; ISSN: 1134-3478",
            120.0,
            22.0,
            420.0,
            30.0,
            8.0,
            22.0,
        ),
        make_raw_span("Página 6 / 12", 480.0, 22.0, 560.0, 32.0, 11.0, 22.0),
    ];
    for i in 0..10 {
        let y = 660.0 - i as f32 * 22.0;
        spans.push(make_raw_span(
            "This body line provides substantive narrative content for the page.",
            60.0,
            y,
            520.0,
            y + 10.0,
            10.0,
            y,
        ));
    }
    let mut page = make_raw_page(0, 612.0, 792.0, spans);
    page.images.push(ImageBox {
        bbox: BBox::new(0.0, 0.0, 612.0, 792.0),
        pixel_width: 1200,
        pixel_height: 1600,
        area_ratio: 1.0,
        has_transparency: false,
        paint_order: PaintOrder::default(),
        object_slot: None,
        fingerprint: None,
        origin: opendataloader_rs::model::ImageOrigin::Embedded,
    });
    let output = analyze_and_render(
        &make_raw_document(vec![page]),
        &LayoutConfig::default(),
        &MarkdownConfig::default(),
    );
    let md = output.combined_markdown();
    assert!(!md.contains("freshwater law"), "{md}");
    assert!(!md.contains("6,592,066"), "{md}");
    assert!(!md.contains("ISSN:"), "{md}");
    assert!(!md.contains("Página 6 / 12"), "{md}");
    assert!(md.contains("substantive narrative content"), "{md}");
}

#[test]
fn table_of_contents_promotes_to_heading_and_table_footnote_stays_outside() {
    let mut toc_title = make_raw_span("Table of Contents", 70.0, 720.0, 190.0, 736.0, 14.0, 720.0);
    toc_title.is_bold = true;
    toc_title.font_weight = Some(700);
    let mut spans = vec![
        toc_title,
        make_raw_span("Dataset", 80.0, 660.0, 140.0, 668.0, 8.0, 660.0),
        make_raw_span("Modality", 220.0, 660.0, 280.0, 668.0, 8.0, 660.0),
        make_raw_span("Tables", 360.0, 660.0, 410.0, 668.0, 8.0, 660.0),
        make_raw_span("PubTables-1M", 80.0, 640.0, 150.0, 648.0, 8.0, 640.0),
        make_raw_span("PDF", 220.0, 640.0, 250.0, 648.0, 8.0, 640.0),
        make_raw_span("948K", 360.0, 640.0, 395.0, 648.0, 8.0, 640.0),
        make_raw_span(
            "∗ Multiple input modalities, such as image or text, can be derived from PDF data.",
            80.0,
            620.0,
            390.0,
            625.0,
            5.0,
            620.0,
        ),
    ];
    for s in &mut spans[1..4] {
        s.is_bold = true;
        s.font_weight = Some(700);
    }
    let mut page = make_raw_page(0, 612.0, 792.0, spans);
    page.lines = vec![
        make_horizontal_line(75.0, 430.0, 674.0, 0.5),
        make_horizontal_line(75.0, 430.0, 654.0, 0.5),
        make_horizontal_line(75.0, 430.0, 632.0, 0.5),
    ];
    let output = analyze_and_render(
        &make_raw_document(vec![page]),
        &LayoutConfig::default(),
        &MarkdownConfig::default(),
    );
    let md = output.combined_markdown();
    assert!(md.contains("# Table of Contents"), "{md}");
    assert!(md.contains("|PubTables-1M|PDF|948K|"), "{md}");
    assert!(!md.contains("|∗ Multiple"), "{md}");
    assert!(md.contains("Multiple input modalities"), "{md}");
}

#[test]
fn shaded_header_cells_and_horizontal_rules_recover_comparison_table() {
    let mut spans = vec![
        make_raw_span("企业类型", 60.0, 412.0, 120.0, 424.0, 12.0, 412.0),
        make_raw_span("目的", 210.0, 412.0, 240.0, 424.0, 12.0, 412.0),
        make_raw_span("模式和特点", 360.0, 412.0, 430.0, 424.0, 12.0, 412.0),
        make_raw_span("优势", 590.0, 412.0, 620.0, 424.0, 12.0, 412.0),
        make_raw_span("典型企业", 800.0, 412.0, 860.0, 424.0, 12.0, 412.0),
    ];
    let rows = [
        (
            360.0,
            "云服务提供商",
            "以物联网为抓手带动上层应用服务业绩增长",
            "目前多以提供底层计算资源与应用使能平台为主",
            "在互联网领域中积累了丰富的技术商业与生态优势经验",
            "阿里云、腾讯云、百度云、亚马逊等",
        ),
        (
            280.0,
            "通信领域厂商",
            "获得流量业务收入并战略布局物联网新机遇",
            "多以连接管理平台及应用使能平台主要功能为主",
            "在连接管理平台具有绝对优势并拥有全球通用连接能力",
            "中国电信天翼物联、中国移动、华为云等",
        ),
        (
            210.0,
            "软件系统服务商",
            "解决内部开发效率与系统集成优化产品服务",
            "以应用开发平台和行业数字化系统服务内容为主",
            "擅长软件设计生产管理运维具备丰富行业开发服务经验",
            "紫光云、广联达筑联、用友网络等",
        ),
    ];
    for (y, c0, c1, c2, c3, c4) in rows {
        spans.push(make_raw_span(c0, 55.0, y, 140.0, y + 12.0, 12.0, y));
        spans.push(make_raw_span(c1, 160.0, y, 295.0, y + 12.0, 12.0, y));
        spans.push(make_raw_span(c2, 308.0, y, 478.0, y + 12.0, 12.0, y));
        spans.push(make_raw_span(c3, 492.0, y, 725.0, y + 12.0, 12.0, y));
        spans.push(make_raw_span(c4, 738.0, y, 916.0, y + 12.0, 12.0, y));
    }
    spans.push(make_raw_span(
        "数据来源：公开行业研究报告整理汇总",
        45.0,
        155.0,
        360.0,
        167.0,
        11.0,
        155.0,
    ));
    spans.push(make_raw_span(
        "以下为表格结束后的跨列连续研报分析正文内容，应当保留在表格之外而不被竖向切碎入表。",
        45.0,
        130.0,
        880.0,
        142.0,
        12.0,
        130.0,
    ));
    let mut page = make_raw_page(0, 960.0, 540.0, spans);
    let header_red = Rgba::new(116, 0, 0, 255);
    page.rects = vec![
        make_filled_rect(40.0, 406.0, 153.0, 429.0, header_red),
        make_filled_rect(153.0, 406.0, 301.0, 429.0, header_red),
        make_filled_rect(301.0, 406.0, 485.0, 429.0, header_red),
        make_filled_rect(485.0, 406.0, 731.0, 429.0, header_red),
        make_filled_rect(731.0, 406.0, 922.0, 429.0, header_red),
    ];
    page.lines = vec![
        make_horizontal_line(40.0, 922.0, 326.0, 1.0),
        make_horizontal_line(40.0, 922.0, 247.0, 1.0),
        make_horizontal_line(40.0, 922.0, 180.0, 1.0),
        make_horizontal_line(40.0, 922.0, 90.0, 1.0),
    ];
    let doc = analyze_document(&make_raw_document(vec![page]), &LayoutConfig::default());
    let tables: Vec<_> = doc.pages[0]
        .nodes
        .iter()
        .filter_map(|n| match n {
            LayoutNode::Table(t) => Some(t),
            _ => None,
        })
        .collect();
    assert_eq!(tables.len(), 1);
    assert_eq!((tables[0].row_count(), tables[0].col_count()), (4, 5));
    assert!(!tables[0].text().contains("数据来源"));
    assert!(!tables[0].text().contains("跨列连续研报分析正文"));
}

#[test]
fn outer_one_cell_frame_does_not_suppress_inner_borderless_numeric_table() {
    let mut spans = Vec::new();
    let records = [
        ("Jagger", "23.0", "Jagger", "23.6"),
        ("TAM 107", "13.5", "2137", "16.0"),
        ("Trego-HWWW", "7.5", "Dominator", "6.5"),
        ("AgriPro Thunderbolt", "4.3", "2163", "1.5"),
    ];
    for (idx, (a, b, c, d)) in records.iter().enumerate() {
        let y = 680.0 - idx as f32 * 14.0;
        let a_right = 80.0 + a.len() as f32 * 5.0;
        let b_left = 193.0 - b.len() as f32 * 5.0;
        let c_right = 230.0 + c.len() as f32 * 5.0;
        let d_left = 342.0 - d.len() as f32 * 5.0;
        spans.push(make_raw_span(a, 80.0, y, a_right, y + 10.0, 10.0, y));
        spans.push(make_raw_span(b, b_left, y, 193.0, y + 10.0, 10.0, y));
        spans.push(make_raw_span(c, 230.0, y, c_right, y + 10.0, 10.0, y));
        spans.push(make_raw_span(d, d_left, y, 342.0, y + 10.0, 10.0, y));
    }
    let mut page = make_raw_page(0, 612.0, 792.0, spans);
    page.lines = vec![
        make_horizontal_line(54.0, 540.0, 720.0, 1.0),
        make_horizontal_line(54.0, 540.0, 600.0, 1.0),
        make_vertical_line(54.0, 600.0, 720.0, 1.0),
        make_vertical_line(540.0, 600.0, 720.0, 1.0),
    ];
    let doc = analyze_document(&make_raw_document(vec![page]), &LayoutConfig::default());
    let has_multi_col = doc.pages[0]
        .nodes
        .iter()
        .any(|n| matches!(n, LayoutNode::Table(t) if t.col_count() == 4 && t.row_count() == 4));
    assert!(has_multi_col, "{:?}", doc.pages[0].nodes);
}

#[test]
fn watermarked_ocr_scan_retains_invisible_text_and_emits_ocr_layer_flag() {
    let page_box = BBox::new(0.0, 0.0, 600.0, 800.0);
    let full_img = ImageBox {
        bbox: page_box,
        pixel_width: 1200,
        pixel_height: 1600,
        area_ratio: 1.0,
        has_transparency: false,
        paint_order: PaintOrder::default(),
        object_slot: None,
        fingerprint: None,
        origin: opendataloader_rs::model::ImageOrigin::Embedded,
    };
    let stats = evaluate_page_stats(
        page_box,
        CharMetrics {
            total_chars: 1200,
            non_whitespace_chars: 1060,
            visible_non_whitespace_chars: 60,
            invisible_non_whitespace_chars: 1000,
            ..CharMetrics::default()
        },
        &[full_img],
    );
    assert!(stats.has_ocr_text_layer);
    assert!(!stats.needs_ocr);

    let mut hidden_body = make_raw_span(
        "Invisible OCR body text preserved despite visible download banner.",
        50.0,
        500.0,
        420.0,
        510.0,
        10.0,
        500.0,
    );
    hidden_body.render_mode = TextRenderMode::Invisible;
    let banner = make_raw_span(
        "Downloaded from example.org",
        50.0,
        770.0,
        240.0,
        778.0,
        8.0,
        770.0,
    );
    let mut page = make_raw_page(0, 600.0, 800.0, vec![banner, hidden_body]);
    page.images.push(full_img);
    page.stats = stats;
    let output = analyze_and_render(
        &make_raw_document(vec![page]),
        &LayoutConfig::default(),
        &MarkdownConfig::default(),
    );
    assert!(output.pages[0].has_ocr_text_layer);
    assert!(
        output
            .combined_markdown()
            .contains("Invisible OCR body text preserved"),
        "{}",
        output.combined_markdown()
    );
}

#[test]
fn fragmented_ocr_rejoins_letters_and_keeps_word_spaces() {
    let mut spans = Vec::new();
    let mut x = 50.0;
    for ch in "rubber sheets".chars() {
        if ch == ' ' {
            x += 5.0;
            continue;
        }
        let mut span = make_raw_span(&ch.to_string(), x, 500.0, x + 4.0, 510.0, 10.0, 500.0);
        span.render_mode = TextRenderMode::Invisible;
        spans.push(span);
        x += 7.0;
    }
    let mut page = make_raw_page(0, 600.0, 800.0, spans);
    page.stats.has_ocr_text_layer = true;
    let markdown = analyze_and_render(
        &make_raw_document(vec![page]),
        &LayoutConfig::default(),
        &MarkdownConfig::default(),
    )
    .combined_markdown();
    assert!(markdown.contains("rubber sheets"), "{markdown}");
}

#[test]
fn multi_row_single_column_callout_box_is_demoted_to_paragraphs() {
    let mut page = make_raw_page(
        0,
        595.0,
        842.0,
        vec![
            make_raw_span("SUBURB TRENDS", 80.0, 700.0, 220.0, 712.0, 12.0, 700.0),
            make_raw_span(
                "The Suburb Trend graphs show median price changes over time.",
                80.0,
                660.0,
                420.0,
                671.0,
                10.5,
                660.0,
            ),
        ],
    );
    page.lines = vec![
        make_horizontal_line(70.0, 450.0, 720.0, 1.0),
        make_horizontal_line(70.0, 450.0, 685.0, 1.0),
        make_horizontal_line(70.0, 450.0, 645.0, 1.0),
        make_vertical_line(70.0, 645.0, 720.0, 1.0),
        make_vertical_line(450.0, 645.0, 720.0, 1.0),
    ];
    let md = analyze_and_render(
        &make_raw_document(vec![page]),
        &LayoutConfig::default(),
        &MarkdownConfig::default(),
    )
    .combined_markdown();
    assert!(md.contains("SUBURB TRENDS"), "{md}");
    assert!(md.contains("The Suburb Trend graphs"), "{md}");
    assert!(!md.contains("|---|"), "{md}");
}

#[test]
fn single_column_tables_preserve_structure_unless_classified_as_text_frames() {
    use opendataloader_rs::{
        markdown::{TableRenderMode, render_table},
        model::{PageIndex, Paragraph, StyledSpan, Table, TableCell, TableCellKind, TextLine},
    };
    let p0 = PageIndex::from_zero_based(0);
    let make_p = |text: &str, y: f32| {
        let span = StyledSpan::from_raw(&make_raw_span(text, 72.0, y, 300.0, y + 10.0, 10.0, y));
        LayoutNode::Paragraph(Paragraph::from_line(TextLine::from_span(p0, span)))
    };
    let mut table = Table::from_cells(
        p0,
        2,
        1,
        vec![
            {
                let mut c = TableCell::new(p0, 0, 0, 1, 1, BBox::new(72.0, 685.0, 450.0, 720.0));
                c.kind = TableCellKind::Header;
                c.contents.push(make_p("CALLOUT TITLE", 700.0));
                c
            },
            {
                let mut c = TableCell::new(p0, 1, 0, 1, 1, BBox::new(72.0, 645.0, 450.0, 685.0));
                c.contents.push(make_p("Callout body text.", 660.0));
                c
            },
        ],
    )
    .unwrap();
    assert!(!table.is_simple_table());
    let rendered = render_table(&table, TableRenderMode::Auto);
    assert!(rendered.contains("<table>"), "{rendered}");
    assert!(rendered.contains("CALLOUT TITLE"), "{rendered}");
    assert!(rendered.contains("Callout body text."), "{rendered}");
    table.is_text_block = true;
    let rendered = render_table(&table, TableRenderMode::Auto);
    assert_eq!(rendered, "CALLOUT TITLE\n\nCallout body text.");
}

#[test]
fn multi_row_header_table_still_uses_html_while_regular_multi_para_uses_gfm() {
    use opendataloader_rs::{
        markdown::{TableRenderMode, render_table},
        model::{PageIndex, Paragraph, StyledSpan, Table, TableCell, TableCellKind, TextLine},
    };
    let p0 = PageIndex::from_zero_based(0);
    let make_p = |text: &str, y: f32| {
        let span = StyledSpan::from_raw(&make_raw_span(text, 72.0, y, 200.0, y + 10.0, 10.0, y));
        LayoutNode::Paragraph(Paragraph::from_line(TextLine::from_span(p0, span)))
    };
    let mut table = Table::from_cells(
        p0,
        3,
        2,
        vec![
            {
                let mut c = TableCell::new(p0, 0, 0, 1, 1, BBox::new(0.0, 60.0, 100.0, 80.0));
                c.kind = TableCellKind::Header;
                c.contents.push(make_p("Group A", 65.0));
                c
            },
            {
                let mut c = TableCell::new(p0, 0, 1, 1, 1, BBox::new(100.0, 60.0, 200.0, 80.0));
                c.kind = TableCellKind::Header;
                c.contents.push(make_p("Group B", 65.0));
                c
            },
            {
                let mut c = TableCell::new(p0, 1, 0, 1, 1, BBox::new(0.0, 40.0, 100.0, 60.0));
                c.kind = TableCellKind::Header;
                c.contents.push(make_p("Unit A", 45.0));
                c
            },
            {
                let mut c = TableCell::new(p0, 1, 1, 1, 1, BBox::new(100.0, 40.0, 200.0, 60.0));
                c.kind = TableCellKind::Header;
                c.contents.push(make_p("Unit B", 45.0));
                c
            },
            {
                let mut c = TableCell::new(p0, 2, 0, 1, 1, BBox::new(0.0, 0.0, 100.0, 40.0));
                c.contents.push(make_p("10", 20.0));
                c
            },
            {
                let mut c = TableCell::new(p0, 2, 1, 1, 1, BBox::new(100.0, 0.0, 200.0, 40.0));
                c.contents.push(make_p("20", 20.0));
                c
            },
        ],
    )
    .unwrap();
    table.rows[0].is_header_row = true;
    table.rows[1].is_header_row = true;
    assert!(!table.is_simple_table());
    assert!(render_table(&table, TableRenderMode::Auto).starts_with("<table>\n"));
}
