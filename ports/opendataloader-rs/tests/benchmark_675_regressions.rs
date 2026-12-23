mod support;

use opendataloader_rs::{
    markdown::{MarkdownConfig, TableRenderMode, render_nodes, render_table},
    model::{BBox, LayoutNode, PageIndex, Paragraph, Table, TableCell, TextFormat, TextLine},
};
use support::mock_page::make_styled_span;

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
