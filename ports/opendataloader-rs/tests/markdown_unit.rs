mod support;

use opendataloader_rs::{
    DocumentOutput, MarkdownConfig, TableRenderMode, analyze_and_render,
    layout::{analyze_document, table::bordered::detect_special_tables},
    markdown::{
        escape_leading_block_marker, escape_markdown_text, format_markdown_link_destination,
        format_markdown_uri_destination, render_document, render_gfm_table, render_html_table,
        render_nodes, render_table,
    },
    model::{
        BBox, FontFlags, Heading, HeadingLevel, ImageBox, ImageNode, LayoutConfig, LayoutNode,
        ListBlock, ListItem, NumberingStyle, PageIndex, PaintOrder, Paragraph, Table, TableCell,
        TableCellKind, TextLine,
    },
};
use support::mock_page::{
    make_bold_span, make_horizontal_line, make_raw_document, make_raw_page, make_raw_span,
    make_styled_span, make_text_line, make_vertical_line,
};

#[cfg(feature = "pdfium")]
use opendataloader_rs::{extract_bytes, extract_bytes_with_config};
#[cfg(feature = "pdfium")]
use support::pdf_builder::{PageSpec, PdfBuilder};

fn make_para(page: u32, text: &str) -> LayoutNode {
    LayoutNode::Paragraph(Paragraph::from_line(make_text_line(
        page, text, 50.0, 700.0, 250.0, 712.0, 12.0, 700.0,
    )))
}

fn make_heading_node(level: u8, text: &str, all_bold: bool) -> LayoutNode {
    let mut span = make_styled_span(text, 50.0, 720.0, 250.0, 736.0, 16.0, 720.0);
    span.is_bold = all_bold;
    if all_bold {
        span.font_weight = 700.0;
    }
    let line = TextLine::from_span(PageIndex::from_zero_based(0), span);
    LayoutNode::Heading(Heading::from_paragraph(
        Paragraph::from_line(line),
        HeadingLevel::new(level).unwrap(),
    ))
}

fn make_bullet_item(lines: &[&str], label_length: usize) -> ListItem {
    let text_lines: Vec<TextLine> = lines
        .iter()
        .enumerate()
        .map(|(i, text)| {
            let y = 700.0 - i as f32 * 14.0;
            make_text_line(0, text, 50.0, y, 250.0, y + 12.0, 12.0, y)
        })
        .collect();
    let mut item = ListItem::from_lines(text_lines).unwrap();
    item.label_length = label_length;
    item
}

fn make_list_node(style: NumberingStyle, items: Vec<ListItem>) -> LayoutNode {
    let mut list = ListBlock::new(PageIndex::from_zero_based(0), style);
    for item in items {
        list.push_item(item);
    }
    LayoutNode::List(list)
}

#[test]
fn heading_levels_and_bold_suppression() {
    let cfg = MarkdownConfig::default();
    for level in 1u8..=6 {
        let md = render_nodes(&[make_heading_node(level, "Section Title", true)], &cfg);
        assert_eq!(md, format!("{} Section Title", "#".repeat(level as usize)));
    }
    let mut mixed_spans = vec![
        make_styled_span("Part ", 50.0, 720.0, 80.0, 736.0, 16.0, 720.0),
        make_bold_span("One", 80.0, 720.0, 115.0, 736.0, 16.0, 720.0),
    ];
    mixed_spans[0].is_bold = false;
    let mixed_heading = LayoutNode::Heading(Heading::from_paragraph(
        Paragraph::from_line(
            TextLine::from_spans(PageIndex::from_zero_based(0), mixed_spans).unwrap(),
        ),
        HeadingLevel::new(2).unwrap(),
    ));
    assert_eq!(render_nodes(&[mixed_heading], &cfg), "## Part **One**");
}

