mod support;

use opendataloader_rs::{
    layout::analyze_document,
    model::{LayoutConfig, LayoutNode, Table, TextSpan},
};
use support::mock_page::{
    make_horizontal_line, make_raw_document, make_raw_page, make_raw_span, make_vertical_line,
};

fn span(text: &str, left: f32, y: f32, width: f32, size: f32) -> TextSpan {
    make_raw_span(text, left, y - 2.0, left + width, y + size, size, y)
}

fn bold_span(text: &str, left: f32, y: f32, width: f32, size: f32) -> TextSpan {
    let mut s = span(text, left, y, width, size);
    s.font_name = "Helvetica-Bold".to_string();
    s.font_weight = Some(700);
    s
}

fn extract_tables_with_size(
    width: f32,
    height: f32,
    texts: Vec<TextSpan>,
    lines: Vec<opendataloader_rs::model::VectorLine>,
) -> Vec<Table> {
    let mut page = make_raw_page(0, width, height, texts);
    page.lines = lines;
    let doc = analyze_document(&make_raw_document(vec![page]), &LayoutConfig::default());
    doc.pages[0]
        .nodes
        .iter()
        .filter_map(|n| match n {
            LayoutNode::Table(t) => Some(t.clone()),
            _ => None,
        })
        .collect()
}

fn extract_tables(
    texts: Vec<TextSpan>,
    lines: Vec<opendataloader_rs::model::VectorLine>,
) -> Vec<Table> {
    extract_tables_with_size(595.0, 842.0, texts, lines)
}

#[test]
fn coarse_bordered_grid_subdivides_columns_and_rows_preserving_group_header() {
    let lines = vec![
        make_horizontal_line(50.0, 450.0, 700.0, 0.8),
        make_horizontal_line(50.0, 450.0, 665.0, 0.8),
        make_horizontal_line(50.0, 450.0, 610.0, 0.8),
        make_vertical_line(50.0, 610.0, 700.0, 0.8),
        make_vertical_line(150.0, 610.0, 700.0, 0.8),
        make_vertical_line(450.0, 610.0, 700.0, 0.8),
    ];
    let texts = vec![
        span("Method", 60.0, 680.0, 40.0, 9.0),
        span("Metrics", 275.0, 688.0, 45.0, 9.0),
        span("P", 180.0, 672.0, 12.0, 9.0),
        span("R", 260.0, 672.0, 12.0, 9.0),
        span("F1", 340.0, 672.0, 15.0, 9.0),
        span("Base", 60.0, 648.0, 30.0, 9.0),
        span("0.81", 175.0, 648.0, 22.0, 9.0),
        span("0.79", 255.0, 648.0, 22.0, 9.0),
        span("0.80", 335.0, 648.0, 22.0, 9.0),
        span("Ours", 60.0, 632.0, 30.0, 9.0),
        span("0.91", 175.0, 632.0, 22.0, 9.0),
        span("0.90", 255.0, 632.0, 22.0, 9.0),
        span("0.90", 335.0, 632.0, 22.0, 9.0),
        span("Oracle", 60.0, 616.0, 34.0, 9.0),
        span("0.95", 175.0, 616.0, 22.0, 9.0),
        span("0.94", 255.0, 616.0, 22.0, 9.0),
        span("0.95", 335.0, 616.0, 22.0, 9.0),
    ];
    let tables = extract_tables(texts, lines);
    assert_eq!(tables.len(), 1);
    assert_eq!(tables[0].col_count(), 4);
    assert_eq!(tables[0].row_count(), 4);
}

#[test]
fn coarse_grid_does_not_split_math_equations_or_parenthetical_notes() {
    let lines = vec![
        make_horizontal_line(50.0, 420.0, 700.0, 0.8),
        make_horizontal_line(50.0, 420.0, 680.0, 0.8),
        make_horizontal_line(50.0, 420.0, 655.0, 0.8),
        make_horizontal_line(50.0, 420.0, 630.0, 0.8),
        make_vertical_line(50.0, 630.0, 700.0, 0.8),
        make_vertical_line(110.0, 630.0, 700.0, 0.8),
        make_vertical_line(420.0, 630.0, 700.0, 0.8),
    ];
    let texts = vec![
        span("p", 70.0, 686.0, 8.0, 9.0),
        span("Fit equation", 200.0, 686.0, 60.0, 9.0),
        span("1.6", 65.0, 663.0, 18.0, 9.0),
        span("fNL", 130.0, 663.0, 20.0, 9.0),
        span("=", 160.0, 663.0, 8.0, 9.0),
        span("17", 178.0, 663.0, 14.0, 9.0),
        span("(chi2", 205.0, 663.0, 26.0, 9.0),
        span("=", 240.0, 663.0, 8.0, 9.0),
        span("11)", 258.0, 663.0, 16.0, 9.0),
        span("1.0", 65.0, 638.0, 18.0, 9.0),
        span("fNL", 130.0, 638.0, 20.0, 9.0),
        span("=", 160.0, 638.0, 8.0, 9.0),
        span("12", 178.0, 638.0, 14.0, 9.0),
        span("(chi2", 205.0, 638.0, 26.0, 9.0),
        span("=", 240.0, 638.0, 8.0, 9.0),
        span("10)", 258.0, 638.0, 16.0, 9.0),
    ];
    let tables = extract_tables(texts, lines);
    assert_eq!(tables.len(), 1);
    assert_eq!(tables[0].col_count(), 2);
}

#[test]
fn coarse_two_row_numeric_slot_splits_even_when_header_has_two_lines() {
    let lines = vec![
        make_horizontal_line(50.0, 350.0, 700.0, 0.8),
        make_horizontal_line(50.0, 350.0, 666.0, 0.8),
        make_horizontal_line(50.0, 350.0, 626.0, 0.8),
        make_vertical_line(50.0, 626.0, 700.0, 0.8),
        make_vertical_line(140.0, 626.0, 700.0, 0.8),
        make_vertical_line(350.0, 626.0, 700.0, 0.8),
    ];
    let texts = vec![
        span("Case", 65.0, 682.0, 24.0, 9.0),
        span("Metric", 160.0, 687.0, 32.0, 9.0),
        span("D", 170.0, 673.0, 10.0, 9.0),
        span("Metric", 230.0, 687.0, 32.0, 9.0),
        span("S", 240.0, 673.0, 10.0, 9.0),
        span("Metric", 295.0, 687.0, 32.0, 9.0),
        span("I", 305.0, 673.0, 10.0, 9.0),
        span("Hired Y", 60.0, 650.0, 42.0, 9.0),
        span("8", 170.0, 650.0, 10.0, 9.0),
        span("1", 240.0, 650.0, 10.0, 9.0),
        span("0", 305.0, 650.0, 10.0, 9.0),
        span("Hired N", 60.0, 634.0, 42.0, 9.0),
        span("1", 170.0, 634.0, 10.0, 9.0),
        span("4", 240.0, 634.0, 10.0, 9.0),
        span("6", 305.0, 634.0, 10.0, 9.0),
    ];
    let tables = extract_tables(texts, lines);
    assert_eq!(tables.len(), 1);
    assert_eq!(tables[0].col_count(), 4);
    assert_eq!(tables[0].row_count(), 3);
}

