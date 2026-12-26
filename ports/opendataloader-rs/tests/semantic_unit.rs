mod support;

use opendataloader_rs::{
    layout::{
        analyze_document, caption, header_footer,
        heading::{self, ModeWeightStatistics, TextNodeStatistics, TextNodeStatisticsConfig},
        list, text_utils,
    },
    model::{
        BBox, HeaderFooter, HeaderFooterKind, Heading, HeadingLevel, ImageBox, ImageNode,
        LayoutConfig, LayoutNode, ListBlock, ListItem, NodeId, NumberingStyle, PageIndex,
        Paragraph, Rgba, SemanticLevel, TextLine,
    },
};
use support::mock_page::{
    make_raw_document, make_raw_page, make_raw_span, make_styled_span, make_text_line,
};

fn make_para_styled(
    page: u32,
    text: &str,
    bbox: [f32; 4],
    font_size: f32,
    weight: f32,
    color: Rgba,
) -> Paragraph {
    let mut span = make_styled_span(text, bbox[0], bbox[1], bbox[2], bbox[3], font_size, bbox[1]);
    span.font_weight = weight;
    span.is_bold = weight >= 600.0;
    span.fill_color = color;
    Paragraph::from_line(TextLine::from_span(PageIndex::from_zero_based(page), span))
}

fn make_list_item(page: u32, id: usize, text: &str, bbox: [f32; 4], font_size: f32) -> ListItem {
    let line = make_text_line(
        page, text, bbox[0], bbox[1], bbox[2], bbox[3], font_size, bbox[1],
    );
    let mut item = ListItem::from_line(line);
    item.id = Some(NodeId(id));
    item
}

#[test]
fn header_footer_processor_basic_headers_and_footers() {
    let mut pages = vec![
        vec![
            LayoutNode::TextLine(make_text_line(
                0, "Header", 10.0, 30.0, 20.0, 40.0, 10.0, 30.0,
            )),
            LayoutNode::TextLine(make_text_line(
                0, "Text", 10.0, 20.0, 20.0, 30.0, 10.0, 20.0,
            )),
            LayoutNode::TextLine(make_text_line(
                0, "Footer1", 10.0, 10.0, 20.0, 20.0, 10.0, 10.0,
            )),
        ],
        vec![
            LayoutNode::TextLine(make_text_line(
                1, "Header", 10.0, 30.0, 20.0, 40.0, 10.0, 30.0,
            )),
            LayoutNode::TextLine(make_text_line(
                1,
                "Different Text",
                10.0,
                20.0,
                20.0,
                30.0,
                10.0,
                20.0,
            )),
            LayoutNode::TextLine(make_text_line(
                1, "Footer2", 10.0, 10.0, 20.0, 20.0, 10.0, 10.0,
            )),
        ],
    ];
    header_footer::process_headers_and_footers(&mut pages, &[None, None]);
    for page in &pages {
        assert_eq!(page.len(), 3);
        assert!(
            matches!(&page[0], LayoutNode::HeaderFooter(hf) if hf.kind == HeaderFooterKind::Header)
        );
        assert!(
            matches!(&page[2], LayoutNode::HeaderFooter(hf) if hf.kind == HeaderFooterKind::Footer)
        );
    }
}

#[test]
fn header_footer_issue385_repeated_body_note_not_absorbed_into_footer() {
    let page_height = 595.0;
    let mut pages = Vec::new();
    let mut boxes = Vec::new();
    let line = |p: u32, text: &str, x: [f32; 2], y: [f32; 2], size: f32| {
        LayoutNode::TextLine(make_text_line(p, text, x[0], y[0], x[1], y[1], size, y[0]))
    };
    for p in 0..4u32 {
        let mut nodes = vec![
            line(
                p,
                &format!("Section {}", p + 1),
                [37.0, 300.0],
                [page_height - 60.0, page_height - 30.0],
                12.0,
            ),
            line(
                p,
                &format!("Body content page {}", p + 1),
                [37.0, 300.0],
                [297.0, 327.0],
                10.0,
            ),
        ];
        if p == 2 || p == 3 {
            nodes.push(line(
                p,
                "※ Repeated note text",
                [223.0, 360.0],
                [117.0, 135.0],
                6.5,
            ));
        }
        let footer_text = if p % 2 == 0 {
            format!("CGM BALANCE {}", p + 17)
        } else {
            format!("{} CERAGEM BALANCE USER MANUAL", p + 17)
        };
        nodes.push(line(p, &footer_text, [37.0, 280.0], [35.0, 44.0], 7.5));
        pages.push(nodes);
        boxes.push(Some(BBox::new(0.0, 0.0, 420.0, page_height)));
    }
    header_footer::process_headers_and_footers(&mut pages, &boxes);
    for (p, nodes) in pages.iter().enumerate() {
        match nodes.last() {
            Some(LayoutNode::HeaderFooter(hf)) => {
                assert_eq!(hf.kind, HeaderFooterKind::Footer);
                assert_eq!(hf.contents.len(), 1, "page {p} footer absorbed note");
            }
            other => panic!("page {p} missing footer: {other:?}"),
        }
    }
    for p in [2usize, 3] {
        assert!(
            pages[p]
                .iter()
                .any(|n| !n.is_header_or_footer() && n.text().contains("Repeated note"))
        );
    }
}

