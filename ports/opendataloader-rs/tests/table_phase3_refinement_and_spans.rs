mod support;

use opendataloader_rs::{
    layout::analyze_document,
    model::{FilledRect, LayoutConfig, LayoutNode, RawPage, Rgba, Table, TextSpan, VectorLine},
};
use support::mock_page::{
    make_filled_rect, make_horizontal_line, make_raw_document, make_raw_page, make_raw_span,
};

fn make_page(texts: Vec<TextSpan>, lines: Vec<VectorLine>, rects: Vec<FilledRect>) -> RawPage {
    let mut page = make_raw_page(0, 612.0, 792.0, texts);
    page.lines = lines;
    page.rects = rects;
    page
}

fn extract_tables(nodes: &[LayoutNode]) -> Vec<&Table> {
    nodes
        .iter()
        .filter_map(|n| match n {
            LayoutNode::Table(t) => Some(t),
            _ => None,
        })
        .collect()
}

fn s(text: &str, left: f32, y: f32, width: f32, fs: f32) -> TextSpan {
    make_raw_span(text, left, y, left + width, y + fs, fs, y)
}

fn sb(text: &str, left: f32, y: f32, width: f32, fs: f32) -> TextSpan {
    let mut span = make_raw_span(text, left, y, left + width, y + fs, fs, y);
    span.font_name = "Helvetica-Bold".to_string();
    span.font_weight = Some(700);
    span.is_bold = true;
    span
}

#[test]
fn shaded_single_tier_centered_header_collapses_into_one_row() {
    let header_bg = Rgba::new(220, 235, 248, 255);
    let rects = vec![make_filled_rect(40.0, 686.0, 560.0, 718.0, header_bg)];
    let lines = vec![make_horizontal_line(40.0, 560.0, 622.0, 0.8)];
    let spans = vec![
        sb("项目投资总额", 260.0, 706.0, 66.0, 9.0),
        sb("拟使用募集资金金", 370.0, 706.0, 80.0, 9.0),
        sb("序号", 50.0, 698.0, 22.0, 9.0),
        sb("项目名称", 110.0, 698.0, 44.0, 9.0),
        sb("项目建设期", 495.0, 698.0, 50.0, 9.0),
        sb("（万元）", 272.0, 690.0, 38.0, 9.0),
        sb("额（万元）", 386.0, 690.0, 48.0, 9.0),
        s("1", 56.0, 670.0, 8.0, 9.0),
        s("医药中间体项目", 110.0, 670.0, 70.0, 9.0),
        s("52,261.23", 270.0, 670.0, 44.0, 9.0),
        s("43,886.66", 384.0, 670.0, 44.0, 9.0),
        s("3年", 510.0, 670.0, 18.0, 9.0),
        s("2", 56.0, 654.0, 8.0, 9.0),
        s("高端医药项目", 110.0, 654.0, 60.0, 9.0),
        s("40,000.00", 270.0, 654.0, 44.0, 9.0),
        s("28,656.10", 384.0, 654.0, 44.0, 9.0),
        s("3年", 510.0, 654.0, 18.0, 9.0),
        s("3", 56.0, 638.0, 8.0, 9.0),
        s("补充流动资金", 110.0, 638.0, 60.0, 9.0),
        s("7,457.24", 274.0, 638.0, 40.0, 9.0),
        s("7,457.24", 388.0, 638.0, 40.0, 9.0),
    ];
    let page = make_page(spans, lines, rects);
    let doc = analyze_document(&make_raw_document(vec![page]), &LayoutConfig::default());
    let tables = extract_tables(&doc.pages[0].nodes);
    assert_eq!(tables.len(), 1);
    assert_eq!((tables[0].row_count(), tables[0].col_count()), (4, 5));
    assert!(tables[0].cell_at(0, 0).unwrap().text().contains("序号"));
    assert!(tables[0].cell_at(0, 2).unwrap().text().contains("万元"));
}

