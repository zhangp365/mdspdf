mod support;

use opendataloader_rs::{
    MarkdownConfig,
    layout::{
        self,
        table::{
            TableBordersCollection,
            bordered::{TableInputItem, TableProcessContext, process_table_borders},
        },
    },
    model::*,
    render_document, render_nodes,
};
use support::mock_page::{
    make_horizontal_line, make_image_node, make_raw_document, make_raw_page, make_raw_span,
    make_styled_span, make_text_line, make_vertical_line,
};

fn paragraph(page: u32, text: &str, y: f32, size: f32) -> Paragraph {
    Paragraph::from_line(make_text_line(
        page,
        text,
        50.0,
        y,
        280.0,
        y + size,
        size,
        y,
    ))
}

#[test]
fn split_chinese_caption_preserves_atomic_dimension_diagram() {
    let mut texts = vec![
        make_raw_span("图", 230.0, 170.0, 240.0, 180.0, 10.0, 170.0),
        make_raw_span("7:", 243.0, 170.0, 252.0, 180.0, 10.0, 170.0),
        make_raw_span("尺寸", 255.0, 170.0, 280.0, 180.0, 10.0, 170.0),
    ];
    for i in 0..12 {
        texts.push(make_raw_span(
            &format!("{}.25", i),
            90.0 + (i % 3) as f32 * 120.0,
            240.0 + (i / 3) as f32 * 80.0,
            120.0 + (i % 3) as f32 * 120.0,
            250.0 + (i / 3) as f32 * 80.0,
            9.0,
            240.0 + (i / 3) as f32 * 80.0,
        ));
    }
    let mut page = make_raw_page(0, 600.0, 800.0, texts);
    page.lines.extend([
        make_horizontal_line(60.0, 500.0, 200.0, 0.5),
        make_horizontal_line(60.0, 500.0, 700.0, 0.5),
        make_vertical_line(60.0, 200.0, 700.0, 0.5),
        make_vertical_line(500.0, 200.0, 700.0, 0.5),
    ]);
    for i in 0..22 {
        page.lines.push(make_horizontal_line(
            80.0 + (i % 3) as f32 * 120.0,
            120.0 + (i % 3) as f32 * 120.0,
            220.0 + i as f32 * 18.0,
            0.5,
        ));
    }
    let result = layout::analyze_page(&page, &LayoutConfig::default());
    let figure = result
        .nodes
        .iter()
        .find_map(|node| {
            if let LayoutNode::Figure(fig) = node {
                (fig.origin == FigureOrigin::TechnicalDiagram).then_some(fig)
            } else {
                None
            }
        })
        .expect("dimension drawing must have an atomic figure");
    assert!(
        figure
            .bbox
            .contains_box(BBox::new(80.0, 220.0, 390.0, 600.0))
    );
    assert!(
        !result
            .nodes
            .iter()
            .any(|node| matches!(node,LayoutNode::Table(t) if !t.is_text_block()))
    );
    let mut trace = Vec::new();
    layout::diagnostics::write_page_diagnostics(&page, &LayoutConfig::default(), &mut trace)
        .unwrap();
    let trace = String::from_utf8(trace).unwrap();
    assert!(trace.contains("proposed"));
    assert!(trace.contains("deduplicate"));
    assert!(trace.contains("TechnicalDiagram"));
}

#[test]
fn html_merged_cell_keeps_its_exported_image_reference() {
    let page = PageIndex::from_zero_based(0);
    let mut cell = TableCell::new(page, 0, 0, 1, 2, BBox::new(50.0, 100.0, 250.0, 250.0));
    let mut image = make_image_node(60.0, 110.0, 200.0, 200.0);
    if let LayoutNode::Image(img) = &mut image {
        img.asset_file = Some("photo.png".into());
        img.alt_text = Some("A \"photo\"".into());
    }
    cell.contents.push(image);
    let table = Table::from_cells(page, 1, 2, vec![cell]).unwrap();
    let md = render_nodes(
        &[LayoutNode::Table(table)],
        &MarkdownConfig {
            image_link_prefix: Some("assets".into()),
            ..Default::default()
        },
    );
    assert!(
        md.contains("<img src=\"assets/photo.png\" alt=\"A &quot;photo&quot;\">"),
        "{md}"
    );
}