#[test]
fn adjacent_ruled_tables_separated_by_prose_do_not_merge_while_text_table_stays_intact() {
    let lines = vec![
        make_horizontal_line(60.0, 260.0, 740.0, 0.8),
        make_horizontal_line(60.0, 260.0, 720.0, 0.8),
        make_horizontal_line(60.0, 260.0, 685.0, 0.8),
        make_horizontal_line(60.0, 260.0, 620.0, 0.8),
        make_horizontal_line(60.0, 260.0, 600.0, 0.8),
        make_horizontal_line(60.0, 260.0, 555.0, 0.8),
    ];
    let texts = vec![
        span("Model", 65.0, 726.0, 32.0, 9.0),
        span("Acc", 150.0, 726.0, 20.0, 9.0),
        span("Loss", 215.0, 726.0, 24.0, 9.0),
        span("NetA", 65.0, 706.0, 26.0, 9.0),
        span("91.2", 150.0, 706.0, 22.0, 9.0),
        span("0.18", 215.0, 706.0, 22.0, 9.0),
        span("NetB", 65.0, 691.0, 26.0, 9.0),
        span("93.4", 150.0, 691.0, 22.0, 9.0),
        span("0.14", 215.0, 691.0, 22.0, 9.0),
        span(
            "See little industry class choose.",
            60.0,
            660.0,
            138.0,
            10.0,
        ),
        span("Draw fear", 208.0, 660.0, 48.0, 10.0),
        span("thus training within.", 60.0, 646.0, 95.0, 10.0),
        span("Feature", 65.0, 606.0, 36.0, 9.0),
        span("Env", 135.0, 606.0, 22.0, 9.0),
        span("Ours", 205.0, 606.0, 26.0, 9.0),
        span("Generator", 65.0, 586.0, 46.0, 9.0),
        span("Open system", 130.0, 586.0, 54.0, 9.0),
        span("Self adjoint", 200.0, 586.0, 52.0, 9.0),
        span("Unitarity", 65.0, 571.0, 40.0, 9.0),
        span("No reduced", 130.0, 571.0, 50.0, 9.0),
        span("Yes exact", 200.0, 571.0, 44.0, 9.0),
    ];
    let tables = extract_tables(texts, lines);
    assert_eq!(tables.len(), 2);
    assert_eq!((tables[0].row_count(), tables[0].col_count()), (3, 3));
    assert_eq!((tables[1].row_count(), tables[1].col_count()), (3, 3));
}

#[test]
fn single_hrule_crossed_by_vertical_rule_recovers_and_subdivides_columns() {
    let lines = vec![
        make_horizontal_line(60.0, 290.0, 680.0, 0.8),
        make_vertical_line(225.0, 682.0, 702.0, 0.8),
        make_vertical_line(225.0, 620.0, 678.0, 0.8),
    ];
    let texts = vec![
        span("Method", 66.0, 688.0, 34.0, 9.0),
        span("Speed", 160.0, 688.0, 30.0, 9.0),
        span("Time", 242.0, 688.0, 24.0, 9.0),
        span("3DGS", 66.0, 666.0, 26.0, 9.0),
        span("1.00x", 162.0, 666.0, 26.0, 9.0),
        span("1.00x", 242.0, 666.0, 26.0, 9.0),
        span("Shader", 66.0, 650.0, 34.0, 9.0),
        span("0.17x", 162.0, 650.0, 26.0, 9.0),
        span("11.05x", 242.0, 650.0, 30.0, 9.0),
        span("3iGS", 66.0, 634.0, 24.0, 9.0),
        span("0.44x", 162.0, 634.0, 26.0, 9.0),
        span("2.07x", 242.0, 634.0, 26.0, 9.0),
    ];
    let tables = extract_tables(texts, lines);
    assert_eq!(tables.len(), 1);
    assert_eq!((tables[0].row_count(), tables[0].col_count()), (4, 3));
}

#[test]
fn pure_vertical_detector_does_not_merge_two_column_ruled_table_headers() {
    let lines = vec![
        make_horizontal_line(55.0, 285.0, 750.0, 0.8),
        make_horizontal_line(55.0, 285.0, 705.0, 0.8),
        make_horizontal_line(55.0, 285.0, 645.0, 0.8),
        make_vertical_line(110.0, 708.0, 748.0, 0.8),
        make_vertical_line(110.0, 648.0, 702.0, 0.8),
        make_horizontal_line(315.0, 545.0, 750.0, 0.8),
        make_horizontal_line(315.0, 545.0, 705.0, 0.8),
        make_horizontal_line(315.0, 545.0, 645.0, 0.8),
        make_vertical_line(385.0, 708.0, 748.0, 0.8),
        make_vertical_line(385.0, 648.0, 702.0, 0.8),
    ];
    let texts = vec![
        span("Editing", 180.0, 736.0, 36.0, 9.0),
        span("Method", 65.0, 725.0, 34.0, 9.0),
        span("Qual", 130.0, 714.0, 24.0, 9.0),
        span("Adh", 185.0, 714.0, 22.0, 9.0),
        span("All", 240.0, 714.0, 18.0, 9.0),
        span("GPT4", 65.0, 688.0, 26.0, 9.0),
        span("3.18", 130.0, 688.0, 22.0, 9.0),
        span("3.45", 185.0, 688.0, 22.0, 9.0),
        span("3.50", 240.0, 688.0, 22.0, 9.0),
        span("Ours", 65.0, 668.0, 26.0, 9.0),
        span("3.71", 130.0, 668.0, 22.0, 9.0),
        span("3.49", 185.0, 668.0, 22.0, 9.0),
        span("3.60", 240.0, 668.0, 22.0, 9.0),
        span("FG-OVD", 445.0, 736.0, 40.0, 9.0),
        span("Model", 325.0, 725.0, 30.0, 9.0),
        span("Hard", 400.0, 714.0, 24.0, 9.0),
        span("Med", 455.0, 714.0, 22.0, 9.0),
        span("Easy", 505.0, 714.0, 24.0, 9.0),
        span("CLIP", 325.0, 688.0, 24.0, 9.0),
        span("15.4", 400.0, 688.0, 22.0, 9.0),
        span("25.3", 455.0, 688.0, 22.0, 9.0),
        span("38.8", 505.0, 688.0, 22.0, 9.0),
        span("EVA", 325.0, 668.0, 24.0, 9.0),
        span("18.3", 400.0, 668.0, 22.0, 9.0),
        span("38.4", 455.0, 668.0, 22.0, 9.0),
        span("62.7", 505.0, 668.0, 22.0, 9.0),
    ];
    let tables = extract_tables(texts, lines);
    assert_eq!(tables.len(), 2);
    assert_eq!(tables[0].col_count(), 4);
    assert_eq!(tables[1].col_count(), 4);
    assert_eq!(tables[0].row_count(), 4);
    assert_eq!(tables[1].row_count(), 4);
}