#[test]
fn unruled_two_line_centered_header_collapses_without_losing_data_rows() {
    let lines = vec![
        make_horizontal_line(140.0, 540.0, 720.0, 0.8),
        make_horizontal_line(140.0, 540.0, 626.0, 0.8),
    ];
    let spans = vec![
        sb("2023年累计保费", 220.0, 709.0, 80.0, 9.0),
        sb("当月保费收入", 390.0, 709.0, 64.0, 9.0),
        sb("公司名称", 150.0, 703.0, 40.0, 9.0),
        sb("同比增速", 326.0, 703.0, 40.0, 9.0),
        sb("环比增速", 482.0, 703.0, 40.0, 9.0),
        sb("（亿元）", 242.0, 697.0, 38.0, 9.0),
        sb("（亿元）", 404.0, 697.0, 38.0, 9.0),
        s("人保财险", 150.0, 682.0, 40.0, 9.0),
        s("4727", 248.0, 682.0, 24.0, 9.0),
        s("6.8%", 334.0, 682.0, 24.0, 9.0),
        s("329", 412.0, 682.0, 20.0, 9.0),
        s("8.8%", 490.0, 682.0, 24.0, 9.0),
        s("平安财险", 150.0, 666.0, 40.0, 9.0),
        s("2736", 248.0, 666.0, 24.0, 9.0),
        s("1.4%", 334.0, 666.0, 24.0, 9.0),
        s("243", 412.0, 666.0, 20.0, 9.0),
        s("3.4%", 490.0, 666.0, 24.0, 9.0),
        s("太保财险", 150.0, 650.0, 40.0, 9.0),
        s("1748", 248.0, 650.0, 24.0, 9.0),
        s("11.8%", 332.0, 650.0, 28.0, 9.0),
        s("138", 412.0, 650.0, 20.0, 9.0),
        s("9.7%", 490.0, 650.0, 24.0, 9.0),
        s("合计", 156.0, 634.0, 24.0, 9.0),
        s("9211", 248.0, 634.0, 24.0, 9.0),
        s("6.0%", 334.0, 634.0, 24.0, 9.0),
        s("709", 412.0, 634.0, 20.0, 9.0),
        s("7.0%", 490.0, 634.0, 24.0, 9.0),
    ];
    let page = make_page(spans, lines, Vec::new());
    let doc = analyze_document(&make_raw_document(vec![page]), &LayoutConfig::default());
    let tables = extract_tables(&doc.pages[0].nodes);
    assert_eq!(tables.len(), 1);
    assert_eq!((tables[0].row_count(), tables[0].col_count()), (5, 5));
    assert!(tables[0].cell_at(0, 0).unwrap().text().contains("公司名称"));
    assert!(tables[0].cell_at(0, 1).unwrap().text().contains("亿元"));
}

