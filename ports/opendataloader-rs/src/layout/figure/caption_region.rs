use super::{caption, expand_bbox};
use crate::{
    layout::{
        color::is_near_white,
        features::{BaseLine, CaptionAnchor, PageFeatures, collect_caption_anchors, is_body_prose},
        filter::FilteredPage,
        table::chart_guard,
    },
    model::{BBox, StyledSpan},
};

#[derive(Clone, Copy)]
struct Graphic {
    bbox: BBox,
    kind: GraphicKind,
}

#[derive(Clone, Copy)]
enum GraphicKind {
    Image,
    Shape,
    Rule,
}

#[derive(Clone, Copy)]
struct FigureSearch<'a> {
    lines: &'a [BaseLine],
    captions: &'a [CaptionAnchor],
    prose: &'a [BBox],
    graphics: &'a [Graphic],
    tables: &'a [BBox],
    page_box: BBox,
}

#[derive(Clone, Copy)]
enum FigureSide {
    Above,
    Below,
}

impl FigureSide {
    fn map(self, bbox: BBox) -> BBox {
        match self {
            Self::Above => bbox,
            Self::Below => BBox::new(bbox.left.0, -bbox.top.0, bbox.right.0, -bbox.bottom.0),
        }
    }
}

impl GraphicKind {
    fn for_path(bbox: BBox) -> Self {
        if bbox.width().0 >= 0.5 && bbox.height().0 >= 0.5 {
            Self::Shape
        } else {
            Self::Rule
        }
    }
}

pub(super) fn figure_caption_boxes(page_box: BBox, spans: &[StyledSpan]) -> Vec<BBox> {
    collect_caption_anchors(page_box, spans)
        .into_iter()
        .filter(|anchor| anchor.kind == caption::CaptionKind::Figure)
        .map(|anchor| anchor.bbox)
        .collect()
}

pub(super) fn propose_caption_figures(features: &PageFeatures<'_>) -> Vec<BBox> {
    let captions = &features.caption_anchors;
    if !captions
        .iter()
        .any(|anchor| anchor.kind == caption::CaptionKind::Figure)
    {
        return Vec::new();
    }
    let lines = &features.base_lines;
    let protected = &features.protected_text;
    let page_w = features.page_box.width().0;
    let grid_tables: Vec<BBox> = features
        .detected_grids
        .iter()
        .filter(|g| {
            let is_paired_wide = features.detected_grids.iter().any(|other| {
                !other.table.is_one_cell_table()
                    && other.table.bbox != g.table.bbox
                    && other.table.bbox.top.0.min(g.table.bbox.top.0)
                        > other.table.bbox.bottom.0.max(g.table.bbox.bottom.0)
                    && other.table.bbox.horizontal_overlap(g.table.bbox) <= 0.0
                    && g.table.bbox.width().0 + other.table.bbox.width().0 >= page_w * 0.55
            });
            !g.table.is_one_cell_table()
                && (g.table.bbox.width().0 >= page_w * 0.55
                    || is_paired_wide
                    || chart_guard::has_nearby_table_caption(
                        g.table.bbox,
                        &features.filtered.spans,
                    ))
        })
        .map(|g| g.table.bbox)
        .collect();
    let graphics = collect_graphics(features.filtered, &grid_tables);
    let mut figures: Vec<BBox> = Vec::new();
    for caption in captions
        .iter()
        .filter(|anchor| anchor.kind == caption::CaptionKind::Figure)
    {
        let mut prose: Vec<BBox> = protected
            .single_line_prose
            .iter()
            .copied()
            .filter(|bbox| {
                !lines.iter().any(|line| {
                    line.bbox == *bbox && is_graphic_annotation(line, caption, &graphics)
                })
            })
            .collect();
        prose.extend(protected.multi_line_prose.iter().copied());
        prose.extend(protected.headings.iter().copied());
        let search = FigureSearch {
            lines,
            captions,
            prose: &prose,
            graphics: &graphics,
            tables: &grid_tables,
            page_box: features.page_box,
        };
        let available = |bbox: &BBox| {
            !figures
                .iter()
                .any(|&other| bbox.intersection_percent(other) > 0.5)
        };
        let above = figure_near_caption(caption, search, FigureSide::Above).filter(available);
        let below = figure_near_caption(caption, search, FigureSide::Below).filter(available);
        let Some(bbox) = above.or(below) else {
            continue;
        };
        let hits_heading = protected
            .headings
            .iter()
            .any(|h| h.intersection_percent(bbox) > 0.15);
        let hits_prose = prose.iter().any(|p| p.intersection_percent(bbox) > 0.20);
        if !hits_heading
            && !hits_prose
            && !figures
                .iter()
                .any(|&other| bbox.intersection_percent(other) > 0.5)
        {
            figures.push(bbox);
        }
    }
    figures
}

