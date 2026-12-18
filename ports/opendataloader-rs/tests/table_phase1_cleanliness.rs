mod support;

use opendataloader_rs::{
    MarkdownConfig, TableRenderMode,
    layout::{analyze_document, filter::filter_page},
    markdown::render_nodes,
    model::{
        BBox, LayoutConfig, LayoutNode, PageIndex, PaintOrder, Paragraph, Rgba, Table, TableCell,
        TableCellKind, TextLine, TextSpan,
    },
};
use support::mock_page::{
    make_filled_rect, make_raw_document, make_raw_page, make_raw_span, make_styled_span,
    make_text_line,
};

fn make_halfwidth_char(
    ch: &str,
    cell_x: f32,
    tight_left: f32,
    tight_right: f32,
    y: f32,
) -> TextSpan {
    let mut span = make_raw_span(ch, tight_left, y, tight_right, y + 6.2, 9.0, y);
    span.loose_bbox = BBox::new(cell_x, y - 1.0, cell_x + 4.5, y + 8.0);
    span
}

#[test]
fn loose_bbox_and_numeric_glue_prevent_spurious_spaces() {
    let glyphs = [
        ("5", 360.0, 360.01, 363.43),
        ("2", 364.5, 364.50, 367.99),
        (",", 369.0, 369.82, 370.91),
        ("2", 373.5, 373.50, 376.98),
        ("6", 378.0, 377.91, 381.52),
        ("1", 382.5, 383.06, 385.63),
        (".", 387.0, 387.11, 388.10),
        ("2", 391.5, 391.50, 394.98),
        ("3", 396.0, 396.01, 399.42),
    ];
    let mut spans: Vec<TextSpan> = glyphs
        .into_iter()
        .map(|(ch, cx, tl, tr)| make_halfwidth_char(ch, cx, tl, tr, 674.8))
        .collect();
    spans.push(make_raw_span(
        "26", 163.5, 650.0, 173.0, 657.2, 10.45, 650.0,
    ));
    spans.push(make_raw_span(".", 174.3, 650.0, 175.5, 651.2, 10.45, 650.0));
    spans.push(make_raw_span(
        "96", 179.3, 650.0, 188.7, 657.2, 10.45, 650.0,
    ));
    spans.push(make_raw_span("%", 191.0, 650.0, 196.0, 657.2, 10.45, 650.0));

    let mut list_a = make_raw_span("1,", 163.5, 620.0, 171.0, 628.0, 10.0, 620.0);
    list_a.followed_by_space = true;
    let list_b = make_raw_span("2", 173.5, 620.0, 178.5, 628.0, 10.0, 620.0);
    spans.push(list_a);
    spans.push(list_b);

    let ticker = [
        ("002821", 60.0, 60.0, 86.0),
        (".", 87.0, 87.1, 88.1),
        ("SZ", 91.5, 91.5, 100.0),
    ];
    for (text, cx, tl, tr) in ticker {
        let mut s = make_raw_span(text, tl, 590.0, tr, 596.2, 9.0, 590.0);
        let loose_r = if text == "." {
            cx + 4.5
        } else {
            tr.max(cx + 4.5)
        };
        s.loose_bbox = BBox::new(cx, 589.0, loose_r, 598.0);
        spans.push(s);
    }

    let doc = analyze_document(
        &make_raw_document(vec![make_raw_page(0, 595.0, 842.0, spans)]),
        &LayoutConfig::default(),
    );
    let md = render_nodes(&doc.pages[0].nodes, &MarkdownConfig::default());
    assert!(md.contains("52,261.23"), "got: {md}");
    assert!(md.contains("26.96%"), "got: {md}");
    assert!(md.contains("1, 2"), "got: {md}");
    assert!(md.contains("002821.SZ"), "got: {md}");
}