#[test]
fn multilevel_header_without_outer_frame_recovers_colspan_and_rowspan() {
    let lines = vec![
        make_horizontal_line(360.0, 424.0, 233.0, 0.6),
        make_horizontal_line(434.0, 498.0, 233.0, 0.6),
        make_horizontal_line(170.0, 498.0, 223.5, 0.8),
    ];
    let spans = vec![
        sb("公司", 172.0, 234.0, 14.0, 6.5),
        sb("公司", 206.0, 234.0, 14.0, 6.5),
        sb("投资", 248.0, 234.0, 14.0, 6.5),
        sb("昨收盘", 285.0, 234.0, 20.0, 6.5),
        sb("总市值", 328.0, 234.0, 20.0, 6.5),
        sb("EPS", 387.0, 234.0, 14.0, 6.5),
        sb("P/EV", 458.0, 234.0, 16.0, 6.5),
        sb("代码", 172.0, 224.5, 14.0, 6.5),
        sb("名称", 206.0, 224.5, 14.0, 6.5),
        sb("评级", 248.0, 224.5, 14.0, 6.5),
        sb("（元）", 288.0, 224.5, 14.0, 6.5),
        sb("（亿元）", 325.0, 224.5, 22.0, 6.5),
        sb("2023E", 372.0, 224.5, 20.0, 6.5),
        sb("2024E", 404.0, 224.5, 20.0, 6.5),
        sb("2023E", 444.0, 224.5, 20.0, 6.5),
        sb("2024E", 476.0, 224.5, 20.0, 6.5),
        s("601628", 172.0, 213.5, 22.0, 6.5),
        s("中国人寿", 206.0, 213.5, 26.0, 6.5),
        s("买入", 248.0, 213.5, 14.0, 6.5),
        s("27.92", 288.0, 213.5, 18.0, 6.5),
        s("7891.5", 328.0, 213.5, 20.0, 6.5),
        s("49.10", 374.0, 213.5, 18.0, 6.5),
        s("55.04", 406.0, 213.5, 18.0, 6.5),
        s("0.71", 448.0, 213.5, 14.0, 6.5),
        s("0.64", 480.0, 213.5, 14.0, 6.5),
        s("601336", 172.0, 204.0, 22.0, 6.5),
        s("新华保险", 206.0, 204.0, 26.0, 6.5),
        s("增持", 248.0, 204.0, 14.0, 6.5),
        s("30.12", 288.0, 204.0, 18.0, 6.5),
        s("939.6", 330.0, 204.0, 18.0, 6.5),
        s("5.12", 376.0, 204.0, 14.0, 6.5),
        s("8.21", 408.0, 204.0, 14.0, 6.5),
        s("0.56", 448.0, 204.0, 14.0, 6.5),
        s("0.51", 480.0, 204.0, 14.0, 6.5),
    ];
    let page = make_page(spans, lines, Vec::new());
    let doc = analyze_document(&make_raw_document(vec![page]), &LayoutConfig::default());
    let tables = extract_tables(&doc.pages[0].nodes);
    assert_eq!(tables.len(), 1);
    let t = tables[0];
    assert_eq!((t.row_count(), t.col_count()), (4, 9));
    assert_eq!(t.cell_at(0, 0).unwrap().row_span, 2);
    assert_eq!(t.cell_at(0, 4).unwrap().row_span, 2);
    assert_eq!(t.cell_at(0, 5).unwrap().col_span, 2);
    assert_eq!(t.cell_at(0, 7).unwrap().col_span, 2);
}

#[test]
fn zebra_multiline_text_blocks_merge_into_logical_records() {
    let band_bg = Rgba::new(238, 240, 245, 255);
    let lines = vec![
        make_horizontal_line(50.0, 550.0, 700.0, 0.8),
        make_horizontal_line(50.0, 550.0, 680.0, 0.8),
        make_horizontal_line(50.0, 550.0, 510.0, 0.8),
    ];
    let rects = vec![
        make_filled_rect(50.0, 608.0, 550.0, 646.0, band_bg),
        make_filled_rect(50.0, 536.0, 550.0, 574.0, band_bg),
    ];
    let mut spans = vec![
        sb("Category", 56.0, 686.0, 46.0, 9.0),
        sb("Class", 140.0, 686.0, 34.0, 9.0),
        sb("Mechanism", 260.0, 686.0, 56.0, 9.0),
        sb("Prognosis", 420.0, 686.0, 50.0, 9.0),
    ];
    let rows = [
        (
            666.0,
            Some("Neurapraxia"),
            "Type 1:",
            "• Local myelin",
            "• Recovery within",
        ),
        (
            655.0,
            None,
            "• Focal conduction",
            "injury primarily",
            "minutes or days",
        ),
        (
            634.0,
            Some("Axonotmesis"),
            "Type 2:",
            "• Disruption of",
            "• Axonal regrowth",
        ),
        (
            623.0,
            None,
            "• Loss of nerve",
            "axonal continuity",
            "required for",
        ),
        (
            612.0,
            None,
            "conduction distally",
            "with degeneration",
            "full recovery",
        ),
        (594.0, None, "Type 3:", "• Loss of axon", "• Disruption of"),
        (
            583.0,
            None,
            "• Loss of nerve",
            "and endoneurial",
            "endoneurial tube",
        ),
        (562.0, None, "Type 4:", "• Damage to", "• Intraneural"),
        (
            551.0,
            None,
            "• Conduction loss",
            "perineurium",
            "scarring blocks",
        ),
        (
            540.0,
            None,
            "at injury site",
            "leaving epineurium",
            "regeneration",
        ),
        (
            524.0,
            Some("Neurotmesis"),
            "Type 5:",
            "• Severance of",
            "• Surgical repair",
        ),
        (
            513.0,
            None,
            "• Complete loss",
            "entire nerve",
            "is required",
        ),
    ];
    for (y, c0, c1, c2, c3) in rows {
        if let Some(label) = c0 {
            spans.push(s(label, 56.0, y, 60.0, 8.5));
        }
        spans.push(s(c1, 140.0, y, 92.0, 8.5));
        spans.push(s(c2, 260.0, y, 96.0, 8.5));
        spans.push(s(c3, 420.0, y, 96.0, 8.5));
    }
    let page = make_page(spans, lines, rects);
    let doc = analyze_document(&make_raw_document(vec![page]), &LayoutConfig::default());
    let tables = extract_tables(&doc.pages[0].nodes);
    assert_eq!(tables.len(), 1);
    assert_eq!((tables[0].row_count(), tables[0].col_count()), (6, 4));
}

