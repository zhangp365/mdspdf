use crate::{
    layout::{caption, visitor::any_node},
    model::{BBox, FigureOrigin, LayoutNode, PageStats, PageTextStatus, RawPage},
};

mod caption_region;
mod composite;
mod logo_filter;
mod materialize;
pub(crate) mod proposers;
mod text_guard;
mod vector_proposer;
mod visual_page;

#[cfg(test)]
mod tests;

pub(crate) use composite::merge_composite_page_images;
pub(crate) use logo_filter::prune_document_images;
pub(crate) use materialize::{extract_figure_title, materialize_figure_regions};
pub(crate) use vector_proposer::propose_vector_figure_regions;
pub(crate) use visual_page::ensure_visual_page_figures;

#[cfg(test)]
pub(crate) use vector_proposer::extract_page_vector_figures;

pub(super) const MAX_FIGURE_PAGE_RATIO: f32 = 0.88;

pub(crate) struct AcceptedFigureRegion {
    pub bbox: BBox,
    pub origin: FigureOrigin,
    pub alt_text: Option<String>,
    pub caption_anchored: bool,
    pub is_framed_card: bool,
}

pub(super) fn stats_with_rendered_figure_labels(raw: &RawPage, nodes: &[LayoutNode]) -> PageStats {
    let mut stats = raw.stats;
    if stats.text_status != PageTextStatus::EncodingCorrupted
        || stats.replacement_chars != 0
        || stats.pua_chars != 0
        || stats.control_chars != 0
    {
        return stats;
    }
    let mut rendered_errors = false;
    for span in raw.texts.iter().filter(|span| span.has_unicode_map_error) {
        if !is_rendered_by_figure(nodes, span.bbox) {
            return stats;
        }
        rendered_errors = true;
    }
    if rendered_errors {
        stats.text_status = PageTextStatus::ReadableText;
        stats.needs_ocr = false;
    }
    stats
}

fn is_rendered_by_figure(nodes: &[LayoutNode], bbox: BBox) -> bool {
    any_node(
        nodes,
        true,
        |node| matches!(node, LayoutNode::Figure(fig) if fig.bbox.contains_box(bbox)),
    )
}

pub(super) fn overlaps_any_table(bbox: BBox, table_boxes: &[BBox]) -> bool {
    table_boxes
        .iter()
        .any(|&tb| bbox.intersection_percent(tb) > 0.2 || tb.intersection_percent(bbox) > 0.2)
}

pub(super) fn expand_bbox(bbox: BBox, left: f32, bottom: f32, right: f32, top: f32) -> BBox {
    BBox::new(
        bbox.left.0 - left,
        bbox.bottom.0 - bottom,
        bbox.right.0 + right,
        bbox.top.0 + top,
    )
}

pub(super) fn is_trailing_prose_fragment(text: &str) -> bool {
    let trimmed = text.trim();
    if !(trimmed.ends_with('.') || trimmed.ends_with('。')) {
        return false;
    }
    let starts_lower = trimmed
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_lowercase());
    starts_lower || trimmed.split_whitespace().count() >= 4
}
