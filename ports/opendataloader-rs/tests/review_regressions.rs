mod support;

#[cfg(feature = "pdfium")]
use opendataloader_rs::{
    layout::collect_page_text, model::PdfPrimitiveSource, pdfium::PdfiumExtractor,
};
use opendataloader_rs::{
    layout::{
        self, analyze_document, analyze_page, collect_page_text_with_policy, filter, header_footer,
        heading, reading_order,
        text_utils::{self, HyphenAction, HyphenationPolicy},
    },
    model::{
        BBox, Caption, FontFlags, Heading, HeadingLevel, HyphenationMode, LayoutConfig,
        LayoutDocument, LayoutNode, ListBlock, ListItem, NodeId, NumberingStyle, PageIndex,
        PaintOrder, Paragraph, Rgba, TextLine, TextRenderMode,
    },
};
use std::collections::{HashMap, HashSet};
use support::mock_page::{
    make_filled_rect, make_horizontal_line, make_line_art_node, make_line_node, make_raw_document,
    make_raw_page, make_raw_span, make_styled_span, make_text_line,
};
#[cfg(feature = "pdfium")]
use support::pdf_builder::{PageSpec, PdfBuilder};

fn assert_valid_ast_references(doc: &LayoutDocument) {
    let mut ids: HashMap<NodeId, &'static str> = HashMap::new();
    let mut list_links: HashMap<NodeId, (Option<NodeId>, Option<NodeId>)> = HashMap::new();
    let mut captions: Vec<(Option<NodeId>, Option<NodeId>)> = Vec::new();
    for page in &doc.pages {
        collect_ast_refs(&page.nodes, &mut ids, &mut list_links, &mut captions);
    }
    for (&lid, &(prev, next)) in &list_links {
        if let Some(p) = prev {
            assert_eq!(list_links.get(&p).and_then(|&(_, n)| n), Some(lid));
        }
        if let Some(n) = next {
            assert_eq!(list_links.get(&n).and_then(|&(p, _)| p), Some(lid));
        }
    }
    for (_, target) in captions {
        if let Some(t) = target {
            assert!(matches!(ids.get(&t), Some(&"image" | &"line_art")));
        }
    }
}

fn collect_ast_refs(
    nodes: &[LayoutNode],
    ids: &mut HashMap<NodeId, &'static str>,
    list_links: &mut HashMap<NodeId, (Option<NodeId>, Option<NodeId>)>,
    captions: &mut Vec<(Option<NodeId>, Option<NodeId>)>,
) {
    for node in nodes {
        if let Some(id) = node.id() {
            let kind = match node {
                LayoutNode::Image(_) => "image",
                LayoutNode::Figure(_) => "figure",
                LayoutNode::LineArt(_) => "line_art",
                LayoutNode::List(_) => "list",
                LayoutNode::Caption(_) => "caption",
                _ => "other",
            };
            ids.insert(id, kind);
        }
        match node {
            LayoutNode::List(list) => {
                if let Some(id) = list.id {
                    list_links.insert(id, (list.previous_list_id, list.next_list_id));
                }
                for item in &list.items {
                    collect_ast_refs(&item.contents, ids, list_links, captions);
                }
            }
            LayoutNode::Caption(Caption {
                id,
                linked_content_id,
                ..
            }) => captions.push((*id, *linked_content_id)),
            LayoutNode::HeaderFooter(hf) => {
                collect_ast_refs(&hf.contents, ids, list_links, captions)
            }
            _ => {}
        }
    }
}

#[test]
fn f02_sparse_selected_pages_preserve_page_index_and_avoid_panic() {
    let mut hf_pages = vec![
        vec![LayoutNode::TextLine(make_text_line(
            2, "Report", 50.0, 760.0, 150.0, 772.0, 12.0, 760.0,
        ))],
        vec![LayoutNode::TextLine(make_text_line(
            4, "Report", 50.0, 760.0, 150.0, 772.0, 12.0, 760.0,
        ))],
    ];
    header_footer::process_headers_and_footers(
        &mut hf_pages,
        &[Some(BBox::new(0.0, 0.0, 600.0, 800.0)); 2],
    );
    assert_eq!(hf_pages[0][0].page(), PageIndex::from_zero_based(2));
    assert_eq!(hf_pages[1][0].page(), PageIndex::from_zero_based(4));

    let page3 = make_raw_page(
        2,
        600.0,
        800.0,
        vec![
            make_raw_span("1. First item", 50.0, 700.0, 180.0, 712.0, 12.0, 700.0),
            make_raw_span("2. Second item", 50.0, 680.0, 190.0, 692.0, 12.0, 680.0),
        ],
    );
    let analyzed = analyze_page(&page3, &LayoutConfig::default());
    assert_eq!(analyzed.index, PageIndex::from_zero_based(2));
    assert!(
        analyzed
            .nodes
            .iter()
            .any(|n| matches!(n, LayoutNode::List(_)))
    );
}

