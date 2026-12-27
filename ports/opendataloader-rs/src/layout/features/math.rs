use super::BaseLine;
use crate::{
    layout::{filter::FilteredPage, line::is_math_font_name},
    model::{BBox, StyledSpan},
};

/// A display equation is rendered atomically when its mathematical typography
/// cannot be represented by the flat inline script model. Inline prose and
/// table expressions are excluded; small attached scripts stay searchable text.
pub(super) fn display_regions(
    page: &FilteredPage,
    lines: &[BaseLine],
    tables: &[BBox],
) -> Vec<BBox> {
    let mut regions: Vec<BBox> = Vec::new();
    let equation_lines = super::group_spans_into_lines(page.page_box, &page.spans);
    for line in &equation_lines {
        if !line.text.contains('=')
            || super::is_body_prose(&line.text)
            || tables.iter().any(|&b| b.contains_center_of(line.bbox))
        {
            continue;
        }
        let spans: Vec<_> = line
            .span_indices
            .iter()
            .filter_map(|i| page.spans.get(i.0))
            .collect();
        let math_chars: usize = spans
            .iter()
            .filter(|s| is_math_font_name(&s.font_name))
            .map(|s| s.char_len())
            .sum();
        if math_chars < 3 || spans.iter().any(|s| !math_component(s, line.font_size)) {
            continue;
        }
        let mut bbox = line.bbox;
        let pad = line.font_size.max(6.0) * 2.2;
        for _ in 0..3 {
            let probe = BBox::new(
                bbox.left.0 - pad,
                bbox.bottom.0 - pad,
                bbox.right.0 + pad,
                bbox.top.0 + pad,
            );
            let previous = bbox;
            for span in &page.spans {
                if probe.contains_center_of(span.bbox)
                    && math_component(span, line.font_size)
                    && !lines.iter().any(|line| {
                        super::is_body_prose(&line.text) && line.bbox.contains_center_of(span.bbox)
                    })
                {
                    bbox = bbox.union(span.bbox);
                }
            }
            if bbox == previous {
                break;
            }
        }
        if bbox.height().0 < line.font_size * 1.3
            || bbox.height().0 > line.font_size * 8.0
            || tables.iter().any(|&b| b.overlap_area(bbox) > 1.0)
        {
            continue;
        }
        if let Some(existing) = regions.iter_mut().find(|b| b.overlap_area(bbox) > 0.0) {
            *existing = existing.union(bbox);
        } else {
            regions.push(bbox);
        }
    }
    regions
}

fn math_component(span: &StyledSpan, host_size: f32) -> bool {
    let text = span.text.trim();
    if text.is_empty() {
        return false;
    }
    is_math_font_name(&span.font_name)
        || span
            .font_name
            .as_bytes()
            .windows(3)
            .any(|part| part.eq_ignore_ascii_case(b"cmr"))
        || text.chars().all(|ch| !ch.is_alphabetic())
        || (span.font_size.0 < host_size * 0.85
            && text.chars().count() <= 8
            && !text.contains(' ')
            && !text.chars().any(|ch| matches!(ch, '\u{3400}'..='\u{9fff}')))
}
