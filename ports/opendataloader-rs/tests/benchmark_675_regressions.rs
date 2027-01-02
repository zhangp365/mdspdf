mod support;

use opendataloader_rs::{
    layout::{analyze_document, header_footer, heading, paragraph, table::split, text_utils},
    markdown::{MarkdownConfig, TableRenderMode, render_document, render_nodes, render_table},
    model::{
        BBox, Caption, HiddenTextAudit, LayoutConfig, LayoutDocument, LayoutNode, LayoutPage,
        LooseBBox, NodeId, PageIndex, PageStats, Paragraph, Table, TableCell, TableCellKind,
        TextFormat, TextLine,
    },
};
use support::mock_page::{
    make_bold_span, make_horizontal_line, make_raw_document, make_raw_page, make_raw_span,
    make_styled_span,
};

fn script_line() -> TextLine {
    let mut spans = Vec::new();
    for (index, (text, format)) in [
        ("H", TextFormat::Normal),
        ("2", TextFormat::Subscript),
        ("O and x", TextFormat::Normal),
        ("2", TextFormat::Superscript),
        (" + y", TextFormat::Normal),
        ("3", TextFormat::Superscript),
        ("4", TextFormat::Superscript),
    ]
    .into_iter()
    .enumerate()
    {
        let x = 60.0 + index as f32 * 20.0;
        let mut span = make_styled_span(text, x, 600.0, x + 20.0, 610.0, 10.0, 600.0);
        span.format = format;
        spans.push(span);
    }
    TextLine::from_spans(PageIndex::from_zero_based(0), spans).unwrap()
}

fn text_line(
    text: &str,
    left: f32,
    bottom: f32,
    right: f32,
    top: f32,
    fs: f32,
    bold: bool,
) -> TextLine {
    let span = if bold {
        make_bold_span(text, left, bottom, right, top, fs, bottom + 2.0)
    } else {
        make_styled_span(text, left, bottom, right, top, fs, bottom + 2.0)
    };
    TextLine::from_spans(PageIndex::from_zero_based(0), vec![span]).unwrap()
}

fn make_grid_table(rows: &[Vec<&str>], x_coords: &[f32], borderless: bool) -> Table {
    let page = PageIndex::from_zero_based(0);
    let col_count = x_coords.len() - 1;
    let mut cells = Vec::new();
    let mut y_coords = Vec::with_capacity(rows.len() + 1);
    for r in 0..=rows.len() {
        y_coords.push(600.0 - r as f32 * 18.0);
    }
    for (r, row) in rows.iter().enumerate() {
        for (c, &txt) in row.iter().enumerate() {
            let bbox = BBox::new(x_coords[c], y_coords[r + 1], x_coords[c + 1], y_coords[r]);
            let mut cell = TableCell::new(page, r, c, 1, 1, bbox);
            if r == 0 {
                cell.kind = TableCellKind::Header;
            }
            if !txt.is_empty() {
                let ln = text_line(
                    txt,
                    bbox.left.0 + 4.0,
                    bbox.bottom.0 + 3.0,
                    bbox.right.0 - 4.0,
                    bbox.top.0 - 3.0,
                    9.0,
                    r == 0,
                );
                cell.contents
                    .push(LayoutNode::Paragraph(Paragraph::from_line(ln)));
            }
            cells.push(cell);
        }
    }
    let mut table = Table::from_cells(page, rows.len(), col_count, cells).unwrap();
    table.is_borderless = borderless;
    table.x_coords = x_coords.to_vec();
    table.y_coords = y_coords;
    table.x_widths = vec![0.5; x_coords.len()];
    table.y_widths = vec![0.5; rows.len() + 1];
    table.rewrite_bboxes_from_coords();
    table
}

#[test]
fn superscripts_and_subscripts_survive_inline_rendering_and_emphasis_coalescing() {
    let node = LayoutNode::Paragraph(Paragraph::from_line(script_line()));
    let result = render_nodes(&[node], &MarkdownConfig::default());
    assert_eq!(result, "H<sub>2</sub>O and x<sup>2</sup> + y<sup>34</sup>");
}

#[test]
fn html_table_cells_preserve_script_semantics_and_escape_text_once() {
    let mut line = script_line();
    line.spans[0].text = "A&B < H".into();
    let page = PageIndex::from_zero_based(0);
    let mut cell = TableCell::new(page, 0, 0, 1, 1, BBox::new(50.0, 580.0, 300.0, 630.0));
    cell.contents
        .push(LayoutNode::Paragraph(Paragraph::from_line(line)));
    let table = Table::from_cells(page, 1, 1, vec![cell]).unwrap();
    let html = render_table(&table, TableRenderMode::AlwaysHtml);
    assert!(
        html.contains("A&amp;B &lt; H<sub>2</sub>O and x<sup>2</sup> + y<sup>34</sup>"),
        "{html}"
    );
    assert!(!html.contains("&lt;sup&gt;"), "{html}");
}

