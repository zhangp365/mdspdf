//! Recover a caption's complete visual before exporting individual PDF objects.
//! PDF image/path boundaries describe drawing operations, not figure boundaries.

use super::{
    GroupedLine, caption, expand_bbox, group_spans_into_column_lines, is_body_prose, is_near_white,
    is_source_or_note_line, protected_prose_regions,
};
use crate::{
    layout::filter::FilteredPage,
    layout::table,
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
    lines: &'a [GroupedLine],
    captions: &'a [GroupedLine],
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
    collect_caption_lines(page_box, spans)
        .into_iter()
        .filter(|line| caption::is_figure_caption_text(&line.text))
        .map(|line| line.bbox)
        .collect()
}

pub(super) fn collect_caption_figures(page: &FilteredPage, spans: &[StyledSpan]) -> Vec<BBox> {
    let captions = collect_caption_lines(page.page_box, spans);
    if !captions
        .iter()
        .any(|line| caption::is_figure_caption_text(&line.text))
    {
        return Vec::new();
    }
    let lines = group_spans_into_column_lines(page.page_box, spans);
    let prose = protected_prose_regions(&lines);
    let tables = table::caption_protected_table_boxes(page);
    let graphics = collect_graphics(page, &tables);
    let mut figures: Vec<BBox> = Vec::new();
    for caption in captions
        .iter()
        .filter(|line| caption::is_figure_caption_text(&line.text))
    {
        let prose: Vec<_> = prose
            .iter()
            .copied()
            .filter(|bbox| {
                !lines.iter().any(|line| {
                    line.bbox == *bbox && is_graphic_annotation(line, caption, &graphics)
                })
            })
            .collect();
        let search = FigureSearch {
            lines: &lines,
            captions: &captions,
            prose: &prose,
            graphics: &graphics,
            tables: &tables,
            page_box: page.page_box,
        };
        let available = |bbox: &BBox| {
            !figures
                .iter()
                .any(|&other| bbox.intersection_percent(other) > 0.5)
        };
        // Prefer the usual caption below a figure. A closer following figure
        // may have its own caption, so proximity alone must not steal it.
        let above = figure_near_caption(caption, search, FigureSide::Above).filter(available);
        let below = figure_near_caption(caption, search, FigureSide::Below).filter(available);
        let bbox = above.or(below);
        let Some(bbox) = bbox else {
            continue;
        };
        if !prose.iter().any(|p| p.intersection_percent(bbox) > 0.5)
            && !figures
                .iter()
                .any(|&other| bbox.intersection_percent(other) > 0.5)
        {
            figures.push(bbox);
        }
    }
    figures
}

fn collect_caption_lines(page_box: BBox, spans: &[StyledSpan]) -> Vec<GroupedLine> {
    let mut captions: Vec<GroupedLine> = Vec::new();
    let is_prefix = |span: &StyledSpan| {
        let text = span.text.trim();
        caption::is_figure_caption_text(text)
            || caption::is_table_caption_text(text)
            || ["figure", "fig.", "fig", "chart", "image", "table", "tab."]
                .iter()
                .any(|word| text.eq_ignore_ascii_case(word))
    };
    for span in spans {
        if !is_prefix(span) {
            continue;
        }
        // Anchor at the caption prefix. A narrow gutter can otherwise join a
        // side figure's caption to the preceding text in the other column.
        let right = spans
            .iter()
            .filter(|peer| {
                is_prefix(peer)
                    && peer.bbox.left.0 > span.bbox.right.0
                    && (peer.baseline.0 - span.baseline.0).abs() <= span.font_size.0 * 0.55
            })
            .map(|peer| peer.bbox.left.0 - 1.0)
            .fold(page_box.right.0, f32::min);
        let row = BBox::new(span.bbox.left.0, span.bbox.bottom.0, right, span.bbox.top.0);
        for mut line in group_spans_into_column_lines(row, spans) {
            if is_numbered_caption(&line.text)
                && !captions
                    .iter()
                    .any(|other| other.bbox.is_close_to(line.bbox, 2.0))
            {
                let column = BBox::new(span.bbox.left.0, page_box.bottom.0, right, line.bbox.top.0);
                let mut baseline = line.baseline;
                for continuation in group_spans_into_column_lines(column, spans) {
                    // Other columns on the same baseline are peers, not the
                    // next caption line. They must not truncate a wrapped caption.
                    if continuation.baseline >= baseline - line.font_size * 0.55 {
                        continue;
                    }
                    if (continuation.bbox.left.0 - span.bbox.left.0).abs() > line.font_size {
                        continue;
                    }
                    if baseline - continuation.baseline > line.font_size * 1.65
                        || (continuation.font_size - line.font_size).abs() > line.font_size * 0.2
                        || is_numbered_caption(&continuation.text)
                    {
                        break;
                    }
                    baseline = continuation.baseline;
                    line.bbox = line.bbox.union(continuation.bbox);
                }
                captions.push(line);
            }
        }
    }
    captions.sort_by(|a, b| {
        b.bbox
            .top
            .0
            .total_cmp(&a.bbox.top.0)
            .then_with(|| a.bbox.left.0.total_cmp(&b.bbox.left.0))
    });
    captions
}

