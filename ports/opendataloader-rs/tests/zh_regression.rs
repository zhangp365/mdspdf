mod support;

use opendataloader_rs::{
    layout::{analyze_document, caption, collect_page_text, line, paragraph},
    model::{
        BBox, FontFlags, ImageBox, LayoutConfig, LayoutNode, NumberingStyle, PageIndex, Paragraph,
        SemanticLevel,
    },
};
use support::mock_page::{
    make_bold_span, make_raw_document, make_raw_page, make_raw_span, make_styled_span,
    make_text_line,
};

#[cfg(feature = "pdfium")]
use opendataloader_rs::{model::PdfPrimitiveSource, pdfium::PdfiumExtractor};
#[cfg(feature = "pdfium")]
use support::pdf_builder::{PageSpec, PdfBuilder};

#[test]
fn zh01_cjk_spacing_and_seamless_line_wrap_and_mixed_latin_spacing() {
    let config = LayoutConfig::default();
    let page = PageIndex::from_zero_based(0);

    let tracked_cjk = vec![
        make_styled_span("中", 50.0, 700.0, 62.0, 712.0, 12.0, 700.0),
        make_styled_span("华", 65.5, 700.0, 77.5, 712.0, 12.0, 700.0),
        make_styled_span("人", 81.0, 700.0, 93.0, 712.0, 12.0, 700.0),
        make_styled_span("民", 96.5, 700.0, 108.5, 712.0, 12.0, 700.0),
    ];
    let cjk_lines = line::process_text_lines(page, tracked_cjk, &[], &[], &config);
    assert_eq!(cjk_lines.len(), 1);
    assert_eq!(cjk_lines[0].text(), "中华人民");

    let mixed_spans = vec![
        make_styled_span("使用", 50.0, 700.0, 74.0, 712.0, 12.0, 700.0),
        make_styled_span("Rust", 78.0, 700.0, 104.0, 712.0, 12.0, 700.0),
        make_styled_span("1.96", 108.0, 700.0, 132.0, 712.0, 12.0, 700.0),
        make_styled_span("开发", 136.0, 700.0, 160.0, 712.0, 12.0, 700.0),
    ];
    let mixed_lines = line::process_text_lines(page, mixed_spans, &[], &[], &config);
    assert_eq!(mixed_lines[0].text(), "使用 Rust 1.96 开发");

    let wrapped_zh = Paragraph::from_lines(vec![
        make_text_line(
            0,
            "本试验采用随机区组设计，共设三个",
            50.0,
            700.0,
            260.0,
            712.0,
            12.0,
            700.0,
        ),
        make_text_line(
            0,
            "重复处理并记录每日生长数据。",
            50.0,
            684.0,
            230.0,
            696.0,
            12.0,
            684.0,
        ),
    ])
    .unwrap();
    assert_eq!(
        wrapped_zh.text(),
        "本试验采用随机区组设计，共设三个重复处理并记录每日生长数据。"
    );
}

#[test]
fn zh01_english_dehyphenation_and_compounds() {
    let line =
        |text: &str, y: f32, right: f32| make_text_line(0, text, 50.0, y, right, y + 12.0, 12.0, y);
    let dehyphen = Paragraph::from_lines(vec![
        line("This is an inter-", 700.0, 160.0),
        line("national standard for well-", 684.0, 190.0),
        line("known state-of-the-", 668.0, 170.0),
        line("art parsers.", 652.0, 120.0),
    ])
    .unwrap();
    assert_eq!(
        dehyphen.text(),
        "This is an international standard for well-known state-of-the-art parsers."
    );
}