#[test]
fn inline_style_transitions_keep_continuous_bold_and_nested_scripts() {
    let mut a = make_styled_span("Climate ", 50.0, 700.0, 95.0, 712.0, 12.0, 700.0);
    a.is_bold = true;
    let mut b = make_styled_span("CO", 95.0, 700.0, 110.0, 712.0, 12.0, 700.0);
    b.is_bold = true;
    b.is_italic = true;
    let mut c = make_styled_span("2", 110.0, 698.0, 116.0, 705.0, 8.0, 698.0);
    c.is_bold = true;
    c.format = TextFormat::Subscript;
    let line = TextLine::from_spans(PageIndex::from_zero_based(0), vec![a, b, c]).unwrap();
    let md = render_nodes(
        &[LayoutNode::Paragraph(Paragraph::from_line(line))],
        &MarkdownConfig::default(),
    );
    assert_eq!(md, "<strong>Climate <em>CO</em><sub>2</sub></strong>");
}

#[test]
fn alphabetic_substrings_in_prose_do_not_become_list_labels() {
    let page = make_raw_page(
        0,
        600.0,
        800.0,
        vec![
            make_raw_span(
                "As with the earlier mission, the system supplies electrical power.",
                50.0,
                700.0,
                290.0,
                712.0,
                12.0,
                700.0,
            ),
            make_raw_span(
                "At the laboratory, scientists manage the next phase of this mission.",
                50.0,
                650.0,
                290.0,
                662.0,
                12.0,
                650.0,
            ),
        ],
    );
    let result = layout::analyze_page(&page, &LayoutConfig::default());
    assert!(
        !result
            .nodes
            .iter()
            .any(|node| matches!(node, LayoutNode::List(_)))
    );
}

#[test]
fn coarse_records_with_superscript_footnote_split_into_independent_rows() {
    let page = PageIndex::from_zero_based(0);
    let mut cells = Vec::new();
    for row in 0..2 {
        for col in 0..3 {
            cells.push(TableCell::new(
                page,
                row,
                col,
                1,
                1,
                BBox::new(
                    50.0 + col as f32 * 100.0,
                    if row == 0 { 700.0 } else { 640.0 },
                    150.0 + col as f32 * 100.0,
                    if row == 0 { 730.0 } else { 700.0 },
                ),
            ));
        }
    }
    let table = Table::from_cells(page, 2, 3, cells).unwrap();
    let mut items = Vec::new();
    for (c, text) in ["Method", "Error", "Score"].iter().enumerate() {
        items.push(TableInputItem::Span(make_styled_span(
            text,
            60.0 + c as f32 * 100.0,
            710.0,
            100.0 + c as f32 * 100.0,
            720.0,
            10.0,
            710.0,
        )));
    }
    for (y, name, score) in [(680.0, "Network A", "8.43"), (660.0, "Network B", "7.89")] {
        for (c, text) in [name, "-", score].iter().enumerate() {
            items.push(TableInputItem::Span(make_styled_span(
                text,
                60.0 + c as f32 * 100.0,
                y,
                100.0 + c as f32 * 100.0,
                y + 10.0,
                10.0,
                y,
            )));
        }
    }
    let mut note = make_styled_span("†", 300.0, 684.0, 304.0, 690.0, 6.0, 684.0);
    note.format = TextFormat::Superscript;
    items.push(TableInputItem::Span(note));
    let mut tables = TableBordersCollection::new();
    tables.push_table(table);
    let config = LayoutConfig::default();
    let result = process_table_borders(
        items,
        &mut tables,
        &TableProcessContext {
            page,
            rects: &[],
            links: &[],
            config: &config,
            demote_one_cell: false,
        },
    );
    let LayoutNode::Table(t) = &result.emitted_nodes[0] else {
        panic!("missing table")
    };
    assert_eq!(t.row_count(), 3, "{t:?}");
    assert!(t.cell_at(1, 0).unwrap().text().contains("Network A"));
    assert!(!t.cell_at(1, 0).unwrap().text().contains("Network B"));
    assert!(t.cell_at(2, 2).unwrap().text().contains("7.89"));
}

