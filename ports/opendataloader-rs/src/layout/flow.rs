//! Logical links only: the reading-order topology and page geometry stay frozen.
use crate::model::{BBox, LayoutNode, Paragraph};

pub(super) fn link_continuations(pages: &mut [Vec<LayoutNode>], page_boxes: &[Option<BBox>]) {
    let mut previous: Option<(usize, usize)> = None;
    let mut links = Vec::new();
    for (slot, nodes) in pages.iter().enumerate() {
        for (index, node) in nodes.iter().enumerate() {
            match node {
                LayoutNode::Image(_)
                | LayoutNode::Figure(_)
                | LayoutNode::LineArt(_)
                | LayoutNode::Caption(_)
                | LayoutNode::HeaderFooter(_) => {}
                LayoutNode::Paragraph(current) if is_footnote(current) => {}
                LayoutNode::List(list)
                    if !list.items.is_empty()
                        && list.items.iter().all(|item| {
                            item.first_line().is_some_and(starts_with_footnote_marker)
                        }) => {}
                LayoutNode::Paragraph(current) => {
                    if let Some((ps, pi)) = previous
                        && let LayoutNode::Paragraph(prev) = &pages[ps][pi]
                        && current
                            .page
                            .zero_based()
                            .saturating_sub(prev.page.zero_based())
                            <= 1
                        && continues(prev, current, page_boxes.get(slot).copied().flatten())
                        && let (Some(from), Some(to)) = (prev.id, current.id)
                    {
                        links.push(((ps, pi), (slot, index), from, to));
                    }
                    previous = Some((slot, index));
                }
                _ => previous = None,
            }
        }
    }
    for ((ps, pi), (cs, ci), from, to) in links {
        if let LayoutNode::Paragraph(prev) = &mut pages[ps][pi] {
            prev.continuation_to = Some(to);
        }
        if let LayoutNode::Paragraph(curr) = &mut pages[cs][ci] {
            curr.continuation_from = Some(from);
        }
    }
}

fn is_footnote(para: &Paragraph) -> bool {
    para.first_line().is_some_and(starts_with_footnote_marker)
}

fn starts_with_footnote_marker(line: &crate::model::TextLine) -> bool {
    line.spans
        .first()
        .is_some_and(|s| s.format == crate::model::TextFormat::Superscript)
}

fn continues(prev: &Paragraph, curr: &Paragraph, page_box: Option<BBox>) -> bool {
    if prev.is_code_block || curr.is_code_block || prev.id == curr.id {
        return false;
    }
    let size = prev.font_size().0.max(1.0);
    if (size - curr.font_size().0).abs() > size * 0.1 {
        return false;
    }
    let left = prev.text();
    let right = curr.text();
    let left = left.trim_end();
    let right = right.trim_start();
    if left.chars().count() < 24
        || left.ends_with(['.', '!', '?', ':', ';', '。', '！', '？', '：', '；'])
    {
        return false;
    }
    let Some(first) = right.chars().next() else {
        return false;
    };
    if !first.is_lowercase() && !matches!(first, '\u{3400}'..='\u{9fff}') {
        return false;
    }
    if prev.page != curr.page {
        return true;
    }
    let same_col = (prev.bbox.left.0 - curr.bbox.left.0).abs() < size * 2.0
        && prev.bbox.bottom.0 >= curr.bbox.top.0 - 2.0
        && prev.bbox.bottom.0 - curr.bbox.top.0 <= size * 3.0;
    let new_col = page_box.is_some_and(|b| {
        curr.bbox.left.0 > prev.bbox.right.0 - size
            && prev.bbox.bottom.0 < b.bottom.0 + b.height().0 * 0.35
            && curr.bbox.top.0 > b.bottom.0 + b.height().0 * 0.65
    });
    same_col || new_col
}
