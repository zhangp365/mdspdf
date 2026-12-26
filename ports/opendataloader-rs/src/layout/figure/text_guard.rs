use crate::layout::features::{
    BaseLine, ProtectedTextSummary, classify_page_text_roles, estimate_page_body_font_size,
};

pub(super) use crate::layout::features::ProtectedTextSummary as ProtectedTextRegions;

pub(super) fn collect_protected_regions(lines: &[BaseLine]) -> ProtectedTextRegions {
    let body_font = estimate_page_body_font_size(lines);
    let (_, summary): (_, ProtectedTextSummary) = classify_page_text_roles(lines, body_font);
    summary
}