#[test]
fn header_footer_issue623_close_footer_lines_and_single_page_protection() {
    let mut pages_623 = Vec::new();
    for p in 0..2u32 {
        let line = make_text_line(p, "Report title", 10.0, 700.0, 200.0, 720.0, 10.0, 700.0);
        let backend_hf = HeaderFooter {
            id: None,
            page: PageIndex::from_zero_based(p),
            kind: HeaderFooterKind::Header,
            bbox: line.bbox,
            contents: vec![LayoutNode::TextLine(line)],
        };
        let body_left = 10.0 + p as f32 * 300.0;
        pages_623.push(vec![
            LayoutNode::HeaderFooter(backend_hf),
            LayoutNode::TextLine(make_text_line(
                p,
                "Chapter 1",
                10.0,
                670.0,
                200.0,
                690.0,
                10.0,
                670.0,
            )),
            LayoutNode::TextLine(make_text_line(
                p,
                "Body text",
                body_left,
                300.0,
                body_left + 190.0,
                320.0,
                10.0,
                300.0,
            )),
        ]);
    }
    header_footer::process_headers_and_footers(&mut pages_623, &[None, None]);
    for page in &pages_623 {
        assert_eq!(page.len(), 3);
        assert!(page[0].is_header_or_footer() && page[0].text().contains("Chapter 1"));
        assert!(page[1].is_header_or_footer() && page[1].text().contains("Report title"));
        assert!(!page[2].is_header_or_footer());
    }
}

#[test]
fn header_footer_close_footer_lines_and_single_page_protection() {
    let mut close_pages: Vec<Vec<LayoutNode>> = (0..3u32)
        .map(|p| {
            vec![
                LayoutNode::TextLine(make_text_line(
                    p,
                    &format!("Body {p}"),
                    37.0,
                    500.0,
                    300.0,
                    530.0,
                    10.0,
                    500.0,
                )),
                LayoutNode::TextLine(make_text_line(
                    p,
                    "Copyright 2026",
                    37.0,
                    55.0,
                    280.0,
                    67.0,
                    7.5,
                    55.0,
                )),
                LayoutNode::TextLine(make_text_line(
                    p,
                    "Company Footer",
                    37.0,
                    35.0,
                    280.0,
                    44.0,
                    7.5,
                    35.0,
                )),
            ]
        })
        .collect();
    header_footer::process_headers_and_footers(&mut close_pages, &[None, None, None]);
    for page in &close_pages {
        let Some(LayoutNode::HeaderFooter(hf)) = page.last() else {
            panic!("expected grouped footer");
        };
        assert_eq!(hf.kind, HeaderFooterKind::Footer);
        assert_eq!(hf.contents.len(), 2);
    }

    let single = make_raw_page(
        0,
        595.0,
        842.0,
        vec![
            make_raw_span("首页大标题", 100.0, 760.0, 400.0, 784.0, 20.0, 760.0),
            make_raw_span("正文第一段内容。", 72.0, 680.0, 300.0, 692.0, 12.0, 680.0),
        ],
    );
    let doc = analyze_document(&make_raw_document(vec![single]), &LayoutConfig::default());
    assert!(doc.pages[0].headers_footers.is_empty());
    assert!(
        doc.pages[0]
            .nodes
            .iter()
            .any(|n| n.text().contains("首页大标题"))
    );

    let single_line_pages: Vec<_> = (0..4u32)
        .map(|p| {
            make_raw_page(
                p,
                595.0,
                842.0,
                vec![make_raw_span(
                    &format!("Unique source page {}", p + 1),
                    30.0,
                    700.0,
                    200.0,
                    712.0,
                    12.0,
                    700.0,
                )],
            )
        })
        .collect();
    let multi_single = analyze_document(
        &make_raw_document(single_line_pages),
        &LayoutConfig::default(),
    );
    for (idx, page) in multi_single.pages.iter().enumerate() {
        assert!(page.headers_footers.is_empty());
        assert!(page.nodes.iter().any(|n| {
            n.text()
                .contains(&format!("Unique source page {}", idx + 1))
        }));
    }
}

