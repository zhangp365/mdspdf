use crate::{
    layout::{rotation::QuarterTurnFrame, visitor::any_node},
    model::{
        BBox, Bounded, FigureNode, FigureOrigin, LayoutNode, NodeId, PageIndex, PageTextStatus,
        RawPage, VisualPageKind,
    },
};

pub(super) const MIN_VISUAL_FIGURE_SIDE_PT: f32 = 20.0;
const MIN_COMPOSITE_OVERLAY_ARTS: usize = 10;

pub(crate) fn ensure_visual_page_figures(
    raw_pages: &[RawPage],
    page_boxes: &[Option<BBox>],
    page_nodes: &mut [Vec<LayoutNode>],
    next_id: &mut usize,
) {
    for (idx, nodes) in page_nodes.iter_mut().enumerate() {
        let Some(raw) = raw_pages.get(idx) else {
            continue;
        };
        if !raw.stats.is_visual_only || raw.stats.needs_ocr {
            continue;
        }
        let page_box = page_boxes
            .get(idx)
            .copied()
            .flatten()
            .unwrap_or_else(|| visual_page_box(raw));
        ensure_single_visual_page(raw, page_box, nodes, next_id);
    }
}

pub(super) fn visual_page_box(raw: &RawPage) -> BBox {
    let frame = QuarterTurnFrame::for_page(raw);
    frame.forward_bbox(raw.effective_box())
}

fn ensure_single_visual_page(
    raw: &RawPage,
    page_box: BBox,
    nodes: &mut Vec<LayoutNode>,
    next_id: &mut usize,
) {
    if contains_figure_line_art(nodes) {
        return;
    }
    let has_image = contains_image_node(nodes);
    let composite = matches!(
        raw.stats.text_status,
        PageTextStatus::VisualOnly(VisualPageKind::FullPageRaster)
    ) && (raw.images.len() >= 2
        || raw.line_arts.len() >= MIN_COMPOSITE_OVERLAY_ARTS);
    if !composite && has_image {
        return;
    }
    let Some(bbox) = visual_content_union(raw) else {
        return;
    };
    if bbox.width().value() < MIN_VISUAL_FIGURE_SIDE_PT
        || bbox.height().value() < MIN_VISUAL_FIGURE_SIDE_PT
    {
        return;
    }
    let crop = bbox.intersect(page_box).unwrap_or(bbox);
    if crop.width().value() < MIN_VISUAL_FIGURE_SIDE_PT
        || crop.height().value() < MIN_VISUAL_FIGURE_SIDE_PT
    {
        return;
    }
    if composite && has_image {
        remove_image_nodes(nodes);
    }
    insert_visual_figure_node(raw.index, crop, nodes, next_id);
}

fn contains_image_node(nodes: &[LayoutNode]) -> bool {
    any_node(nodes, true, |node| matches!(node, LayoutNode::Image(_)))
}

fn contains_figure_line_art(nodes: &[LayoutNode]) -> bool {
    any_node(nodes, true, |node| matches!(node, LayoutNode::Figure(_)))
}

fn remove_image_nodes(nodes: &mut Vec<LayoutNode>) {
    nodes.retain(|node| !matches!(node, LayoutNode::Image(_)));
    for node in nodes.iter_mut() {
        match node {
            LayoutNode::List(list) => {
                for item in &mut list.items {
                    remove_image_nodes(&mut item.contents);
                }
            }
            LayoutNode::Table(table) => {
                for cell in &mut table.cells {
                    remove_image_nodes(&mut cell.contents);
                }
            }
            LayoutNode::HeaderFooter(hf) => remove_image_nodes(&mut hf.contents),
            _ => {}
        }
    }
}

fn visual_content_union(raw: &RawPage) -> Option<BBox> {
    let frame = QuarterTurnFrame::for_page(raw);
    let page_box = raw.effective_box();
    let mut acc: Option<BBox> = None;
    for image in &raw.images {
        acc = union_visible_box(acc, image.bbox, page_box);
    }
    for art in &raw.line_arts {
        acc = union_visible_box(acc, *art, page_box);
    }
    for line in &raw.lines {
        acc = union_visible_box(acc, line.bbox(), page_box);
    }
    for rect in &raw.rects {
        acc = union_visible_box(acc, rect.bbox, page_box);
    }
    acc.map(|bbox| frame.forward_bbox(bbox))
}

fn union_visible_box(acc: Option<BBox>, source: BBox, page_box: BBox) -> Option<BBox> {
    let Some(rect) = source.intersect(page_box) else {
        return acc;
    };
    Some(match acc {
        Some(acc) => acc.union(rect),
        None => rect,
    })
}

fn insert_visual_figure_node(
    page: PageIndex,
    bbox: BBox,
    nodes: &mut Vec<LayoutNode>,
    next_id: &mut usize,
) {
    let mut fig = FigureNode::new_cropped(page, bbox, FigureOrigin::FullPageVisual);
    fig.id = Some(NodeId(*next_id));
    let node = LayoutNode::Figure(fig);
    *next_id += 1;
    let mid_y = bbox.center().1.0;
    let insert_pos = nodes
        .iter()
        .position(|node| node.bbox().center().1.0 < mid_y)
        .unwrap_or(nodes.len());
    nodes.insert(insert_pos, node);
}