#[test]
fn superscript_ghost_line_merges_and_centered_multirow_header_collapses() {
    let lines = vec![
        make_horizontal_line(60.0, 360.0, 740.0, 0.8),
        make_horizontal_line(160.0, 355.0, 718.0, 0.5),
        make_horizontal_line(60.0, 360.0, 696.0, 0.8),
        make_horizontal_line(60.0, 360.0, 648.0, 0.8),
    ];
    let texts = vec![
        span("Benchmark", 230.0, 724.0, 56.0, 9.5),
        span("Model", 72.0, 713.0, 32.0, 9.5),
        span("Acc", 180.0, 702.0, 22.0, 9.5),
        span("Err", 290.0, 702.0, 20.0, 9.5),
        span("Base", 72.0, 678.0, 26.0, 9.5),
        span("0.91", 180.0, 678.0, 22.0, 9.5),
        span("10", 290.0, 678.0, 12.0, 9.5),
        span("-2", 302.0, 683.0, 8.0, 6.5),
        span("Ours", 72.0, 658.0, 26.0, 9.5),
        span("0.95", 180.0, 658.0, 22.0, 9.5),
        span("10", 290.0, 658.0, 12.0, 9.5),
        span("-3", 302.0, 663.0, 8.0, 6.5),
    ];
    let tables = extract_tables(texts, lines);
    assert_eq!(tables.len(), 1);
    let t = &tables[0];
    assert_eq!((t.row_count(), t.col_count()), (4, 3));
    assert_eq!(t.cell_at(0, 0).unwrap().row_span, 2);
    assert_eq!(t.cell_at(0, 1).unwrap().col_span, 2);
}

#[test]
fn grouped_body_centered_multirow_labels_recover_rowspans() {
    let lines = vec![
        make_horizontal_line(60.0, 380.0, 740.0, 0.8),
        make_horizontal_line(60.0, 380.0, 720.0, 0.8),
        make_horizontal_line(60.0, 380.0, 660.0, 0.8),
    ];
    let texts = vec![
        span("Group", 70.0, 726.0, 32.0, 9.5),
        span("Batch", 160.0, 726.0, 30.0, 9.5),
        span("Adam", 240.0, 726.0, 28.0, 9.5),
        span("Ours", 320.0, 726.0, 26.0, 9.5),
        span("Small", 70.0, 704.0, 28.0, 9.5),
        span("24", 165.0, 704.0, 14.0, 9.5),
        span("20.8", 240.0, 704.0, 22.0, 9.5),
        span("20.6", 320.0, 704.0, 22.0, 9.5),
        span("2", 165.0, 688.0, 10.0, 9.5),
        span("12.6", 240.0, 688.0, 22.0, 9.5),
        span("12.4", 320.0, 688.0, 22.0, 9.5),
        span("XL", 70.0, 680.0, 16.0, 9.5),
        span("4", 165.0, 672.0, 10.0, 9.5),
        span("12.5", 240.0, 672.0, 22.0, 9.5),
        span("12.2", 320.0, 672.0, 22.0, 9.5),
    ];
    let tables = extract_tables(texts, lines);
    assert_eq!(tables.len(), 1);
    let t = &tables[0];
    assert_eq!((t.row_count(), t.col_count()), (4, 4));
    assert_eq!(t.cell_at(2, 0).unwrap().row_span, 2);
}

#[test]
fn coarse_grid_does_not_split_spaced_cjk_decimals_or_cjk_prose_lines() {
    let lines = vec![
        make_horizontal_line(50.0, 320.0, 700.0, 0.8),
        make_horizontal_line(50.0, 320.0, 680.0, 0.8),
        make_horizontal_line(50.0, 320.0, 660.0, 0.8),
        make_horizontal_line(50.0, 320.0, 640.0, 0.8),
        make_horizontal_line(50.0, 320.0, 620.0, 0.8),
        make_vertical_line(50.0, 620.0, 700.0, 0.8),
        make_vertical_line(170.0, 620.0, 700.0, 0.8),
        make_vertical_line(320.0, 620.0, 700.0, 0.8),
    ];
    let texts = vec![
        span("等级", 90.0, 686.0, 24.0, 10.0),
        span("一 般", 205.0, 686.0, 28.0, 10.0),
        span("地 区", 248.0, 686.0, 28.0, 10.0),
        span("高级熟练工", 70.0, 666.0, 52.0, 10.0),
        span("10.", 215.0, 666.0, 16.0, 10.0),
        span("26", 248.0, 666.0, 14.0, 10.0),
        span("熟练工", 80.0, 646.0, 32.0, 10.0),
        span("7.", 220.0, 646.0, 11.0, 10.0),
        span("61", 248.0, 646.0, 14.0, 10.0),
        span("普工", 85.0, 626.0, 22.0, 10.0),
        span("4.", 220.0, 626.0, 11.0, 10.0),
        span("90", 248.0, 626.0, 14.0, 10.0),
    ];
    let tables = extract_tables(texts, lines);
    assert_eq!(tables.len(), 1);
    assert_eq!(tables[0].col_count(), 2);
}

