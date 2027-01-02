use super::{BaseLine, CaptionAnchor};
use crate::{
    layout::{caption::CaptionKind, filter::FilteredPage, table::chart_guard},
    model::BBox,
};

pub(super) fn framed_diagrams(
    page: &FilteredPage,
    one_cell_frames: &[BBox],
    rect_frames: &[BBox],
    lines: &[BaseLine],
    captions: &[CaptionAnchor],
    table_boxes: &[BBox],
    protected_boxes: &[BBox],
) -> Vec<BBox> {
    let candidate_frames = collect_diagram_frame_candidates(page, one_cell_frames, rect_frames);
    let mut result: Vec<BBox> = Vec::new();
    for &frame in &candidate_frames {
        let Some(caption) = matching_figure_caption(frame, captions, protected_boxes) else {
            continue;
        };
        if matches_pure_axis_aligned_table(page, frame, table_boxes) {
            continue;
        }
        if !is_diagram_frame(page, frame, lines) {
            continue;
        }
        let merged = merge_sibling_panel_frames(frame, caption, &candidate_frames, lines);
        let with_legend =
            extend_frame_to_legend_above_caption(page, merged, caption, lines, protected_boxes);
        if !result
            .iter()
            .any(|other| with_legend.intersection_percent(*other) > 0.85)
        {
            result.push(with_legend);
        }
    }
    for region in label_dominated_figures(page, lines, captions, table_boxes, protected_boxes) {
        if !result.iter().any(|other| {
            region.intersection_percent(*other) > 0.50 || other.intersection_percent(region) > 0.50
        }) {
            result.push(region);
        }
    }
    result
}

fn collect_diagram_frame_candidates(
    page: &FilteredPage,
    one_cell_frames: &[BBox],
    rect_frames: &[BBox],
) -> Vec<BBox> {
    let page_area = page.page_box.area().max(1.0);
    let mut frames = Vec::new();
    let all_candidates = one_cell_frames
        .iter()
        .copied()
        .chain(rect_frames.iter().copied())
        .chain(page.line_arts.iter().copied())
        .chain(page.chart_line_arts.iter().copied());
    for frame in all_candidates {
        if frame.width().0 < 140.0 || frame.height().0 < 95.0 || frame.area() >= page_area * 0.88 {
            continue;
        }
        if !frames
            .iter()
            .any(|&other: &BBox| frame.is_close_to(other, 4.0))
        {
            frames.push(frame);
        }
    }
    frames
}

fn matching_figure_caption<'a>(
    frame: BBox,
    captions: &'a [CaptionAnchor],
    protected_boxes: &[BBox],
) -> Option<&'a CaptionAnchor> {
    captions.iter().find(|caption| {
        if caption.kind != CaptionKind::Figure || caption.bbox.horizontal_overlap(frame) <= 0.0 {
            return false;
        }
        let gap = frame.bottom.0 - caption.bbox.top.0;
        let tight_limit = caption.font_size.max(8.0) * 4.0;
        let above_gap = caption.bbox.bottom.0 - frame.top.0;
        if gap.abs() < tight_limit || (0.0..tight_limit).contains(&above_gap) {
            return true;
        }
        let legend_limit = caption.font_size.max(8.0) * 11.0;
        if gap > 0.0 && gap <= legend_limit {
            let band = BBox::new(
                frame.left.0,
                caption.bbox.top.0 + 1.0,
                frame.right.0,
                frame.bottom.0 - 1.0,
            );
            return !protected_boxes
                .iter()
                .any(|&p| p.intersection_percent(band) > 0.25);
        }
        false
    })
}