/// Repeated image columns in a captioned ruled table need one regional crop to
/// retain the relationship between pictures, waveforms, glyphs and text cells.
pub(super) fn propose_image_table_regions(features: &PageFeatures<'_>) -> Vec<BBox> {
    let mut found = Vec::new();
    for caption in features
        .caption_anchors
        .iter()
        .filter(|c| c.kind == caption::CaptionKind::Table)
    {
        let rules: Vec<_> = features
            .filtered
            .lines
            .iter()
            .filter(|l| {
                l.orientation == crate::model::LineOrientation::Horizontal
                    && l.bbox().width().0 >= features.page_box.width().0 * 0.5
                    && l.bbox().center().1.0 > caption.bbox.top.0
            })
            .collect();
        let bottom = rules
            .iter()
            .filter(|r| r.bbox().center().1.0 - caption.bbox.top.0 < 40.0)
            .min_by(|a, b| a.bbox().center().1.0.total_cmp(&b.bbox().center().1.0));
        let Some(bottom) = bottom else {
            continue;
        };
        let bb = bottom.bbox();
        let top = rules
            .iter()
            .filter(|r| {
                let b = r.bbox();
                (b.left.0 - bb.left.0).abs() < 4.0
                    && (b.right.0 - bb.right.0).abs() < 4.0
                    && !features
                        .caption_anchors
                        .iter()
                        .any(|c| c.bbox.top.0 < b.center().1.0 && c.bbox.bottom.0 > bb.center().1.0)
            })
            .max_by(|a, b| a.bbox().center().1.0.total_cmp(&b.bbox().center().1.0));
        let Some(top) = top else {
            continue;
        };
        let region = BBox::new(
            bb.left.0,
            bb.center().1.0,
            bb.right.0,
            top.bbox().center().1.0,
        );
        let images: Vec<_> = features
            .filtered
            .images
            .iter()
            .filter(|image| {
                region.contains_box(image.bbox)
                    && image.bbox.width().0 >= 24.0
                    && image.bbox.height().0 >= 12.0
            })
            .collect();
        if images.len() < 6 {
            continue;
        }
        let mut xs: Vec<_> = images.iter().map(|i| i.bbox.center().0.0).collect();
        xs.sort_by(f32::total_cmp);
        xs.dedup_by(|a, b| (*a - *b).abs() < 12.0);
        if !(2..=4).contains(&xs.len()) {
            continue;
        }
        let rows = images
            .iter()
            .filter(|i| (i.bbox.center().0.0 - xs[0]).abs() < 12.0)
            .count();
        if rows < 3
            || xs.iter().any(|&x| {
                images
                    .iter()
                    .filter(|i| (i.bbox.center().0.0 - x).abs() < 12.0)
                    .count()
                    != rows
            })
        {
            continue;
        }
        if !found.iter().any(|b: &BBox| b.is_close_to(region, 2.0)) {
            found.push(region);
        }
    }
    found
}

fn is_graphic_annotation(line: &BaseLine, caption: &CaptionAnchor, graphics: &[Graphic]) -> bool {
    if line.font_size >= caption.font_size * 0.99 {
        return false;
    }
    let margin_y = line.font_size.max(6.0) * 3.0;
    let margin_x = line.font_size.max(6.0) * 2.0;
    let near_shape = graphics.iter().any(|graphic| {
        matches!(graphic.kind, GraphicKind::Image | GraphicKind::Shape)
            && graphic.bbox.width().0 >= 10.0
            && graphic.bbox.height().0 >= 10.0
            && expand_bbox(graphic.bbox, margin_x, margin_y, margin_x, margin_y)
                .contains_center_of(line.bbox)
    });
    if near_shape {
        return true;
    }
    let trimmed = line.text.trim();
    line.font_size <= caption.font_size * 0.78
        && !trimmed.ends_with(['.', '。', '!', '！', '?', '？'])
        && graphics.iter().any(|graphic| {
            expand_bbox(graphic.bbox, margin_x, margin_y, margin_x, margin_y)
                .overlap_area(line.bbox)
                > 0.0
        })
}