#[test]
fn cross_page_prose_chain_retains_geometry_and_defers_footnote() {
    let mut first = paragraph(
        0,
        "A long sentence continues across the page with an unfinished",
        80.0,
        12.0,
    );
    first.id = Some(NodeId(1));
    let mut next = paragraph(1, "word and finishes here.", 700.0, 12.0);
    next.id = Some(NodeId(2));
    first.continuation_to = next.id;
    next.continuation_from = first.id;
    let foot = paragraph(0, "1 A separate footnote.", 40.0, 8.0);
    let pages = vec![
        LayoutPage {
            index: first.page,
            media_box: BBox::new(0.0, 0.0, 600.0, 800.0),
            nodes: vec![
                LayoutNode::Paragraph(first.clone()),
                LayoutNode::Paragraph(foot),
            ],
            headers_footers: vec![],
            stats: PageStats::default(),
            hidden_text: HiddenTextAudit::default(),
            has_dense_math: false,
        },
        LayoutPage {
            index: next.page,
            media_box: BBox::new(0.0, 0.0, 600.0, 800.0),
            nodes: vec![LayoutNode::Paragraph(next.clone())],
            headers_footers: vec![],
            stats: PageStats::default(),
            hidden_text: HiddenTextAudit::default(),
            has_dense_math: false,
        },
    ];
    let doc = LayoutDocument {
        page_count: 2,
        pages,
        has_encoding_issues: false,
    };
    let md = render_document(&doc, &MarkdownConfig::default()).combined_markdown();
    assert!(md.contains("unfinished word and finishes here."), "{md}");
    assert_eq!(md.matches("word and finishes").count(), 1);
    assert_eq!(doc.pages[1].nodes[0].bbox(), next.bbox);
    assert!(md.find("finishes here").unwrap() < md.find("separate footnote").unwrap());
}

#[test]
fn normal_single_character_answers_remain_readable() {
    let page = make_raw_page(
        0,
        600.0,
        800.0,
        vec![make_raw_span("否", 50.0, 700.0, 62.0, 712.0, 12.0, 700.0)],
    );
    let doc = layout::analyze_document(&make_raw_document(vec![page]), &LayoutConfig::default());
    assert!(
        render_document(&doc, &MarkdownConfig::default())
            .combined_markdown()
            .contains('否')
    );
}

#[test]
fn repeated_linked_notice_is_retained_once_outside_headings_and_tables() {
    let mut pages = Vec::new();
    for n in 0..3 {
        let mut page = make_raw_page(
            n,
            600.0,
            800.0,
            vec![
                make_raw_span(
                    "不推荐用于新项目 (TEST)",
                    300.0,
                    30.0,
                    500.0,
                    42.0,
                    12.0,
                    30.0,
                ),
                make_raw_span(
                    "A normal paragraph remains part of the document.",
                    50.0,
                    650.0,
                    450.0,
                    662.0,
                    12.0,
                    650.0,
                ),
            ],
        );
        page.links.push(LinkAnnot {
            bbox: BBox::new(290.0, 25.0, 510.0, 45.0),
            uri: "https://example.org/status".into(),
        });
        pages.push(page);
    }
    let doc = layout::analyze_document(&make_raw_document(pages), &LayoutConfig::default());
    let md = render_document(&doc, &MarkdownConfig::default()).combined_markdown();
    assert_eq!(md.matches("(TEST)").count(), 1, "{md}");
    assert!(
        !doc.pages
            .iter()
            .flat_map(|p| &p.nodes)
            .any(|n| matches!(n,LayoutNode::Heading(h) if h.paragraph.text().contains("TEST")))
    );
}