#[test]
fn newspaper_masthead_rule_and_column_dividers_are_not_detected_as_table() {
    let lines = vec![
        make_horizontal_line(40.0, 550.0, 760.0, 0.8),
        make_vertical_line(295.0, 480.0, 780.0, 0.8),
    ];
    let texts = vec![
        span("第4版 2010年12月21日", 50.0, 766.0, 120.0, 10.0),
        span("时事新闻", 340.0, 766.0, 50.0, 10.0),
        span(
            "近日，有关部门联合下发通知，要求各地深入开展活动。",
            48.0,
            735.0,
            235.0,
            10.0,
        ),
        span(
            "记者采访了解到，多地已经启动配套保障机制，进展顺利。",
            305.0,
            735.0,
            235.0,
            10.0,
        ),
        span(
            "通知指出，要围绕加快发展现代农业和农村公共服务体系。",
            48.0,
            715.0,
            235.0,
            10.0,
        ),
        span(
            "相关负责人表示，下一阶段将继续完善长效服务机制。",
            305.0,
            715.0,
            235.0,
            10.0,
        ),
        span(
            "同时，各地要结合实际开展多种形式的主题宣传教育活动。",
            48.0,
            695.0,
            235.0,
            10.0,
        ),
        span(
            "群众对此次惠民举措普遍给予积极评价，参与度明显提升。",
            305.0,
            695.0,
            235.0,
            10.0,
        ),
    ];
    let tables = extract_tables(texts, lines);
    assert!(
        tables.is_empty(),
        "newspaper columns should not be detected as table"
    );
}

#[test]
fn broadsheet_newspaper_horizontal_rules_are_not_detected_as_table() {
    let lines = vec![
        make_horizontal_line(10.0, 980.0, 1380.0, 0.8),
        make_horizontal_line(10.0, 980.0, 1340.0, 0.8),
        make_horizontal_line(20.0, 960.0, 620.0, 0.8),
        make_horizontal_line(20.0, 960.0, 220.0, 0.8),
    ];
    let texts = vec![
        span("第4版 2010年12月21日", 20.0, 1355.0, 140.0, 10.0),
        span("时事新闻", 420.0, 1355.0, 60.0, 14.0),
        span(
            "本报讯近日，有关部门联合下发通知，要求各地深入开展活动。",
            20.0,
            1280.0,
            135.0,
            9.0,
        ),
        span(
            "产品、法律法规和法律服务、科学知识和实用技术送下乡。",
            180.0,
            1280.0,
            135.0,
            9.0,
        ),
        span(
            "体系，加大农村乡土人才培养力度，促进文化科技常下乡。",
            340.0,
            1280.0,
            135.0,
            9.0,
        ),
        span(
            "记者走进社区，处处感受着互帮互助的和谐氛围与温暖。",
            500.0,
            1280.0,
            135.0,
            9.0,
        ),
        span(
            "通知指出，要围绕加快发展现代农业、建设农村公共服务。",
            20.0,
            1260.0,
            135.0,
            9.0,
        ),
        span(
            "建设完善各类公共服务设施，提高农民群众的思想素质。",
            180.0,
            1260.0,
            135.0,
            9.0,
        ),
        span(
            "通知要求，各地各有关部门要高度重视下乡工作和落实。",
            340.0,
            1260.0,
            135.0,
            9.0,
        ),
        span(
            "为将文明建设推向城市的每一个角落，全市广泛开展活动。",
            500.0,
            1260.0,
            135.0,
            9.0,
        ),
        span(
            "通知强调，要把集中开展形势政策宣传教育作为重要任务。",
            20.0,
            1240.0,
            135.0,
            9.0,
        ),
        span(
            "把实现常态化机制化作为重要依托，健全城市支援机制。",
            180.0,
            1240.0,
            135.0,
            9.0,
        ),
        span(
            "确保全年工作有计划、分阶段持续开展，丰富农村生活。",
            340.0,
            1240.0,
            135.0,
            9.0,
        ),
        span(
            "如今，这种城市精神已经融入市民生活，扎根人民群众。",
            500.0,
            1240.0,
            135.0,
            9.0,
        ),
        span(
            "会议期间，各地代表围绕推进基层民主管理交流经验。",
            20.0,
            560.0,
            135.0,
            9.0,
        ),
        span(
            "丰富多彩的文化和精神文明创建活动像磁石一样吸引群众。",
            180.0,
            560.0,
            135.0,
            9.0,
        ),
        span(
            "近年来，农村基础设施建设获得重大进展，民生持续改善。",
            340.0,
            560.0,
            135.0,
            9.0,
        ),
        span(
            "回顾五年来的农业农村发展，取得的成绩来之不易，令人鼓舞。",
            500.0,
            560.0,
            135.0,
            9.0,
        ),
    ];
    let tables = extract_tables_with_size(991.0, 1418.0, texts, lines);
    assert!(
        tables.is_empty(),
        "broadsheet newspaper horizontal rules should not form a table"
    );
}

#[test]
fn ruled_table_compact_numeric_columns_do_not_merge_into_colspan() {
    let lines = vec![
        make_horizontal_line(317.0, 541.0, 604.0, 0.8),
        make_horizontal_line(317.0, 541.0, 581.0, 0.8),
        make_horizontal_line(317.0, 541.0, 484.0, 0.8),
        make_horizontal_line(317.0, 541.0, 461.0, 0.8),
    ];
    let texts = vec![
        span("Target", 322.2, 590.0, 26.7, 9.0),
        span("Model", 351.2, 590.0, 26.1, 9.0),
        span("0%", 458.2, 590.0, 10.6, 9.0),
        span("100%", 483.4, 590.0, 20.0, 9.0),
        span("Ratio", 513.3, 590.0, 22.6, 9.0),
        span("Deepseek-VL2-Small", 322.2, 567.0, 77.8, 9.0),
        span("42.7%", 453.1, 567.0, 20.7, 9.0),
        span("64.6%", 483.0, 567.0, 20.8, 9.0),
        span("2.6%", 516.4, 567.0, 16.4, 9.0),
        span("Deepseek-VL2", 322.2, 548.0, 53.9, 9.0),
        span("23.6%", 453.1, 548.0, 20.7, 9.0),
        span("64.0%", 483.0, 548.0, 20.8, 9.0),
        span("2.5%", 516.4, 548.0, 16.4, 9.0),
        span("Kimi-VL-A3B-Instruct", 322.2, 530.0, 83.0, 9.0),
        span("9.9%", 455.3, 530.0, 16.4, 9.0),
        span("64.3%", 483.0, 530.0, 20.8, 9.0),
        span("2.3%", 516.4, 530.0, 16.4, 9.0),
        span("Kimi-VL-Thinking", 322.2, 511.0, 87.9, 9.0),
        span("(T)", 412.4, 511.0, 11.0, 9.0),
        span("16.8%", 453.1, 511.0, 20.7, 9.0),
        span("54.0%", 483.0, 511.0, 20.8, 9.0),
        span("2.3%", 516.4, 511.0, 16.4, 9.0),
        span("Average", 322.2, 470.0, 29.0, 9.0),
        span("20.8%", 453.4, 470.0, 20.1, 9.0),
        span("60.9%", 483.3, 470.0, 20.2, 9.0),
        span("2.4%", 516.6, 470.0, 16.0, 9.0),
    ];
    let tables = extract_tables(texts, lines);
    assert_eq!(tables.len(), 1);
    let table = &tables[0];
    assert_eq!(table.col_count(), 4);
    assert_eq!(table.row_count(), 6);
    assert!(
        table.cells.iter().all(|c| c.col_span == 1),
        "compact numeric columns should remain separate 1-col cells"
    );
    assert_eq!(table.cell_at(1, 1).unwrap().text(), "42.7%");
    assert_eq!(table.cell_at(1, 2).unwrap().text(), "64.6%");
    assert_eq!(table.cell_at(4, 1).unwrap().text(), "16.8%");
    assert_eq!(table.cell_at(4, 2).unwrap().text(), "54.0%");
}

