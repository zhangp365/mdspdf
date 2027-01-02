pub(crate) mod base_lines;
mod diagrams;
pub(crate) mod geometry;
mod math;
pub(crate) mod text_roles;

pub(crate) use base_lines::{BaseLine, group_spans_into_column_lines, group_spans_into_lines};
pub(crate) use geometry::{
    coalesce_adjacent_same_color_rects, detect_rect_frames, is_cad_blueprint_page,
};
pub(crate) use text_roles::{
    CaptionAnchor, ProtectedTextSummary, ProvisionalTextRole, classify_page_text_roles,
    classify_page_text_roles_with_images, collect_caption_anchors, detect_toc_regions,
    estimate_page_body_font_size, is_body_prose, is_prose_sentence,
};

use crate::{
    layout::{
        filter::FilteredPage,
        line,
        table::{chart_guard, grid},
    },
    model::{BBox, FillGeometry, FilledRect, LayoutConfig},
};

pub(crate) struct PreparedPageGrid {
    pub caption_anchors: Vec<CaptionAnchor>,
    pub used_lines: Vec<bool>,
    pub coalesced_rects: Vec<FilledRect>,
    pub rect_frames: Vec<BBox>,
    pub detected_grids: Vec<grid::DetectedGrid>,
    pub rejected_chart_grids: Vec<BBox>,
    pub one_cell_frames: Vec<BBox>,
    pub framed_chart_boxes: Vec<BBox>,
    pub is_cad_blueprint: bool,
}

pub(crate) struct PageFeatures<'a> {
    pub filtered: &'a FilteredPage,
    pub page_box: BBox,
    pub used_lines: Vec<bool>,
    pub base_lines: Vec<BaseLine>,
    pub text_roles: Vec<ProvisionalTextRole>,
    pub protected_text: ProtectedTextSummary,
    pub caption_anchors: Vec<CaptionAnchor>,
    pub coalesced_rects: Vec<FilledRect>,
    pub rect_frames: Vec<BBox>,
    pub detected_grids: Vec<grid::DetectedGrid>,
    pub rejected_chart_grids: Vec<BBox>,
    pub one_cell_frames: Vec<BBox>,
    pub framed_chart_boxes: Vec<BBox>,
    pub is_cad_blueprint: bool,
    pub diagram_regions: Vec<BBox>,
    pub math_regions: Vec<BBox>,
    pub toc_regions: Vec<BBox>,
    pub has_dense_math: bool,
}

pub(crate) fn prepare_page_decorations_and_grids(
    filtered: &mut FilteredPage,
    config: &LayoutConfig,
) -> PreparedPageGrid {
    let caption_anchors = collect_caption_anchors(filtered.page_box, &filtered.spans);
    let is_cad_blueprint = is_cad_blueprint_page(filtered);
    if is_cad_blueprint {
        return PreparedPageGrid {
            caption_anchors,
            used_lines: vec![false; filtered.lines.len()],
            coalesced_rects: Vec::new(),
            rect_frames: Vec::new(),
            detected_grids: Vec::new(),
            rejected_chart_grids: Vec::new(),
            one_cell_frames: Vec::new(),
            framed_chart_boxes: Vec::new(),
            is_cad_blueprint: true,
        };
    }
    let coalesced_rects = coalesce_adjacent_same_color_rects(&filtered.rects);
    let rect_frames = detect_rect_frames(&filtered.lines);
    let empty_used = vec![false; filtered.lines.len()];
    let initial_raw = grid::detect_page_grids_with_spans(
        filtered.page,
        filtered.page_box,
        &filtered.lines,
        &empty_used,
        &filtered.spans,
    )
    .grids;
    let mut protected_rules =
        derive_protected_form_rules(filtered, &initial_raw, &coalesced_rects, &caption_anchors);
    protected_rules.resize(filtered.lines.len(), false);
    for (index, line) in filtered.lines.iter().enumerate() {
        let bbox = line.bbox();
        if let Some(bg) = filtered
            .rects
            .iter()
            .filter(|r| {
                r.is_exact_rect
                    && !r.color_uncertain
                    && r.fill_color.a == 255
                    && r.bbox.contains_box(bbox)
                    && r.bbox.area() > bbox.area() * 2.0
            })
            .min_by(|a, b| a.bbox.area().total_cmp(&b.bbox.area()))
            && super::text_utils::contrast_ratio_over(line.color, bg.fill_color) < 1.8
        {
            protected_rules[index] = true;
        }
    }
    let used_lines = line::apply_text_decorations_with_protected_lines(
        &mut filtered.spans,
        &filtered.lines,
        config.detect_strikethrough,
        &protected_rules,
    );
    let grids_affected = initial_raw.iter().any(|g| {
        g.used_line_indices
            .iter()
            .any(|&idx| used_lines.get(idx).copied().unwrap_or(false))
    });
    let mut raw_grids = if grids_affected {
        grid::detect_page_grids_with_spans(
            filtered.page,
            filtered.page_box,
            &filtered.lines,
            &used_lines,
            &filtered.spans,
        )
        .grids
    } else {
        initial_raw
    };
    grid::complete_shaded_grids(filtered, &coalesced_rects, &mut raw_grids);
    let (mut detected_grids, rejected_chart_grids, one_cell_frames) =
        partition_detected_grids(filtered, raw_grids, &coalesced_rects, &caption_anchors);
    grid::refine_cell_geometry(&mut detected_grids, &coalesced_rects, &filtered.spans);
    let framed_chart_boxes = collect_framed_chart_boxes(filtered, &one_cell_frames, &rect_frames);
    PreparedPageGrid {
        caption_anchors,
        used_lines,
        coalesced_rects,
        rect_frames,
        detected_grids,
        rejected_chart_grids,
        one_cell_frames,
        framed_chart_boxes,
        is_cad_blueprint: false,
    }
}

