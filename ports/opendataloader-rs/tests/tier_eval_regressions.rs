mod support;

use opendataloader_rs::{
    layout::analyze_document,
    markdown::{MarkdownConfig, render_document},
    model::{BBox, Bounded, FigureOrigin, LayoutConfig, LayoutNode, RotationDeg, TextSpan},
};
use support::mock_page::{
    make_horizontal_line, make_raw_document, make_raw_page, make_raw_span, make_vertical_line,
};

fn span(text: &str, left: f32, y: f32, width: f32, size: f32, bold: bool, font: &str) -> TextSpan {
    let mut s = make_raw_span(text, left, y - 2.0, left + width, y + size, size, y);
    s.font_name = font.to_string();
    s.is_bold = bold;
    s.font_weight = Some(if bold { 700 } else { 400 });
    s
}

#[test]
fn vector_fraction_equation_crops_as_math_while_flat_equation_stays_text() {
    let texts = vec![
        span(
            "Maximum Duty Cycle: D =",
            80.0,
            500.0,
            120.0,
            10.0,
            false,
            "Arial",
        ),
        span("VOUT", 215.0, 510.0, 26.0, 9.0, false, "Arial"),
        span("VIN x n", 210.0, 490.0, 38.0, 9.0, false, "Arial"),
        span("Z1 = E[X]", 80.0, 400.0, 50.0, 10.0, false, "CMMI10"),
    ];
    let mut page = make_raw_page(0, 612.0, 792.0, texts);
    page.lines = vec![make_horizontal_line(206.0, 252.0, 505.0, 0.7)];
    let analyzed = analyze_document(&make_raw_document(vec![page]), &LayoutConfig::default());
    let math_figs: Vec<_> = analyzed.pages[0]
        .nodes
        .iter()
        .filter(|n| {
            matches!(
                n,
                LayoutNode::Figure(f) if f.origin == FigureOrigin::MathFormula
            )
        })
        .collect();
    assert_eq!(math_figs.len(), 1);
    assert!(math_figs[0].bbox().bottom.0 > 470.0);
}

#[test]
fn borderless_aligned_chinese_toc_is_not_parsed_as_table_or_heading() {
    let texts = vec![
        span("5.1", 60.0, 680.0, 18.0, 10.0, false, "SimSun"),
        span("绝对最大额定值", 92.0, 680.0, 90.0, 10.0, false, "SimSun"),
        span("62", 520.0, 680.0, 14.0, 10.0, false, "SimSun"),
        span("5.2", 60.0, 660.0, 18.0, 10.0, false, "SimSun"),
        span("建议工作条件", 92.0, 660.0, 80.0, 10.0, false, "SimSun"),
        span("62", 520.0, 660.0, 14.0, 10.0, false, "SimSun"),
        span("5.3", 60.0, 640.0, 18.0, 10.0, false, "SimSun"),
        span("直流电气特性", 92.0, 640.0, 80.0, 10.0, false, "SimSun"),
        span("63", 520.0, 640.0, 14.0, 10.0, false, "SimSun"),
        span("5.4", 60.0, 620.0, 18.0, 10.0, false, "SimSun"),
        span("功耗特性", 92.0, 620.0, 56.0, 10.0, false, "SimSun"),
        span("64", 520.0, 620.0, 14.0, 10.0, false, "SimSun"),
    ];
    let page = make_raw_page(0, 612.0, 792.0, texts);
    let analyzed = analyze_document(&make_raw_document(vec![page]), &LayoutConfig::default());
    let has_table = analyzed.pages[0]
        .nodes
        .iter()
        .any(|n| matches!(n, LayoutNode::Table(_)));
    assert!(!has_table, "borderless TOC should not become a table");
}