#[test]
fn ruled_table_compact_subheaders_split_while_group_headers_keep_colspan() {
    let lines = vec![
        make_horizontal_line(317.6, 540.5, 600.0, 0.8),
        make_horizontal_line(322.1, 429.5, 577.0, 0.8),
        make_horizontal_line(438.7, 535.9, 577.0, 0.8),
        make_horizontal_line(317.6, 540.5, 554.0, 0.8),
        make_horizontal_line(317.6, 540.5, 530.0, 0.8),
    ];
    let texts = vec![
        span("VQA", 356.6, 586.0, 17.4, 8.8),
        span("tasks", 376.3, 586.0, 18.6, 8.8),
        span("Segmentation", 462.2, 586.0, 50.2, 8.8),
        span("test-VQA", 317.6, 563.0, 40.5, 8.8),
        span("In-House-VQA", 367.5, 563.0, 61.9, 8.8),
        span("test-Seg", 438.8, 563.0, 35.5, 8.8),
        span("In-House-Seg", 483.6, 563.0, 56.9, 8.8),
        span("3140", 329.2, 540.0, 17.3, 8.8),
        span("653", 391.9, 540.0, 13.1, 8.8),
        span("860", 450.0, 540.0, 13.0, 8.8),
        span("347", 505.5, 540.0, 13.1, 8.8),
    ];
    let tables = extract_tables(texts, lines);
    assert_eq!(tables.len(), 1);
    let table = &tables[0];
    assert_eq!(table.col_count(), 4);
    assert_eq!(table.row_count(), 3);
    assert_eq!(table.cell_at(0, 0).unwrap().col_span, 2);
    assert_eq!(table.cell_at(0, 2).unwrap().col_span, 2);
    assert_eq!(table.cell_at(1, 0).unwrap().text(), "test-VQA");
    assert_eq!(table.cell_at(1, 1).unwrap().text(), "In-House-VQA");
    assert_eq!(table.cell_at(1, 2).unwrap().text(), "test-Seg");
    assert_eq!(table.cell_at(1, 3).unwrap().text(), "In-House-Seg");
}

#[test]
fn ruled_table_preserves_long_left_label_and_assigns_grazing_header_right() {
    let lines = vec![
        make_horizontal_line(55.0, 290.0, 665.0, 0.8),
        make_horizontal_line(55.0, 290.0, 645.0, 0.8),
        make_horizontal_line(55.0, 290.0, 560.0, 0.8),
    ];
    let texts = vec![
        span("Research", 60.1, 651.0, 33.1, 9.0),
        span("Area", 95.5, 651.0, 17.2, 9.0),
        span("Count", 262.4, 651.0, 22.5, 9.0),
        span("Life", 60.1, 630.0, 18.0, 9.0),
        span("sciences", 80.5, 630.0, 30.0, 9.0),
        span("264", 268.0, 630.0, 16.9, 9.0),
        span("Computer", 60.1, 614.0, 36.9, 9.0),
        span("and", 99.4, 614.0, 13.9, 9.0),
        span("information", 115.7, 614.0, 43.8, 9.0),
        span("services", 161.9, 614.0, 28.8, 9.0),
        span("57", 275.4, 614.0, 9.5, 9.0),
        span("Geosciences,", 60.1, 598.0, 46.9, 9.0),
        span("atmospheric", 109.4, 598.0, 45.4, 9.0),
        span("sciences", 157.1, 598.0, 30.0, 9.0),
        span("&", 189.4, 598.0, 6.0, 9.0),
        span("ocean", 197.8, 598.0, 21.7, 9.0),
        span("sciences", 221.8, 598.0, 30.0, 9.0),
        span("33", 275.4, 598.0, 9.5, 9.0),
        span("Education", 60.1, 582.0, 40.0, 9.0),
        span("11", 275.4, 582.0, 9.5, 9.0),
    ];
    let tables = extract_tables(texts, lines);
    assert_eq!(tables.len(), 1);
    let table = &tables[0];
    assert_eq!(table.col_count(), 2);
    assert_eq!(table.cell_at(0, 1).unwrap().text(), "Count");
    assert_eq!(table.cell_at(3, 1).unwrap().text(), "33");
    assert!(
        table
            .cell_at(3, 0)
            .unwrap()
            .text()
            .ends_with("ocean sciences")
    );
}

#[test]
fn header_word_with_tiny_left_overhang_stays_in_its_own_column() {
    let lines = vec![
        make_horizontal_line(70.0, 292.0, 745.0, 0.8),
        make_horizontal_line(70.0, 292.0, 725.0, 0.8),
        make_horizontal_line(70.0, 292.0, 665.0, 0.8),
    ];
    let texts = vec![
        span("Model", 74.1, 732.0, 22.3, 8.7),
        span("Fine-tune", 138.8, 732.0, 34.1, 8.7),
        span("data", 175.0, 732.0, 15.2, 8.7),
        span("R@5", 204.0, 732.0, 16.9, 8.7),
        span("(up)", 223.0, 732.0, 11.0, 8.7),
        span("Neg@5", 248.0, 732.0, 28.0, 8.7),
        span("CLIP", 74.1, 710.0, 17.5, 8.7),
        span("CC12M-NegCap", 138.8, 710.0, 58.0, 8.7),
        span("58.5", 212.7, 710.0, 14.0, 8.7),
        span("57.8", 258.4, 710.0, 14.1, 8.7),
        span("NegCLIP", 74.1, 692.0, 32.0, 8.7),
        span("CC12M-NegFull", 138.8, 692.0, 57.3, 8.7),
        span("69.0", 212.7, 692.0, 14.0, 8.7),
        span("67.0", 258.4, 692.0, 14.1, 8.7),
        span("Tarsier", 74.1, 674.0, 24.9, 8.7),
        span("+", 101.1, 674.0, 4.8, 8.7),
        span("TARA", 108.1, 674.0, 22.0, 8.7),
        span("Ours", 138.8, 674.0, 17.3, 8.7),
        span("72.6", 211.9, 674.0, 15.6, 8.7),
        span("68.7", 257.7, 674.0, 15.5, 8.7),
    ];
    let tables = extract_tables(texts, lines);
    assert_eq!(tables.len(), 1);
    let table = &tables[0];
    assert_eq!(table.col_count(), 4);
    assert_eq!(table.cell_at(0, 1).unwrap().text(), "Fine-tune data");
    assert_eq!(table.cell_at(0, 2).unwrap().text(), "R@5 (up)");
    assert_eq!(table.cell_at(3, 0).unwrap().text(), "Tarsier + TARA");
    assert_eq!(table.cell_at(3, 1).unwrap().text(), "Ours");
}