fn collect_framed_chart_boxes(
    filtered: &FilteredPage,
    one_cell_frames: &[BBox],
    rect_frames: &[BBox],
) -> Vec<BBox> {
    let mut candidates: Vec<BBox> = one_cell_frames.to_vec();
    for &frame in rect_frames {
        if !candidates.iter().any(|b| b.is_close_to(frame, 3.0)) {
            candidates.push(frame);
        }
    }
    candidates
        .into_iter()
        .filter(|&frame| {
            chart_guard::is_framed_chart_region(
                frame,
                &filtered.spans,
                &filtered.rects,
                &filtered.chart_line_arts,
                &filtered.lines,
                &filtered.images,
            )
        })
        .collect()
}

fn derive_protected_form_rules(
    filtered: &FilteredPage,
    raw_grids: &[grid::DetectedGrid],
    coalesced_rects: &[FilledRect],
    caption_anchors: &[CaptionAnchor],
) -> Vec<bool> {
    let has_outline = filtered.rects.iter().any(|r| {
        matches!(r.geometry, FillGeometry::OpaqueApprox)
            && r.bbox.width().0 >= 40.0
            && r.bbox.height().0 >= 40.0
    });
    if raw_grids.is_empty() {
        return Vec::new();
    }
    let mut protected = vec![false; filtered.lines.len()];
    for g in raw_grids {
        if g.table.is_one_cell_table()
            || chart_guard::looks_like_chart_plot_grid_with_coalesced(
                &g.table,
                &filtered.spans,
                &filtered.rects,
                coalesced_rects,
                &filtered.chart_line_arts,
                caption_anchors,
            )
        {
            continue;
        }
        let matches_outline = has_outline
            && filtered.rects.iter().any(|r| {
                matches!(r.geometry, FillGeometry::OpaqueApprox)
                    && g.table.bbox.intersection_percent(r.bbox) > 0.95
                    && r.bbox.area() < g.table.bbox.area() * 1.25
            });
        for &idx in &g.used_line_indices {
            let line = &filtered.lines[idx];
            let bounds = line.bbox();
            let is_cell_wall = g.table.row_count() >= 2
                && g.table.col_count() >= 2
                && line.orientation == crate::model::LineOrientation::Horizontal
                && g.table
                    .y_coords
                    .iter()
                    .any(|&y| (y - bounds.center().1.0).abs() <= 1.5)
                && [bounds.left.0, bounds.right.0]
                    .iter()
                    .all(|&x| g.table.x_coords.iter().any(|&wall| (wall - x).abs() <= 1.5));
            if matches_outline || is_cell_wall {
                protected[idx] = true;
            }
        }
    }
    protected
}