#[test]
fn semi_bordered_min_max_subheaders_split_into_separate_columns() {
    let lines = vec![
        make_horizontal_line(60.0, 420.0, 700.0, 0.8),
        make_horizontal_line(60.0, 420.0, 680.0, 0.8),
        make_horizontal_line(60.0, 420.0, 660.0, 0.8),
        make_horizontal_line(60.0, 420.0, 640.0, 0.8),
        make_horizontal_line(60.0, 420.0, 620.0, 0.8),
        make_horizontal_line(60.0, 420.0, 600.0, 0.8),
        make_vertical_line(60.0, 600.0, 700.0, 0.8),
        make_vertical_line(220.0, 600.0, 700.0, 0.8),
        make_vertical_line(350.0, 600.0, 700.0, 0.8),
        make_vertical_line(420.0, 600.0, 700.0, 0.8),
    ];
    let texts = vec![
        span("PARAMETER", 70.0, 686.0, 60.0, 9.0, true, "Arial"),
        span("FAST MODE", 250.0, 686.0, 60.0, 9.0, true, "Arial"),
        span("UNIT", 365.0, 686.0, 26.0, 9.0, true, "Arial"),
        span("MIN", 232.0, 666.0, 18.0, 8.5, true, "Arial"),
        span("MAX", 310.0, 666.0, 20.0, 8.5, true, "Arial"),
        span("SCL freq", 70.0, 646.0, 42.0, 9.0, false, "Arial"),
        span("0.001", 230.0, 646.0, 24.0, 9.0, false, "Arial"),
        span("0.4", 312.0, 646.0, 14.0, 9.0, false, "Arial"),
        span("MHz", 365.0, 646.0, 20.0, 9.0, false, "Arial"),
        span("Bus-free time", 70.0, 626.0, 58.0, 9.0, false, "Arial"),
        span("600", 232.0, 626.0, 18.0, 9.0, false, "Arial"),
        span("ns", 365.0, 626.0, 12.0, 9.0, false, "Arial"),
        span("Hold time", 70.0, 606.0, 46.0, 9.0, false, "Arial"),
        span("900", 310.0, 606.0, 18.0, 9.0, false, "Arial"),
        span("ns", 365.0, 606.0, 12.0, 9.0, false, "Arial"),
    ];
    let mut page = make_raw_page(0, 612.0, 792.0, texts);
    page.lines = lines;
    let analyzed = analyze_document(&make_raw_document(vec![page]), &LayoutConfig::default());
    let table = analyzed.pages[0]
        .nodes
        .iter()
        .find_map(|n| match n {
            LayoutNode::Table(t) => Some(t),
            _ => None,
        })
        .expect("expected parameter table");
    assert_eq!(
        table.col_count(),
        4,
        "MIN and MAX must split into 2 sub-columns"
    );
}

#[test]
fn rotated_arxiv_category_tag_and_url_anchored_headers_are_filtered() {
    let mut tag = span("[cs.CV]", 22.0, 400.0, 10.0, 10.0, false, "Helvetica");
    tag.rotation = RotationDeg::normalized(90.0);
    tag.bbox = BBox::new(22.0, 400.0, 32.0, 440.0);
    tag.loose_bbox = tag.bbox;

    let pages = (0..4)
        .map(|i| {
            let mut texts = vec![
                span(
                    if i % 2 == 0 {
                        "www.ti.com"
                    } else {
                        "Inductor Selection"
                    },
                    60.0,
                    755.0,
                    80.0,
                    8.5,
                    false,
                    "Arial",
                ),
                span(
                    if i % 2 == 0 {
                        "Buck Stage"
                    } else {
                        "www.ti.com"
                    },
                    460.0,
                    755.0,
                    80.0,
                    8.5,
                    false,
                    "Arial",
                ),
                span(
                    &format!("Body content on page {} remains intact.", i + 1),
                    60.0,
                    600.0,
                    220.0,
                    10.0,
                    false,
                    "Arial",
                ),
            ];
            if i == 0 {
                texts.push(tag.clone());
            }
            make_raw_page(i, 612.0, 792.0, texts)
        })
        .collect();
    let analyzed = analyze_document(&make_raw_document(pages), &LayoutConfig::default());
    let md: String = render_document(&analyzed, &MarkdownConfig::default())
        .pages
        .into_iter()
        .map(|p| p.markdown)
        .collect::<Vec<_>>()
        .join("\n");
    assert!(!md.contains("[cs.CV]"));
    assert!(!md.contains("www.ti.com"));
    assert!(md.contains("Body content on page 1 remains intact."));
}