#[test]
fn f03_and_f04_stroke_unknown_bg_and_foreground_occlusion() {
    let mut stroke_only = make_raw_span("Outline", 50.0, 700.0, 140.0, 716.0, 16.0, 700.0);
    stroke_only.render_mode = TextRenderMode::Stroke;
    stroke_only.fill_color = Rgba::WHITE;
    stroke_only.stroke_color = Some(Rgba::BLACK);
    stroke_only.paint_order = PaintOrder::new(2);

    let mut white_unknown = make_raw_span("KeepWhite", 50.0, 640.0, 150.0, 652.0, 12.0, 640.0);
    white_unknown.fill_color = Rgba::WHITE;
    white_unknown.paint_order = PaintOrder::new(2);

    let mut occluded = make_raw_span("Covered", 50.0, 560.0, 140.0, 572.0, 12.0, 560.0);
    occluded.paint_order = PaintOrder::new(2);

    let mut white_on_white = make_raw_span("Hidden", 50.0, 480.0, 140.0, 492.0, 12.0, 480.0);
    white_on_white.fill_color = Rgba::WHITE;
    white_on_white.paint_order = PaintOrder::new(2);

    let mut page = make_raw_page(
        0,
        600.0,
        800.0,
        vec![stroke_only, white_unknown, occluded, white_on_white],
    );
    let mut cover = make_filled_rect(40.0, 550.0, 200.0, 585.0, Rgba::WHITE);
    cover.paint_order = PaintOrder::new(5);
    let mut white_bg = make_filled_rect(40.0, 470.0, 200.0, 505.0, Rgba::WHITE);
    white_bg.paint_order = PaintOrder::new(1);
    page.rects.push(cover);
    page.rects.push(white_bg);
    page.stats.visible_non_whitespace_chars = 30;

    let filtered = filter::filter_page(&page, &LayoutConfig::default());
    let texts: Vec<&str> = filtered.spans.iter().map(|s| s.text.as_str()).collect();
    assert_eq!(texts, vec!["Outline", "KeepWhite"]);
}

#[test]
fn f05_chinese_section_headings_not_swallowed_into_list() {
    let bold = |text: &str, x: f32, y: f32, size: f32| {
        let mut s = make_raw_span(text, x, y, x + 160.0, y + size, size, y);
        s.is_bold = true;
        s.font_weight = Some(700);
        s
    };
    let body = |text: &str, x: f32, y: f32| make_raw_span(text, x, y, 505.0, y + 12.0, 12.0, y);
    let page = make_raw_page(
        0,
        595.0,
        842.0,
        vec![
            bold("关于风险提示性公告", 120.0, 750.0, 14.0),
            body("主办券商持续督导发现以下重大事项需要披露。", 114.0, 700.0),
            bold("一、 定期报告披露基本情况", 90.0, 650.0, 12.0),
            body(
                "公司未能按期披露半年度报告，现就相关情况说明如下。",
                114.0,
                626.0,
            ),
            body("此外公司亦未按期披露后续定期报告内容。", 90.0, 602.0),
            bold("二、 对公司的影响", 90.0, 555.0, 12.0),
            body(
                "根据相关业务规则，信息披露违规将触发自律监管措施。",
                114.0,
                531.0,
            ),
            body("公司股票仍将维持每周转让一次的交易安排。", 90.0, 507.0),
            bold("三、 主办券商提示", 90.0, 460.0, 12.0),
            body(
                "主办券商将持续督促公司尽快完成报告编制与披露。",
                114.0,
                436.0,
            ),
            body("特此公告。", 90.0, 412.0),
        ],
    );
    let doc = analyze_document(&make_raw_document(vec![page]), &LayoutConfig::default());
    let headings: Vec<(u8, String)> = doc.pages[0]
        .nodes
        .iter()
        .filter_map(|n| match n {
            LayoutNode::Heading(h) => Some((h.level.value(), h.paragraph.text())),
            _ => None,
        })
        .collect();
    let list_count = doc.pages[0]
        .nodes
        .iter()
        .filter(|n| matches!(n, LayoutNode::List(_)))
        .count();
    assert_eq!(headings.len(), 4, "{headings:?}");
    assert_eq!(list_count, 0);
    assert_eq!(headings[0].0, 1);
    assert_eq!(headings[1].0, 2);
}

#[test]
fn f06_char_weighted_heading_statistics() {
    let body = Paragraph::from_line(make_text_line(
        0,
        &"body text ".repeat(200),
        50.0,
        200.0,
        500.0,
        212.0,
        10.0,
        200.0,
    ));
    let mut stats = heading::TextNodeStatistics::default();
    stats.add_paragraph(&body);
    for i in 0..20 {
        let label = Paragraph::from_line(make_text_line(
            0,
            &format!("Label {i}"),
            50.0,
            300.0,
            100.0,
            312.0,
            12.0,
            300.0,
        ));
        stats.add_paragraph(&label);
    }
    assert!(stats.font_size_rarity_boost(12.0) > 0.0);
}

#[test]
fn f07_heading_levels_respect_numbering_depth() {
    let make_h = |text: &str, y: f32| {
        Heading::from_paragraph(
            Paragraph::from_line(make_text_line(0, text, 50.0, y, 180.0, y + 12.0, 12.0, y)),
            HeadingLevel::new(1).unwrap(),
        )
    };
    let mut headings = vec![
        make_h("1 Introduction", 700.0),
        make_h("1.1 Background", 650.0),
        make_h("1.1.1 Scope", 600.0),
    ];
    heading::detect_headings_levels_slice(&mut headings);
    assert_eq!(headings[0].level.value(), 1);
    assert_eq!(headings[1].level.value(), 2);
    assert_eq!(headings[2].level.value(), 3);

    let mut zh_headings = vec![make_h("一、总则", 700.0), make_h("（一）适用范围", 650.0)];
    heading::detect_headings_levels_slice(&mut zh_headings);
    assert_eq!(zh_headings[0].level.value(), 1);
    assert_eq!(zh_headings[1].level.value(), 2);
}