#[test]
fn mode_weight_and_text_node_statistics_match_upstream_math() {
    let mut mode_stats = ModeWeightStatistics::new(10.0, 32.0, 9.0, 14.0);
    for s in [10.0, 12.0, 12.0, 12.0, 14.0] {
        mode_stats.add_score(s);
    }
    mode_stats.sort_by_frequency();
    assert!((mode_stats.mode() - 12.0).abs() < 0.001);

    let mut empty_mode = ModeWeightStatistics::new(10.0, 32.0, 9.0, 13.0);
    empty_mode.add_score(5.0);
    empty_mode.add_score(7.0);
    empty_mode.sort_by_frequency();
    assert!(empty_mode.mode().abs() < 0.001);

    let mut boost_stats = ModeWeightStatistics::new(10.0, 32.0, 9.0, 13.0);
    for s in [12.0, 12.0, 12.0, 10.0, 14.0, 16.0] {
        boost_stats.add_score(s);
    }
    assert!((boost_stats.boost(14.0) - 0.5).abs() < 0.001);
    assert!((boost_stats.boost(16.0) - 1.0).abs() < 0.001);
    assert!(boost_stats.boost(12.0).abs() < 0.001);

    let cfg = TextNodeStatisticsConfig::default();
    let mut node_stats = TextNodeStatistics::new(cfg.clone());
    for &(sz, wt) in &[
        (12.0, 400.0),
        (12.0, 400.0),
        (11.0, 395.0),
        (14.0, 410.0),
        (16.0, 430.0),
    ] {
        node_stats.add_metrics(sz, wt);
    }
    assert!(node_stats.font_size_rarity_boost(12.0).abs() < 0.001);
    assert!(
        (node_stats.font_size_rarity_boost(14.0) - cfg.font_size_rarity_boost / 2.0).abs() < 0.001
    );
    assert!((node_stats.font_size_rarity_boost(16.0) - cfg.font_size_rarity_boost).abs() < 0.001);
    assert!(node_stats.font_weight_rarity_boost(400.0).abs() < 0.001);
    assert!(
        (node_stats.font_weight_rarity_boost(410.0) - cfg.font_weight_rarity_boost / 2.0).abs()
            < 0.001
    );
    assert!(
        (node_stats.font_weight_rarity_boost(430.0) - cfg.font_weight_rarity_boost).abs() < 0.001
    );
}

#[test]
fn heading_processor_detects_headings_and_levels_and_guards_plain_lists() {
    let mut nodes = vec![
        LayoutNode::Paragraph(make_para_styled(
            0,
            "HEADING",
            [10.0, 30.0, 80.0, 50.0],
            20.0,
            700.0,
            Rgba::BLACK,
        )),
        LayoutNode::Paragraph(make_para_styled(
            0,
            "Paragraph",
            [10.0, 10.0, 80.0, 20.0],
            10.0,
            700.0,
            Rgba::new(128, 128, 128, 255),
        )),
    ];
    heading::process_headings(&mut nodes, false);
    assert_eq!(nodes.len(), 2);
    assert!(matches!(nodes[0], LayoutNode::Heading(_)));

    let mut headings = vec![
        Heading::from_paragraph(
            make_para_styled(
                0,
                "HEADING",
                [10.0, 30.0, 80.0, 50.0],
                20.0,
                700.0,
                Rgba::BLACK,
            ),
            HeadingLevel::new(1).unwrap(),
        ),
        Heading::from_paragraph(
            make_para_styled(
                0,
                "Subhead",
                [10.0, 10.0, 80.0, 20.0],
                10.0,
                700.0,
                Rgba::new(128, 128, 128, 255),
            ),
            HeadingLevel::new(1).unwrap(),
        ),
    ];
    heading::detect_headings_levels_slice(&mut headings);
    assert_eq!(headings[0].level.value(), 1);
    assert_eq!(headings[1].level.value(), 2);
}

