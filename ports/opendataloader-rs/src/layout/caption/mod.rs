// SPDX-License-Identifier: MPL-2.0
// Derived in part from veraPDF-wcag-algs (https://github.com/veraPDF/veraPDF-wcag-algs),
// licensed under MPL-2.0 (see LICENSE-MPL-2.0).

pub(crate) mod matcher;

use super::text_utils::{EPSILON, FLOATING_POINT_EPS, are_close_eps, uniform_probability};
use crate::model::{BBox, Bounded, Caption, ImageBox, LayoutNode, NodeId, PageIndex, Paragraph};

pub use matcher::caption_content_probability;
#[allow(unused_imports)]
pub(crate) use matcher::{
    CaptionKind, CaptionMatch, is_caption_or_note_text, is_caption_prefix_token,
    is_figure_caption_text, is_numbered_caption, is_source_or_note_line, is_table_caption_text,
    is_table_footnote_marker_text, parse_caption_label,
};

pub const CAPTION_PROBABILITY: f32 = 0.75;

const CAPTION_VERTICAL_OFFSET_RATIO: f32 = 1.0;
const CAPTION_HORIZONTAL_OFFSET_RATIO: f32 = 1.0;
const SUBTLE_IMAGE_RATIO_THRESHOLD: f32 = 0.01;
const INTERVAL_BEFORE_IMAGE: [f32; 2] = [-0.2, 1.8];
const INTERVAL_AFTER_IMAGE: [f32; 2] = [0.0, 1.8];
const INTERVAL_LEFT_SIDE: [f32; 2] = [0.0, 1.8];
const INTERVAL_RIGHT_SIDE: [f32; 2] = [0.0, 1.8];
const INTERVAL_STANDARD: f32 = 1.0;
const WITH_TOLERANCE_FACTOR: f32 = 0.33;
const CAPTION_PARAMS: [f32; 8] = [1.0, 0.95, 0.9, 0.85, 0.2, 0.1, 0.03, 0.003];

#[derive(Clone, Copy, Debug)]
struct VisualTarget {
    id: Option<NodeId>,
    page: PageIndex,
    bbox: BBox,
    is_table: bool,
}

pub fn process_captions(contents: &mut [LayoutNode]) {
    for node in contents.iter_mut() {
        if let LayoutNode::Table(table) = node {
            for cell in &mut table.cells {
                process_captions(&mut cell.contents);
            }
        }
    }
    link_preclassified_captions(contents);
    bind_remaining_captions_spatially(contents);
}

fn bind_remaining_captions_spatially(contents: &mut [LayoutNode]) {
    let mut linked_visuals: Vec<NodeId> = contents
        .iter()
        .filter_map(|node| match node {
            LayoutNode::Caption(c) => c.linked_content_id,
            _ => None,
        })
        .collect();
    let visuals: Vec<(usize, VisualTarget)> = contents
        .iter()
        .enumerate()
        .filter_map(|(idx, node)| {
            visual_target_of(node)
                .filter(|vis| vis.id.is_none_or(|id| !linked_visuals.contains(&id)))
                .map(|vis| (idx, vis))
        })
        .collect();
    if visuals.is_empty() {
        return;
    }
    let mut candidates = collect_spatial_caption_candidates(contents, &visuals);
    candidates.sort_by(|a, b| {
        b.explicit
            .cmp(&a.explicit)
            .then_with(|| b.preferred_side.cmp(&a.preferred_side))
            .then_with(|| b.prob.total_cmp(&a.prob))
            .then_with(|| a.gap.total_cmp(&b.gap))
    });
    let mut used_visuals = vec![false; visuals.len()];
    let mut used_paras = vec![false; contents.len()];
    for cand in candidates {
        if used_visuals[cand.vis_slot] || used_paras[cand.para_idx] {
            continue;
        }
        let target = visuals[cand.vis_slot].1;
        if let LayoutNode::Paragraph(para) = &contents[cand.para_idx] {
            let caption = Caption::from_paragraph(para.clone(), target.id);
            contents[cand.para_idx] = LayoutNode::Caption(caption);
            used_visuals[cand.vis_slot] = true;
            used_paras[cand.para_idx] = true;
            if let Some(id) = target.id {
                linked_visuals.push(id);
            }
        }
    }
}

struct SpatialCaptionCandidate {
    vis_slot: usize,
    para_idx: usize,
    explicit: bool,
    preferred_side: bool,
    prob: f32,
    gap: f32,
}