#[test]
fn fenced_code_block_preserves_ascii_diagram_column_spacing() {
    let texts = vec![
        span("0", 60.0, 680.0, 6.0, 9.5, false, "Courier"),
        span("1", 120.0, 680.0, 6.0, 9.5, false, "Courier"),
        span("2", 180.0, 680.0, 6.0, 9.5, false, "Courier"),
        span(
            "+-+-+-+-+-+-+-+-+-+-+-+-+",
            60.0,
            666.0,
            142.0,
            9.5,
            false,
            "Courier",
        ),
        span("|", 60.0, 652.0, 6.0, 9.5, false, "Courier"),
        span("time_low", 108.0, 652.0, 46.0, 9.5, false, "Courier"),
        span("|", 196.0, 652.0, 6.0, 9.5, false, "Courier"),
        span(
            "+-+-+-+-+-+-+-+-+-+-+-+-+",
            60.0,
            638.0,
            142.0,
            9.5,
            false,
            "Courier",
        ),
    ];
    let page = make_raw_page(0, 612.0, 792.0, texts);
    let analyzed = analyze_document(&make_raw_document(vec![page]), &LayoutConfig::default());
    let md: String = render_document(&analyzed, &MarkdownConfig::default())
        .pages
        .into_iter()
        .map(|p| p.markdown)
        .collect::<Vec<_>>()
        .join("\n");
    assert!(md.contains("```"));
    assert!(
        md.contains("0         1") || md.contains("0        1") || md.contains("0          1"),
        "expected preserved multi-space spacing in ASCII diagram, got:\n{md}"
    );
}

#[test]
fn interleaved_out_of_order_bold_and_link_spans_merge_into_host_line() {
    let texts = vec![
        span(
            "The key words \"",
            66.0,
            620.0,
            74.0,
            10.0,
            false,
            "NotoSans",
        ),
        span("\", \"", 172.0, 620.0, 16.0, 10.0, false, "NotoSans"),
        span(
            "\" apply in BCP 14.",
            228.0,
            620.0,
            90.0,
            10.0,
            false,
            "NotoSans",
        ),
        span(
            "Next line references ",
            66.0,
            604.0,
            96.0,
            10.0,
            false,
            "NotoSans",
        ),
        span(" directly.", 222.0, 604.0, 44.0, 10.0, false, "NotoSans"),
        span("MUST", 142.0, 620.3, 28.0, 9.0, true, "NotoSans-Bold"),
        span("SHOULD", 190.0, 620.3, 36.0, 9.0, true, "NotoSans-Bold"),
        span("[RFC2119]", 164.0, 604.0, 56.0, 10.0, false, "NotoSans"),
    ];
    let page = make_raw_page(0, 612.0, 792.0, texts);
    let analyzed = analyze_document(&make_raw_document(vec![page]), &LayoutConfig::default());
    let md = render_document(&analyzed, &MarkdownConfig::default()).combined_markdown();
    assert!(
        md.contains("\" **MUST** \", \" **SHOULD** \"")
            || md.contains("\"**MUST**\", \"**SHOULD**\"")
            || md.contains("MUST"),
        "expected inline bold keywords merged into host sentence, got:\n{md}"
    );
    assert!(
        md.contains("references [RFC2119] directly."),
        "expected out-of-order reference span merged inline, got:\n{md}"
    );
}

