use crate::{
    layout::features::{
        BaseLine, ProtectedTextSummary, classify_page_text_roles,
        classify_page_text_roles_with_images, estimate_page_body_font_size,
    },
    model::BBox,
};

pub(super) use crate::layout::features::ProtectedTextSummary as ProtectedTextRegions;

pub(super) fn collect_protected_regions(lines: &[BaseLine]) -> ProtectedTextRegions {
    let body_font = estimate_page_body_font_size(lines);
    let (_, summary): (_, ProtectedTextSummary) = classify_page_text_roles(lines, body_font);
    summary
}

pub(super) fn collect_protected_regions_with_images(
    lines: &[BaseLine],
    figure_image_boxes: &[BBox],
) -> (f32, ProtectedTextRegions) {
    let body_font = estimate_page_body_font_size(lines);
    let (_, summary): (_, ProtectedTextSummary) =
        classify_page_text_roles_with_images(lines, body_font, figure_image_boxes);
    (body_font, summary)
}