#[test]
fn heading_processor_guards_plain_lists() {
    let mut plain_list = ListBlock::new(PageIndex::from_zero_based(0), NumberingStyle::Arabic);
    plain_list.push_item(make_list_item(
        0,
        1,
        "1. Item one",
        [10.0, 50.0, 90.0, 64.0],
        14.0,
    ));
    plain_list.push_item(make_list_item(
        0,
        2,
        "2. Item two",
        [10.0, 30.0, 90.0, 44.0],
        14.0,
    ));
    let mut guarded = vec![
        LayoutNode::List(plain_list),
        LayoutNode::Paragraph(make_para_styled(
            0,
            "Body text",
            [10.0, 10.0, 90.0, 20.0],
            10.0,
            400.0,
            Rgba::BLACK,
        )),
    ];
    heading::process_headings(&mut guarded, false);
    assert!(matches!(guarded[0], LayoutNode::List(_)));
}

#[test]
fn level_processor_detects_levels_for_headings_paragraphs_and_lists() {
    let mut para_pages = vec![vec![
        LayoutNode::Heading(Heading::from_paragraph(
            make_para_styled(
                0,
                "Title",
                [10.0, 60.0, 80.0, 80.0],
                20.0,
                700.0,
                Rgba::BLACK,
            ),
            HeadingLevel::new(1).unwrap(),
        )),
        LayoutNode::Heading(Heading::from_paragraph(
            make_para_styled(0, "Sub", [10.0, 45.0, 80.0, 58.0], 14.0, 700.0, Rgba::BLACK),
            HeadingLevel::new(2).unwrap(),
        )),
        LayoutNode::Paragraph(make_para_styled(
            0,
            "- test",
            [10.0, 30.0, 40.0, 40.0],
            20.0,
            700.0,
            Rgba::BLACK,
        )),
        LayoutNode::Paragraph(make_para_styled(
            0,
            "+ test",
            [10.0, 15.0, 40.0, 25.0],
            10.0,
            700.0,
            Rgba::new(128, 128, 128, 255),
        )),
    ]];
    heading::detect_levels(&mut para_pages);
    assert_eq!(para_pages[0][0].level(), Some(SemanticLevel::DocTitle));
    assert_eq!(para_pages[0][1].level(), Some(SemanticLevel::Subtitle));
    assert_eq!(para_pages[0][2].level(), Some(SemanticLevel::Depth(1)));
    assert_eq!(para_pages[0][3].level(), Some(SemanticLevel::Depth(2)));
}

#[test]
fn level_processor_detects_levels_for_lists() {
    let mut list1 = ListBlock::new(PageIndex::from_zero_based(0), NumberingStyle::Arabic);
    list1.push_item(make_list_item(
        0,
        1,
        "1. test",
        [10.0, 70.0, 40.0, 80.0],
        10.0,
    ));
    list1.push_item(make_list_item(
        0,
        2,
        "2. test",
        [10.0, 60.0, 40.0, 70.0],
        10.0,
    ));
    let mut list2 = ListBlock::new(PageIndex::from_zero_based(0), NumberingStyle::Arabic);
    list2.push_item(make_list_item(
        0,
        3,
        "3. test",
        [10.0, 50.0, 40.0, 60.0],
        10.0,
    ));
    let mut list3 = ListBlock::new(PageIndex::from_zero_based(0), NumberingStyle::Unordered);
    list3.push_item(make_list_item(
        0,
        4,
        "- test",
        [10.0, 30.0, 40.0, 40.0],
        10.0,
    ));
    list3.push_item(make_list_item(
        0,
        5,
        "- test",
        [10.0, 20.0, 40.0, 30.0],
        10.0,
    ));

    let mut list_pages = vec![vec![
        LayoutNode::List(list1),
        LayoutNode::List(list2),
        LayoutNode::List(list3),
    ]];
    heading::detect_levels(&mut list_pages);
    assert_eq!(list_pages[0][0].level(), Some(SemanticLevel::Depth(1)));
    assert_eq!(list_pages[0][1].level(), Some(SemanticLevel::Depth(1)));
    assert_eq!(list_pages[0][2].level(), Some(SemanticLevel::Depth(2)));
}

