mod support;

use opendataloader_rs::{MarkdownConfig, layout, model::*, render_nodes};
use support::mock_page::{make_raw_page, make_raw_span};

#[test]
fn small_gray_corner_page_number_does_not_prefix_same_baseline_prose() {
    let mut number = make_raw_span("9", 48.0, 28.0, 55.0, 47.0, 14.0, 32.8);
    number.fill_color = Rgba {
        r: 186,
        g: 186,
        b: 186,
        a: 255,
    };
    let page = make_raw_page(
        8,
        1600.0,
        900.0,
        vec![
            make_raw_span(
                "The company had improved for the fourth year in a",
                73.0,
                56.0,
                690.0,
                80.0,
                18.0,
                62.0,
            ),
            number,
            make_raw_span(
                "row with more reliable products.",
                73.0,
                26.0,
                500.0,
                51.0,
                18.0,
                32.3,
            ),
        ],
    );
    let result = layout::analyze_page(&page, &LayoutConfig::default());
    let markdown = render_nodes(&result.nodes, &MarkdownConfig::default());
    assert!(markdown.contains("year in a row with"), "{markdown}");
    assert!(!markdown.contains("9 row"), "{markdown}");
    assert!(result.headers_footers.iter().any(|footer| {
        footer.kind == HeaderFooterKind::Footer
            && footer.contents.iter().any(|node| node.text().trim() == "9")
    }));
}

#[test]
fn ordinary_numbered_body_text_at_the_bottom_is_preserved() {
    let page = make_raw_page(
        8,
        1600.0,
        900.0,
        vec![
            make_raw_span("9", 48.0, 26.0, 55.0, 51.0, 18.0, 32.3),
            make_raw_span(
                "Review this record carefully.",
                73.0,
                26.0,
                500.0,
                51.0,
                18.0,
                32.3,
            ),
        ],
    );
    let result = layout::analyze_page(&page, &LayoutConfig::default());
    assert!(result.nodes.iter().any(|node| node.text().contains('9')));
    assert!(
        !result
            .headers_footers
            .iter()
            .any(|footer| { footer.contents.iter().any(|node| node.text().trim() == "9") })
    );
}