#[test]
fn gfm_table_cells_suppress_bold_and_italic_while_body_keeps_emphasis() {
    let mut bold_span = make_styled_span("Total", 10.0, 20.0, 45.0, 30.0, 10.0, 20.0);
    bold_span.is_bold = true;
    let mut italic_span = make_styled_span("Margin", 55.0, 20.0, 95.0, 30.0, 10.0, 20.0);
    italic_span.is_italic = true;
    let mut link_span = make_styled_span("Report", 55.0, 40.0, 95.0, 50.0, 10.0, 40.0);
    link_span.is_bold = true;
    link_span.uri = Some("https://example.com/r".to_string());

    let p0 = PageIndex::from_zero_based(0);
    let mut c00 = TableCell::new(p0, 0, 0, 1, 1, BBox::new(0.0, 40.0, 50.0, 60.0));
    c00.kind = TableCellKind::Header;
    c00.contents
        .push(LayoutNode::Paragraph(Paragraph::from_line(make_text_line(
            0, "Item", 10.0, 40.0, 40.0, 50.0, 10.0, 40.0,
        ))));
    let mut c01 = TableCell::new(p0, 0, 1, 1, 1, BBox::new(50.0, 40.0, 110.0, 60.0));
    c01.kind = TableCellKind::Header;
    c01.contents
        .push(LayoutNode::Paragraph(Paragraph::from_line(
            TextLine::from_span(p0, link_span),
        )));
    let mut c10 = TableCell::new(p0, 1, 0, 1, 1, BBox::new(0.0, 15.0, 50.0, 40.0));
    c10.contents
        .push(LayoutNode::Paragraph(Paragraph::from_line(
            TextLine::from_span(p0, bold_span.clone()),
        )));
    let mut c11 = TableCell::new(p0, 1, 1, 1, 1, BBox::new(50.0, 15.0, 110.0, 40.0));
    c11.contents
        .push(LayoutNode::Paragraph(Paragraph::from_line(
            TextLine::from_span(p0, italic_span),
        )));
    let table = Table::from_cells(p0, 2, 2, vec![c00, c01, c10, c11]).unwrap();
    let body_para = LayoutNode::Paragraph(Paragraph::from_line(TextLine::from_span(p0, bold_span)));

    let cfg = MarkdownConfig {
        table_mode: TableRenderMode::AlwaysGfm,
        ..MarkdownConfig::default()
    };
    let md = render_nodes(&[body_para, LayoutNode::Table(table)], &cfg);
    assert!(
        md.contains("**Total**"),
        "body emphasis should remain: {md}"
    );
    assert!(
        md.contains("|Item|[Report](https://example.com/r)|\n|---|---|\n|Total|Margin|"),
        "table cells should omit bold/italic markers: {md}"
    );
}

#[test]
fn overlaid_white_template_tag_is_filtered_while_standalone_white_badge_stays() {
    let mut hidden_tag = make_raw_span("[Table_Profit]", 29.9, 267.3, 73.1, 274.2, 8.0, 267.3);
    hidden_tag.fill_color = Rgba::WHITE;
    hidden_tag.paint_order = PaintOrder::new(1);

    let mut visible_header = make_raw_span("(Rmb mn)", 29.6, 264.5, 56.7, 270.5, 7.0, 264.5);
    visible_header.fill_color = Rgba::new(35, 85, 140, 255);
    visible_header.paint_order = PaintOrder::new(2);

    let mut standalone_white = make_raw_span("WhiteBadge", 120.0, 500.0, 185.0, 512.0, 10.0, 500.0);
    standalone_white.fill_color = Rgba::WHITE;
    standalone_white.paint_order = PaintOrder::new(3);

    let mut on_dark_white = make_raw_span("OnDarkBanner", 120.0, 600.0, 195.0, 612.0, 10.0, 600.0);
    on_dark_white.fill_color = Rgba::WHITE;
    on_dark_white.paint_order = PaintOrder::new(5);

    let mut dark_rect = make_filled_rect(110.0, 595.0, 220.0, 618.0, Rgba::new(35, 85, 140, 255));
    dark_rect.paint_order = PaintOrder::new(4);

    let mut page = make_raw_page(
        0,
        595.0,
        842.0,
        vec![hidden_tag, visible_header, standalone_white, on_dark_white],
    );
    page.rects.push(dark_rect);
    page.stats.visible_non_whitespace_chars = 40;

    let filtered = filter_page(&page, &LayoutConfig::default());
    let texts: Vec<&str> = filtered.spans.iter().map(|s| s.text.as_str()).collect();
    assert!(!texts.contains(&"[Table_Profit]"), "texts={texts:?}");
    assert!(texts.contains(&"(Rmb mn)"), "texts={texts:?}");
    assert!(texts.contains(&"WhiteBadge"), "texts={texts:?}");
    assert!(texts.contains(&"OnDarkBanner"), "texts={texts:?}");
}