#[test]
fn list_processor_lines_text_nodes_neighbor_merge_and_edge_labels() {
    let mut pages = vec![vec![
        LayoutNode::TextLine(make_text_line(
            0, "1. test", 10.0, 30.0, 50.0, 40.0, 10.0, 30.0,
        )),
        LayoutNode::TextLine(make_text_line(
            0, "2. test", 10.0, 20.0, 50.0, 30.0, 10.0, 20.0,
        )),
    ]];
    list::process_lists(&mut pages, false);
    assert_eq!(pages[0].len(), 1);
    assert!(matches!(pages[0][0], LayoutNode::List(_)));

    let text_nodes = vec![
        LayoutNode::Paragraph(Paragraph::from_line(make_text_line(
            0, "1. test", 10.0, 30.0, 50.0, 40.0, 10.0, 30.0,
        ))),
        LayoutNode::Paragraph(Paragraph::from_line(make_text_line(
            0, "2. test", 10.0, 20.0, 50.0, 30.0, 10.0, 20.0,
        ))),
    ];
    let from_nodes = list::process_lists_from_text_nodes(text_nodes);
    assert_eq!(from_nodes.len(), 1);
    assert!(matches!(from_nodes[0], LayoutNode::List(_)));

    let mut l1 = ListBlock::new(PageIndex::from_zero_based(0), NumberingStyle::Arabic);
    l1.push_item(make_list_item(
        0,
        1,
        "1. test",
        [10.0, 50.0, 50.0, 60.0],
        10.0,
    ));
    l1.push_item(make_list_item(
        0,
        2,
        "2. test",
        [10.0, 40.0, 50.0, 50.0],
        10.0,
    ));
    let mut l2 = ListBlock::new(PageIndex::from_zero_based(0), NumberingStyle::Arabic);
    l2.push_item(make_list_item(
        0,
        3,
        "3. test",
        [10.0, 30.0, 50.0, 40.0],
        10.0,
    ));
    l2.push_item(make_list_item(
        0,
        4,
        "4. test",
        [10.0, 20.0, 50.0, 30.0],
        10.0,
    ));
    let mut merged = vec![vec![LayoutNode::List(l1), LayoutNode::List(l2)]];
    list::check_neighbor_lists(&mut merged);
    assert_eq!(merged[0].len(), 1);
    let LayoutNode::List(combined) = &merged[0][0] else {
        panic!("expected merged list");
    };
    assert_eq!(combined.items.len(), 4);
}

#[test]
fn list_processor_handles_korean_and_edge_labels() {
    let mut edge1 = vec![vec![
        LayoutNode::TextLine(make_text_line(0, "1", 10.0, 50.0, 20.0, 60.0, 10.0, 50.0)),
        LayoutNode::TextLine(make_text_line(
            0,
            "가. 첫 번째 항목",
            10.0,
            40.0,
            80.0,
            50.0,
            10.0,
            40.0,
        )),
        LayoutNode::TextLine(make_text_line(
            0,
            "나. 두 번째 항목",
            10.0,
            30.0,
            80.0,
            40.0,
            10.0,
            30.0,
        )),
        LayoutNode::TextLine(make_text_line(0, ")", 10.0, 20.0, 20.0, 30.0, 10.0, 20.0)),
    ]];
    list::process_lists(&mut edge1, false);
    assert!(!edge1[0].is_empty() && edge1[0].len() <= 4);

    let mut edge2 = vec![vec![
        LayoutNode::TextLine(make_text_line(0, "a", 10.0, 50.0, 20.0, 60.0, 10.0, 50.0)),
        LayoutNode::TextLine(make_text_line(0, "b", 10.0, 40.0, 20.0, 50.0, 10.0, 40.0)),
        LayoutNode::TextLine(make_text_line(0, "1)", 10.0, 30.0, 20.0, 40.0, 10.0, 30.0)),
        LayoutNode::TextLine(make_text_line(0, "2)", 10.0, 20.0, 20.0, 30.0, 10.0, 20.0)),
    ]];
    list::process_lists(&mut edge2, false);
    assert!(!edge2[0].is_empty() && edge2[0].len() <= 4);
}

#[test]
fn list_processor_recognizes_line_art_bullet_lists() {
    let mut line1 = make_text_line(
        0,
        "First graphic bullet item",
        80.0,
        700.0,
        260.0,
        712.0,
        10.0,
        700.0,
    );
    line1.connected_bullet = Some(BBox::new(68.0, 703.0, 73.0, 708.0));
    let mut line2 = make_text_line(
        0,
        "Second graphic bullet item",
        80.0,
        684.0,
        260.0,
        696.0,
        10.0,
        684.0,
    );
    line2.connected_bullet = Some(BBox::new(68.0, 687.0, 73.0, 692.0));
    let mut pages = vec![vec![
        LayoutNode::TextLine(line1),
        LayoutNode::TextLine(line2),
    ]];
    list::process_lists(&mut pages, false);
    assert_eq!(pages[0].len(), 1);
    let LayoutNode::List(list_block) = &pages[0][0] else {
        panic!("expected graphic bullet list");
    };
    assert_eq!(list_block.numbering_style, NumberingStyle::Unordered);
    assert_eq!(list_block.items.len(), 2);
}