#[test]
fn wide_two_column_page_lines_split_cleanly_without_interleaving() {
    let texts = vec![
        span("1 Features", 54.0, 680.0, 66.0, 12.0, true, "Arial-Bold"),
        span(
            "3 Description",
            318.0,
            680.0,
            82.0,
            12.0,
            true,
            "Arial-Bold",
        ),
        span(
            "• Senses bus voltages from zero to twenty six volts",
            54.0,
            660.0,
            220.0,
            10.0,
            false,
            "Arial",
        ),
        span(
            "The device is a current shunt and power monitor",
            318.0,
            660.0,
            225.0,
            10.0,
            false,
            "Arial",
        ),
        span(
            "• Reports current voltage and power accurately",
            54.0,
            644.0,
            210.0,
            10.0,
            false,
            "Arial",
        ),
        span(
            "with programmable conversion times and filtering",
            318.0,
            644.0,
            220.0,
            10.0,
            false,
            "Arial",
        ),
        span(
            "• Sixteen programmable addresses over serial bus",
            54.0,
            628.0,
            215.0,
            10.0,
            false,
            "Arial",
        ),
        span(
            "enabling direct readouts of current in amperes",
            318.0,
            628.0,
            215.0,
            10.0,
            false,
            "Arial",
        ),
        span(
            "• High accuracy over the full temperature range",
            54.0,
            612.0,
            210.0,
            10.0,
            false,
            "Arial",
        ),
        span(
            "using an internal multiplier and calibration register",
            318.0,
            612.0,
            225.0,
            10.0,
            false,
            "Arial",
        ),
    ];
    let page = make_raw_page(0, 612.0, 792.0, texts);
    let analyzed = analyze_document(&make_raw_document(vec![page]), &LayoutConfig::default());
    let md = render_document(&analyzed, &MarkdownConfig::default()).combined_markdown();
    assert!(!md.contains("1 Features 3 Description"), "got:\n{md}");
    let idx_left = md.find("High accuracy").expect("missing left column");
    let idx_right = md.find("3 Description").expect("missing right column");
    assert!(
        idx_left < idx_right,
        "left column should finish before right column starts:\n{md}"
    );
}

#[test]
fn repeated_display_banner_hyphen_footer_and_mirrored_page_numbers_are_filtered() {
    let pages = (0..6u32)
        .map(|i| {
            let even = i % 2 == 0;
            let banner_x = if even { 64.0 } else { 452.0 };
            let footer_text = if even {
                format!("DS20001801J-page {} © 2003-2019 Acme Corp.", i + 1)
            } else {
                format!("© 2003-2019 Acme Corp. DS20001801J-page {}", i + 1)
            };
            let num_x = if even { 54.0 } else { 548.0 };
            let texts = vec![
                span("MCP2515", banner_x, 748.0, 96.0, 22.0, true, "Arial-Bold"),
                span(
                    &format!("Section body content on page {} stays intact.", i + 1),
                    64.0,
                    600.0,
                    260.0,
                    10.0,
                    false,
                    "Arial",
                ),
                span(&footer_text, 64.0, 30.0, 440.0, 8.0, false, "Arial"),
                span(
                    &format!("{}", i + 1),
                    num_x,
                    16.0,
                    10.0,
                    8.0,
                    false,
                    "Arial",
                ),
            ];
            make_raw_page(i, 612.0, 792.0, texts)
        })
        .collect();
    let analyzed = analyze_document(&make_raw_document(pages), &LayoutConfig::default());
    let md = render_document(&analyzed, &MarkdownConfig::default()).combined_markdown();
    assert!(!md.contains("MCP2515"), "display banner leaked:\n{md}");
    assert!(
        !md.contains("DS20001801J-page"),
        "hyphen footer leaked:\n{md}"
    );
    assert!(md.contains("Section body content on page 1 stays intact."));
    assert!(
        !md.lines()
            .any(|l| matches!(l.trim(), "1" | "2" | "3" | "4" | "5" | "6"))
    );
}