#[test]
fn f08_stale_and_asymmetric_list_links_are_pruned() {
    let mut list = ListBlock::new(PageIndex::from_zero_based(0), NumberingStyle::Unordered);
    list.id = Some(NodeId(123));
    list.previous_list_id = Some(NodeId(999));
    list.next_list_id = Some(NodeId(888));
    list.push_item(ListItem::from_line(make_text_line(
        0, "- item", 50.0, 700.0, 100.0, 712.0, 12.0, 700.0,
    )));
    let mut pages = vec![vec![LayoutNode::List(list)]];
    layout::assign_document_node_ids(&mut pages);
    let LayoutNode::List(list) = &pages[0][0] else {
        panic!("expected list");
    };
    assert!(list.previous_list_id.is_none());
    assert!(list.next_list_id.is_none());
}

#[test]
fn f09_vector_rules_and_line_art_figure_captions_survive_pipeline() {
    let mut rule_page = make_raw_page(0, 600.0, 800.0, vec![]);
    rule_page
        .line_arts
        .push(BBox::new(50.0, 400.0, 550.0, 401.0));
    rule_page
        .lines
        .push(make_horizontal_line(50.0, 550.0, 400.0, 1.0));
    let analyzed = analyze_page(&rule_page, &LayoutConfig::default());
    assert!(
        analyzed
            .nodes
            .iter()
            .any(|n| matches!(n, LayoutNode::LineArt(_)))
    );

    let mut fig_page = make_raw_page(
        0,
        600.0,
        800.0,
        vec![make_raw_span(
            "Figure 1: Architecture diagram",
            120.0,
            405.0,
            320.0,
            417.0,
            11.0,
            405.0,
        )],
    );
    fig_page
        .line_arts
        .push(BBox::new(100.0, 425.0, 340.0, 540.0));
    let doc = analyze_document(&make_raw_document(vec![fig_page]), &LayoutConfig::default());
    assert_valid_ast_references(&doc);
    let has_caption = doc.pages[0]
        .nodes
        .iter()
        .any(|n| matches!(n, LayoutNode::Caption(c) if c.linked_content_id.is_some()));
    assert!(has_caption);
}

struct AlwaysKeepHyphen;

impl HyphenationPolicy for AlwaysKeepHyphen {
    fn decide(&self, _left: &str, _right: &str, _first: char, _soft: bool) -> HyphenAction {
        HyphenAction::KeepHyphen
    }
}

#[test]
fn f10_f11_f12_hyphenation_partial_crop_and_non_adjacent_dedup() {
    let compound = vec![
        make_text_line(0, "a cost-", 50.0, 700.0, 100.0, 712.0, 12.0, 700.0),
        make_text_line(
            0,
            "effective method",
            50.0,
            685.0,
            150.0,
            697.0,
            12.0,
            685.0,
        ),
    ];
    assert_eq!(
        text_utils::join_lines_text(&compound),
        "a cost-effective method"
    );

    let broken = vec![
        make_text_line(0, "the re-", 50.0, 700.0, 100.0, 712.0, 12.0, 700.0),
        make_text_line(0, "search project", 50.0, 685.0, 150.0, 697.0, 12.0, 685.0),
    ];
    assert_eq!(text_utils::join_lines_text(&broken), "the research project");
    assert_eq!(
        text_utils::join_lines_text_with_policy(&broken, &AlwaysKeepHyphen),
        "the re-search project"
    );

    let mut span = make_raw_span("HIDDENvisible", 0.0, 700.0, 130.0, 712.0, 12.0, 700.0);
    span.symbol_ends = (0..=13).map(|i| i as f32 * 10.0).collect();
    let mut page = make_raw_page(0, 600.0, 800.0, vec![span]);
    page.crop_box = Some(BBox::new(60.0, 0.0, 650.0, 800.0));
    assert_eq!(page.effective_box(), BBox::new(60.0, 0.0, 600.0, 800.0));
    let filtered = filter::filter_page(&page, &LayoutConfig::default());
    let joined: String = filtered.spans.iter().map(|s| s.text.as_str()).collect();
    assert_eq!(joined, "visible");

    let mut dup = vec![
        make_styled_span("Text", 50.0, 700.0, 100.0, 712.0, 12.0, 700.0),
        make_styled_span("Text", 50.0, 400.0, 100.0, 412.0, 12.0, 400.0),
        make_styled_span("Text", 50.0, 700.0, 100.0, 712.0, 12.0, 700.0),
    ];
    filter::remove_same_spans(&mut dup);
    assert_eq!(dup.len(), 2);
    let ys: HashSet<i32> = dup.iter().map(|s| s.bbox.bottom.0.round() as i32).collect();
    assert_eq!(ys, HashSet::from([400, 700]));
}