fn collect_spatial_caption_candidates(
    contents: &[LayoutNode],
    visuals: &[(usize, VisualTarget)],
) -> Vec<SpatialCaptionCandidate> {
    let mut candidates = Vec::new();
    for (vis_slot, &(vis_idx, vis)) in visuals.iter().enumerate() {
        for (para_idx, node) in contents.iter().enumerate() {
            let LayoutNode::Paragraph(para) = node else {
                continue;
            };
            if para.is_space_only()
                || para.page != vis.page
                || vis.bbox.contains_center_of(para.bbox)
                || para.bbox.intersection_percent(vis.bbox) >= 0.5
            {
                continue;
            }
            let prob = node_caption_probability(node, vis);
            if prob < CAPTION_PROBABILITY
                || has_intervening_block(contents, vis_idx, para_idx, vis.bbox, para.bbox)
            {
                continue;
            }
            let explicit = caption_content_probability(para, vis.is_table) > EPSILON;
            let is_below = para.bbox.top.0 <= vis.bbox.bottom.0 + FLOATING_POINT_EPS;
            let is_above = para.bbox.bottom.0 >= vis.bbox.top.0 - FLOATING_POINT_EPS;
            let preferred_side = if vis.is_table { is_above } else { is_below };
            let gap = if is_below {
                (vis.bbox.bottom.0 - para.bbox.top.0).max(0.0)
            } else if is_above {
                (para.bbox.bottom.0 - vis.bbox.top.0).max(0.0)
            } else {
                (para.bbox.left.0 - vis.bbox.right.0)
                    .max(vis.bbox.left.0 - para.bbox.right.0)
                    .max(0.0)
            };
            candidates.push(SpatialCaptionCandidate {
                vis_slot,
                para_idx,
                explicit,
                preferred_side,
                prob,
                gap,
            });
        }
    }
    candidates
}

fn has_intervening_block(
    contents: &[LayoutNode],
    vis_idx: usize,
    para_idx: usize,
    vis_box: BBox,
    para_box: BBox,
) -> bool {
    let (band_bottom, band_top) = if para_box.top.0 <= vis_box.bottom.0 + FLOATING_POINT_EPS {
        (para_box.top.0, vis_box.bottom.0)
    } else if para_box.bottom.0 >= vis_box.top.0 - FLOATING_POINT_EPS {
        (vis_box.top.0, para_box.bottom.0)
    } else {
        return false;
    };
    let left = vis_box.left.0.min(para_box.left.0);
    let right = vis_box.right.0.max(para_box.right.0);
    contents.iter().enumerate().any(|(idx, node)| {
        if idx == vis_idx || idx == para_idx {
            return false;
        }
        let is_blocker = matches!(
            node,
            LayoutNode::Image(_)
                | LayoutNode::Figure(_)
                | LayoutNode::Table(_)
                | LayoutNode::Heading(_)
                | LayoutNode::Paragraph(_)
                | LayoutNode::Caption(_)
                | LayoutNode::List(_)
        );
        if !is_blocker {
            return false;
        }
        let b = node.bbox();
        let cy = b.center().1.0;
        let x_overlap = b.right.0.min(right) - b.left.0.max(left);
        cy > band_bottom + 1.0 && cy < band_top - 1.0 && x_overlap > 10.0
    })
}

fn link_preclassified_captions(contents: &mut [LayoutNode]) {
    if !contents
        .iter()
        .any(|n| matches!(n, LayoutNode::Caption(c) if c.linked_content_id.is_none()))
    {
        return;
    }
    let figures: Vec<_> = contents
        .iter()
        .filter_map(|n| match n {
            LayoutNode::Figure(fig) => Some((fig.page, fig.bbox, fig.id)),
            _ => None,
        })
        .collect();
    for node in contents.iter_mut() {
        if let LayoutNode::Caption(c) = node
            && c.linked_content_id.is_none()
        {
            c.linked_content_id = figures
                .iter()
                .filter(|(page, bbox, _)| {
                    *page == c.page && bbox.contains_center_of(c.paragraph.bbox)
                })
                .min_by(|a, b| a.1.area().total_cmp(&b.1.area()))
                .and_then(|(_, _, id)| *id);
        }
    }
}

fn visual_target_of(node: &LayoutNode) -> Option<VisualTarget> {
    match node {
        LayoutNode::Table(table) if !table.is_text_block() => Some(VisualTarget {
            id: table.id,
            page: table.page,
            bbox: table.bbox,
            is_table: true,
        }),
        LayoutNode::Image(img) if !is_image_subtle(&img.image) => Some(VisualTarget {
            id: img.id,
            page: img.page,
            bbox: img.image.bbox,
            is_table: false,
        }),
        LayoutNode::Figure(fig) => Some(VisualTarget {
            id: fig.id,
            page: fig.page,
            bbox: fig.bbox,
            is_table: false,
        }),
        LayoutNode::LineArt(art) if is_captionable_line_art(art.bbox) => Some(VisualTarget {
            id: art.id,
            page: art.page,
            bbox: art.bbox,
            is_table: false,
        }),
        _ => None,
    }
}