#[test]
fn repeated_parenthesized_section_qualifier_is_not_a_running_header() {
    let mut pages = Vec::new();
    for n in 0..3 {
        pages.push(make_raw_page(
            n,
            600.0,
            800.0,
            vec![
                make_raw_span(
                    &format!("Statement {}", n + 1),
                    50.0,
                    760.0,
                    250.0,
                    778.0,
                    18.0,
                    760.0,
                ),
                make_raw_span("(Preliminary)", 50.0, 730.0, 190.0, 748.0, 18.0, 730.0),
                make_raw_span(
                    "Financial figures belong to this statement.",
                    50.0,
                    650.0,
                    450.0,
                    662.0,
                    12.0,
                    650.0,
                ),
            ],
        ));
    }
    let doc = layout::analyze_document(&make_raw_document(pages), &LayoutConfig::default());
    let md = render_document(&doc, &MarkdownConfig::default()).combined_markdown();
    assert_eq!(md.matches("(Preliminary)").count(), 3, "{md}");
}

#[test]
fn display_fraction_is_atomic_and_does_not_consume_adjacent_prose() {
    let mut spans = vec![
        make_raw_span(
            "A preceding sentence remains searchable.",
            50.0,
            550.0,
            440.0,
            560.0,
            10.0,
            550.0,
        ),
        make_raw_span("f(x)", 120.0, 500.0, 145.0, 510.0, 10.0, 500.0),
        make_raw_span("=", 150.0, 500.0, 160.0, 510.0, 10.0, 500.0),
        make_raw_span("a", 175.0, 516.0, 182.0, 526.0, 10.0, 516.0),
        make_raw_span("b", 175.0, 490.0, 182.0, 500.0, 10.0, 490.0),
        make_raw_span(
            "The following paragraph also remains searchable.",
            50.0,
            440.0,
            450.0,
            450.0,
            10.0,
            440.0,
        ),
    ];
    for i in [1, 3, 4] {
        spans[i].font_name = "CMMI10".into();
        spans[i].is_italic = true;
    }
    let page = make_raw_page(0, 600.0, 800.0, spans);
    let doc = layout::analyze_page(&page, &LayoutConfig::default());
    let fig = doc
        .nodes
        .iter()
        .find_map(|n| {
            if let LayoutNode::Figure(f) = n {
                (f.origin == FigureOrigin::MathFormula).then_some(f)
            } else {
                None
            }
        })
        .expect("missing formula figure");
    assert!(fig.bbox.contains_box(BBox::new(175.0, 490.0, 182.0, 526.0)));
    assert!(fig.bbox.bottom.0 > 450.0 && fig.bbox.top.0 < 550.0);
    let text = layout::collect_page_text(&doc.nodes);
    assert!(text.contains("preceding sentence"));
    assert!(text.contains("following paragraph"));
}

#[cfg(feature = "pdfium")]
#[test]
fn thick_stroke_backdrop_preserves_visible_command_but_not_hidden_black_text() {
    use opendataloader_rs::{model::PdfPrimitiveSource, pdfium::PdfiumExtractor};
    use support::pdf_builder::{PageSpec, PdfBuilder};
    let mut builder = PdfBuilder::new();
    let mut page = PageSpec::new(600.0, 800.0);
    page.content.push_str(
        "0.05 0.05 0.1 rg 0 0 600 800 re f\nq 1 0.8 0.8 RG 14 w 50 700 m 140 700 l S Q\n",
    );
    page = page
        .colored_text("F4", 10.0, 55.0, 697.0, [0.0, 0.0, 0.0], "record_audio")
        .colored_text("F1", 10.0, 50.0, 600.0, [0.05, 0.05, 0.1], "Hidden text");
    builder.add_page(page);
    let raw = PdfiumExtractor
        .extract_bytes(&builder.build(), None)
        .unwrap();
    let filtered = layout::filter::filter_page(&raw.pages[0], &LayoutConfig::default());
    let text: String = filtered.spans.iter().map(|s| s.text.as_str()).collect();
    assert!(text.contains("record_audio"), "{text}");
    assert!(!text.contains("Hidden text"));
}