fn extend_frame_to_legend_above_caption(
    page: &FilteredPage,
    frame: BBox,
    caption: &CaptionAnchor,
    lines: &[BaseLine],
    protected_boxes: &[BBox],
) -> BBox {
    let gap = frame.bottom.0 - caption.bbox.top.0;
    if gap <= caption.font_size.max(8.0) * 3.0 {
        return frame;
    }
    let band = BBox::new(
        frame.left.0,
        caption.bbox.top.0 + 2.0,
        frame.right.0,
        frame.bottom.0,
    );
    if protected_boxes
        .iter()
        .any(|&p| p.intersection_percent(band) > 0.20)
    {
        return frame;
    }
    let has_legend_graphics = page.rects.iter().any(|r| band.contains_center_of(r.bbox))
        || page.lines.iter().any(|l| band.contains_center_of(l.bbox()));
    let has_prose = lines
        .iter()
        .any(|l| band.contains_center_of(l.bbox) && super::is_body_prose(&l.text));
    if !has_legend_graphics || has_prose {
        return frame;
    }
    let mut out = frame;
    for r in &page.rects {
        if band.contains_center_of(r.bbox) {
            out = out.union(r.bbox);
        }
    }
    for l in lines {
        if band.contains_center_of(l.bbox) {
            out = out.union(l.bbox);
        }
    }
    out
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
            .count()
        + page
            .rects
            .iter()
            .filter(|r| !r.fill_color.is_transparent() && frame.contains_center_of(r.bbox))
            .count();
    labels >= 8 && prose <= 2 && graphics >= 16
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

fn matches_pure_axis_aligned_table(page: &FilteredPage, frame: BBox, table_boxes: &[BBox]) -> bool {
    let Some(&table_box) = table_boxes
        .iter()
        .find(|&&tb| frame.intersection_percent(tb) > 0.75)
    else {
        return false;
    };
    let has_internal_vector_art = page
        .chart_line_arts
        .iter()
        .chain(page.line_arts.iter())
        .any(|&art| !art.is_close_to(table_box, 4.0) && table_box.contains_center_of(art));
    !has_internal_vector_art
}

fn label_dominated_figures(
    page: &FilteredPage,
    lines: &[BaseLine],
    captions: &[CaptionAnchor],
    table_boxes: &[BBox],
    protected_boxes: &[BBox],
) -> Vec<BBox> {
    let page_w = page.page_box.width().0;
    let real_tables: Vec<BBox> = table_boxes
        .iter()
        .copied()
        .filter(|&tb| {
            tb.width().0 >= page_w * 0.28 || chart_guard::has_nearby_table_caption(tb, &page.spans)
        })
        .collect();
    let mut out = Vec::new();
    for caption in captions.iter().filter(|c| c.kind == CaptionKind::Figure) {
        for side in [CaptionSide::BelowFigure, CaptionSide::AboveFigure] {
            if let Some(region) = label_dominated_for_caption(
                page,
                lines,
                caption,
                captions,
                &real_tables,
                protected_boxes,
                side,
            ) {
                out.push(region);
                break;
            }
        }
    }
    out
}

fn is_figure_source_or_note_line(text: &str) -> bool {
    let trimmed = text.trim_start();
    let lower = trimmed.to_ascii_lowercase();
    lower.starts_with("source:")
        || lower.starts_with("sources:")
        || lower.starts_with("note:")
        || lower.starts_with("notes:")
        || trimmed.starts_with("资料来源")
        || trimmed.starts_with("数据来源")
        || trimmed.starts_with("来源：")
        || trimmed.starts_with("来源:")
}

#[derive(Clone, Copy)]
enum CaptionSide {
    BelowFigure,
    AboveFigure,
}

#[allow(clippy::too_many_arguments)]
fn label_dominated_for_caption(
    page: &FilteredPage,
    lines: &[BaseLine],
    caption: &CaptionAnchor,
    all_captions: &[CaptionAnchor],
    real_tables: &[BBox],
    protected_boxes: &[BBox],
    side: CaptionSide,
) -> Option<BBox> {
    let margin = page.page_box.height().0 * 0.07;
    let (mut bottom, mut top) = match side {
        CaptionSide::BelowFigure => (caption.bbox.top.0 + 3.0, page.page_box.top.0 - margin),
        CaptionSide::AboveFigure => (page.page_box.bottom.0 + margin, caption.bbox.bottom.0 - 3.0),
    };
    let barriers = real_tables
        .iter()
        .chain(protected_boxes.iter())
        .copied()
        .chain(
            all_captions
                .iter()
                .filter(|other| other.bbox != caption.bbox)
                .map(|other| other.bbox),
        )
        .chain(
            lines
                .iter()
                .filter(|line| {
                    matches!(side, CaptionSide::AboveFigure)
                        && is_figure_source_or_note_line(&line.text)
                })
                .map(|line| line.bbox),
        );
    for barrier in barriers {
        match side {
            CaptionSide::BelowFigure if barrier.bottom.0 > caption.bbox.top.0 + 3.0 => {
                top = top.min(barrier.bottom.0 - 2.0);
            }
            CaptionSide::AboveFigure if barrier.top.0 < caption.bbox.bottom.0 - 3.0 => {
                bottom = bottom.max(barrier.top.0 + 2.0);
            }
            _ => {}
        }
    }
    if top - bottom < 120.0 {
        return None;
    }
    let corridor = BBox::new(page.page_box.left.0, bottom, page.page_box.right.0, top);
    let inside_table = |b: BBox| {
        real_tables
            .iter()
            .any(|&tb| b.intersection_percent(tb) > 0.25 || tb.contains_center_of(b))
    };
    let has_corridor_prose = lines.iter().any(|line| {
        corridor.contains_center_of(line.bbox)
            && !line.text.trim().is_empty()
            && !inside_table(line.bbox)
            && !is_subfigure_label(&line.text)
            && (super::is_body_prose(&line.text) || line.text.trim().chars().count() >= 55)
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
    if labels.len() < 24 || labels.iter().any(|s| s.text.chars().count() >= 55) {
        return None;
    }
    let graphics: Vec<_> = page
        .lines
        .iter()
        .map(|l| l.bbox())
        .chain(page.chart_line_arts.iter().copied())
        .chain(page.line_arts.iter().copied())
        .chain(
            page.rects
                .iter()
                .filter(|r| !r.fill_color.is_transparent())
                .map(|r| r.bbox),
        )
        .filter(|&b| {
            corridor.contains_box(b) && b.area() < page.page_box.area() * 0.8 && !inside_table(b)
        })
        .collect();
    if graphics.len() < 16 {
        return None;
    }
    let core = graphics.into_iter().reduce(BBox::union)?;
    if core.width().0 < 140.0 || core.height().0 < 120.0 {
        return None;
    }
    let region = labels.iter().fold(core, |b, s| b.union(s.bbox));
    let hits_table = real_tables.iter().any(|&tb| {
        tb.intersection_percent(region) > 0.20 || region.intersection_percent(tb) > 0.20
    });
    (!hits_table && region.area() < page.page_box.area() * 0.88).then_some(region)
}

fn is_subfigure_label(text: &str) -> bool {
    let t = text.trim();
    t.starts_with('(')
        && t.len() >= 4
        && t.as_bytes()[1].is_ascii_lowercase()
        && t.as_bytes()[2] == b')'
}