#[test]
fn format_link_and_uri_destinations_match_upstream() {
    assert_eq!(
        format_markdown_link_destination("imageFile1.png"),
        "<imageFile1.png>"
    );
    assert_eq!(
        format_markdown_link_destination("my paper_images/imageFile1.png"),
        "<my paper_images/imageFile1.png>"
    );
    assert_eq!(
        format_markdown_link_destination("draft (v2) [rc]/imageFile1.png"),
        "<draft (v2) [rc]/imageFile1.png>"
    );
    assert_eq!(
        format_markdown_link_destination("John's \"draft\"_images/imageFile1.png"),
        "<John's \"draft\"_images/imageFile1.png>"
    );
    assert_eq!(
        format_markdown_link_destination("100% (final)#1/imageFile1.png"),
        "<100% (final)#1/imageFile1.png>"
    );
    assert_eq!(
        format_markdown_link_destination("a<b>c/imageFile1.png"),
        "<a\\<b\\>c/imageFile1.png>"
    );
    assert_eq!(
        format_markdown_link_destination("a\\b/imageFile1.png"),
        "<a\\\\b/imageFile1.png>"
    );
    assert_eq!(
        format_markdown_link_destination("a\nb/imageFile1.png"),
        "<a b/imageFile1.png>"
    );
    assert_eq!(
        format_markdown_link_destination("a\rb/imageFile1.png"),
        "<a b/imageFile1.png>"
    );
    assert_eq!(
        format_markdown_link_destination("文档/imageFile1.png"),
        "<文档/imageFile1.png>"
    );

    assert_eq!(
        format_markdown_uri_destination("https://example.com/a (b)\\c"),
        "https://example.com/a%20\\(b\\)\\\\c"
    );
}

#[test]
fn escape_markdown_text_preserves_prose_and_escapes_html_constructs() {
    assert_eq!(escape_markdown_text(""), "");
    assert_eq!(escape_markdown_text("a\u{0000}b"), "ab");
    assert_eq!(escape_markdown_text("A & B"), "A & B");
    assert_eq!(escape_markdown_text("S&P 500"), "S&P 500");
    assert_eq!(escape_markdown_text("a < b"), "a < b");
    assert_eq!(escape_markdown_text("a > b"), "a > b");
    assert_eq!(escape_markdown_text("Val <2>"), "Val <2>");
    assert_eq!(
        escape_markdown_text("<tag> A & B </tag>"),
        "&lt;tag&gt; A & B &lt;/tag&gt;"
    );
    assert_eq!(escape_markdown_text("Plain text 123"), "Plain text 123");
    assert_eq!(escape_markdown_text("&amp;"), "&amp;amp;");
    assert_eq!(escape_markdown_text("&#123;"), "&amp;#123;");
    assert_eq!(escape_leading_block_marker("> 50%"), "\\> 50%");

    assert_eq!(
        opendataloader_rs::markdown::escape_html_text("<tag> A & B </tag>"),
        "&lt;tag&gt; A &amp; B &lt;/tag&gt;"
    );
}

#[test]
fn unordered_list_escapes_leading_block_markers_issue_827() {
    let cfg = MarkdownConfig::default();
    let list = make_list_node(
        NumberingStyle::Unordered,
        vec![
            make_bullet_item(&["\u{2022} # of users in the plan"], 1),
            make_bullet_item(&["\u{2022} 1. Introduction to the plan"], 1),
            make_bullet_item(&["\u{2022}   - three spaces"], 1),
        ],
    );
    assert_eq!(
        render_nodes(&[list], &cfg),
        "-  \\# of users in the plan\n-  1\\. Introduction to the plan\n-    \\- three spaces"
    );

    let keep_cfg = MarkdownConfig {
        keep_line_breaks: true,
        ..MarkdownConfig::default()
    };
    let multi = make_list_node(
        NumberingStyle::Unordered,
        vec![
            make_bullet_item(&["\u{2022} #", "continuation"], 1),
            make_bullet_item(&["\u{2022} 1.", "continuation"], 1),
        ],
    );
    assert_eq!(
        render_nodes(&[multi], &keep_cfg),
        "-  \\#\ncontinuation\n-  1\\.\ncontinuation"
    );

    let four_spaces = make_list_node(
        NumberingStyle::Unordered,
        vec![make_bullet_item(&["\u{2022}    # four spaces"], 1)],
    );
    assert_eq!(render_nodes(&[four_spaces], &cfg), "-     # four spaces");
    assert_eq!(
        escape_leading_block_marker("2025. Budget"),
        "2025\\. Budget"
    );
    assert_eq!(escape_leading_block_marker("---"), "\\---");
}

