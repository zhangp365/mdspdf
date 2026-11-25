mod support;

use opendataloader_rs::{
    layout::{analyze_document, collect_page_text, line, paragraph},
    model::{LayoutConfig, LayoutNode, PageIndex, Paragraph},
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
        make_text_line(0, "本试验采用随机区组设计，共设三个", 50.0, 700.0, 260.0, 712.0, 12.0, 700.0),
        make_text_line(0, "重复处理并记录每日生长数据。", 50.0, 684.0, 230.0, 696.0, 12.0, 684.0),
    ])
    .unwrap();
    assert_eq!(
        wrapped_zh.text(),
        "本试验采用随机区组设计，共设三个重复处理并记录每日生长数据。"
    );

    let dehyphen = Paragraph::from_lines(vec![
        make_text_line(0, "This is an inter-", 50.0, 700.0, 160.0, 712.0, 12.0, 700.0),
        make_text_line(0, "national standard for well-", 50.0, 684.0, 190.0, 696.0, 12.0, 684.0),
        make_text_line(0, "known state-of-the-", 50.0, 668.0, 170.0, 680.0, 12.0, 668.0),
        make_text_line(0, "art parsers.", 50.0, 652.0, 120.0, 664.0, 12.0, 652.0),
    ])
    .unwrap();
    assert_eq!(
        dehyphen.text(),
        "This is an international standard for well-known state-of-the-art parsers."
    );
}

#[test]
fn zh02_chinese_two_column_paper_with_full_width_title_reads_left_then_right() {
    let mut title = make_raw_span("基于植物生理指标的田间对照试验分析", 110.0, 740.0, 485.0, 758.0, 16.0, 740.0);
    title.is_bold = true;
    title.font_weight = Some(700);
    let page = make_raw_page(
        0,
        595.0,
        842.0,
        vec![
            title,
            make_raw_span("左栏第一段开篇描述试验场地概况，", 50.0, 680.0, 285.0, 691.0, 10.5, 680.0),
            make_raw_span("左栏第一段续行说明土壤水分测定。", 50.0, 664.0, 285.0, 675.0, 10.5, 664.0),
            make_raw_span("左栏第二段分析光照强度对叶片的影响，", 50.0, 636.0, 285.0, 647.0, 10.5, 636.0),
            make_raw_span("左栏第二段结语给出显著性检验结论。", 50.0, 620.0, 285.0, 631.0, 10.5, 620.0),
            make_raw_span("右栏第一段对比不同施肥梯度的产量，", 310.0, 680.0, 545.0, 691.0, 10.5, 680.0),
            make_raw_span("右栏第一段续行展示方差分析指标。", 310.0, 664.0, 545.0, 675.0, 10.5, 664.0),
            make_raw_span("右栏第二段总结田间推广建议方案，", 310.0, 636.0, 545.0, 647.0, 10.5, 636.0),
            make_raw_span("右栏第二段结语展望后续研究方向。", 310.0, 620.0, 545.0, 631.0, 10.5, 620.0),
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
        LayoutNode::TextLine(make_text_line(0, "预算报告回顾了过去数年的财政收支变化，", 50.0, 700.0, 290.0, 711.0, 11.0, 700.0)),
        LayoutNode::TextLine(make_text_line(0, "2025年一般公共预算收入继续保持平稳增长。", 50.0, 685.0, 290.0, 696.0, 11.0, 685.0)),
    ];
    let paras = paragraph::process_paragraphs(year_lines);
    assert_eq!(paras.len(), 1);
    assert!(paras[0].text().contains("2025年一般公共预算收入"));

    let chinese_item_lines = vec![
        LayoutNode::TextLine(make_text_line(0, "一、总体目标说明", 50.0, 700.0, 180.0, 712.0, 12.0, 700.0)),
        LayoutNode::TextLine(make_text_line(0, "（一）核心考核指标", 50.0, 684.0, 190.0, 696.0, 12.0, 684.0)),
        LayoutNode::TextLine(make_text_line(0, "1、完成年度重点任务", 50.0, 668.0, 200.0, 680.0, 12.0, 668.0)),
    ];
    let item_paras = paragraph::process_paragraphs(chinese_item_lines);
    assert_eq!(item_paras.len(), 3);

    let bold_heading_line = make_bold_span("第二章 实施细则", 50.0, 720.0, 160.0, 732.0, 12.0, 720.0);
    assert_eq!(bold_heading_line.font_weight, 700.0);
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