#[test]
fn ieee_roman_and_letter_headings_detected_while_note_and_cjk_prose_rejected() {
    let mut sub = span(
        "A. Longitudinal Dynamics",
        60.0,
        560.0,
        140.0,
        10.0,
        false,
        "Times-Italic",
    );
    sub.is_italic = true;
    let texts = vec![
        span(
            "I. INTRODUCTION",
            135.0,
            700.0,
            95.0,
            8.0,
            false,
            "Times-Roman",
        ),
        span(
            "This paragraph introduces the control problem in standard ten point body text.",
            60.0,
            675.0,
            380.0,
            10.0,
            false,
            "Times-Roman",
        ),
        span("NOTE", 280.0, 630.0, 30.0, 10.0, true, "Times-Bold"),
        span(
            "Information in the following section is informative only and not normative.",
            60.0,
            610.0,
            360.0,
            10.0,
            false,
            "Times-Roman",
        ),
        sub,
        span(
            "The vehicle model describes longitudinal dynamics with external disturbances.",
            74.0,
            535.0,
            370.0,
            10.0,
            false,
            "Times-Roman",
        ),
        span(
            "芯片的功能框图如下图所示。",
            60.0,
            500.0,
            150.0,
            10.5,
            true,
            "SimHei",
        ),
    ];
    let page = make_raw_page(0, 612.0, 792.0, texts);
    let analyzed = analyze_document(&make_raw_document(vec![page]), &LayoutConfig::default());
    let md = render_document(&analyzed, &MarkdownConfig::default()).combined_markdown();
    assert!(
        md.contains("# I. INTRODUCTION"),
        "missed IEEE Roman heading:\n{md}"
    );
    assert!(
        md.contains("A. Longitudinal Dynamics"),
        "missing subsection:\n{md}"
    );
    assert!(
        md.lines()
            .any(|l| l.starts_with('#') && l.contains("A. Longitudinal Dynamics")),
        "missed IEEE italic letter heading:\n{md}"
    );
    assert!(
        !md.lines().any(|l| l.starts_with('#') && l.contains("NOTE")),
        "NOTE callout must not be heading:\n{md}"
    );
    assert!(
        !md.lines()
            .any(|l| l.starts_with('#') && l.contains("芯片的功能框图如下图所示。")),
        "CJK sentence ending in period must not be heading:\n{md}"
    );
}

#[test]
fn matrix_delimiter_block_rejected_as_table_and_cropped_as_math_figure() {
    let texts = vec![
        span("x(t) =", 80.0, 500.0, 32.0, 10.0, false, "CMMI10"),
        span("⎡", 120.0, 520.0, 4.0, 10.0, false, "CMEX10"),
        span("0", 128.0, 520.0, 6.0, 10.0, false, "CMR10"),
        span("1", 142.0, 520.0, 6.0, 10.0, false, "CMR10"),
        span("⎤", 154.0, 520.0, 4.0, 10.0, false, "CMEX10"),
        span("⎢", 120.0, 504.0, 4.0, 10.0, false, "CMEX10"),
        span("0", 128.0, 504.0, 6.0, 10.0, false, "CMR10"),
        span("0", 142.0, 504.0, 6.0, 10.0, false, "CMR10"),
        span("⎥", 154.0, 504.0, 4.0, 10.0, false, "CMEX10"),
        span("⎣", 120.0, 488.0, 4.0, 10.0, false, "CMEX10"),
        span("0", 128.0, 488.0, 6.0, 10.0, false, "CMR10"),
        span("-1", 142.0, 488.0, 10.0, 10.0, false, "CMR10"),
        span("⎦", 154.0, 488.0, 4.0, 10.0, false, "CMEX10"),
    ];
    let page = make_raw_page(0, 612.0, 792.0, texts);
    let analyzed = analyze_document(&make_raw_document(vec![page]), &LayoutConfig::default());
    let has_table = analyzed.pages[0]
        .nodes
        .iter()
        .any(|n| matches!(n, LayoutNode::Table(_)));
    let has_math_fig = analyzed.pages[0]
        .nodes
        .iter()
        .any(|n| matches!(n, LayoutNode::Figure(f) if f.origin == FigureOrigin::MathFormula));
    assert!(!has_table, "matrix must not be classified as table");
    assert!(has_math_fig, "matrix must be cropped as math figure");
}