fn collect_graphics(page: &FilteredPage, tables: &[BBox]) -> Vec<Graphic> {
    let mut graphics = Vec::new();
    let mut push = |bbox: BBox, kind| {
        if (bbox.width().0 >= 0.5 || bbox.height().0 >= 0.5)
            && bbox.area() < page.page_box.area() * 0.7
            && !tables.iter().any(|table| table.contains_center_of(bbox))
            && !(bbox.width().0 > page.page_box.width().0 * 0.6
                && bbox.height().0 < 2.0
                && bbox.top.0 > page.page_box.top.0 - page.page_box.height().0 * 0.07)
        {
            graphics.push(Graphic { bbox, kind });
        }
    };
    for image in &page.images {
        push(image.bbox, GraphicKind::Image);
    }
    for &bbox in &page.chart_line_arts {
        push(bbox, GraphicKind::for_path(bbox));
    }
    for rect in &page.rects {
        if !rect.fill_color.is_transparent() && !is_near_white(rect.fill_color) {
            push(rect.bbox, GraphicKind::for_path(rect.bbox));
        }
    }
    for line in &page.lines {
        push(line.bbox(), GraphicKind::Rule);
    }
    graphics
}

fn figure_near_caption(
    caption: &CaptionAnchor,
    search: FigureSearch<'_>,
    side: FigureSide,
) -> Option<BBox> {
    let corridor = build_caption_corridor(caption, search, side)?;
    let inside = |bbox: BBox| {
        bbox.left.0 >= corridor.left.0
            && bbox.right.0 <= corridor.right.0
            && bbox.bottom.0 >= corridor.bottom.0
            && bbox.top.0 <= corridor.top.0
    };
    let caption_box = side.map(caption.bbox);
    let nearest = search
        .graphics
        .iter()
        .filter(|g| inside(side.map(g.bbox)))
        .min_by(|a, b| {
            side.map(a.bbox)
                .bottom
                .0
                .total_cmp(&side.map(b.bbox).bottom.0)
        })?;
    let gap_to_graphic = side.map(nearest.bbox).bottom.0 - caption_box.top.0;
    if gap_to_graphic > caption.font_size * 6.0
        && !has_bridging_figure_labels(
            caption,
            caption_box,
            side.map(nearest.bbox).bottom.0,
            search,
            side,
            inside,
        )
    {
        return None;
    }
    let bbox = grow_graphic_cluster(side.map(nearest.bbox), caption, search, side, inside);
    let (images, paths) = count_cluster_graphics(bbox, search.graphics, side, inside);
    let is_composite = images >= 2 || paths >= 2;
    if (!is_composite && images != 1) || bbox.width().0 < 55.0 || bbox.height().0 < 40.0 {
        return None;
    }
    let expanded = expand_with_figure_labels(bbox, caption, search, side, inside);
    if !is_composite && expanded == bbox {
        return None;
    }
    let page_area = side.map(search.page_box).area().max(1.0);
    (expanded.area() / page_area <= super::MAX_FIGURE_PAGE_RATIO).then_some(side.map(expanded))
}

fn build_caption_corridor(
    caption: &CaptionAnchor,
    search: FigureSearch<'_>,
    side: FigureSide,
) -> Option<BBox> {
    let page_box = side.map(search.page_box);
    let caption_box = side.map(caption.bbox);
    let pad = caption.font_size.max(6.0) * 2.0;
    let mut corridor = BBox::new(
        page_box.left.0,
        caption_box.top.0,
        page_box.right.0,
        page_box.top.0,
    );
    for barrier in search
        .prose
        .iter()
        .copied()
        .map(|bbox| side.map(bbox))
        .filter(|barrier| {
            barrier.bottom.0 > caption_box.top.0
                && barrier.bottom.0 - caption_box.top.0 < caption.font_size * 12.0
        })
    {
        if barrier.right.0 <= caption.bbox.left.0 + pad {
            corridor.left.0 = corridor.left.0.max(barrier.right.0 + 2.0);
        } else if barrier.left.0 >= caption.bbox.right.0 - pad {
            corridor.right.0 = corridor.right.0.min(barrier.left.0 - 2.0);
        }
    }
    for peer in search
        .captions
        .iter()
        .filter(|peer| (peer.baseline - caption.baseline).abs() <= caption.font_size * 35.0)
    {
        if peer.bbox.right.0 < caption.bbox.left.0 {
            corridor.left.0 = corridor
                .left
                .0
                .max((peer.bbox.right.0 + caption.bbox.left.0) * 0.5);
        } else if peer.bbox.left.0 > caption.bbox.right.0 {
            corridor.right.0 = corridor
                .right
                .0
                .min((caption.bbox.right.0 + peer.bbox.left.0) * 0.5);
        }
    }
    for &barrier in search.prose.iter().chain(search.tables).chain(
        search.captions.iter().map(|anchor| &anchor.bbox).chain(
            search
                .lines
                .iter()
                .filter(|line| caption::is_table_caption_text(&line.text))
                .map(|line| &line.bbox),
        ),
    ) {
        let barrier = side.map(barrier);
        let overlap =
            (barrier.right.0.min(corridor.right.0) - barrier.left.0.max(corridor.left.0)).max(0.0);
        if barrier.bottom.0 > caption_box.top.0
            && overlap > barrier.width().0.min(corridor.width().0) * 0.3
        {
            corridor.top.0 = corridor.top.0.min(barrier.bottom.0 - 2.0);
        }
    }
    (corridor.top.0 > corridor.bottom.0).then_some(corridor)
}