#[test]
fn single_level_numbered_bold_heading_is_not_rejected_as_narrative_prose() {
    let mut nodes = vec![
        LayoutNode::Paragraph(Paragraph::from_line(text_line(
            "Summing up, both limits above can be used to argue in favor of time asymmetry across large systems.",
            75.0,
            450.0,
            435.0,
            462.0,
            10.0,
            false,
        ))),
        LayoutNode::Paragraph(Paragraph::from_line(text_line(
            "8. Numerical computations in the combinatorial multiverse",
            75.0,
            415.0,
            372.0,
            428.0,
            11.0,
            true,
        ))),
        LayoutNode::Paragraph(Paragraph::from_line(text_line(
            "With the setup in Sections 6 and 7, we can now generate instances for small parameter values.",
            75.0,
            390.0,
            435.0,
            402.0,
            10.0,
            false,
        ))),
    ];
    heading::process_headings(&mut nodes, false);
    assert!(
        nodes.iter().any(
            |n| matches!(n, LayoutNode::Heading(h) if h.paragraph.text().contains("8. Numerical"))
        ),
        "expected numbered heading to be promoted"
    );
}

#[test]
fn standalone_bold_heading_does_not_merge_with_following_body_paragraph() {
    let nodes = vec![
        LayoutNode::TextLine(text_line(
            "3. RECOLLECTION OF NATIONAL INITIATIVES",
            157.0,
            740.0,
            350.0,
            754.0,
            11.5,
            true,
        )),
        LayoutNode::TextLine(text_line(
            "Partners were also asked to recollect initiatives from their respective countries.",
            85.0,
            724.0,
            517.0,
            735.0,
            11.0,
            false,
        )),
    ];
    let merged = paragraph::process_page_paragraphs(nodes);
    assert_eq!(merged.len(), 2);
}

#[test]
fn single_page_header_footer_strips_roman_prefix_and_cjk_extreme_header() {
    let page_box = BBox::new(0.0, 0.0, 595.0, 842.0);
    let mut pages = vec![vec![
        LayoutNode::TextLine(text_line(
            "策略研究策略月报 9",
            131.0,
            798.0,
            534.0,
            810.0,
            10.5,
            false,
        )),
        LayoutNode::TextLine(text_line(
            "xxiv Research handbook on freshwater law",
            70.0,
            770.0,
            330.0,
            780.0,
            9.0,
            false,
        )),
        LayoutNode::TextLine(text_line(
            "Interdisciplinary studies may have a positive impact on the development of law and policy.",
            70.0,
            748.0,
            480.0,
            758.0,
            10.0,
            false,
        )),
        LayoutNode::TextLine(text_line(
            "Chapters 8 and 9 note that the practice of international tribunals consolidates rules.",
            70.0,
            734.0,
            480.0,
            744.0,
            10.0,
            false,
        )),
        LayoutNode::TextLine(text_line(
            "Dispute settlement provisions are contained in the 1992 Convention and related treaties.",
            70.0,
            720.0,
            480.0,
            730.0,
            10.0,
            false,
        )),
        LayoutNode::TextLine(text_line(
            "Moreover, judicial and diplomatic means exist to assist states in resolving disputes.",
            70.0,
            706.0,
            480.0,
            716.0,
            10.0,
            false,
        )),
        LayoutNode::TextLine(text_line(
            "Additional legal scholarship explores cooperation across shared basins and rivers.",
            70.0,
            692.0,
            480.0,
            702.0,
            10.0,
            false,
        )),
    ]];
    header_footer::process_headers_and_footers(&mut pages, &[Some(page_box)]);
    let body_text: String = pages[0]
        .iter()
        .filter(|n| !matches!(n, LayoutNode::HeaderFooter(_)))
        .map(LayoutNode::text)
        .collect();
    assert!(!body_text.contains("策略研究策略月报"));
    assert!(!body_text.contains("xxiv"));
}