#[cfg(feature = "pdfium")]
#[test]
fn f01_pdfium_effective_font_size_handles_ctm_and_tm_scaling() {
    let mut pdf = PdfBuilder::new();
    pdf.add_page(
        PageSpec::new(600.0, 800.0)
            .raw_op("q 0.05 0 0 0.05 0 0 cm BT /F1 221 Tf 1 0 0 1 1000 14000 Tm (Scaled down line one) Tj 1 0 0 1 1000 13600 Tm (Scaled down line two) Tj ET Q")
            .raw_op("q BT /F1 1 Tf 10 0 0 10 50 600 Tm (Scaled up line) Tj ET Q"),
    );
    let raw = PdfiumExtractor.extract_bytes(&pdf.build(), None).unwrap();
    let down = raw.pages[0]
        .texts
        .iter()
        .find(|s| s.text.contains("Scaled down line one"))
        .unwrap();
    assert!((down.raw_font_size.0 - 221.0).abs() < 0.5);
    assert!(
        (down.font_size.0 - 11.05).abs() < 0.2,
        "got {}",
        down.font_size.0
    );

    let up = raw.pages[0]
        .texts
        .iter()
        .find(|s| s.text.contains("Scaled up line"))
        .unwrap();
    assert!((up.raw_font_size.0 - 1.0).abs() < 0.05);
    assert!(
        (up.font_size.0 - 10.0).abs() < 0.2,
        "got {}",
        up.font_size.0
    );

    let filtered = filter::filter_page(&raw.pages[0], &LayoutConfig::default());
    let lines = layout::line::build_page_lines(filtered, &LayoutConfig::default());
    assert!(
        lines.len() >= 3,
        "expected 3 distinct lines, got {}",
        lines.len()
    );
}

#[cfg(feature = "pdfium")]
#[test]
fn f02_f03_f04_f05_pdfium_end_to_end_regressions() {
    let mut sel_pdf = PdfBuilder::new();
    sel_pdf.add_page(PageSpec::new(600.0, 800.0).text("F1", 12.0, 50.0, 700.0, "Cover"));
    sel_pdf.add_page(
        PageSpec::new(600.0, 800.0)
            .text("F1", 12.0, 50.0, 700.0, "1. First selected")
            .text("F1", 12.0, 50.0, 680.0, "2. Second selected"),
    );
    let raw_sel = PdfiumExtractor
        .extract_bytes(&sel_pdf.build(), Some(&[PageIndex::from_zero_based(1)]))
        .unwrap();
    let doc_sel = analyze_document(&raw_sel, &LayoutConfig::default());
    assert_eq!(doc_sel.pages[0].index, PageIndex::from_zero_based(1));
    assert!(
        doc_sel.pages[0]
            .nodes
            .iter()
            .any(|n| matches!(n, LayoutNode::List(_)))
    );
    assert_valid_ast_references(&doc_sel);

    let mut vis_pdf = PdfBuilder::new();
    vis_pdf.add_page(
        PageSpec::new(600.0, 800.0)
            .raw_op("1 g 0 0 600 800 re f 0 0 1 rg 40 680 m 40 675 45 670 50 670 c 200 670 l 205 670 210 675 210 680 c 210 720 l 210 725 205 730 200 730 c 50 730 l 45 730 40 725 40 720 c h f 1 g")
            .text("F1", 12.0, 60.0, 700.0, "White pill label")
            .raw_op("q 1 g 0 G 0.4 w BT /F1 18 Tf 1 Tr 1 0 0 1 50 620 Tm (Stroke outline) Tj ET Q")
            .raw_op("q 0 g 0 G 0.3 w BT /F1 12 Tf 2 Tr 1 0 0 1 50 560 Tm (Faux bold heading) Tj ET Q")
            .raw_op("0 g")
            .text("F1", 12.0, 50.0, 500.0, "Covered secret")
            .raw_op("1 g 40 490 200 30 re f"),
    );
    let raw_vis = PdfiumExtractor
        .extract_bytes(&vis_pdf.build(), None)
        .unwrap();
    assert!(
        raw_vis.pages[0]
            .texts
            .iter()
            .any(|s| s.text.contains("Faux bold")
                && s.is_bold
                && s.effective_font_weight() >= 700.0)
    );
    let doc_vis = analyze_document(&raw_vis, &LayoutConfig::default());
    let text = collect_page_text(&doc_vis.pages[0].nodes);
    assert!(text.contains("White pill label"), "{text}");
    assert!(text.contains("Stroke outline"), "{text}");
    assert!(text.contains("Faux bold heading"), "{text}");
    assert!(!text.contains("Covered secret"), "{text}");
}