fn is_graphic_annotation(line: &GroupedLine, caption: &GroupedLine, graphics: &[Graphic]) -> bool {
    line.font_size < caption.font_size * 0.99
        && graphics.iter().any(|graphic| {
            matches!(graphic.kind, GraphicKind::Image | GraphicKind::Shape)
                && graphic.bbox.width().0 >= 10.0
                && graphic.bbox.height().0 >= 10.0
                && expand_bbox(
                    graphic.bbox,
                    line.font_size,
                    line.font_size * 3.0,
                    line.font_size,
                    line.font_size * 3.0,
                )
                .contains_center_of(line.bbox)
        })
}

fn is_numbered_caption(text: &str) -> bool {
    if !caption::is_figure_caption_text(text) && !caption::is_table_caption_text(text) {
        return false;
    }
    let text = text.trim();
    if text.starts_with(['图', '附', '插', '表']) {
        return true;
    }
    // "Figure 2 shows ..." is a body reference, not a caption anchor.
    let Some((_, rest)) = text.split_once(char::is_whitespace) else {
        return false;
    };
    rest.trim_start()
        .trim_start_matches(|c: char| c.is_ascii_digit())
        .starts_with([':', '.', '：'])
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
    caption: &GroupedLine,
    search: FigureSearch<'_>,
    side: FigureSide,
) -> Option<BBox> {
    let FigureSearch {
        lines,
        captions,
        prose,
        graphics,
        tables,
        page_box,
    } = search;
    let page_box = side.map(page_box);
    let caption_box = side.map(caption.bbox);
    let pad = caption.font_size.max(6.0) * 2.0;
    let mut corridor = BBox::new(
        page_box.left.0,
        caption_box.top.0,
        page_box.right.0,
        page_box.top.0,
    );
    // Centred captions are often much narrower than their image grid. Infer
    // column walls from neighbouring prose/captions rather than caption width.
    for barrier in prose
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
    for peer in captions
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
    // A neighbouring column must not act as a vertical barrier. A paragraph
    // in this column, or another caption, does end this figure's search area.
    for &barrier in prose.iter().chain(tables).chain(
        captions
            .iter()
            .chain(
                lines
                    .iter()
                    .filter(|line| caption::is_table_caption_text(&line.text)),
            )
            .map(|line| &line.bbox),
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
    if corridor.top.0 <= corridor.bottom.0 {
        return None;
    }
    let inside = |bbox: BBox| {
        bbox.left.0 >= corridor.left.0
            && bbox.right.0 <= corridor.right.0
            && bbox.bottom.0 >= corridor.bottom.0
            && bbox.top.0 <= corridor.top.0
    };
    let nearest = graphics
        .iter()
        .filter(|g| inside(side.map(g.bbox)))
        .min_by(|a, b| {
            side.map(a.bbox)
                .bottom
                .0
                .total_cmp(&side.map(b.bbox).bottom.0)
        })?;
    if side.map(nearest.bbox).bottom.0 - caption_box.top.0 > caption.font_size * 6.0 {
        return None;
    }
    let mut bbox = side.map(nearest.bbox);
    // Join rows in the caption's column rather than requiring paths/images to
    // touch. Subplots and image grids often have no shared drawing object.
    let row_gap = (caption.font_size * 10.0).clamp(40.0, 120.0);
    loop {
        let previous = bbox;
        for graphic in graphics.iter().filter(|g| inside(side.map(g.bbox))) {
            let graphic_box = side.map(graphic.bbox);
            if graphic_box.bottom.0 <= bbox.top.0 + row_gap
                && graphic_box.top.0 >= bbox.bottom.0 - row_gap
                && !tables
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
    let is_composite = images >= 2 || paths >= 2;
    if (!is_composite && images != 1) || bbox.width().0 < 55.0 || bbox.height().0 < 40.0 {
        return None;
    }
    // Include axis labels, panel labels and titles, keeping the caption and
    // paragraph text outside the rendered crop.
    let graphic_box = bbox;
    // A legend can wrap over several short lines. Bound the passes so a page
    // with many tiny labels cannot turn this local expansion into an open search.
    for _ in 0..3 {
        let previous = bbox;
        for line in lines {
            let line_box = side.map(line.bbox);
            if !caption::is_figure_caption_text(&line.text)
                && !caption::is_table_caption_text(&line.text)
                && !is_source_or_note_line(&line.text)
                && (!is_body_prose(&line.text) || is_graphic_annotation(line, caption, graphics))
                && inside(line_box)
                && (graphic_box.contains_center_of(line_box)
                    || (line.font_size <= caption.font_size * 1.2
                        && !(line.is_bold && line.font_size > caption.font_size * 1.1)))
                && expand_bbox(bbox, pad, pad, pad, pad).overlap_area(line_box) > 0.0
                && !tables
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
    // A single bitmap may have separate PDF column headings or axis labels.
    // Render it as a figure only when those labels extend its original bounds.
    if !is_composite && bbox == graphic_box {
        return None;
    }
    (bbox.area() / page_box.area().max(1.0) <= super::MAX_FIGURE_PAGE_RATIO)
        .then_some(side.map(bbox))
}