#[test]
fn folded_booktabs_lookup_and_multi_panel_tables_are_not_split() {
    let folded = make_grid_table(
        &[
            vec!["Hyperparameter", "Value", "Hyperparameter", "Value"],
            vec!["One-electron layer", "256", "Two-electron layer", "32"],
            vec!["Nuclear layer", "32", "Number of layers", "3"],
            vec!["Determinants", "8", "Optimizer", "KFAC"],
        ],
        &[45.0, 260.0, 325.0, 495.0, 550.0],
        true,
    );
    let split_folded = split::split_finalized_table(folded);
    assert_eq!(split_folded.len(), 1);

    let panel = make_grid_table(
        &[
            vec!["", "One-phase ISM", ""],
            vec!["Propeller model", "Constant field", "Exponential decay"],
            vec!["A", "4700", "3200"],
            vec!["B", "4100", "2800"],
            vec!["", "Two-phase ISM", ""],
            vec!["Propeller model", "Constant field", "Exponential decay"],
            vec!["A", "1300", "900"],
            vec!["B", "1100", "750"],
        ],
        &[318.0, 392.0, 460.0, 540.0],
        true,
    );
    let split_panel = split::split_finalized_table(panel);
    assert_eq!(split_panel.len(), 1);
}

#[test]
fn all_caps_tight_kerning_does_not_split_mid_word() {
    let mut left = make_styled_span("V", 100.0, 500.0, 108.0, 512.0, 12.0, 502.0);
    left.loose_bbox = LooseBBox::new(BBox::new(100.0, 500.0, 108.2, 512.0));
    let mut right = make_styled_span("ORTEX", 108.7, 500.0, 145.0, 512.0, 12.0, 502.0);
    right.loose_bbox = LooseBBox::new(BBox::new(108.7, 500.0, 145.0, 512.0));
    let line = TextLine::from_spans(PageIndex::from_zero_based(0), vec![left, right]).unwrap();
    assert_eq!(line.text(), "VORTEX");
}

#[test]
fn out_of_order_inline_subscript_anchors_to_matching_host_span() {
    let page = PageIndex::from_zero_based(0);
    let host = make_styled_span("Z", 100.0, 500.0, 107.0, 510.0, 10.0, 502.0);
    let eq = make_styled_span("=", 120.0, 500.0, 127.0, 510.0, 10.0, 502.0);
    let mut line = TextLine::from_spans(page, vec![host, eq]).unwrap();
    let mut sub = make_styled_span("01", 107.2, 497.5, 114.0, 504.0, 6.5, 499.0);
    let prob = text_utils::count_one_line_probability(&mut line, &mut sub);
    assert!(
        prob > 0.5,
        "expected subscript to attach to host Z, got prob={prob}"
    );
    assert_eq!(sub.format, TextFormat::Subscript);
}

fn make_top_margin_table(page: u32, id: usize, section_header: &str) -> Table {
    let page_idx = PageIndex::from_zero_based(page);
    let xs = [40.0, 220.0, 320.0, 420.0];
    let ys = [740.0, 720.0, 700.0, 680.0, 660.0];
    let rows_data = [
        vec!["", "2025", "2026"],
        vec!["", "Q1", "Q2"],
        vec![section_header, "", ""],
        vec!["World total", "74.91", "76.08"],
    ];
    let mut cells = Vec::new();
    for (r, row) in rows_data.iter().enumerate() {
        for (c, txt) in row.iter().enumerate() {
            let bbox = BBox::new(xs[c], ys[r + 1], xs[c + 1], ys[r]);
            let mut cell = TableCell::new(page_idx, r, c, 1, 1, bbox);
            if r < 3 {
                cell.kind = TableCellKind::Header;
            }
            if !txt.is_empty() {
                let sp = make_styled_span(
                    txt,
                    xs[c] + 2.0,
                    ys[r + 1] + 2.0,
                    xs[c + 1] - 2.0,
                    ys[r] - 2.0,
                    9.0,
                    ys[r + 1] + 4.0,
                );
                let line = TextLine::from_spans(page_idx, vec![sp]).unwrap();
                cell.contents = vec![LayoutNode::Paragraph(
                    Paragraph::from_lines(vec![line]).unwrap(),
                )];
            }
            cells.push(cell);
        }
    }
    let mut table = Table::from_cells(page_idx, 4, 3, cells).unwrap();
    table.id = Some(NodeId(id));
    for r in 0..3 {
        table.rows[r].is_header_row = true;
    }
    table
}