#[test]
fn caption_processor_and_placement_rules() {
    let mut nodes = vec![
        LayoutNode::Paragraph(Paragraph::from_line(make_text_line(
            1, "test", 10.0, 10.0, 20.0, 20.0, 10.0, 10.0,
        ))),
        LayoutNode::Image(ImageNode {
            id: Some(NodeId(42)),
            page: PageIndex::from_zero_based(1),
            image: ImageBox {
                bbox: BBox::new(10.0, 20.0, 20.0, 30.0),
                pixel_width: 100,
                pixel_height: 100,
                area_ratio: 0.1,
                has_transparency: false,
                paint_order: Default::default(),
                object_slot: None,
                fingerprint: None,
                origin: opendataloader_rs::model::ImageOrigin::Embedded,
            },
            alt_text: None,
            asset_file: None,
        }),
    ];
    caption::process_captions(&mut nodes);
    assert_eq!(nodes.len(), 2);
    let LayoutNode::Caption(cap) = &nodes[0] else {
        panic!("expected caption node");
    };
    assert_eq!(cap.linked_content_id, Some(NodeId(42)));

    let figure = BBox::new(100.0, 400.0, 300.0, 600.0);
    assert!(caption::is_caption_first_child(
        Some(BBox::new(100.0, 610.0, 300.0, 630.0)),
        Some(figure)
    ));
    assert!(!caption::is_caption_first_child(
        Some(BBox::new(100.0, 370.0, 300.0, 390.0)),
        Some(figure)
    ));

    let side_fig = BBox::new(300.0, 400.0, 500.0, 600.0);
    assert!(caption::is_caption_first_child(
        Some(BBox::new(100.0, 450.0, 250.0, 550.0)),
        Some(side_fig)
    ));
    assert!(!caption::is_caption_first_child(
        Some(BBox::new(550.0, 450.0, 700.0, 550.0)),
        Some(side_fig)
    ));

    let table = BBox::new(30.0, 180.0, 580.0, 740.0);
    assert!(caption::is_caption_first_child(
        Some(BBox::new(150.0, 700.0, 450.0, 730.0)),
        Some(table)
    ));
    assert!(!caption::is_caption_first_child(
        Some(BBox::new(150.0, 190.0, 450.0, 210.0)),
        Some(table)
    ));

    assert!(caption::is_caption_first_child(
        None,
        Some(BBox::new(0.0, 0.0, 10.0, 10.0))
    ));
    assert!(caption::is_caption_first_child(
        Some(BBox::new(0.0, 0.0, 10.0, 10.0)),
        None
    ));
}

#[test]
fn issue827_commonmark_unordered_list_item_prefix_escaping() {
    let cases = [
        ("# of users in the plan", "\\# of users in the plan"),
        ("## of users in the plan", "\\## of users in the plan"),
        (
            "1. Introduction to the plan",
            "1\\. Introduction to the plan",
        ),
        (
            "1) Introduction to the plan",
            "1\\) Introduction to the plan",
        ),
        (
            "2024. Annual plan of the office",
            "2024\\. Annual plan of the office",
        ),
        ("- of users in the plan", "\\- of users in the plan"),
        ("+ of users in the plan", "\\+ of users in the plan"),
        ("* of users in the plan", "\\* of users in the plan"),
        ("#", "\\#"),
        ("#hashtag of the plan", "#hashtag of the plan"),
        (
            "1.5 million users of the plan",
            "1.5 million users of the plan",
        ),
        (
            "####### of users in the plan",
            "####### of users in the plan",
        ),
        (
            "1234567890. Ten digits of the plan",
            "1234567890. Ten digits of the plan",
        ),
        ("Plan of the site office", "Plan of the site office"),
    ];
    for (input, expected) in cases {
        assert_eq!(
            text_utils::escape_markdown_list_item_prefix(input, true),
            expected
        );
    }
    assert_eq!(
        text_utils::escape_markdown_list_item_prefix("1. Introduction to the plan", false),
        "1. Introduction to the plan"
    );
}