#[test]
fn ordered_toc_list_does_not_absorb_following_unnumbered_toc_entries() {
    let spans = vec![
        make_raw_span(
            "1. Introduction.......................1",
            72.0,
            680.0,
            500.0,
            692.0,
            10.0,
            682.0,
        ),
        make_raw_span(
            "2. Scope..............................4",
            72.0,
            662.0,
            500.0,
            674.0,
            10.0,
            664.0,
        ),
        make_raw_span(
            "3. Profile............................6",
            72.0,
            644.0,
            500.0,
            656.0,
            10.0,
            646.0,
        ),
        make_raw_span(
            "References...........................18",
            72.0,
            626.0,
            500.0,
            638.0,
            10.0,
            628.0,
        ),
        make_raw_span(
            "Appendix A. Glossary.................20",
            72.0,
            608.0,
            500.0,
            620.0,
            10.0,
            610.0,
        ),
    ];
    let page = make_raw_page(0, 612.0, 792.0, spans);
    let doc = layout::analyze_document(&make_raw_document(vec![page]), &LayoutConfig::default());
    let md = render_document(&doc, &MarkdownConfig::default()).combined_markdown();
    let profile_line = md
        .lines()
        .find(|l| l.contains("Profile"))
        .expect("Profile line");
    assert!(!profile_line.contains("References"), "{md}");
    assert!(!profile_line.contains("Glossary"), "{md}");
    assert!(
        md.lines()
            .any(|l| l.contains("References") && !l.contains("Glossary")),
        "{md}"
    );
}

#[test]
fn stacked_images_with_stream_order_separated_captions_bind_one_to_one() {
    let mut img9 = make_image_node(172.0, 376.0, 439.0, 665.0);
    let mut img10 = make_image_node(112.0, 166.0, 500.0, 344.0);
    img9.set_id(NodeId(1));
    img10.set_id(NodeId(2));
    let cap9 = LayoutNode::Paragraph(Paragraph::from_line(make_text_line(
        0,
        "Fig. 9. Decentralized API gateway pattern",
        221.0,
        353.0,
        391.0,
        367.0,
        10.0,
        356.0,
    )));
    let cap10 = LayoutNode::Paragraph(Paragraph::from_line(make_text_line(
        0,
        "Fig. 10. Service-to-service traffic flows",
        150.0,
        143.0,
        462.0,
        157.0,
        10.0,
        146.0,
    )));
    let mut nodes = vec![img9, img10, cap9, cap10];
    layout::caption::process_captions(&mut nodes);
    let linked: Vec<(Option<NodeId>, String)> = nodes
        .iter()
        .filter_map(|n| match n {
            LayoutNode::Caption(c) => Some((c.linked_content_id, c.paragraph.text())),
            _ => None,
        })
        .collect();
    assert_eq!(linked.len(), 2, "{linked:?}");
    assert!(
        linked
            .iter()
            .any(|(id, t)| *id == Some(NodeId(1)) && t.contains("Fig. 9."))
    );
    assert!(
        linked
            .iter()
            .any(|(id, t)| *id == Some(NodeId(2)) && t.contains("Fig. 10."))
    );
}