fn grow_graphic_cluster(
    mut bbox: BBox,
    caption: &CaptionAnchor,
    search: FigureSearch<'_>,
    side: FigureSide,
    inside: impl Fn(BBox) -> bool,
) -> BBox {
    let row_gap = (caption.font_size * 10.0).clamp(40.0, 120.0);
    loop {
        let previous = bbox;
        for graphic in search.graphics.iter().filter(|g| inside(side.map(g.bbox))) {
            let graphic_box = side.map(graphic.bbox);
            if graphic_box.bottom.0 <= bbox.top.0 + row_gap
                && graphic_box.top.0 >= bbox.bottom.0 - row_gap
                && !search
                    .tables
                    .iter()
                    .any(|table| bbox.union(graphic_box).overlap_area(side.map(*table)) > 1.0)
            {
                bbox = bbox.union(graphic_box);
            }
        }
        if bbox == previous {
            break;
        }
    }
    bbox
}

fn count_cluster_graphics(
    bbox: BBox,
    graphics: &[Graphic],
    side: FigureSide,
    inside: impl Fn(BBox) -> bool,
) -> (usize, usize) {
    let mut images = 0;
    let mut paths = 0;
    for graphic in graphics
        .iter()
        .filter(|g| inside(side.map(g.bbox)) && bbox.contains_center_of(side.map(g.bbox)))
    {
        match graphic.kind {
            GraphicKind::Image => images += 1,
            GraphicKind::Shape => paths += 1,
            GraphicKind::Rule => {}
        }
    }
    (images, paths)
}

fn expand_with_figure_labels(
    graphic_box: BBox,
    caption: &CaptionAnchor,
    search: FigureSearch<'_>,
    side: FigureSide,
    inside: impl Fn(BBox) -> bool,
) -> BBox {
    let pad = caption.font_size.max(6.0) * 2.0;
    let mut bbox = graphic_box;
    for _ in 0..3 {
        let previous = bbox;
        for line in search.lines {
            let line_box = side.map(line.bbox);
            if !caption::is_figure_caption_text(&line.text)
                && !caption::is_table_caption_text(&line.text)
                && !caption::is_source_or_note_line(&line.text)
                && !search
                    .prose
                    .iter()
                    .any(|p| line.bbox.intersection_percent(*p) > 0.25)
                && (!is_body_prose(&line.text)
                    || is_graphic_annotation(line, caption, search.graphics))
                && inside(line_box)
                && (graphic_box.contains_center_of(line_box)
                    || is_attachable_figure_label(line, caption))
                && expand_bbox(bbox, pad, pad, pad, pad).overlap_area(line_box) > 0.0
                && !search
                    .tables
                    .iter()
                    .any(|table| bbox.union(line_box).overlap_area(side.map(*table)) > 1.0)
            {
                bbox = bbox.union(line_box);
            }
        }
        if bbox == previous {
            break;
        }
    }
    bbox
}

fn has_bridging_figure_labels(
    caption: &CaptionAnchor,
    caption_box: BBox,
    graphic_bottom: f32,
    search: FigureSearch<'_>,
    side: FigureSide,
    inside: impl Fn(BBox) -> bool,
) -> bool {
    let gap = graphic_bottom - caption_box.top.0;
    if gap > caption.font_size * 11.0 {
        return false;
    }
    let bridge_labels = search
        .lines
        .iter()
        .filter(|line| {
            let line_box = side.map(line.bbox);
            inside(line_box)
                && line_box.bottom.0 >= caption_box.top.0 - 2.0
                && line_box.top.0 <= graphic_bottom + 2.0
                && !caption::is_figure_caption_text(&line.text)
                && !caption::is_table_caption_text(&line.text)
                && !caption::is_source_or_note_line(&line.text)
                && !is_body_prose(&line.text)
                && !search
                    .prose
                    .iter()
                    .any(|p| line.bbox.intersection_percent(*p) > 0.25)
                && is_attachable_figure_label(line, caption)
        })
        .count();
    bridge_labels >= 2
}

fn is_attachable_figure_label(line: &BaseLine, caption: &CaptionAnchor) -> bool {
    if line.font_size <= caption.font_size * 1.2
        && !(line.is_bold && line.font_size > caption.font_size * 1.1)
    {
        return true;
    }
    let compact_len = line.text.chars().filter(|c| !c.is_whitespace()).count();
    !line.is_bold && compact_len <= 6 && line.font_size <= caption.font_size * 1.4
}