fn is_captionable_line_art(bbox: BBox) -> bool {
    let w = bbox.width().0;
    let h = bbox.height().0;
    if w < 40.0 || h < 30.0 {
        return false;
    }
    let ratio = w.min(h) / w.max(h);
    ratio >= 0.1
}

pub fn is_image_subtle(image: &ImageBox) -> bool {
    let width = image.bbox.width().0;
    let height = image.bbox.height().0;
    if are_close_eps(width, 0.0, EPSILON) || are_close_eps(height, 0.0, EPSILON) {
        return true;
    }
    let ratio = width.min(height) / width.max(height);
    ratio < SUBTLE_IMAGE_RATIO_THRESHOLD
}

pub fn is_text_not_contained_in_target(target_bbox: BBox, para: &Paragraph) -> bool {
    let size = para.font_size().0;
    !target_bbox.contains_with_margin(
        para.bbox,
        size * CAPTION_HORIZONTAL_OFFSET_RATIO,
        size * CAPTION_VERTICAL_OFFSET_RATIO,
    )
}

fn node_caption_probability(node: &LayoutNode, target: VisualTarget) -> f32 {
    match node {
        LayoutNode::Paragraph(para) => {
            if target.is_table {
                table_caption_probability(para, target.page, target.bbox)
            } else {
                image_caption_probability(para, target.page, target.bbox)
            }
        }
        _ => 0.0,
    }
}

pub fn image_caption_probability(para: &Paragraph, image_page: PageIndex, image_bbox: BBox) -> f32 {
    let text = para.text();
    if parse_caption_label(&text).is_none() && crate::layout::features::is_body_prose(&text) {
        return 0.0;
    }
    if let Some(line) = para.first_line() {
        let text = line.text();
        if parse_caption_label(&text).is_none()
            && text
                .char_indices()
                .any(|(i, ch)| ch.is_whitespace() && parse_caption_label(&text[i..]).is_some())
        {
            return 0.0;
        }
    }
    let content_prob = caption_content_probability(para, false);
    let lines_prob = lines_number_caption_probability(para);
    let vertical_prob = caption_vertical_probability(para, image_page, image_bbox);
    let horizontal_prob = caption_horizontal_probability(para, image_bbox);
    let normal = vertical_prob * horizontal_prob * lines_prob + content_prob;

    let side = if content_prob > EPSILON {
        side_caption_horizontal_probability(para, image_bbox)
            * side_caption_vertical_probability(para, image_page, image_bbox)
            * side_caption_spacing_probability(para, image_bbox)
            * lines_prob
            + content_prob
    } else {
        0.0
    };
    normal.max(side).min(1.0)
}

pub fn table_caption_probability(para: &Paragraph, table_page: PageIndex, table_bbox: BBox) -> f32 {
    // Reuse the first-line text already needed by lexical caption scoring.
    let content_prob = if let Some(first_line) = para.first_line() {
        let text = first_line.text();
        if para.lines.len() == 1
            && text.trim_end().ends_with(['.', '。', '!', '！', '?', '？'])
            && parse_caption_label(&text).is_none()
            && crate::layout::features::is_body_prose(&text)
        {
            return 0.0;
        }
        matcher::caption_content_probability_from_text(&text, true)
    } else {
        0.0
    };
    let prob = caption_vertical_probability(para, table_page, table_bbox)
        * caption_horizontal_probability(para, table_bbox)
        * lines_number_caption_probability(para)
        + content_prob;
    prob.min(1.0)
}

fn lines_number_caption_probability(para: &Paragraph) -> f32 {
    let extra = para.lines.len().saturating_sub(1) as f32;
    (1.0 - CAPTION_PARAMS[7] * extra * extra).max(0.0)
}

fn caption_vertical_probability(
    para: &Paragraph,
    target_page: PageIndex,
    target_bbox: BBox,
) -> f32 {
    if para.page != para.last_page() || para.page != target_page {
        return 0.0;
    }
    let font_size = para.font_size().0;
    if font_size <= 0.0 {
        return 0.0;
    }
    if para.last_baseline().0 > target_bbox.top.0 + FLOATING_POINT_EPS {
        return uniform_probability(
            INTERVAL_BEFORE_IMAGE,
            (para.bbox.bottom.0 - target_bbox.top.0) / font_size,
            INTERVAL_STANDARD,
        );
    }
    if para.first_baseline().0 < target_bbox.bottom.0 - FLOATING_POINT_EPS {
        return uniform_probability(
            INTERVAL_AFTER_IMAGE,
            (target_bbox.bottom.0 - para.bbox.top.0) / font_size,
            INTERVAL_STANDARD,
        );
    }
    0.0
}