#[test]
fn r02_default_cross_layout_detector_and_guards() {
    let header_case = vec![
        make_line_node("Header", 10.0, 85.0, 190.0, 95.0),
        make_line_node("Left", 10.0, 45.0, 70.0, 75.0),
        make_line_node("Right", 120.0, 45.0, 190.0, 75.0),
    ];
    assert_eq!(
        reading_order::identify_cross_layout_indices(&header_case, reading_order::DEFAULT_BETA),
        vec![0]
    );

    let single_column = vec![
        make_line_node("Title", 164.0, 761.0, 425.0, 778.0),
        make_line_node("Year", 256.0, 737.0, 340.0, 747.0),
        make_line_node("Section", 90.0, 691.0, 143.0, 700.0),
        make_line_node("Body", 90.0, 594.0, 463.0, 663.0),
    ];
    assert!(
        reading_order::identify_cross_layout_indices(&single_column, reading_order::DEFAULT_BETA)
            .is_empty()
    );
    let ordered_single: Vec<String> = reading_order::sort(single_column)
        .into_iter()
        .map(|n| n.text())
        .collect();
    assert_eq!(ordered_single, vec!["Title", "Year", "Section", "Body"]);

    let asymmetric = vec![
        make_line_node("SidebarA", 63.0, 505.0, 226.0, 562.0),
        make_line_node("SidebarB", 63.0, 454.0, 226.0, 500.0),
        make_line_node("MainA", 243.0, 552.0, 551.0, 578.0),
        make_line_node("MainB", 243.0, 447.0, 551.0, 548.0),
        make_line_node("SubL", 243.0, 380.0, 360.0, 400.0),
        make_line_node("SubR", 420.0, 380.0, 551.0, 400.0),
    ];
    assert!(
        reading_order::identify_cross_layout_indices(&asymmetric, reading_order::DEFAULT_BETA)
            .is_empty()
    );
}

#[test]
fn r02_spread_reads_entire_left_page_before_right_page() {
    let nodes = vec![
        make_line_node("L1", 62.7, 235.6, 422.3, 623.6),
        make_line_node("L2", 62.7, 199.6, 421.7, 227.6),
        make_line_node("L3", 62.7, 91.6, 422.0, 191.6),
        make_line_node("R1", 570.1, 397.6, 929.4, 623.6),
        make_line_node("R2", 570.3, 235.6, 929.4, 317.6),
        make_line_node("R3", 570.0, 91.6, 929.3, 227.6),
        make_line_art_node(62.4, 84.7, 134.1, 85.7),
        make_line_node("Footnote", 63.0, 63.1, 929.3, 83.6),
        make_line_art_node(60.8, 32.9, 61.1, 54.9),
        make_line_art_node(930.9, 32.9, 931.2, 54.9),
        make_line_node("Footer", 43.0, 37.2, 948.5, 49.1),
    ];
    let with_art: Vec<String> = reading_order::sort(nodes.clone())
        .into_iter()
        .filter(|n| !matches!(n, LayoutNode::LineArt(_)))
        .map(|n| n.text())
        .collect();
    assert_eq!(
        with_art,
        vec!["L1", "L2", "L3", "R1", "R2", "R3", "Footnote", "Footer"]
    );

    let without_art_input: Vec<LayoutNode> = nodes
        .into_iter()
        .filter(|n| !matches!(n, LayoutNode::LineArt(_)))
        .collect();
    let without_art: Vec<String> = reading_order::sort(without_art_input)
        .into_iter()
        .map(|n| n.text())
        .collect();
    assert_eq!(
        without_art,
        vec!["L1", "L2", "L3", "R1", "R2", "R3", "Footnote", "Footer"]
    );
}

#[cfg(feature = "pdfium")]
#[test]
fn r01_pdfium_triangle_hole_and_clipped_rect_visibility() {
    let mut tri_pdf = PdfBuilder::new();
    tri_pdf.add_page(
        PageSpec::new(600.0, 800.0)
            .raw_op("1 g 0 0 600 800 re f 0 g 40 680 m 240 680 l 40 740 l h f")
            .text("F1", 12.0, 155.0, 720.0, "Visible corner")
            .text("F1", 10.0, 50.0, 686.0, "Hidden inside"),
    );
    let tri_raw = PdfiumExtractor
        .extract_bytes(&tri_pdf.build(), None)
        .unwrap();
    let tri_doc = analyze_document(&tri_raw, &LayoutConfig::default());
    let tri_text = collect_page_text(&tri_doc.pages[0].nodes);
    assert!(tri_text.contains("Visible corner"), "{tri_text}");
    assert!(!tri_text.contains("Hidden inside"), "{tri_text}");

    let mut hole_pdf = PdfBuilder::new();
    hole_pdf.add_page(
        PageSpec::new(600.0, 800.0)
            .text("F1", 12.0, 60.0, 700.0, "Visible through hole")
            .raw_op("1 g 40 680 240 60 re 50 690 220 40 re f*")
            .raw_op("0 g")
            .text("F1", 12.0, 60.0, 550.0, "Visible winding hole")
            .raw_op(
                "1 g 40 530 m 280 530 l 280 590 l 40 590 l h \
                 50 540 m 50 580 l 270 580 l 270 540 l h f",
            ),
    );
    let hole_raw = PdfiumExtractor
        .extract_bytes(&hole_pdf.build(), None)
        .unwrap();
    let hole_doc = analyze_document(&hole_raw, &LayoutConfig::default());
    let hole_text = collect_page_text(&hole_doc.pages[0].nodes);
    assert!(hole_text.contains("Visible through hole"), "{hole_text}");
    assert!(hole_text.contains("Visible winding hole"), "{hole_text}");

    let mut clip_pdf = PdfBuilder::new();
    clip_pdf.add_page(
        PageSpec::new(600.0, 800.0)
            .text("F1", 12.0, 60.0, 700.0, "Visible outside clip")
            .raw_op("q 0 0 20 20 re W n 1 g 40 680 240 60 re f Q")
            .raw_op("0 g")
            .text("F1", 12.0, 60.0, 600.0, "Visible outside cm clip")
            .raw_op("q 1 0 0 1 10 10 cm 0 0 20 20 re W n 1 g 40 580 240 60 re f Q")
            .raw_op("0 g")
            .text("F1", 12.0, 155.0, 520.0, "Visible non-rect clip")
            .raw_op("q 40 480 m 240 480 l 40 540 l h W n 1 g 40 480 240 60 re f Q"),
    );
    let clip_raw = PdfiumExtractor
        .extract_bytes(&clip_pdf.build(), None)
        .unwrap();
    let clip_doc = analyze_document(&clip_raw, &LayoutConfig::default());
    let clip_text = collect_page_text(&clip_doc.pages[0].nodes);
    assert!(clip_text.contains("Visible outside clip"), "{clip_text}");
    assert!(clip_text.contains("Visible outside cm clip"), "{clip_text}");
    assert!(clip_text.contains("Visible non-rect clip"), "{clip_text}");
}