#[test]
fn left_aligned_section_banner_does_not_split_ruled_table() {
    let lines = vec![
        make_horizontal_line(50.0, 320.0, 720.0, 0.8),
        make_horizontal_line(50.0, 320.0, 700.0, 0.6),
        make_horizontal_line(50.0, 320.0, 650.0, 0.6),
        make_horizontal_line(50.0, 320.0, 632.0, 0.6),
        make_horizontal_line(50.0, 320.0, 582.0, 0.8),
    ];
    let texts = vec![
        bold_span("Model", 56.0, 706.0, 34.0, 9.0),
        bold_span("Acc", 190.0, 706.0, 22.0, 9.0),
        bold_span("F1", 268.0, 706.0, 14.0, 9.0),
        span("BaseA", 56.0, 682.0, 30.0, 9.0),
        span("71.2", 188.0, 682.0, 20.0, 9.0),
        span("70.1", 264.0, 682.0, 20.0, 9.0),
        span("BaseB", 56.0, 662.0, 30.0, 9.0),
        span("73.5", 188.0, 662.0, 20.0, 9.0),
        span("72.4", 264.0, 662.0, 20.0, 9.0),
        span("Fine-tuned Variants", 56.0, 637.0, 92.0, 9.0),
        span("Ours-S", 56.0, 614.0, 34.0, 9.0),
        span("82.1", 188.0, 614.0, 20.0, 9.0),
        span("81.6", 264.0, 614.0, 20.0, 9.0),
        span("Ours-L", 56.0, 594.0, 34.0, 9.0),
        span("85.4", 188.0, 594.0, 20.0, 9.0),
        span("84.9", 264.0, 594.0, 20.0, 9.0),
    ];
    let tables = extract_tables(texts, lines);
    assert_eq!(tables.len(), 1);
    assert_eq!(tables[0].col_count(), 3);
    assert!(tables[0].row_count() >= 5);
}

#[test]
fn double_rule_header_picks_first_rule_and_splits_overpacked_rowspan_group() {
    let lines = vec![
        make_horizontal_line(40.0, 420.0, 720.0, 0.8),
        make_horizontal_line(40.0, 420.0, 700.5, 0.6),
        make_horizontal_line(40.0, 420.0, 699.0, 0.6),
        make_horizontal_line(40.0, 280.0, 680.0, 0.6),
        make_horizontal_line(40.0, 420.0, 620.5, 0.6),
        make_horizontal_line(40.0, 420.0, 619.0, 0.6),
        make_horizontal_line(40.0, 420.0, 600.0, 0.8),
        make_vertical_line(40.0, 600.0, 720.0, 0.8),
        make_vertical_line(85.0, 620.0, 700.0, 0.8),
        make_vertical_line(200.0, 620.0, 720.0, 0.8),
        make_vertical_line(280.0, 620.0, 720.0, 0.8),
        make_vertical_line(420.0, 600.0, 720.0, 0.8),
    ];
    let texts = vec![
        span("points", 100.0, 706.0, 30.0, 9.0),
        span("l-vectors", 220.0, 706.0, 40.0, 9.0),
        span("topological data", 315.0, 706.0, 70.0, 9.0),
        span("(1", 50.0, 686.0, 10.0, 8.5),
        span("0", 105.0, 686.0, 6.0, 8.5),
        span("0)", 165.0, 686.0, 10.0, 8.5),
        span("-5", 215.0, 686.0, 10.0, 8.5),
        span("0", 255.0, 686.0, 6.0, 8.5),
        span("R", 290.0, 686.0, 8.0, 8.5),
        span("10J14", 330.0, 686.0, 30.0, 8.5),
        span("(1", 50.0, 666.0, 10.0, 8.5),
        span("1", 105.0, 666.0, 6.0, 8.5),
        span("0)", 165.0, 666.0, 10.0, 8.5),
        span("1", 215.0, 666.0, 6.0, 8.5),
        span("0", 255.0, 666.0, 6.0, 8.5),
        span("c2", 290.0, 666.0, 10.0, 8.5),
        span("(110, 50)", 330.0, 666.0, 40.0, 8.5),
        span("(1", 50.0, 648.0, 10.0, 8.5),
        span("0", 105.0, 648.0, 6.0, 8.5),
        span("1)", 165.0, 648.0, 10.0, 8.5),
        span("0", 215.0, 648.0, 6.0, 8.5),
        span("1", 255.0, 648.0, 6.0, 8.5),
        span("c3", 290.0, 648.0, 10.0, 8.5),
        span("(-410)", 330.0, 648.0, 28.0, 8.5),
        span("(1", 50.0, 630.0, 10.0, 8.5),
        span("-2", 105.0, 630.0, 10.0, 8.5),
        span("-1)", 165.0, 630.0, 12.0, 8.5),
        span("1", 215.0, 630.0, 6.0, 8.5),
        span("-2", 255.0, 630.0, 10.0, 8.5),
        span("X", 290.0, 630.0, 8.0, 8.5),
        span("2160", 330.0, 630.0, 24.0, 8.5),
        span("Delta = 1 - 4z", 120.0, 606.0, 75.0, 8.5),
    ];
    let tables = extract_tables(texts, lines);
    assert_eq!(tables.len(), 1);
    let table = &tables[0];
    assert!(table.rows[0].is_header_row);
    assert!(!table.rows[1].is_header_row);
    assert_eq!(table.row_count(), 6);
    assert_eq!(table.col_count(), 7);
    assert_eq!(table.cell_at(1, 5).unwrap().text(), "R");
    assert_eq!(table.cell_at(4, 6).unwrap().text(), "2160");
}