pub fn caption_horizontal_probability(para: &Paragraph, target_bbox: BBox) -> f32 {
    if box_contains_para(target_bbox, para) && are_strong_center_overlapping(para, target_bbox) {
        return CAPTION_PARAMS[0];
    }
    if box_contains_para(target_bbox, para) && are_center_overlapping(para, target_bbox) {
        return CAPTION_PARAMS[1];
    }
    if para_contains_box(para, target_bbox) && are_strong_center_overlapping(para, target_bbox) {
        return CAPTION_PARAMS[2];
    }
    if para_contains_box(para, target_bbox) && are_center_overlapping(para, target_bbox) {
        return CAPTION_PARAMS[3];
    }
    0.0
}

fn box_contains_para(target: BBox, para: &Paragraph) -> bool {
    let tol = WITH_TOLERANCE_FACTOR * para.font_size().0;
    para.bbox.left.0 + tol > target.left.0 && para.bbox.right.0 < target.right.0 + tol
}

fn para_contains_box(para: &Paragraph, target: BBox) -> bool {
    let tol = WITH_TOLERANCE_FACTOR * para.font_size().0;
    target.left.0 + tol > para.bbox.left.0 && target.right.0 < para.bbox.right.0 + tol
}

fn are_strong_center_overlapping(para: &Paragraph, target: BBox) -> bool {
    let tol = WITH_TOLERANCE_FACTOR * para.font_size().0;
    let text_center = para.bbox.center().0.0;
    let target_center = target.center().0.0;
    if text_center + tol > target.right.0 || text_center < target.left.0 + tol {
        return false;
    }
    if target_center + tol > para.bbox.right.0 || target_center < para.bbox.left.0 + tol {
        return false;
    }
    true
}

fn are_center_overlapping(para: &Paragraph, target: BBox) -> bool {
    let tol = WITH_TOLERANCE_FACTOR * para.font_size().0;
    let text_center = para.bbox.center().0.0;
    let target_center = target.center().0.0;
    (text_center + tol < target.right.0 && text_center > target.left.0 + tol)
        || (target_center + tol < para.bbox.right.0 && target_center > para.bbox.left.0 + tol)
}

fn side_caption_horizontal_probability(para: &Paragraph, target: BBox) -> f32 {
    if para.bbox.left.0 > target.right.0 || para.bbox.right.0 < target.left.0 {
        1.0
    } else {
        0.0
    }
}

fn side_caption_vertical_probability(
    para: &Paragraph,
    target_page: PageIndex,
    target: BBox,
) -> f32 {
    if para.page != para.last_page() || para.page != target_page {
        return 0.0;
    }
    if para.bbox.top.0 < target.top.0 - FLOATING_POINT_EPS
        && para.bbox.bottom.0 > target.bottom.0 + FLOATING_POINT_EPS
    {
        1.0
    } else {
        0.0
    }
}

fn side_caption_spacing_probability(para: &Paragraph, target: BBox) -> f32 {
    let font_size = para.font_size().0;
    if font_size <= 0.0 {
        return 0.0;
    }
    if para.bbox.left.0 > target.right.0 {
        return uniform_probability(
            INTERVAL_RIGHT_SIDE,
            (para.bbox.left.0 - target.right.0) / font_size,
            INTERVAL_STANDARD,
        );
    }
    if para.bbox.right.0 < target.left.0 {
        return uniform_probability(
            INTERVAL_LEFT_SIDE,
            (target.left.0 - para.bbox.right.0) / font_size,
            INTERVAL_STANDARD,
        );
    }
    0.0
}

pub fn is_caption_first_child(caption: Option<BBox>, parent: Option<BBox>) -> bool {
    let (Some(caption), Some(parent)) = (caption, parent) else {
        return true;
    };
    let (cap_cx, cap_cy) = caption.center();
    let (par_cx, par_cy) = parent.center();
    if cap_cy.0 > parent.top.0 {
        true
    } else if cap_cy.0 < parent.bottom.0 {
        false
    } else if cap_cx.0 >= parent.left.0 && cap_cx.0 <= parent.right.0 {
        cap_cy.0 >= par_cy.0
    } else {
        cap_cx.0 < par_cx.0
    }
}

pub fn caption_bbox_for_node(node: &LayoutNode) -> BBox {
    node.bbox()
}
