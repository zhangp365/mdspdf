//! Detach a corner page number before baseline grouping can turn it into a list.
use super::filter::FilteredPage;
use crate::model::{HeaderFooter, HeaderFooterKind, LayoutNode, TextLine};

pub(super) fn detach(page: &mut FilteredPage) -> Option<LayoutNode> {
    let index = page.spans.iter().position(|span| {
        let text = span.text.trim();
        if text.len() > 4
            || text.parse::<u32>().ok() != Some(page.page.one_based())
            || span.bbox.top.0 > page.page_box.bottom.0 + page.page_box.height().0 * 0.08
            || (span.bbox.center().0.0 > page.page_box.left.0 + page.page_box.width().0 * 0.05
                && span.bbox.center().0.0 < page.page_box.right.0 - page.page_box.width().0 * 0.05)
        {
            return false;
        }
        let brightness = |c: crate::model::Rgba| u16::from(c.r) + u16::from(c.g) + u16::from(c.b);
        page.spans.iter().any(|body| {
            let gap =
                (body.bbox.left.0 - span.bbox.right.0).max(span.bbox.left.0 - body.bbox.right.0);
            !body.is_whitespace_only()
                && body.font_size.0 >= span.font_size.0 * 1.2
                && (body.baseline.0 - span.baseline.0).abs() < span.font_size.0 * 0.12
                && gap >= span.font_size.0 * 0.8
                && gap <= span.font_size.0 * 4.0
                && brightness(span.fill_color) > brightness(body.fill_color) + 60
        })
    })?;
    let span = page.spans.remove(index);
    Some(LayoutNode::HeaderFooter(HeaderFooter {
        id: None,
        page: page.page,
        kind: HeaderFooterKind::Footer,
        bbox: span.bbox,
        contents: vec![LayoutNode::TextLine(TextLine::from_span(page.page, span))],
    }))
}