#[test]
fn issue_755_nested_list_indentation_and_guards() {
    let cfg = MarkdownConfig::default();

    let innermost = make_list_node(
        NumberingStyle::Unordered,
        vec![make_bullet_item(&["- innermost item"], 2)],
    );
    let mut inner_item = make_bullet_item(&["- inner item"], 2);
    inner_item.contents.push(innermost);
    let inner = make_list_node(NumberingStyle::Unordered, vec![inner_item]);
    let mut outer_item = make_bullet_item(&["- outer item"], 2);
    outer_item.contents.push(inner);
    let outer = make_list_node(NumberingStyle::Unordered, vec![outer_item]);

    let md = render_nodes(&[outer, make_para(0, "text after the list")], &cfg);
    let lines: Vec<&str> = md.lines().filter(|l| !l.trim().is_empty()).collect();
    assert_eq!(lines[0], "- outer item");
    assert_eq!(lines[1], "  - inner item");
    assert_eq!(lines[2], "    - innermost item");
    assert_eq!(lines[3], "text after the list");

    let mut item_with_para = make_bullet_item(&["- outer item"], 2);
    item_with_para
        .contents
        .push(make_para(0, "text below the outer item"));
    item_with_para.contents.push(make_list_node(
        NumberingStyle::Unordered,
        vec![make_bullet_item(&["- inner item"], 2)],
    ));
    let guarded = make_list_node(NumberingStyle::Unordered, vec![item_with_para]);
    let guarded_md = render_nodes(&[guarded], &cfg);
    let guarded_lines: Vec<&str> = guarded_md
        .lines()
        .filter(|l| !l.trim().is_empty())
        .collect();
    assert_eq!(guarded_lines[1], "text below the outer item");
    assert_eq!(guarded_lines[2], "- inner item");

    let mut item_with_img = make_bullet_item(&["- outer item"], 2);
    item_with_img.contents.push(LayoutNode::Image(ImageNode {
        id: None,
        page: PageIndex::from_zero_based(0),
        image: ImageBox {
            bbox: BBox::new(0.0, 0.0, 10.0, 10.0),
            pixel_width: 10,
            pixel_height: 10,
            area_ratio: 0.01,
            has_transparency: false,
            paint_order: PaintOrder::default(),
            object_slot: None,
            fingerprint: None,
            origin: opendataloader_rs::model::ImageOrigin::Embedded,
        },
        alt_text: None,
        asset_file: None,
    }));
    item_with_img.contents.push(make_list_node(
        NumberingStyle::Unordered,
        vec![make_bullet_item(&["- inner after image"], 2)],
    ));
    let after_img_md = render_nodes(
        &[make_list_node(
            NumberingStyle::Unordered,
            vec![item_with_img],
        )],
        &cfg,
    );
    assert!(
        after_img_md.contains("  - inner after image"),
        "{after_img_md}"
    );

    let ordered_a = make_list_node(
        NumberingStyle::Arabic,
        vec![
            make_bullet_item(&["1. first"], 2),
            make_bullet_item(&["2. second"], 2),
        ],
    );
    let ordered_b = make_list_node(
        NumberingStyle::Arabic,
        vec![
            make_bullet_item(&["1. third"], 2),
            make_bullet_item(&["2. fourth"], 2),
        ],
    );
    let ordered_md = render_nodes(&[ordered_a, ordered_b], &cfg);
    assert_eq!(
        ordered_md,
        "1. first\n2. second\n\n<!-- -->\n\n1. third\n2. fourth"
    );
}