#[test]
fn zh02_chinese_two_column_paper_with_full_width_title_reads_left_then_right() {
    let mut title = make_raw_span(
        "基于植物生理指标的田间对照试验分析",
        110.0,
        740.0,
        485.0,
        758.0,
        16.0,
        740.0,
    );
    title.is_bold = true;
    title.font_weight = Some(700);
    let col =
        |text: &str, x0: f32, y: f32| make_raw_span(text, x0, y, x0 + 235.0, y + 11.0, 10.5, y);
    let page = make_raw_page(
        0,
        595.0,
        842.0,
        vec![
            title,
            col("左栏第一段开篇描述试验场地概况，", 50.0, 680.0),
            col("左栏第一段续行说明土壤水分测定。", 50.0, 664.0),
            col("左栏第二段分析光照强度对叶片的影响，", 50.0, 636.0),
            col("左栏第二段结语给出显著性检验结论。", 50.0, 620.0),
            col("右栏第一段对比不同施肥梯度的产量，", 310.0, 680.0),
            col("右栏第一段续行展示方差分析指标。", 310.0, 664.0),
            col("右栏第二段总结田间推广建议方案，", 310.0, 636.0),
            col("右栏第二段结语展望后续研究方向。", 310.0, 620.0),
        ],
    );
    let doc = analyze_document(&make_raw_document(vec![page]), &LayoutConfig::default());
    let text = collect_page_text(&doc.pages[0].nodes);
    let anchors = [
        "基于植物生理指标的田间对照试验分析",
        "左栏第一段开篇描述试验场地概况，左栏第一段续行说明土壤水分测定。",
        "左栏第二段分析光照强度对叶片的影响，左栏第二段结语给出显著性检验结论。",
        "右栏第一段对比不同施肥梯度的产量，右栏第一段续行展示方差分析指标。",
        "右栏第二段总结田间推广建议方案，右栏第二段结语展望后续研究方向。",
    ];
    let mut prev = 0;
    for (idx, anchor) in anchors.iter().enumerate() {
        let pos = text
            .find(anchor)
            .unwrap_or_else(|| panic!("missing anchor #{idx} \"{anchor}\" in:\n{text}"));
        if idx > 0 {
            assert!(pos > prev, "anchor #{idx} out of order in:\n{text}");
        }
        prev = pos;
    }
}

#[test]
fn zh06_and_zh10_numeric_decimals_minus_and_leading_years_preserved() {
    let config = LayoutConfig::default();
    let page = PageIndex::from_zero_based(0);
    let numeric_spans = vec![
        make_styled_span("-", 50.0, 700.0, 54.0, 710.0, 10.0, 700.0),
        make_styled_span("12", 56.0, 700.0, 68.0, 710.0, 10.0, 700.0),
        make_styled_span(".", 70.0, 700.0, 72.5, 710.0, 10.0, 700.0),
        make_styled_span("34", 74.5, 700.0, 86.5, 710.0, 10.0, 700.0),
        make_styled_span("kg", 90.0, 700.0, 102.0, 710.0, 10.0, 700.0),
    ];
    let lines = line::process_text_lines(page, numeric_spans, &[], &[], &config);
    assert_eq!(lines[0].text(), "-12.34 kg");

    let year_lines = vec![
        LayoutNode::TextLine(make_text_line(
            0,
            "预算报告回顾了过去数年的财政收支变化，",
            50.0,
            700.0,
            290.0,
            711.0,
            11.0,
            700.0,
        )),
        LayoutNode::TextLine(make_text_line(
            0,
            "2025年一般公共预算收入继续保持平稳增长。",
            50.0,
            685.0,
            290.0,
            696.0,
            11.0,
            685.0,
        )),
    ];
    let paras = paragraph::process_paragraphs(year_lines);
    assert_eq!(paras.len(), 1);
    assert!(paras[0].text().contains("2025年一般公共预算收入"));

    let item_line = |text: &str, y: f32, right: f32| {
        LayoutNode::TextLine(make_text_line(0, text, 50.0, y, right, y + 12.0, 12.0, y))
    };
    let chinese_item_lines = vec![
        item_line("一、总体目标说明", 700.0, 180.0),
        item_line("（一）核心考核指标", 684.0, 190.0),
        item_line("1、完成年度重点任务", 668.0, 200.0),
    ];
    let item_paras = paragraph::process_paragraphs(chinese_item_lines);
    assert_eq!(item_paras.len(), 3);

    let bold_heading_line =
        make_bold_span("第二章 实施细则", 50.0, 720.0, 160.0, 732.0, 12.0, 720.0);
    assert_eq!(bold_heading_line.font_weight, 700.0);
}