#[test]
fn shared_cmidrule_splits_side_by_side_header_groups() {
    let lines = vec![
        make_horizontal_line(50.0, 410.0, 720.0, 0.8),
        make_horizontal_line(145.0, 405.0, 700.0, 0.5),
        make_horizontal_line(50.0, 410.0, 680.0, 0.6),
        make_horizontal_line(50.0, 410.0, 630.0, 0.8),
    ];
    let texts = vec![
        span("Models", 56.0, 696.0, 36.0, 9.0),
        span("Mean", 175.0, 706.0, 26.0, 9.0),
        span("Max", 265.0, 706.0, 20.0, 9.0),
        span("Last", 355.0, 706.0, 22.0, 9.0),
        span("RL", 154.0, 686.0, 14.0, 9.0),
        span("tau", 204.0, 686.0, 16.0, 9.0),
        span("RL", 244.0, 686.0, 14.0, 9.0),
        span("tau", 294.0, 686.0, 16.0, 9.0),
        span("RL", 334.0, 686.0, 14.0, 9.0),
        span("tau", 384.0, 686.0, 16.0, 9.0),
        span("LLaMA3.1", 56.0, 662.0, 46.0, 9.0),
        span("56.1", 152.0, 662.0, 20.0, 9.0),
        span("3.53", 202.0, 662.0, 20.0, 9.0),
        span("55.8", 242.0, 662.0, 20.0, 9.0),
        span("3.52", 292.0, 662.0, 20.0, 9.0),
        span("54.0", 332.0, 662.0, 20.0, 9.0),
        span("3.47", 382.0, 662.0, 20.0, 9.0),
        span("Qwen3", 56.0, 642.0, 34.0, 9.0),
        span("56.0", 152.0, 642.0, 20.0, 9.0),
        span("2.77", 202.0, 642.0, 20.0, 9.0),
        span("55.5", 242.0, 642.0, 20.0, 9.0),
        span("2.76", 292.0, 642.0, 20.0, 9.0),
        span("55.4", 332.0, 642.0, 20.0, 9.0),
        span("2.77", 382.0, 642.0, 20.0, 9.0),
    ];
    let tables = extract_tables(texts, lines);
    assert_eq!(tables.len(), 1);
    let table = &tables[0];
    assert_eq!(table.col_count(), 7);
    assert_eq!(table.cell_at(0, 1).unwrap().col_span, 2);
    assert_eq!(table.cell_at(0, 3).unwrap().col_span, 2);
    assert_eq!(table.cell_at(0, 5).unwrap().col_span, 2);
}

#[test]
fn two_column_page_same_y_rules_do_not_merge_horizontally() {
    let lines = vec![
        make_horizontal_line(45.0, 275.0, 720.0, 0.8),
        make_horizontal_line(45.0, 275.0, 700.0, 0.5),
        make_horizontal_line(45.0, 275.0, 650.0, 0.8),
        make_horizontal_line(315.0, 545.0, 720.0, 0.8),
        make_horizontal_line(315.0, 545.0, 700.0, 0.5),
        make_horizontal_line(315.0, 545.0, 650.0, 0.8),
    ];
    let texts = vec![
        span("Left", 52.0, 706.0, 24.0, 9.0),
        span("Score", 195.0, 706.0, 28.0, 9.0),
        span("A1", 52.0, 682.0, 16.0, 9.0),
        span("0.91", 195.0, 682.0, 22.0, 9.0),
        span("A2", 52.0, 662.0, 16.0, 9.0),
        span("0.94", 195.0, 662.0, 22.0, 9.0),
        span("Right", 322.0, 706.0, 28.0, 9.0),
        span("Loss", 470.0, 706.0, 24.0, 9.0),
        span("B1", 322.0, 682.0, 16.0, 9.0),
        span("0.12", 470.0, 682.0, 22.0, 9.0),
        span("B2", 322.0, 662.0, 16.0, 9.0),
        span("0.09", 470.0, 662.0, 22.0, 9.0),
    ];
    let tables = extract_tables(texts, lines);
    assert_eq!(tables.len(), 2);
    assert!(
        tables
            .iter()
            .all(|t| t.col_count() == 2 && t.row_count() == 3)
    );
}

#[test]
fn open_top_left_corner_grid_recovers_bordered_table() {
    let lines = vec![
        make_horizontal_line(140.0, 320.0, 720.0, 0.8),
        make_horizontal_line(60.0, 320.0, 700.0, 0.8),
        make_horizontal_line(60.0, 320.0, 680.0, 0.8),
        make_horizontal_line(60.0, 320.0, 660.0, 0.8),
        make_vertical_line(60.0, 660.0, 700.0, 0.8),
        make_vertical_line(140.0, 660.0, 720.0, 0.8),
        make_vertical_line(230.0, 660.0, 720.0, 0.8),
        make_vertical_line(320.0, 660.0, 720.0, 0.8),
    ];
    let texts = vec![
        span("Col1", 170.0, 706.0, 24.0, 9.0),
        span("Col2", 260.0, 706.0, 24.0, 9.0),
        span("Row1", 80.0, 686.0, 26.0, 9.0),
        span("1.2", 175.0, 686.0, 16.0, 9.0),
        span("3.4", 265.0, 686.0, 16.0, 9.0),
        span("Row2", 80.0, 666.0, 26.0, 9.0),
        span("5.6", 175.0, 666.0, 16.0, 9.0),
        span("7.8", 265.0, 666.0, 16.0, 9.0),
    ];
    let tables = extract_tables(texts, lines);
    assert_eq!(tables.len(), 1);
    assert_eq!(tables[0].row_count(), 3);
    assert_eq!(tables[0].col_count(), 3);
}