#[test]
fn issue_828_struck_list_labels_produce_balanced_markdown() {
    let cfg = MarkdownConfig::default();
    let struck_item = |label: &str, body: &str, strike_label: bool, strike_body: bool| {
        let mut s_lbl = make_styled_span(label, 50.0, 700.0, 62.0, 711.0, 11.0, 700.0);
        s_lbl.is_strikethrough = strike_label;
        let mut s_body = make_styled_span(body, 62.0, 700.0, 200.0, 711.0, 11.0, 700.0);
        s_body.is_strikethrough = strike_body;
        let line =
            TextLine::from_spans(PageIndex::from_zero_based(0), vec![s_lbl, s_body]).unwrap();
        let mut item = ListItem::from_line(line);
        item.label_length = label.chars().count();
        item
    };

    let struck_bullets = make_list_node(
        NumberingStyle::Unordered,
        vec![
            struck_item("\u{2022} ", "Item one", true, true),
            struck_item("\u{2022} ", "Item two", true, false),
            struck_item("\u{2022} ", "Item three", false, true),
        ],
    );
    assert_eq!(
        render_nodes(&[struck_bullets], &cfg),
        "- ~~Item one~~\n- Item two\n- ~~Item three~~"
    );

    let struck_ordered = make_list_node(
        NumberingStyle::Arabic,
        vec![
            struck_item("1. ", "First", true, true),
            struck_item("2. ", "Second", true, true),
        ],
    );
    assert_eq!(
        render_nodes(&[struck_ordered], &cfg),
        "- ~~1. First~~\n- ~~2. Second~~"
    );
}

#[test]
fn inline_styles_links_and_cjk_punctuation_flanking() {
    let cfg = MarkdownConfig::default();
    let mut s1 = make_styled_span("Hello ", 50.0, 700.0, 80.0, 712.0, 12.0, 700.0);
    s1.is_bold = true;
    let mut s2 = make_styled_span("world", 80.0, 700.0, 115.0, 712.0, 12.0, 700.0);
    s2.is_bold = true;
    let s3 = make_styled_span(" and ", 115.0, 700.0, 140.0, 712.0, 12.0, 700.0);
    let mut s4 = make_styled_span("italic", 140.0, 700.0, 170.0, 712.0, 12.0, 700.0);
    s4.is_italic = true;
    let mut s5 = make_styled_span(" [docs]", 170.0, 700.0, 210.0, 712.0, 12.0, 700.0);
    s5.uri = Some("https://example.org/a(b) c".to_string());
    let line =
        TextLine::from_spans(PageIndex::from_zero_based(0), vec![s1, s2, s3, s4, s5]).unwrap();
    let md = render_nodes(&[LayoutNode::Paragraph(Paragraph::from_line(line))], &cfg);
    assert_eq!(
        md,
        "**Hello world** and *italic* [\\[docs\\]](https://example.org/a\\(b\\)%20c)"
    );

    let cjk_ok = TextLine::from_spans(
        PageIndex::from_zero_based(0),
        vec![
            make_styled_span("前缀", 50.0, 680.0, 74.0, 692.0, 12.0, 680.0),
            make_bold_span("核心", 74.0, 680.0, 98.0, 692.0, 12.0, 680.0),
            make_styled_span("后缀", 98.0, 680.0, 122.0, 692.0, 12.0, 680.0),
        ],
    )
    .unwrap();
    assert_eq!(
        render_nodes(&[LayoutNode::Paragraph(Paragraph::from_line(cjk_ok))], &cfg),
        "前缀**核心**后缀"
    );

    let cjk_punct_guard = TextLine::from_spans(
        PageIndex::from_zero_based(0),
        vec![
            make_bold_span("中文（说明）", 50.0, 660.0, 120.0, 672.0, 12.0, 660.0),
            make_styled_span("后续", 120.0, 660.0, 144.0, 672.0, 12.0, 660.0),
        ],
    )
    .unwrap();
    let guarded = render_nodes(
        &[LayoutNode::Paragraph(Paragraph::from_line(cjk_punct_guard))],
        &cfg,
    );
    assert_eq!(guarded, "中文（说明）后续");
}