#[test]
fn multi_panel_framed_diagram_keeps_all_sibling_panels_under_shared_caption() {
    let mut texts = vec![make_raw_span(
        "Figure 3: Differences in pre-training model architectures.",
        72.0,
        620.0,
        525.0,
        632.0,
        10.0,
        622.0,
    )];
    for (x, title) in [(110.0, "BERT"), (220.0, "GPT"), (390.0, "ELMo")] {
        texts.push(make_raw_span(title, x, 755.0, x + 40.0, 767.0, 10.0, 757.0));
    }
    for i in 0..10 {
        texts.push(make_raw_span(
            "Lstm",
            325.0 + (i % 5) as f32 * 36.0,
            695.0 + (i / 5) as f32 * 25.0,
            350.0 + (i % 5) as f32 * 36.0,
            705.0 + (i / 5) as f32 * 25.0,
            8.0,
            697.0 + (i / 5) as f32 * 25.0,
        ));
    }
    let mut page = make_raw_page(0, 612.0, 792.0, texts);
    for (l, r) in [(80.0, 192.0), (198.0, 306.0), (312.0, 524.0)] {
        page.lines.extend([
            make_horizontal_line(l, r, 678.0, 1.0),
            make_horizontal_line(l, r, 777.0, 1.0),
            make_vertical_line(l, 678.0, 777.0, 1.0),
            make_vertical_line(r, 678.0, 777.0, 1.0),
        ]);
    }
    for i in 0..24 {
        page.lines.push(make_horizontal_line(
            320.0 + (i % 4) as f32 * 45.0,
            350.0 + (i % 4) as f32 * 45.0,
            685.0 + (i / 4) as f32 * 12.0,
            0.6,
        ));
    }
    let result = layout::analyze_page(&page, &LayoutConfig::default());
    let figure = result
        .nodes
        .iter()
        .find_map(|n| match n {
            LayoutNode::Figure(f) => Some(f),
            _ => None,
        })
        .expect("expected merged multi-panel figure");
    assert!(
        figure.bbox.left.0 <= 85.0 && figure.bbox.right.0 >= 520.0,
        "{:?}",
        figure.bbox
    );
}

#[test]
fn long_title_above_body_size_is_not_rejected_as_prose() {
    let page = make_raw_page(
        0,
        612.0,
        792.0,
        vec![
            make_raw_span(
                "PubTables-1M: Towards comprehensive table extraction from unstructured documents",
                72.0,
                710.0,
                540.0,
                728.0,
                16.0,
                712.0,
            ),
            make_raw_span(
                "This body paragraph introduces the dataset and describes the evaluation protocol in detail across multiple benchmarks.",
                72.0,
                650.0,
                540.0,
                660.0,
                10.0,
                652.0,
            ),
            make_raw_span(
                "Additional prose lines establish the dominant document body font size clearly for heading inference.",
                72.0,
                634.0,
                540.0,
                644.0,
                10.0,
                636.0,
            ),
        ],
    );
    let doc = layout::analyze_document(&make_raw_document(vec![page]), &LayoutConfig::default());
    assert!(doc.pages[0].nodes.iter().any(|n| {
        matches!(n, LayoutNode::Heading(h) if h.paragraph.text().contains("PubTables-1M"))
    }));
}

