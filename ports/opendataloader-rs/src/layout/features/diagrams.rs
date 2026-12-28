use super::{BaseLine, CaptionAnchor};
use crate::{
    layout::{caption::CaptionKind, filter::FilteredPage},
    model::BBox,
};

/// A closed drawing frame with a figure caption and many independent graphics is
/// an atomic diagram, not a collection of small tables made out of its symbols.
pub(super) fn framed_diagrams(
    page: &FilteredPage,
    frames: &[BBox],
    lines: &[BaseLine],
    captions: &[CaptionAnchor],
    table_boxes: &[BBox],
    protected_boxes: &[BBox],
) -> Vec<BBox> {
    let mut result: Vec<BBox> = Vec::new();
    for &frame in frames {
        if frame.width().0 < 140.0 || frame.height().0 < 95.0 {
            continue;
        }
        let Some(caption) = matching_figure_caption(frame, captions) else {
            continue;
        };
        if !is_diagram_frame(page, frame, lines) {
            continue;
        }
        let merged = merge_sibling_panel_frames(frame, caption, frames, lines);
        if !result
            .iter()
            .any(|other| merged.intersection_percent(*other) > 0.85)
        {
            result.push(merged);
        }
    }
    if result.is_empty()
        && let Some(region) =
            label_dominated_figure(page, lines, captions, table_boxes, protected_boxes)
    {
        result.push(region);
    }
    result
}

fn matching_figure_caption(frame: BBox, captions: &[CaptionAnchor]) -> Option<&CaptionAnchor> {
    captions.iter().find(|caption| {
        caption.kind == CaptionKind::Figure
            && caption.bbox.horizontal_overlap(frame) > 0.0
            && (frame.bottom.0 - caption.bbox.top.0).abs() < caption.font_size.max(8.0) * 4.0
    })
}

fn is_diagram_frame(page: &FilteredPage, frame: BBox, lines: &[BaseLine]) -> bool {
    let (labels, prose) = count_frame_text(frame, lines);
    let graphics = page
        .lines
        .iter()
        .filter(|line| frame.contains_center_of(line.bbox()))
        .count()
        + page
            .chart_line_arts
            .iter()
            .filter(|&&bbox| frame.contains_center_of(bbox))
            .count();
    labels >= 8 && prose <= 2 && graphics >= 20
}

fn count_frame_text(frame: BBox, lines: &[BaseLine]) -> (usize, usize) {
    let mut labels = 0;
    let mut prose = 0;
    for line in lines
        .iter()
        .filter(|line| frame.contains_center_of(line.bbox))
    {
        if line.text.chars().filter(|c| !c.is_whitespace()).count() <= 42 {
            labels += 1;
        } else if super::is_body_prose(&line.text) {
            prose += 1;
        }
    }
    (labels, prose)
}

fn merge_sibling_panel_frames(
    seed: BBox,
    caption: &CaptionAnchor,
    frames: &[BBox],
    lines: &[BaseLine],
) -> BBox {
    let mut merged = seed;
    for &peer in frames {
        if peer.width().0 < 60.0 || peer.height().0 < 70.0 {
            continue;
        }
        let v_overlap = (seed.top.0.min(peer.top.0) - seed.bottom.0.max(peer.bottom.0)).max(0.0);
        let max_h = seed.height().0.max(peer.height().0).max(1.0);
        if v_overlap / max_h < 0.75 || caption.bbox.horizontal_overlap(peer) <= 0.0 {
            continue;
        }
        let (_, prose) = count_frame_text(peer, lines);
        if prose <= 2 {
            merged = merged.union(peer);
        }
    }
    merged
}

fn label_dominated_figure(
    page: &FilteredPage,
    lines: &[BaseLine],
    captions: &[CaptionAnchor],
    table_boxes: &[BBox],
    protected_boxes: &[BBox],
) -> Option<BBox> {
    if captions.len() != 1 || captions[0].kind != CaptionKind::Figure || page.lines.len() < 16 {
        return None;
    }
    let caption = &captions[0];
    let mut top = page.page_box.top.0 - page.page_box.height().0 * 0.07;
    for &barrier in table_boxes.iter().chain(protected_boxes.iter()) {
        if barrier.bottom.0 > caption.bbox.top.0 + 3.0 {
            top = top.min(barrier.bottom.0 - 2.0);
        }
    }
    if top - (caption.bbox.top.0 + 3.0) < 140.0 {
        return None;
    }
    let corridor = BBox::new(
        page.page_box.left.0,
        caption.bbox.top.0 + 3.0,
        page.page_box.right.0,
        top,
    );
    let inside_table = |b: BBox| {
        table_boxes
            .iter()
            .any(|&tb| b.intersection_percent(tb) > 0.25 || tb.contains_center_of(b))
    };
    let has_corridor_prose = lines.iter().any(|line| {
        corridor.contains_center_of(line.bbox)
            && !line.text.trim().is_empty()
            && !inside_table(line.bbox)
            && (super::is_body_prose(&line.text) || line.text.trim().chars().count() >= 45)
    });
    if has_corridor_prose {
        return None;
    }
    let labels: Vec<_> = page
        .spans
        .iter()
        .filter(|s| {
            corridor.contains_center_of(s.bbox) && !s.is_whitespace_only() && !inside_table(s.bbox)
        })
        .collect();
    if labels.len() < 30 || labels.iter().any(|s| s.text.chars().count() >= 45) {
        return None;
    }
    let graphics: Vec<_> = page
        .lines
        .iter()
        .map(|l| l.bbox())
        .chain(page.chart_line_arts.iter().copied())
        .chain(
            page.rects
                .iter()
                .filter(|r| !r.fill_color.is_transparent())
                .map(|r| r.bbox),
        )
        .filter(|&b| {
            corridor.contains_box(b) && b.area() < page.page_box.area() * 0.7 && !inside_table(b)
        })
        .collect();
    if graphics.len() < 16 {
        return None;
    }
    let core = graphics.into_iter().reduce(BBox::union)?;
    if core.width().0 < 140.0 || core.height().0 < 140.0 {
        return None;
    }
    let region = labels.iter().fold(core, |b, s| b.union(s.bbox));
    let hits_table = table_boxes.iter().any(|&tb| {
        tb.intersection_percent(region) > 0.20 || region.intersection_percent(tb) > 0.20
    });
    (!hits_table && region.area() < page.page_box.area() * 0.85).then_some(region)
}