#[test]
fn dual_mode_table_rendering_gfm_and_html() {
    let p0 = PageIndex::from_zero_based(0);
    let simple = Table::from_cells(
        p0,
        2,
        2,
        vec![
            {
                let mut c = TableCell::new(p0, 0, 0, 1, 1, BBox::new(0.0, 20.0, 50.0, 40.0));
                c.kind = TableCellKind::Header;
                c.contents.push(make_para(0, "Col | A"));
                c
            },
            {
                let mut c = TableCell::new(p0, 0, 1, 1, 1, BBox::new(50.0, 20.0, 100.0, 40.0));
                c.kind = TableCellKind::Header;
                c.contents.push(make_para(0, "Col B"));
                c
            },
            {
                let mut c = TableCell::new(p0, 1, 0, 1, 1, BBox::new(0.0, 0.0, 50.0, 20.0));
                c.contents.push(make_para(0, "Val 1"));
                c
            },
            {
                let mut c = TableCell::new(p0, 1, 1, 1, 1, BBox::new(50.0, 0.0, 100.0, 20.0));
                c.contents.push(make_para(0, "Val <2>"));
                c
            },
        ],
    )
    .unwrap();
    assert!(simple.is_simple_table());
    let simple_md = render_table(&simple, TableRenderMode::Auto);
    assert_eq!(simple_md, "|Col \\| A|Col B|\n|---|---|\n|Val 1|Val <2>|");

    let multi_block = Table::from_cells(
        p0,
        2,
        2,
        vec![
            {
                let mut c = TableCell::new(p0, 0, 0, 1, 1, BBox::new(0.0, 40.0, 50.0, 60.0));
                c.kind = TableCellKind::Header;
                c.contents.push(make_para(0, "条款"));
                c
            },
            {
                let mut c = TableCell::new(p0, 0, 1, 1, 1, BBox::new(50.0, 40.0, 150.0, 60.0));
                c.kind = TableCellKind::Header;
                c.contents.push(make_para(0, "说明"));
                c
            },
            {
                let mut c = TableCell::new(p0, 1, 0, 1, 1, BBox::new(0.0, 0.0, 50.0, 40.0));
                c.contents.push(make_para(0, "第一条"));
                c
            },
            {
                let mut c = TableCell::new(p0, 1, 1, 1, 1, BBox::new(50.0, 0.0, 150.0, 40.0));
                c.contents.push(make_para(0, "第一段说明"));
                c.contents.push(make_para(0, "第二段 & 备注"));
                c
            },
        ],
    )
    .unwrap();
    assert!(multi_block.is_simple_table());
    let multi_gfm = render_table(&multi_block, TableRenderMode::Auto);
    assert_eq!(
        multi_gfm,
        "|条款|说明|\n|---|---|\n|第一条|第一段说明<br>第二段 & 备注|"
    );
    let multi_html = render_table(&multi_block, TableRenderMode::AlwaysHtml);
    assert!(multi_html.starts_with("<table>\n<thead>\n"), "{multi_html}");
    assert!(
        multi_html.contains("<td>第一段说明<br>第二段 &amp; 备注</td>"),
        "{multi_html}"
    );

    let special_nodes = detect_special_tables(
        vec![
            LayoutNode::TextLine(make_text_line(
                0, "수신", 10.0, 30.0, 40.0, 40.0, 10.0, 30.0,
            )),
            LayoutNode::TextLine(make_text_line(
                0, "경유", 10.0, 20.0, 40.0, 30.0, 10.0, 20.0,
            )),
            LayoutNode::TextLine(make_text_line(
                0,
                "제목: 테스트",
                10.0,
                10.0,
                90.0,
                20.0,
                10.0,
                10.0,
            )),
        ],
        &LayoutConfig::default(),
    );
    let LayoutNode::Table(special) = &special_nodes[0] else {
        panic!("expected Table");
    };
    let gfm_special = render_gfm_table(special);
    assert_eq!(gfm_special.matches("수신").count(), 1);
    assert_eq!(gfm_special.matches("경유").count(), 1);
    let html_special = render_html_table(special);
    assert!(html_special.contains("colspan=\"2\""), "{html_special}");
}