#[test]
fn zh03_chinese_headers_footers_stripped_and_two_column_order_preserved() {
    let col =
        |text: &str, x0: f32, y: f32| make_raw_span(text, x0, y, x0 + 230.0, y + 11.0, 10.5, y);
    let build_page = |p: u32, left_body: &str, right_body: &str| {
        make_raw_page(
            p,
            595.0,
            842.0,
            vec![
                make_raw_span("中国农业科学", 240.0, 795.0, 355.0, 805.0, 9.0, 795.0),
                col(left_body, 50.0, 680.0),
                col("左栏延续讨论对照样本表现。", 50.0, 664.0),
                col(right_body, 315.0, 680.0),
                col("右栏延续给出方差分析表。", 315.0, 664.0),
                make_raw_span(
                    &format!("第 {} 页 共 2 页", p + 1),
                    255.0,
                    42.0,
                    340.0,
                    51.0,
                    9.0,
                    42.0,
                ),
            ],
        )
    };
    let doc_raw = make_raw_document(vec![
        build_page(
            0,
            "第一页左栏正文说明试验区域。",
            "第一页右栏正文描述采样策略。",
        ),
        build_page(
            1,
            "第二页左栏正文分析测定结果。",
            "第二页右栏正文总结应用前景。",
        ),
    ]);
    let body_only = analyze_document(&doc_raw, &LayoutConfig::default());
    for page in &body_only.pages {
        assert_eq!(page.headers_footers.len(), 2);
        let text = collect_page_text(&page.nodes);
        assert!(!text.contains("中国农业科学"));
        assert!(!text.contains("共 2 页"));
    }
    let text0 = collect_page_text(&body_only.pages[0].nodes);
    assert!(text0.find("左栏延续").unwrap() < text0.find("第一页右栏正文").unwrap());

    let with_hf = analyze_document(
        &doc_raw,
        &LayoutConfig {
            include_header_footer: true,
            ..LayoutConfig::default()
        },
    );
    assert!(
        with_hf.pages[0]
            .nodes
            .iter()
            .any(LayoutNode::is_header_or_footer)
    );
}