#[test]
fn centered_body_sandwich_records_collapse_to_single_rows() {
    let spans = vec![
        s("PG-12", 58.0, 725.0, 24.0, 10.0),
        s("6", 122.0, 725.0, 6.0, 10.0),
        s("-", 162.0, 725.0, 4.0, 10.0),
        s("20", 195.0, 725.0, 10.0, 10.0),
        s("AP ammo", 220.0, 725.0, 40.0, 10.0),
        s("PG-13", 58.0, 708.0, 24.0, 10.0),
        s("7", 122.0, 708.0, 6.0, 10.0),
        s("-", 162.0, 708.0, 4.0, 10.0),
        s("20", 195.0, 708.0, 10.0, 10.0),
        s("AP ammo", 220.0, 708.0, 40.0, 10.0),
        s("PG-14", 58.0, 691.0, 24.0, 10.0),
        s("8", 122.0, 691.0, 6.0, 10.0),
        s("-", 162.0, 691.0, 4.0, 10.0),
        s("20", 195.0, 691.0, 10.0, 10.0),
        s("AP ammo", 220.0, 691.0, 40.0, 10.0),
        s("Low Tech", 51.0, 672.0, 36.0, 10.0),
        s("10", 195.0, 672.0, 10.0, 10.0),
        s("3", 122.0, 666.0, 6.0, 10.0),
        s("+5", 159.0, 666.0, 10.0, 10.0),
        s("Machinegun**", 40.0, 660.0, 58.0, 10.0),
        s("bursts", 187.0, 660.0, 24.0, 10.0),
        s("High Tech", 50.0, 643.0, 38.0, 10.0),
        s("20", 195.0, 643.0, 10.0, 10.0),
        s("3", 122.0, 637.0, 6.0, 10.0),
        s("+5", 159.0, 637.0, 10.0, 10.0),
        s("AP ammo", 220.0, 637.0, 40.0, 10.0),
        s("Machinegun**", 40.0, 631.0, 58.0, 10.0),
        s("bursts", 187.0, 631.0, 24.0, 10.0),
    ];
    let page = make_page(spans, Vec::new(), Vec::new());
    let doc = analyze_document(&make_raw_document(vec![page]), &LayoutConfig::default());
    let tables = extract_tables(&doc.pages[0].nodes);
    assert_eq!(tables.len(), 1);
    assert_eq!((tables[0].row_count(), tables[0].col_count()), (5, 5));
    assert!(
        tables[0]
            .cell_at(3, 0)
            .unwrap()
            .text()
            .contains("Machinegun")
    );
    assert_eq!(tables[0].cell_at(3, 1).unwrap().text(), "3");
    assert!(tables[0].cell_at(3, 3).unwrap().text().contains("bursts"));
}

