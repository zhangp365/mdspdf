use super::filter::FilteredPage;
use super::text_utils::contrast_ratio_over;
use crate::model::{BBox, Bounded, LayoutNode, Rgba, StyledSpan, TextLine};
use std::collections::{HashMap, HashSet};

const MIN_REPEAT_PAGES: usize = 3;
const MIN_REPEAT_RATIO: f32 = 0.5;
const BODY_MIN_Y_RATIO: f32 = 0.12;
const BODY_MAX_Y_RATIO: f32 = 0.88;
const MAX_WATERMARK_ALPHA: u8 = 140;
const MAX_WATERMARK_CONTRAST: f32 = 2.5;
const MIN_LARGE_OVERLAP_FONT_PT: f32 = 24.0;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct RepeatedLineKey {
    text: String,
    cx_bucket: i32,
    cy_bucket: i32,
    fs_bucket: i32,
}

#[derive(Default)]
struct RepeatStats {
    pages: HashSet<usize>,
    suspicious_hits: usize,
}

pub(crate) fn filter_repeated_body_watermark_spans(pages: &mut [FilteredPage]) {
    let total_pages = pages.len();
    if total_pages < MIN_REPEAT_PAGES {
        return;
    }
    let mut groups: HashMap<RepeatedLineKey, RepeatStats> = HashMap::new();
    for (page_idx, page) in pages.iter().enumerate() {
        collect_page_span_candidates(page_idx, &page.spans, page.page_box, &mut groups);
    }
    let min_pages = MIN_REPEAT_PAGES.max((total_pages as f32 * MIN_REPEAT_RATIO).ceil() as usize);
    let watermark_keys: HashSet<RepeatedLineKey> = groups
        .into_iter()
        .filter(|(_, stats)| stats.pages.len() >= min_pages && stats.suspicious_hits > 0)
        .map(|(key, _)| key)
        .collect();
    if watermark_keys.is_empty() {
        return;
    }
    for page in pages.iter_mut() {
        let page_box = page.page_box;
        page.spans.retain(|span| {
            span_key(span, page_box).is_none_or(|key| !watermark_keys.contains(&key))
        });
    }
}

fn collect_page_span_candidates(
    page_idx: usize,
    spans: &[StyledSpan],
    page_box: BBox,
    groups: &mut HashMap<RepeatedLineKey, RepeatStats>,
) {
    for (idx, span) in spans.iter().enumerate() {
        let Some(key) = span_key(span, page_box) else {
            continue;
        };
        let suspicious = has_span_watermark_cue(span, idx, spans);
        let entry = groups.entry(key).or_default();
        entry.pages.insert(page_idx);
        if suspicious {
            entry.suspicious_hits += 1;
        }
    }
}

fn span_key(span: &StyledSpan, page_box: BBox) -> Option<RepeatedLineKey> {
    if span.is_hidden {
        return None;
    }
    build_body_key(span.text.trim(), span.bbox, span.font_size.0, page_box)
}

fn build_body_key(
    trimmed: &str,
    bbox: BBox,
    font_size: f32,
    page_box: BBox,
) -> Option<RepeatedLineKey> {
    if trimmed.is_empty() || trimmed.len() > 160 {
        return None;
    }
    let page_w = page_box.width().0;
    let page_h = page_box.height().0;
    if page_w <= 1.0 || page_h <= 1.0 {
        return None;
    }
    let center = bbox.center();
    let rel_y = (center.1.0 - page_box.bottom.0) / page_h;
    if !(BODY_MIN_Y_RATIO..=BODY_MAX_Y_RATIO).contains(&rel_y) {
        return None;
    }
    let rel_x = (center.0.0 - page_box.left.0) / page_w;
    Some(RepeatedLineKey {
        text: trimmed.to_owned(),
        cx_bucket: (rel_x * 20.0).round() as i32,
        cy_bucket: (rel_y * 20.0).round() as i32,
        fs_bucket: (font_size / 2.0).round() as i32,
    })
}