#[test]
fn compact_numeric_gutters_split_while_paren_and_slash_stay_intact() {
    let lines = vec![
        make_horizontal_line(40.0, 270.0, 740.0, 0.8),
        make_horizontal_line(40.0, 270.0, 720.0, 0.5),
        make_horizontal_line(40.0, 270.0, 650.0, 0.8),
        make_horizontal_line(310.0, 540.0, 740.0, 0.8),
        make_horizontal_line(310.0, 540.0, 720.0, 0.5),
        make_horizontal_line(310.0, 540.0, 650.0, 0.8),
    ];
    let texts = vec![
        span("Obj", 45.0, 726.0, 18.0, 9.5),
        span("A", 112.0, 726.0, 8.0, 9.5),
        span("B", 136.0, 726.0, 8.0, 9.5),
        span("C", 160.0, 726.0, 8.0, 9.5),
        span("VLD (NLL)", 45.0, 704.0, 56.0, 9.5),
        span("0.82", 106.0, 704.0, 18.0, 9.5),
        span("0.70", 129.0, 704.0, 18.0, 9.5),
        span("0.61", 152.0, 704.0, 18.0, 9.5),
        span("VLD (MSE)", 45.0, 686.0, 56.0, 9.5),
        span("0.71", 106.0, 686.0, 18.0, 9.5),
        span("0.67", 129.0, 686.0, 18.0, 9.5),
        span("0.61", 152.0, 686.0, 18.0, 9.5),
        span("VLD (VIP)", 45.0, 668.0, 56.0, 9.5),
        span("0.73", 106.0, 668.0, 18.0, 9.5),
        span("0.53", 129.0, 668.0, 18.0, 9.5),
        span("0.43", 152.0, 668.0, 18.0, 9.5),
        span("Model", 315.0, 726.0, 30.0, 9.5),
        span("Mem", 392.0, 726.0, 24.0, 9.5),
        span("Ratio", 468.0, 726.0, 28.0, 9.5),
        span("M1", 315.0, 704.0, 14.0, 9.5),
        span("12", 386.0, 704.0, 11.0, 9.5),
        span("(100%)", 401.5, 704.0, 30.0, 9.5),
        span("99.1 /", 460.0, 704.0, 26.0, 9.5),
        span("97.5", 490.5, 704.0, 18.0, 9.5),
        span("M2", 315.0, 686.0, 14.0, 9.5),
        span("8", 386.0, 686.0, 11.0, 9.5),
        span("(66%)", 401.5, 686.0, 26.0, 9.5),
        span("85.2 /", 460.0, 686.0, 26.0, 9.5),
        span("37.8", 490.5, 686.0, 18.0, 9.5),
        span("M3", 315.0, 668.0, 14.0, 9.5),
        span("4", 386.0, 668.0, 11.0, 9.5),
        span("(33%)", 401.5, 668.0, 26.0, 9.5),
        span("93.6 /", 460.0, 668.0, 26.0, 9.5),
        span("40.5", 490.5, 668.0, 18.0, 9.5),
    ];
    let tables = extract_tables(texts, lines);
    assert_eq!(tables.len(), 2);
    let left_t = tables.iter().find(|t| t.bbox.left.0 < 100.0).unwrap();
    let right_t = tables.iter().find(|t| t.bbox.left.0 > 280.0).unwrap();
    assert_eq!(left_t.col_count(), 4);
    assert_eq!(right_t.col_count(), 3);
}

#[test]
fn single_hrule_table_and_metric_row_named_image_recover() {
    let lines = vec![
        make_horizontal_line(50.0, 260.0, 720.0, 0.8),
        make_horizontal_line(320.0, 465.0, 745.0, 0.8),
        make_horizontal_line(320.0, 465.0, 720.0, 0.6),
        make_horizontal_line(320.0, 465.0, 645.0, 0.8),
    ];
    let texts = vec![
        bold_span("Task", 56.0, 726.0, 24.0, 9.0),
        bold_span("P", 140.0, 726.0, 10.0, 9.0),
        bold_span("R", 210.0, 726.0, 10.0, 9.0),
        span("Alpha", 56.0, 704.0, 26.0, 9.0),
        span("0.81", 136.0, 704.0, 20.0, 9.0),
        span("0.79", 206.0, 704.0, 20.0, 9.0),
        span("Beta", 56.0, 688.0, 22.0, 9.0),
        span("0.85", 136.0, 688.0, 20.0, 9.0),
        span("0.83", 206.0, 688.0, 20.0, 9.0),
        span("Gamma", 56.0, 672.0, 32.0, 9.0),
        span("0.90", 136.0, 672.0, 20.0, 9.0),
        span("0.88", 206.0, 672.0, 20.0, 9.0),
        bold_span("Modality", 326.0, 728.0, 52.0, 12.0),
        bold_span("AUC-ROC", 392.0, 728.0, 62.0, 12.0),
        span("Image", 326.0, 700.0, 30.0, 12.0),
        span("88.658", 408.0, 700.0, 32.0, 12.0),
        span("Video", 326.0, 678.0, 30.0, 12.0),
        span("88.388", 408.0, 678.0, 32.0, 12.0),
        span("Audio", 326.0, 656.0, 30.0, 12.0),
        span("81.250", 408.0, 656.0, 32.0, 12.0),
    ];
    let tables = extract_tables(texts, lines);
    assert_eq!(tables.len(), 2);
    let left_t = tables.iter().find(|t| t.bbox.left.0 < 100.0).unwrap();
    let right_t = tables.iter().find(|t| t.bbox.left.0 > 300.0).unwrap();
    assert_eq!(left_t.col_count(), 3);
    assert_eq!(left_t.row_count(), 4);
    assert_eq!(right_t.col_count(), 2);
    assert_eq!(right_t.row_count(), 4);
}

#[test]
fn two_col_glossary_table_merges_justified_right_column_wraps() {
    let lines = vec![
        make_horizontal_line(50.0, 270.0, 740.0, 0.8),
        make_horizontal_line(50.0, 270.0, 722.0, 0.6),
        make_horizontal_line(50.0, 270.0, 600.0, 0.8),
    ];
    let texts = vec![
        bold_span("Symbol", 56.0, 728.0, 34.0, 9.5),
        bold_span("Meaning", 104.0, 728.0, 40.0, 9.5),
        span("tau_f", 60.0, 708.0, 22.0, 9.5),
        span("Controls total lifetime of SMBHB", 104.0, 708.0, 158.0, 9.5),
        span("population, in Gyr.", 104.0, 695.0, 88.0, 9.5),
        span("nu_in", 60.0, 678.0, 24.0, 9.5),
        span("Controls hardening rate index.", 104.0, 678.0, 158.0, 9.5),
        span("psi_0", 60.0, 661.0, 24.0, 9.5),
        span("Two dimensionless parameters for", 104.0, 661.0, 158.0, 9.5),
        span("the stellar mass function.", 104.0, 648.0, 110.0, 9.5),
        span("A4Cast", 56.0, 631.0, 34.0, 9.5),
        span("Realistic PTA data set based", 104.0, 631.0, 158.0, 9.5),
        span("on", 104.0, 618.0, 11.0, 9.5),
        span("45", 132.0, 618.0, 10.0, 9.5),
        span("pulsars", 158.0, 618.0, 34.0, 9.5),
        span("from", 206.0, 618.0, 22.0, 9.5),
        span("using", 240.0, 618.0, 22.0, 9.5),
        span("NANOGrav 12.5-year data.", 104.0, 605.0, 120.0, 9.5),
    ];
    let tables = extract_tables(texts, lines);
    assert_eq!(tables.len(), 1);
    assert_eq!(tables[0].col_count(), 2);
    assert_eq!(tables[0].row_count(), 5);
}