#[test]
fn margin_filter_keeps_left_table_index_column_under_header_and_rules() {
    let mut texts = vec![
        make_raw_span("Year", 42.0, 700.0, 62.0, 710.0, 10.0, 702.0),
        make_raw_span("Value", 120.0, 700.0, 160.0, 710.0, 10.0, 702.0),
    ];
    for row in 1..=8 {
        let y = 700.0 - row as f32 * 18.0;
        texts.push(make_raw_span(
            &row.to_string(),
            44.0,
            y,
            52.0,
            y + 10.0,
            10.0,
            y + 2.0,
        ));
        texts.push(make_raw_span(
            "123.45",
            120.0,
            y,
            160.0,
            y + 10.0,
            10.0,
            y + 2.0,
        ));
    }
    let mut page = make_raw_page(0, 600.0, 800.0, texts);
    page.lines.extend([
        make_horizontal_line(40.0, 300.0, 714.0, 0.8),
        make_horizontal_line(40.0, 300.0, 696.0, 0.8),
        make_horizontal_line(40.0, 300.0, 550.0, 0.8),
    ]);
    let filtered = layout::filter::filter_page(&page, &LayoutConfig::default());
    let nums: Vec<&str> = filtered
        .spans
        .iter()
        .map(|s| s.text.trim())
        .filter(|t| matches!(*t, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8"))
        .collect();
    assert_eq!(nums.len(), 8, "{nums:?}");
}

#[test]
fn uniform_bold_with_subscript_stays_markdown_without_html_strong() {
    let mut a = make_styled_span("Storage for CO", 50.0, 700.0, 130.0, 712.0, 12.0, 700.0);
    a.is_bold = true;
    let mut b = make_styled_span("2", 130.0, 698.0, 136.0, 705.0, 8.0, 698.0);
    b.is_bold = true;
    b.format = TextFormat::Subscript;
    let line = TextLine::from_spans(PageIndex::from_zero_based(0), vec![a, b]).unwrap();
    let md = render_nodes(
        &[LayoutNode::Paragraph(Paragraph::from_line(line))],
        &MarkdownConfig::default(),
    );
    assert!(!md.contains("<strong>"), "{md}");
    assert!(md.contains("<sub>**2**</sub>"), "{md}");
}

#[test]
fn cmr_body_question_next_to_equation_is_not_absorbed_as_math_figure() {
    let mut spans = vec![
        make_raw_span(
            "2. Find the value of the ratio",
            50.0,
            526.0,
            260.0,
            536.0,
            10.0,
            526.0,
        ),
        make_raw_span("f(x)", 120.0, 500.0, 145.0, 510.0, 10.0, 500.0),
        make_raw_span("=", 150.0, 500.0, 160.0, 510.0, 10.0, 500.0),
        make_raw_span("a", 175.0, 514.0, 182.0, 522.0, 10.0, 514.0),
        make_raw_span("b", 175.0, 490.0, 182.0, 498.0, 10.0, 490.0),
    ];
    spans[0].font_name = "CMR10".into();
    for i in [1, 3, 4] {
        spans[i].font_name = "CMMI10".into();
        spans[i].is_italic = true;
    }
    let page = make_raw_page(0, 600.0, 800.0, spans);
    let doc = layout::analyze_page(&page, &LayoutConfig::default());
    let text = layout::collect_page_text(&doc.nodes);
    assert!(text.contains("Find the value of the ratio"), "{text}");
}

#[test]
fn monospace_english_prose_is_not_rendered_as_fenced_code_block() {
    let prose_lines = [
        "All children admitted to the hospital during this period were re-",
        "viewed and immunisation data verified for all of them. There were",
        "many children who had received all required first year doses of",
        "triple antigen according to the recommended national schedule.",
    ];
    let mut raw_spans = Vec::new();
    for (i, txt) in prose_lines.iter().enumerate() {
        let y = 700.0 - i as f32 * 13.0;
        let mut s = make_raw_span(txt, 60.0, y, 360.0, y + 10.0, 10.0, y + 2.0);
        s.font_name = "Courier".into();
        raw_spans.push(s);
    }
    let page = make_raw_page(0, 600.0, 800.0, raw_spans);
    let doc = layout::analyze_page(&page, &LayoutConfig::default());
    let md = render_nodes(&doc.nodes, &MarkdownConfig::default());
    assert!(!md.contains("```"), "{md}");
    assert!(md.contains("reviewed and immunisation data"), "{md}");
}

#[test]
fn multicol_wrapped_continuation_merges_when_anchor_column_empty() {
    let mut page = make_raw_page(
        0,
        600.0,
        800.0,
        vec![
            make_raw_span("Milestone", 90.0, 632.0, 160.0, 641.0, 9.0, 633.0),
            make_raw_span("Milestone Date", 250.0, 632.0, 330.0, 641.0, 9.0, 633.0),
            make_raw_span("Deliverable", 400.0, 632.0, 470.0, 641.0, 9.0, 633.0),
            make_raw_span("Initiate Pre-design", 90.0, 612.0, 175.0, 621.0, 9.0, 613.0),
            make_raw_span("September 10, 2001", 250.0, 612.0, 335.0, 621.0, 9.0, 613.0),
            make_raw_span("Notice to Proceed", 400.0, 612.0, 480.0, 621.0, 9.0, 613.0),
            make_raw_span(
                "Complete Design Development",
                90.0,
                590.0,
                215.0,
                599.0,
                9.0,
                591.0,
            ),
            make_raw_span("November 6, 2002", 250.0, 590.0, 325.0, 599.0, 9.0, 591.0),
            make_raw_span(
                "Design Development documents",
                400.0,
                590.0,
                525.0,
                599.0,
                9.0,
                591.0,
            ),
            make_raw_span(
                "(approx. 60% design level)",
                90.0,
                579.0,
                200.0,
                588.0,
                9.0,
                580.0,
            ),
            make_raw_span(
                "submitted to EPA/EPD",
                400.0,
                579.0,
                495.0,
                588.0,
                9.0,
                580.0,
            ),
            make_raw_span(
                "Complete Final Design",
                90.0,
                556.0,
                190.0,
                565.0,
                9.0,
                557.0,
            ),
            make_raw_span("May 2, 2003", 250.0, 556.0, 305.0, 565.0, 9.0, 557.0),
            make_raw_span(
                "Final Design document",
                400.0,
                556.0,
                500.0,
                565.0,
                9.0,
                557.0,
            ),
        ],
    );
    page.lines.extend([
        make_horizontal_line(84.0, 540.0, 645.0, 0.8),
        make_horizontal_line(84.0, 540.0, 628.0, 0.8),
        make_horizontal_line(84.0, 540.0, 550.0, 0.8),
    ]);
    let doc = layout::analyze_page(&page, &LayoutConfig::default());
    let md = render_nodes(&doc.nodes, &MarkdownConfig::default());
    assert!(
        md.contains("Complete Design Development (approx. 60% design level)"),
        "{md}"
    );
    assert!(
        md.contains("Design Development documents submitted to EPA/EPD"),
        "{md}"
    );
}

#[test]
fn left_numeric_column_beside_left_aligned_code_column_splits() {
    let rows = [
        ("Course Alpha", "12", "SECS-P/01"),
        ("Course Beta", "9", "IUS/07"),
        ("Course Gamma", "6", "SECS-S/03"),
        ("Course Delta", "9", "INF/01"),
    ];
    let mut spans = vec![
        make_raw_span("Learning activity", 40.0, 660.0, 130.0, 670.0, 9.5, 662.0),
        make_raw_span("Ects", 466.0, 660.0, 484.0, 670.0, 9.5, 662.0),
        make_raw_span("Sector", 492.0, 660.0, 520.0, 670.0, 9.5, 662.0),
    ];
    for (i, (name, ects, sector)) in rows.iter().enumerate() {
        let y = 645.0 - i as f32 * 12.0;
        let num_l = if ects.len() == 2 { 479.4 } else { 483.0 };
        spans.push(make_raw_span(name, 40.0, y, 140.0, y + 9.0, 9.0, y + 1.5));
        spans.push(make_raw_span(ects, num_l, y, 486.4, y + 9.0, 9.0, y + 1.5));
        spans.push(make_raw_span(
            sector,
            492.4,
            y,
            528.0,
            y + 9.0,
            9.0,
            y + 1.5,
        ));
    }
    let mut page = make_raw_page(0, 600.0, 800.0, spans);
    page.lines.extend([
        make_horizontal_line(30.0, 560.0, 674.0, 0.8),
        make_horizontal_line(30.0, 560.0, 657.0, 0.8),
        make_horizontal_line(30.0, 560.0, 600.0, 0.8),
    ]);
    let doc = layout::analyze_page(&page, &LayoutConfig::default());
    let table = doc
        .nodes
        .iter()
        .find_map(|n| match n {
            LayoutNode::Table(t) => Some(t),
            _ => None,
        })
        .expect("table detected");
    assert_eq!(table.col_count(), 3);
    let md = render_nodes(&doc.nodes, &MarkdownConfig::default());
    assert!(md.contains("|9|INF/01|"), "{md}");
}