#[test]
fn standalone_captioned_and_partial_header_tables_keep_full_thead() {
    let media_box = BBox::new(0.0, 0.0, 612.0, 792.0);
    let t1 = make_top_margin_table(0, 1, "Production");
    let t2 = make_top_margin_table(1, 2, "Petroleum");
    let cap_span = make_bold_span(
        "Table 3b. Non-OPEC Production",
        40.0,
        745.0,
        260.0,
        757.0,
        10.0,
        747.0,
    );
    let cap_line = TextLine::from_spans(PageIndex::from_zero_based(1), vec![cap_span]).unwrap();
    let cap = Caption::from_paragraph(
        Paragraph::from_lines(vec![cap_line]).unwrap(),
        Some(NodeId(2)),
    );

    let doc = LayoutDocument {
        page_count: 2,
        pages: vec![
            LayoutPage {
                index: PageIndex::from_zero_based(0),
                media_box,
                nodes: vec![LayoutNode::Table(t1.clone())],
                stats: PageStats::default(),
                has_dense_math: false,
                headers_footers: Vec::new(),
                hidden_text: HiddenTextAudit::default(),
            },
            LayoutPage {
                index: PageIndex::from_zero_based(1),
                media_box,
                nodes: vec![LayoutNode::Caption(cap), LayoutNode::Table(t2.clone())],
                stats: PageStats::default(),
                has_dense_math: false,
                headers_footers: Vec::new(),
                hidden_text: HiddenTextAudit::default(),
            },
        ],
        has_encoding_issues: false,
    };
    let rendered = render_document(&doc, &MarkdownConfig::default());
    let page2_md = &rendered.pages[1].markdown;
    assert!(
        page2_md.contains("2025"),
        "captioned standalone table lost top header row:\n{page2_md}"
    );
    assert!(
        page2_md.contains("Q1"),
        "captioned standalone table lost second header row:\n{page2_md}"
    );
    assert!(
        page2_md.contains("Petroleum"),
        "captioned standalone table lost section header row:\n{page2_md}"
    );

    let uncaptioned_doc = LayoutDocument {
        page_count: 2,
        pages: vec![
            LayoutPage {
                index: PageIndex::from_zero_based(0),
                media_box,
                nodes: vec![LayoutNode::Table(t1)],
                stats: PageStats::default(),
                has_dense_math: false,
                headers_footers: Vec::new(),
                hidden_text: HiddenTextAudit::default(),
            },
            LayoutPage {
                index: PageIndex::from_zero_based(1),
                media_box,
                nodes: vec![LayoutNode::Table(t2)],
                stats: PageStats::default(),
                has_dense_math: false,
                headers_footers: Vec::new(),
                hidden_text: HiddenTextAudit::default(),
            },
        ],
        has_encoding_issues: false,
    };
    let rendered_uncap = render_document(&uncaptioned_doc, &MarkdownConfig::default());
    let uncap_p2 = &rendered_uncap.pages[1].markdown;
    assert!(
        uncap_p2.contains("2025"),
        "partial-header unmerged table lost top header row:\n{uncap_p2}"
    );
    assert!(
        uncap_p2.contains("Q1"),
        "partial-header unmerged table lost second header row:\n{uncap_p2}"
    );
}

#[test]
fn above_figure_caption_preserves_trailing_source_attribution_line() {
    let mut caption = make_raw_span(
        "Figure 1.2. Per capita GDP growth in 2020",
        60.0,
        700.0,
        340.0,
        712.0,
        10.0,
        702.0,
    );
    caption.is_bold = true;
    let mut spans = vec![caption];
    for i in 0..28 {
        let col = i % 7;
        let row = i / 7;
        let x = 90.0 + col as f32 * 52.0;
        let y = 650.0 - row as f32 * 40.0;
        spans.push(make_raw_span(
            &format!("{:.1}", col as f32 * 1.5),
            x,
            y,
            x + 24.0,
            y + 9.0,
            8.0,
            y + 1.0,
        ));
    }
    spans.push(make_raw_span(
        "Source: World Bank (2022a)",
        60.0,
        460.0,
        210.0,
        470.0,
        9.0,
        462.0,
    ));

    let mut page = make_raw_page(0, 595.0, 842.0, spans);
    for i in 0..18 {
        let y = 660.0 - i as f32 * 9.0;
        page.lines.push(make_horizontal_line(80.0, 460.0, y, 0.7));
    }
    let raw = make_raw_document(vec![page]);
    let layout = analyze_document(&raw, &LayoutConfig::default());
    let rendered = render_document(&layout, &MarkdownConfig::default());
    let md = &rendered.pages[0].markdown;
    assert!(
        md.contains("Source: World Bank (2022a)"),
        "Source attribution below above-captioned figure was dropped:\n{md}"
    );
}