#[test]
fn r03_partially_occluded_span_keeps_visible_suffix_and_splits_hidden_prefix() {
    let mut span = make_raw_span("HIDDENvisible", 50.0, 700.0, 180.0, 712.0, 12.0, 700.0);
    span.paint_order = PaintOrder::new(1);
    span.symbol_ends = (0..=13).map(|i| 50.0 + i as f32 * 10.0).collect();
    let mut page = make_raw_page(0, 600.0, 800.0, vec![span.clone()]);
    let mut cover = make_filled_rect(45.0, 690.0, 170.0, 725.0, Rgba::WHITE);
    cover.paint_order = PaintOrder::new(2);
    page.rects.push(cover.clone());

    let filtered = filter::filter_page(&page, &LayoutConfig::default());
    let visible_text: String = filtered.spans.iter().map(|s| s.text.as_str()).collect();
    assert_eq!(visible_text, "e");

    let keep_hidden_cfg = LayoutConfig {
        filter_hidden_text: false,
        ..LayoutConfig::default()
    };
    let with_hidden = filter::filter_page(&page, &keep_hidden_cfg);
    assert_eq!(with_hidden.spans.len(), 2);
    assert!(with_hidden.spans[0].is_hidden);
    assert_eq!(with_hidden.spans[0].text, "HIDDENvisibl");
    assert!(!with_hidden.spans[1].is_hidden);
    assert_eq!(with_hidden.spans[1].text, "e");

    span.symbol_ends.clear();
    let mut fallback_page = make_raw_page(0, 600.0, 800.0, vec![span]);
    fallback_page.rects.push(cover);
    let fallback = filter::filter_page(&fallback_page, &LayoutConfig::default());
    assert!(fallback.spans.iter().any(|s| s.text.contains('e')));
}

#[test]
fn r04_char_weighted_statistics_cover_all_list_items_and_each_span_size() {
    let mut list = ListBlock::new(PageIndex::from_zero_based(0), NumberingStyle::Arabic);
    list.push_item(ListItem::from_line(make_text_line(
        0, "1. Label", 50.0, 700.0, 150.0, 712.0, 12.0, 700.0,
    )));
    list.push_item(ListItem::from_line(make_text_line(
        0,
        &format!("2. {}", "body ".repeat(500)),
        50.0,
        600.0,
        500.0,
        610.0,
        10.0,
        600.0,
    )));
    let mut list_stats = heading::collect_page_statistics(&[LayoutNode::List(list)]);
    assert!(list_stats.font_size_rarity_boost(12.0) > 0.0);

    let mixed_spans = vec![
        make_styled_span(&"a".repeat(100), 50.0, 700.0, 150.0, 710.0, 10.0, 700.0),
        make_styled_span(&"b".repeat(90), 150.0, 700.0, 240.0, 712.0, 12.0, 700.0),
    ];
    let para_a = Paragraph::from_line(
        TextLine::from_spans(PageIndex::from_zero_based(0), mixed_spans).unwrap(),
    );
    let para_b = Paragraph::from_line(make_text_line(
        0,
        &"c".repeat(20),
        50.0,
        600.0,
        150.0,
        612.0,
        12.0,
        600.0,
    ));
    let mut span_stats = heading::collect_page_statistics(&[
        LayoutNode::Paragraph(para_a),
        LayoutNode::Paragraph(para_b),
    ]);
    assert_eq!(span_stats.font_size_rarity_boost(12.0), 0.0);
}

#[test]
fn r05_same_level_numbered_and_unnumbered_headings_share_level() {
    let make_h = |text: &str| {
        Heading::from_paragraph(
            Paragraph::from_line(make_text_line(
                0, text, 50.0, 700.0, 180.0, 714.0, 14.0, 700.0,
            )),
            HeadingLevel::new(1).unwrap(),
        )
    };
    let mut flat = vec![
        make_h("Introduction"),
        make_h("1 Methods"),
        make_h("Conclusion"),
    ];
    heading::detect_headings_levels_slice(&mut flat);
    assert_eq!(
        flat.iter().map(|h| h.level.value()).collect::<Vec<_>>(),
        vec![1, 1, 1]
    );

    let mut nested = vec![
        make_h("Introduction"),
        make_h("1 Methods"),
        make_h("1.1 Setup"),
        make_h("1.2 Evaluation"),
        make_h("Conclusion"),
    ];
    heading::detect_headings_levels_slice(&mut nested);
    assert_eq!(
        nested.iter().map(|h| h.level.value()).collect::<Vec<_>>(),
        vec![1, 1, 2, 2, 1]
    );
}