#[test]
fn zh04_chinese_multilevel_headings_and_nested_lists() {
    let bold = |text: &str, x: f32, y: f32, size: f32| {
        let mut span = make_raw_span(text, x, y, x + 220.0, y + size, size, y);
        span.is_bold = true;
        span.font_weight = Some(700);
        span
    };
    let body = |text: &str, x: f32, y: f32| make_raw_span(text, x, y, x + 260.0, y + 10.5, 10.5, y);
    let page = make_raw_page(
        0,
        595.0,
        842.0,
        vec![
            bold("第一章 绪论", 72.0, 760.0, 16.0),
            body("本章概述研究背景、核心问题与整体结构安排。", 72.0, 735.0),
            bold("一、研究背景", 72.0, 705.0, 13.0),
            body("近年来多栏中文版面解析需求持续增长。", 72.0, 682.0),
            bold("（一）实验设计", 72.0, 652.0, 10.5),
            body("实验选取多种来源样本进行系统对比评估。", 72.0, 630.0),
            body("一、数据采集阶段的主要任务如下：", 72.0, 595.0),
            body("（一）收集公开年度报告样本", 90.0, 578.0),
            body("（二）整理双栏学术期刊样本", 90.0, 562.0),
            body("二、结果评测阶段的核心指标如下：", 72.0, 540.0),
            body("1、段落合并准确率统计", 90.0, 524.0),
            body("2、多级列表还原完整度", 90.0, 508.0),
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
    for (lvl, needle) in [
        (1u8, "第一章 绪论"),
        (2, "一、研究背景"),
        (3, "（一）实验设计"),
    ] {
        assert!(
            headings
                .iter()
                .any(|(l, t)| *l == lvl && t.contains(needle)),
            "{headings:?}"
        );
    }

    let outer_list = doc.pages[0]
        .nodes
        .iter()
        .find_map(|n| match n {
            LayoutNode::List(l) if l.text().contains("数据采集阶段") => Some(l),
            _ => None,
        })
        .expect("missing outer Chinese list");
    assert_eq!(outer_list.numbering_style, NumberingStyle::Chinese);
    assert_eq!(outer_list.level, Some(SemanticLevel::Depth(1)));
    assert_eq!(outer_list.items.len(), 2);
    assert!(outer_list.items[0].contents.iter().any(|n| {
        matches!(n, LayoutNode::List(inner) if inner.items.len() == 2 && inner.level == Some(SemanticLevel::Depth(2)))
    }));
    assert!(doc.pages[0].nodes.iter().any(|n| matches!(
        n,
        LayoutNode::List(l) if l.numbering_style == NumberingStyle::Arabic && l.items.len() == 2 && l.level == Some(SemanticLevel::Depth(3))
    )));
}

#[test]
fn zh11_and_zh13_monospace_code_preserved_and_chinese_captions_linked() {
    let mono = |text: &str, y: f32, right: f32| {
        let mut s = make_raw_span(text, 72.0, y, right, y + 10.0, 10.0, y);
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
                "图中的曲线表明该参数保持稳定趋势。",
                72.0,
                760.0,
                320.0,
                771.0,
                11.0,
                760.0,
            ),
            mono("let total = compute(values);", 700.0, 220.0),
            mono("println!(\"ok\");", 686.0, 200.0),
            make_raw_span(
                "图 1 实验流程示意图",
                140.0,
                420.0,
                260.0,
                431.0,
                10.5,
                420.0,
            ),
        ],
    );
    page.images.push(ImageBox {
        bbox: BBox::new(100.0, 440.0, 300.0, 560.0),
        pixel_width: 400,
        pixel_height: 240,
        area_ratio: 0.05,
        has_transparency: false,
        paint_order: Default::default(),
    });
    let doc = analyze_document(&make_raw_document(vec![page]), &LayoutConfig::default());
    let nodes = &doc.pages[0].nodes;
    let img_id = nodes
        .iter()
        .find_map(|n| match n {
            LayoutNode::Image(img) => img.id,
            _ => None,
        })
        .expect("missing image id");
    assert!(
        nodes
            .iter()
            .any(|n| matches!(n, LayoutNode::Paragraph(p) if p.is_monospace()))
    );
    assert!(nodes.iter().any(|n| matches!(
        n,
        LayoutNode::Caption(c) if c.paragraph.text().contains("图 1") && c.linked_content_id == Some(img_id)
    )));
    assert!(
        !nodes.iter().any(
            |n| matches!(n, LayoutNode::Caption(c) if c.paragraph.text().contains("图中的曲线"))
        )
    );
}

#[test]
fn zh13_chinese_table_caption_probability() {
    let table_cap = Paragraph::from_line(make_text_line(
        0,
        "表 2 关键指标对比",
        140.0,
        568.0,
        260.0,
        579.0,
        10.5,
        568.0,
    ));
    let table_prob = caption::table_caption_probability(
        &table_cap,
        PageIndex::from_zero_based(0),
        BBox::new(100.0, 440.0, 300.0, 560.0),
    );
    assert!(table_prob >= caption::CAPTION_PROBABILITY);
}

#[cfg(feature = "pdfium")]
#[test]
fn zh12_fullwidth_digits_preserved_through_layout_pipeline() {
    let mut pdf = PdfBuilder::new();
    pdf.add_tounicode_font(
        "FNum",
        &[
            (b'A', 0xFF11),
            (b'B', 0xFF12),
            (b'C', 0x002E),
            (b'D', 0xFF15),
        ],
    );
    pdf.add_page(
        PageSpec::new(600.0, 800.0)
            .text("FNum", 12.0, 50.0, 700.0, "ABCD")
            .text("F1", 12.0, 120.0, 700.0, "mm/yr"),
    );
    let raw = PdfiumExtractor.extract_bytes(&pdf.build(), None).unwrap();
    let doc = analyze_document(&raw, &LayoutConfig::default());
    let text = collect_page_text(&doc.pages[0].nodes);
    assert!(text.contains("１２.５"), "unexpected text: {text:?}");
    assert!(text.contains("mm/yr"), "unexpected text: {text:?}");
    assert!(!doc.has_encoding_issues);
}