#[test]
fn zh07_zh09_zh10_zh11_stage5_markdown_regressions() {
    let mono = |text: &str, x: f32, y: f32| {
        let mut s = make_raw_span(text, x, y, x + 180.0, y + 10.0, 10.0, y);
        s.font_name = "CourierNew".to_string();
        s.font_flags = FontFlags::from_raw(FontFlags::FIXED_PITCH);
        s
    };
    let mut page = make_raw_page(
        0,
        595.0,
        842.0,
        vec![
            make_raw_span(
                "2025. 年度财政报告指出预算执行平稳。",
                60.0,
                770.0,
                320.0,
                781.0,
                11.0,
                770.0,
            ),
            make_raw_span("以下为配置示例：", 60.0, 740.0, 200.0, 751.0, 11.0, 740.0),
            mono("fn check(a: i32, b: i32) -> bool {", 60.0, 715.0),
            mono("a < b && b > 0", 72.0, 701.0),
            mono("}", 60.0, 687.0),
        ],
    );
    let mut merged_spans = vec![
        make_raw_span("区域", 70.0, 585.0, 110.0, 595.0, 10.0, 585.0),
        make_raw_span("2024年度", 230.0, 596.0, 290.0, 606.0, 10.0, 596.0),
        make_raw_span("收入", 180.0, 572.0, 210.0, 582.0, 10.0, 572.0),
        make_raw_span("利润", 300.0, 572.0, 330.0, 582.0, 10.0, 572.0),
        make_raw_span("华东区", 70.0, 536.0, 110.0, 546.0, 10.0, 536.0),
        make_raw_span("520.0", 180.0, 548.0, 215.0, 558.0, 10.0, 548.0),
        make_raw_span("110.5", 300.0, 548.0, 335.0, 558.0, 10.0, 548.0),
        make_raw_span("480.0", 180.0, 524.0, 215.0, 534.0, 10.0, 524.0),
        make_raw_span("96.2", 300.0, 524.0, 335.0, 534.0, 10.0, 524.0),
    ];
    for s in merged_spans.iter_mut().take(4) {
        s.is_bold = true;
        s.font_weight = Some(700);
    }
    page.texts.extend(merged_spans);
    page.lines = vec![
        make_horizontal_line(60.0, 380.0, 614.0, 1.0),
        make_horizontal_line(160.0, 380.0, 590.0, 0.8),
        make_horizontal_line(60.0, 380.0, 566.0, 0.8),
        make_horizontal_line(160.0, 380.0, 542.0, 0.8),
        make_horizontal_line(60.0, 380.0, 518.0, 1.0),
        make_vertical_line(60.0, 518.0, 614.0, 1.0),
        make_vertical_line(160.0, 518.0, 614.0, 0.8),
        make_vertical_line(270.0, 518.0, 590.0, 0.8),
        make_vertical_line(380.0, 518.0, 614.0, 1.0),
    ];

    let output = analyze_and_render(
        &make_raw_document(vec![page]),
        &LayoutConfig::default(),
        &MarkdownConfig::default(),
    );
    let md = &output.pages[0].markdown;
    assert!(md.contains("2025\\. 年度财政报告"), "{md}");
    assert!(
        md.contains("```\nfn check(a: i32, b: i32) -> bool {\n  a < b && b > 0\n}\n```"),
        "{md}"
    );
    assert!(md.contains("<th rowspan=\"2\">区域</th>"), "{md}");
    assert!(md.contains("<th colspan=\"2\">2024年度</th>"), "{md}");
    assert!(md.contains("<td rowspan=\"2\">华东区</td>"), "{md}");
    assert!(!output.pages[0].needs_ocr);
}