#[test]
fn r06_hyphenation_compounds_pdf_evidence_and_policy_propagation() {
    for (a, b, expected) in [
        ("a cost-", "benefit analysis", "a cost-benefit analysis"),
        ("twenty-", "one people", "twenty-one people"),
        ("editor-", "in-chief", "editor-in-chief"),
        ("self-", "ish", "self-ish"),
    ] {
        let ls = vec![
            make_text_line(0, a, 50.0, 700.0, 180.0, 712.0, 12.0, 700.0),
            make_text_line(0, b, 50.0, 685.0, 180.0, 697.0, 12.0, 685.0),
        ];
        assert_eq!(text_utils::join_lines_text(&ls), expected);
    }

    let mut explicit = make_text_line(0, "self-", 50.0, 700.0, 100.0, 712.0, 12.0, 700.0);
    explicit.spans.last_mut().unwrap().ends_with_pdf_hyphen = true;
    let tail = make_text_line(0, "ish", 50.0, 685.0, 100.0, 697.0, 12.0, 685.0);
    assert_eq!(text_utils::join_lines_text(&[explicit, tail]), "selfish");

    let page = make_raw_page(
        0,
        600.0,
        800.0,
        vec![
            make_raw_span("the re-", 50.0, 700.0, 120.0, 712.0, 12.0, 700.0),
            make_raw_span("search project", 50.0, 686.0, 160.0, 698.0, 12.0, 686.0),
        ],
    );
    let keep_cfg = LayoutConfig {
        hyphenation_mode: HyphenationMode::KeepHyphen,
        ..LayoutConfig::default()
    };
    let doc_keep = analyze_document(&make_raw_document(vec![page.clone()]), &keep_cfg);
    assert!(doc_keep.pages[0].nodes[0].text().contains("re-search"));

    let doc_smart = analyze_document(&make_raw_document(vec![page]), &LayoutConfig::default());
    assert!(doc_smart.pages[0].nodes[0].text().contains("research"));
    assert!(
        collect_page_text_with_policy(&doc_smart.pages[0].nodes, &AlwaysKeepHyphen)
            .contains("re-search")
    );
}

#[test]
fn r06_monospace_code_blocks_preserve_line_boundaries_without_affecting_cjk() {
    let mono_line = |text: &str, y: f32| {
        let mut s = make_styled_span(text, 50.0, y, 260.0, y + 10.0, 9.5, y);
        s.font_name = "CourierNewPSMT".to_string();
        s.is_monospace = true;
        TextLine::from_span(PageIndex::from_zero_based(0), s)
    };
    let code_para = Paragraph::from_lines(vec![
        mono_line("$ cargo install office2pdf-cli", 700.0),
        mono_line("$ office2pdf --version", 686.0),
        mono_line("office2pdf 0.6.0", 672.0),
    ])
    .unwrap();
    assert_eq!(
        code_para.text(),
        "$ cargo install office2pdf-cli\n$ office2pdf --version\noffice2pdf 0.6.0"
    );

    let cjk_fixed = |text: &str, y: f32| {
        let mut s = make_styled_span(text, 50.0, y, 260.0, y + 12.0, 12.0, y);
        s.font_name = "SimSun".to_string();
        s.is_monospace = FontFlags::from_raw(FontFlags::FIXED_PITCH).is_fixed_pitch();
        TextLine::from_span(PageIndex::from_zero_based(0), s)
    };
    let cjk_para = Paragraph::from_lines(vec![
        cjk_fixed("中文字体即使带有等宽标志", 700.0),
        cjk_fixed("也应按自然正文无缝拼接。", 684.0),
    ])
    .unwrap();
    assert_eq!(
        cjk_para.text(),
        "中文字体即使带有等宽标志也应按自然正文无缝拼接。"
    );
}

#[cfg(feature = "pdfium")]
#[test]
fn r07_pdfium_filled_vector_figure_reaches_caption_and_skips_backdrops() {
    let mut pdf = PdfBuilder::new();
    pdf.add_page(
        PageSpec::new(600.0, 800.0)
            .filled_rect(100.0, 500.0, 200.0, 100.0, [0.0, 0.0, 1.0])
            .text("F1", 11.0, 100.0, 480.0, "Figure 1: A blue rectangle")
            .filled_rect(100.0, 320.0, 220.0, 26.0, [0.1, 0.3, 0.7])
            .raw_op("1 g")
            .text("F1", 12.0, 115.0, 328.0, "White pill badge label"),
    );
    let raw = PdfiumExtractor.extract_bytes(&pdf.build(), None).unwrap();
    let doc = analyze_document(&raw, &LayoutConfig::default());
    assert_valid_ast_references(&doc);
    assert!(doc.pages[0].nodes.iter().any(|n| matches!(
        n,
        LayoutNode::Caption(c) if c.linked_content_id.is_some()
    )));
    let text = collect_page_text(&doc.pages[0].nodes);
    assert!(text.contains("White pill badge label"), "{text}");
    let line_arts = doc.pages[0]
        .nodes
        .iter()
        .filter(|n| matches!(n, LayoutNode::LineArt(_)))
        .count();
    assert_eq!(line_arts, 1, "nodes={:?}", doc.pages[0].nodes);
}