#[test]
fn lowercase_left_and_right_single_column_continuations_merge_cleanly() {
    let lines = vec![
        make_horizontal_line(50.0, 460.0, 720.0, 0.8),
        make_horizontal_line(50.0, 460.0, 702.0, 0.8),
        make_horizontal_line(50.0, 460.0, 612.0, 0.8),
    ];
    let spans = vec![
        sb("Exposure", 56.0, 708.0, 42.0, 8.5),
        sb("Cases", 220.0, 708.0, 26.0, 8.5),
        sb("Controls", 290.0, 708.0, 38.0, 8.5),
        sb("OR", 380.0, 708.0, 16.0, 8.5),
        s("Low", 56.0, 688.0, 18.0, 8.5),
        s("40", 224.0, 688.0, 12.0, 8.5),
        s("37", 296.0, 688.0, 12.0, 8.5),
        s("1.45", 376.0, 688.0, 20.0, 8.5),
        s("Medium", 56.0, 678.0, 34.0, 8.5),
        s("29", 224.0, 678.0, 12.0, 8.5),
        s("43", 296.0, 678.0, 12.0, 8.5),
        s("0.79", 376.0, 678.0, 20.0, 8.5),
        s("p-value of test for linear", 56.0, 668.0, 104.0, 8.5),
        s("0.23", 376.0, 668.0, 20.0, 8.5),
        s("trend (with ref cat)", 74.0, 658.0, 78.0, 8.5),
        s("Intensity of exposure", 56.0, 648.0, 92.0, 8.5),
        s("High", 56.0, 638.0, 22.0, 8.5),
        s("15", 224.0, 638.0, 12.0, 8.5),
        s("14", 296.0, 638.0, 12.0, 8.5),
        s("0.91", 376.0, 638.0, 20.0, 8.5),
    ];
    let page = make_page(spans, lines, Vec::new());
    let doc = analyze_document(&make_raw_document(vec![page]), &LayoutConfig::default());
    let tables = extract_tables(&doc.pages[0].nodes);
    assert_eq!(tables.len(), 1);
    assert_eq!((tables[0].row_count(), tables[0].col_count()), (6, 4));
    assert!(tables[0].cell_at(3, 0).unwrap().text().contains("trend"));
    assert_eq!(
        tables[0].cell_at(4, 0).unwrap().text(),
        "Intensity of exposure"
    );
}

#[test]
fn bimodal_numeric_table_with_section_gaps_is_not_over_merged() {
    let lines = vec![
        make_horizontal_line(50.0, 420.0, 720.0, 0.8),
        make_horizontal_line(50.0, 420.0, 702.0, 0.8),
        make_horizontal_line(50.0, 420.0, 580.0, 0.8),
    ];
    let mut spans = vec![
        sb("Metric", 56.0, 708.0, 36.0, 9.0),
        sb("2022", 180.0, 708.0, 24.0, 9.0),
        sb("2023", 260.0, 708.0, 24.0, 9.0),
        sb("2024", 340.0, 708.0, 24.0, 9.0),
    ];
    let rows = [
        (688.0, "Revenue", "100.0", "120.0", "145.0"),
        (676.0, "Cost", "60.0", "70.0", "82.0"),
        (664.0, "Gross", "40.0", "50.0", "63.0"),
        (640.0, "OpEx", "18.0", "20.0", "23.0"),
        (628.0, "EBIT", "22.0", "30.0", "40.0"),
        (604.0, "Net", "17.0", "24.0", "32.0"),
        (592.0, "EPS", "1.70", "2.40", "3.20"),
    ];
    for (y, label, a, b, c) in rows {
        spans.push(s(label, 56.0, y, 42.0, 9.0));
        spans.push(s(a, 180.0, y, 28.0, 9.0));
        spans.push(s(b, 260.0, y, 28.0, 9.0));
        spans.push(s(c, 340.0, y, 28.0, 9.0));
    }
    let page = make_page(spans, lines, Vec::new());
    let doc = analyze_document(&make_raw_document(vec![page]), &LayoutConfig::default());
    let tables = extract_tables(&doc.pages[0].nodes);
    assert_eq!(tables.len(), 1);
    assert_eq!((tables[0].row_count(), tables[0].col_count()), (8, 4));
}