fn has_span_watermark_cue(span: &StyledSpan, self_idx: usize, spans: &[StyledSpan]) -> bool {
    let rem = span.rotation.0.rem_euclid(90.0);
    if rem.min(90.0 - rem) >= 10.0 {
        return true;
    }
    if span.fill_color.a <= MAX_WATERMARK_ALPHA
        || contrast_ratio_over(span.fill_color, Rgba::WHITE) < MAX_WATERMARK_CONTRAST
    {
        return true;
    }
    let lower = span.text.to_ascii_lowercase();
    let stamp_text = lower.contains("preview")
        || lower.contains("watermark")
        || lower.contains("standards.iteh.ai")
        || lower.contains("confidential")
        || lower.contains("do not distribute");
    if stamp_text {
        return true;
    }
    spans.iter().enumerate().any(|(idx, other)| {
        idx != self_idx
            && !other.is_hidden
            && !other.text.trim().is_empty()
            && span.bbox.overlaps(other.bbox)
            && span.bbox.overlap_ratio(other.bbox) > 0.05
    })
}

pub fn filter_repeated_body_watermarks(
    page_nodes: &mut [Vec<LayoutNode>],
    page_boxes: &[Option<BBox>],
) {
    let total_pages = page_nodes.len();
    if total_pages < MIN_REPEAT_PAGES {
        return;
    }
    let mut groups: HashMap<RepeatedLineKey, RepeatStats> = HashMap::new();
    for (page_idx, nodes) in page_nodes.iter().enumerate() {
        let Some(page_box) = page_boxes.get(page_idx).copied().flatten() else {
            continue;
        };
        collect_page_candidates(page_idx, nodes, page_box, &mut groups);
    }
    let min_pages = MIN_REPEAT_PAGES.max((total_pages as f32 * MIN_REPEAT_RATIO).ceil() as usize);
    let watermark_keys: HashSet<RepeatedLineKey> = groups
        .into_iter()
        .filter(|(_, stats)| stats.pages.len() >= min_pages && stats.suspicious_hits > 0)
        .map(|(key, _)| key)
        .collect();
    if watermark_keys.is_empty() {
        return;
    }
    for (page_idx, nodes) in page_nodes.iter_mut().enumerate() {
        let Some(page_box) = page_boxes.get(page_idx).copied().flatten() else {
            continue;
        };
        nodes.retain(|node| {
            let LayoutNode::TextLine(line) = node else {
                return true;
            };
            line_key(line, page_box).is_none_or(|key| !watermark_keys.contains(&key))
        });
    }
}

fn collect_page_candidates(
    page_idx: usize,
    nodes: &[LayoutNode],
    page_box: BBox,
    groups: &mut HashMap<RepeatedLineKey, RepeatStats>,
) {
    for (idx, node) in nodes.iter().enumerate() {
        let LayoutNode::TextLine(line) = node else {
            continue;
        };
        let Some(key) = line_key(line, page_box) else {
            continue;
        };
        let suspicious = has_watermark_visual_cue(line, idx, nodes);
        let entry = groups.entry(key).or_default();
        entry.pages.insert(page_idx);
        if suspicious {
            entry.suspicious_hits += 1;
        }
    }
}

fn line_key(line: &TextLine, page_box: BBox) -> Option<RepeatedLineKey> {
    let text = line.text();
    build_body_key(text.trim(), line.bbox, line.font_size.0, page_box)
}

fn has_watermark_visual_cue(line: &TextLine, self_idx: usize, nodes: &[LayoutNode]) -> bool {
    let mut faint = false;
    let mut diagonal = false;
    for span in &line.spans {
        if span.text.trim().is_empty() {
            continue;
        }
        let rem = span.rotation.0.rem_euclid(90.0);
        if rem.min(90.0 - rem) >= 10.0 {
            diagonal = true;
        }
        if span.fill_color.a <= MAX_WATERMARK_ALPHA
            || contrast_ratio_over(span.fill_color, Rgba::WHITE) < MAX_WATERMARK_CONTRAST
        {
            faint = true;
        }
    }
    if faint || diagonal {
        return true;
    }
    if line.font_size.0 < MIN_LARGE_OVERLAP_FONT_PT {
        return false;
    }
    nodes.iter().enumerate().any(|(idx, other)| {
        idx != self_idx
            && matches!(
                other,
                LayoutNode::TextLine(_) | LayoutNode::Paragraph(_) | LayoutNode::Table(_)
            )
            && line.bbox.overlaps(other.bbox())
    })
}