#[cfg(feature = "pdfium")]
#[test]
fn r08_pdfium_rotated_text_crop_removes_outside_characters() {
    let mut pdf = PdfBuilder::new();
    let mut spec = PageSpec::new(600.0, 800.0).rotated_text_90("F1", 20.0, 200.0, 50.0, "ABCDEF");
    spec.crop_box = Some([0.0, 100.0, 600.0, 800.0]);
    pdf.add_page(spec);
    let raw = PdfiumExtractor.extract_bytes(&pdf.build(), None).unwrap();
    let filtered = filter::filter_page(&raw.pages[0], &LayoutConfig::default());
    let text: String = filtered.spans.iter().map(|s| s.text.as_str()).collect();
    assert!(!text.contains("ABC"), "outside crop text survived: {text}");
    assert!(text.contains("EF"), "visible rotated text lost: {text}");
}

#[test]
fn r09_hyphen_continuation_and_prose_years_not_split_into_lists() {
    let raw_line = |text: &str, y: f32, hyphen: bool| {
        let mut span = make_raw_span(text, 72.0, y, 290.0, y + 10.0, 10.0, y);
        span.ends_with_pdf_hyphen = hyphen;
        span
    };
    let page = make_raw_page(
        0,
        612.0,
        792.0,
        vec![
            raw_line("Revenues from those sources totaled $183 bil-", 700.0, true),
            raw_line("lion in 2025, or 0.6 percent of GDP.", 686.0, false),
            raw_line("In baseline projections, about 80 per-", 654.0, true),
            raw_line("cent of excise tax receipts come from fuel.", 640.0, false),
            raw_line(
                "Excise tax revenues are projected to rise from $108 bil-",
                608.0,
                true,
            ),
            raw_line("lion in 2026 to $119 billion in 2036.", 594.0, false),
        ],
    );
    let doc = analyze_document(&make_raw_document(vec![page]), &LayoutConfig::default());
    assert!(
        !doc.pages[0]
            .nodes
            .iter()
            .any(|node| matches!(node, LayoutNode::List(_))),
        "unexpected list in {:?}",
        doc.pages[0].nodes
    );
    let md = opendataloader_rs::render_page(
        &doc.pages[0],
        &opendataloader_rs::MarkdownConfig::default(),
    );
    assert!(md.contains("$183 billion in 2025"), "{md}");
    assert!(md.contains("about 80 percent of excise"), "{md}");
    assert!(md.contains("$108 billion in 2026 to $119 billion"), "{md}");
    assert!(!md.contains("- lion"), "{md}");
}

#[test]
fn r10_prose_prefixes_rejected_while_valid_lists_and_headers_preserved() {
    let line = |text: &str, y: f32| make_raw_span(text, 72.0, y, 360.0, y + 10.0, 10.0, y);
    let prose_page = make_raw_page(
        0,
        612.0,
        792.0,
        vec![
            line("in 2025, receipts rose sharply.", 700.0),
            line("in 2026 to $119 billion.", 670.0),
            line("the total rose by 10 percent first.", 630.0),
            line("the total rose by 11 percent next.", 600.0),
            line("Amendment by section 321(b)(1) effective soon.", 560.0),
            line("Amendment by section 322(a) effective later.", 530.0),
        ],
    );
    let prose_doc = analyze_document(
        &make_raw_document(vec![prose_page]),
        &LayoutConfig::default(),
    );
    assert!(
        !prose_doc.pages[0]
            .nodes
            .iter()
            .any(|node| matches!(node, LayoutNode::List(_))),
        "prose lines misclassified as list: {:?}",
        prose_doc.pages[0].nodes
    );

    let build_valid_page = |p: u32, hdr_num: u32| {
        make_raw_page(
            p,
            612.0,
            792.0,
            vec![
                make_raw_span(
                    &format!("Chapter 4 Revenue Outlook {hdr_num}"),
                    72.0,
                    750.0,
                    320.0,
                    760.0,
                    9.0,
                    750.0,
                ),
                line("Step 1 Connect power supply.", 680.0),
                line("Step 2 Verify status lights.", 664.0),
                line("1. First spaced item.", 620.0),
                line("2 . Second spaced item.", 604.0),
            ],
        )
    };
    let valid_doc = analyze_document(
        &make_raw_document(vec![build_valid_page(0, 93), build_valid_page(1, 94)]),
        &LayoutConfig::default(),
    );
    assert_eq!(valid_doc.pages[0].headers_footers.len(), 1);
    assert_eq!(valid_doc.pages[1].headers_footers.len(), 1);
    let list_count = valid_doc.pages[0]
        .nodes
        .iter()
        .filter(|node| matches!(node, LayoutNode::List(_)))
        .count();
    assert_eq!(list_count, 2, "nodes={:?}", valid_doc.pages[0].nodes);
}