#[test]
fn merged_continuation_table_page_does_not_trigger_false_needs_ocr() {
    let build_page = |p: u32, rows: &[(&str, &str)]| {
        let mut spans = Vec::new();
        let top = 716.0_f32;
        let row_h = 24.0_f32;
        let bot = top - rows.len() as f32 * row_h;
        let mut lines = Vec::new();
        for r in 0..=rows.len() {
            lines.push(make_horizontal_line(
                60.0,
                380.0,
                top - r as f32 * row_h,
                0.8,
            ));
        }
        for x in [60.0, 220.0, 380.0] {
            lines.push(make_vertical_line(x, bot, top, 0.8));
        }
        for (r, &(c0, c1)) in rows.iter().enumerate() {
            let y = top - r as f32 * row_h - 16.0;
            let mut s0 = make_raw_span(c0, 72.0, y, 160.0, y + 10.0, 10.0, y);
            let mut s1 = make_raw_span(c1, 232.0, y, 320.0, y + 10.0, 10.0, y);
            if r == 0 {
                s0.is_bold = true;
                s0.font_weight = Some(700);
                s1.is_bold = true;
                s1.font_weight = Some(700);
            }
            spans.push(s0);
            spans.push(s1);
        }
        let mut page = make_raw_page(p, 595.0, 842.0, spans);
        page.lines = lines;
        page
    };

    let p0 = build_page(0, &[("科目", "金额"), ("收入", "100"), ("成本", "60")]);
    let p1 = build_page(1, &[("科目", "金额"), ("费用", "20"), ("利润", "20")]);
    let p2 = make_raw_page(2, 595.0, 842.0, Vec::new());
    let mut p3 = make_raw_page(3, 595.0, 842.0, Vec::new());
    p3.stats.needs_ocr = true;

    let layout = analyze_document(
        &make_raw_document(vec![p0, p1, p2, p3]),
        &LayoutConfig::default(),
    );
    let output: DocumentOutput = render_document(&layout, &MarkdownConfig::default());
    assert!(!output.pages[0].needs_ocr);
    assert!(!output.pages[1].needs_ocr);
    assert!(!output.pages[2].needs_ocr);
    assert!(output.pages[3].needs_ocr);
    assert_eq!(output.pages_needing_ocr_one_based(), vec![4]);
    assert!(output.combined_markdown().contains("利润"));
}

#[cfg(feature = "pdfium")]
#[test]
fn issue_828_end_to_end_struck_list_pdf() {
    let mut pdf = PdfBuilder::new();
    let mut page = PageSpec::new(612.0, 792.0);
    for (idx, body) in ["Item one", "Item two", "Item three"].iter().enumerate() {
        let y = 700.0 - idx as f32 * 20.0;
        page = page
            .text("F1", 11.0, 72.0, y, &format!("\u{2022} {body}"))
            .stroked_line(72.0, y + 3.5, 126.0, y + 3.5, 0.75, false);
    }
    pdf.add_page(page);
    let bytes = pdf.build();

    let with_strike = extract_bytes(&bytes, None).unwrap();
    let md = &with_strike.pages[0].markdown;
    for item in ["- ~~Item one~~", "- ~~Item two~~", "- ~~Item three~~"] {
        assert!(md.contains(item), "expected {item} in:\n{md}");
    }
    assert!(!md.contains('\u{2022}'), "bullet leaked:\n{md}");

    let without_strike = extract_bytes_with_config(
        &bytes,
        None,
        &LayoutConfig {
            detect_strikethrough: false,
            ..LayoutConfig::default()
        },
        &MarkdownConfig::default(),
    )
    .unwrap();
    assert!(!without_strike.pages[0].markdown.contains("~~"));
}