fn partition_detected_grids(
    filtered: &FilteredPage,
    raw_grids: Vec<grid::DetectedGrid>,
    coalesced_rects: &[FilledRect],
    caption_anchors: &[CaptionAnchor],
) -> (Vec<grid::DetectedGrid>, Vec<BBox>, Vec<BBox>) {
    let mut detected = Vec::new();
    let mut rejected = Vec::new();
    let mut one_cell = Vec::new();
    for g in raw_grids {
        if chart_guard::looks_like_chart_plot_grid_with_coalesced(
            &g.table,
            &filtered.spans,
            &filtered.rects,
            coalesced_rects,
            &filtered.chart_line_arts,
            caption_anchors,
        ) {
            rejected.push(g.table.bbox);
        } else {
            if g.table.is_one_cell_table() {
                one_cell.push(g.table.bbox);
            }
            detected.push(g);
        }
    }
    (detected, rejected, one_cell)
}

impl<'a> PageFeatures<'a> {
    pub(crate) fn from_prepared(filtered: &'a FilteredPage, prepared: PreparedPageGrid) -> Self {
        let base_lines = group_spans_into_column_lines(filtered.page_box, &filtered.spans);
        let median_body_font = estimate_page_body_font_size(&base_lines);
        let page_area = filtered.page_box.area().max(1.0);
        let figure_image_boxes: Vec<BBox> = filtered
            .images
            .iter()
            .filter(|img| {
                img.bbox.area() < page_area * 0.70
                    && img.bbox.width().0 >= 40.0
                    && img.bbox.height().0 >= 30.0
            })
            .map(|img| img.bbox)
            .collect();
        let (mut text_roles, mut protected_text) = classify_page_text_roles_with_images(
            &base_lines,
            median_body_font,
            &figure_image_boxes,
        );
        let full_lines = group_spans_into_lines(filtered.page_box, &filtered.spans);
        let (_, toc_regions) = detect_toc_regions(&full_lines, filtered.page_box);
        if !toc_regions.is_empty() {
            for (idx, line) in base_lines.iter().enumerate() {
                if toc_regions
                    .iter()
                    .any(|&toc| line.bbox.intersection_percent(toc) >= 0.50)
                {
                    text_roles[idx] = ProvisionalTextRole::TocEntry;
                    protected_text.headings.retain(|&b| b != line.bbox);
                }
            }
        }
        let caption_anchors = prepared.caption_anchors;
        let table_boxes: Vec<_> = prepared
            .detected_grids
            .iter()
            .filter(|g| !g.table.is_one_cell_table())
            .map(|g| g.table.bbox)
            .collect();
        let protected_barriers: Vec<_> = protected_text
            .multi_line_prose
            .iter()
            .copied()
            .chain(protected_text.headings.iter().copied())
            .collect();
        let diagram_regions = diagrams::framed_diagrams(
            filtered,
            &prepared.one_cell_frames,
            &prepared.rect_frames,
            &base_lines,
            &caption_anchors,
            &table_boxes,
            &protected_barriers,
        );
        let math_regions =
            math::display_regions(filtered, &base_lines, &table_boxes, &protected_barriers);
        let has_dense_math = math::page_has_dense_math(filtered, &math_regions);
        let inside_diagram = |bbox: BBox| {
            diagram_regions
                .iter()
                .chain(&math_regions)
                .chain(&prepared.rejected_chart_grids)
                .any(|&frame| bbox.intersection_percent(frame) >= 0.95)
        };
        for (line, role) in base_lines.iter().zip(&mut text_roles) {
            if inside_diagram(line.bbox) {
                *role = ProvisionalTextRole::GraphicLabel;
            }
        }
        protected_text
            .multi_line_prose
            .retain(|&bbox| !inside_diagram(bbox));
        protected_text
            .single_line_prose
            .retain(|&bbox| !inside_diagram(bbox));
        protected_text
            .headings
            .retain(|&bbox| !inside_diagram(bbox));
        Self {
            filtered,
            page_box: filtered.page_box,
            used_lines: prepared.used_lines,
            base_lines,
            text_roles,
            protected_text,
            caption_anchors,
            coalesced_rects: prepared.coalesced_rects,
            rect_frames: prepared.rect_frames,
            detected_grids: prepared.detected_grids,
            rejected_chart_grids: prepared.rejected_chart_grids,
            one_cell_frames: prepared.one_cell_frames,
            framed_chart_boxes: prepared.framed_chart_boxes,
            is_cad_blueprint: prepared.is_cad_blueprint,
            diagram_regions,
            math_regions,
            toc_regions,
            has_dense_math,
        }
    }
}
