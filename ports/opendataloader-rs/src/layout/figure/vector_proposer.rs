#[cfg(test)]
use super::materialize::{collect_all_available_spans, consume_figures_and_build_nodes};
use super::{
    AcceptedFigureRegion, MAX_FIGURE_PAGE_RATIO, expand_bbox, is_trailing_prose_fragment,
    materialize::extract_figure_title, overlaps_any_table, text_guard,
};
#[cfg(test)]
use crate::layout::features::{coalesce_adjacent_same_color_rects, detect_rect_frames};
#[cfg(test)]
use crate::layout::table::TableExtractionHints;
#[cfg(test)]
use crate::model::LayoutNode;
use crate::{
    layout::{
        caption,
        color::{is_light_neutral_gray, is_near_white},
        features::{
            BaseLine, PageFeatures, ProtectedTextSummary, group_spans_into_column_lines,
            group_spans_into_lines, is_body_prose, is_prose_sentence,
        },
        filter::FilteredPage,
        table::chart_guard,
    },
    model::{
        BBox, FigureOrigin, FilledRect, LayoutConfig, LineOrientation, StyledSpan,
        is_pdf_whitespace,
    },
};

const MIN_CORE_WIDTH: f32 = 55.0;
const MIN_CORE_HEIGHT: f32 = 40.0;
const SEED_CLUSTER_PAD: f32 = 12.0;
const MIN_FRAME_WIDTH: f32 = 140.0;
const MIN_FRAME_HEIGHT: f32 = 95.0;

#[derive(Clone, Copy)]
struct PlotSeed {
    bbox: BBox,
    is_rejected_grid: bool,
    is_line_art: bool,
    is_colored_rect: bool,
    is_grid_line: bool,
    is_dashed_grid: bool,
}

#[derive(Clone, Copy)]
struct VerifiedCore {
    bbox: BBox,
}

pub(crate) fn propose_vector_figure_regions(
    features: &PageFeatures<'_>,
    config: &LayoutConfig,
) -> Vec<AcceptedFigureRegion> {
    if !config.detect_figures() || features.is_cad_blueprint {
        return Vec::new();
    }
    let filtered = features.filtered;
    let all_spans = &filtered.spans;
    let table_boxes: Vec<BBox> = features
        .detected_grids
        .iter()
        .filter(|g| !g.table.is_one_cell_table())
        .map(|g| g.table.bbox)
        .collect();
    let mut rejected_boxes = features.rejected_chart_grids.clone();
    for &frame in &features.framed_chart_boxes {
        if !rejected_boxes.iter().any(|b| b.is_close_to(frame, 3.0)) {
            rejected_boxes.push(frame);
        }
    }
    let frames = collect_candidate_frames_from_features(features, all_spans, &table_boxes);
    let seeds = collect_plot_seeds_from_features(
        features,
        all_spans,
        &table_boxes,
        &rejected_boxes,
        &frames,
    );
    finalize_vector_figure_regions(
        filtered,
        &features.coalesced_rects,
        all_spans,
        &table_boxes,
        &frames,
        seeds,
        &features.protected_text,
    )
}

#[cfg(test)]
pub(crate) fn extract_page_vector_figures(
    filtered: &mut FilteredPage,
    used_lines: &mut [bool],
    table_nodes: &mut Vec<LayoutNode>,
    table_boxes: &[BBox],
    hints: &TableExtractionHints,
    config: &LayoutConfig,
) -> Vec<LayoutNode> {
    if !config.detect_figures() {
        return Vec::new();
    }
    let all_spans = collect_all_available_spans(&filtered.spans, table_nodes);
    let coalesced_rects = coalesce_adjacent_same_color_rects(&filtered.rects);
    let frames = collect_candidate_frames(filtered, &all_spans, table_boxes, hints);
    let seeds = collect_plot_seeds(
        filtered,
        used_lines,
        &coalesced_rects,
        &all_spans,
        table_boxes,
        &hints.rejected_chart_boxes,
        &frames,
    );
    let page_lines = group_spans_into_column_lines(filtered.page_box, &all_spans);
    let protected = text_guard::collect_protected_regions(&page_lines);
    let accepted = finalize_vector_figure_regions(
        filtered,
        &coalesced_rects,
        &all_spans,
        table_boxes,
        &frames,
        seeds,
        &protected,
    );
    drop(all_spans);
    if accepted.is_empty() {
        return Vec::new();
    }
    consume_figures_and_build_nodes(filtered, used_lines, table_nodes, accepted, config)
}

fn finalize_vector_figure_regions(
    filtered: &FilteredPage,
    coalesced_rects: &[FilledRect],
    all_spans: &[StyledSpan],
    table_boxes: &[BBox],
    frames: &[BBox],
    mut seeds: Vec<PlotSeed>,
    protected: &ProtectedTextSummary,
) -> Vec<AcceptedFigureRegion> {
    if seeds.is_empty() && frames.is_empty() {
        return Vec::new();
    }
    let protected_boxes: Vec<BBox> = protected.all().collect();
    seeds = split_coarse_seeds(seeds, &protected_boxes, filtered, all_spans);
    if seeds.is_empty() && frames.is_empty() {
        return Vec::new();
    }
    let cores = cluster_and_verify_cores(
        filtered,
        coalesced_rects,
        all_spans,
        &seeds,
        &protected_boxes,
    );
    if cores.is_empty() && frames.is_empty() {
        return Vec::new();
    }
    let figure_boxes = build_figure_boxes(
        filtered,
        all_spans,
        table_boxes,
        frames,
        &cores,
        &protected_boxes,
    );
    figure_boxes
        .into_iter()
        .filter(|&bbox| {
            let table_captioned = chart_guard::has_nearby_table_caption(bbox, all_spans)
                && !chart_guard::has_nearby_figure_caption(bbox, all_spans);
            !table_captioned
                && !has_prose_paragraphs(bbox, all_spans, 2)
                && !looks_like_shaded_ruled_table_cluster(
                    bbox,
                    0,
                    2,
                    &filtered.chart_line_arts,
                    coalesced_rects,
                    all_spans,
                )
                && !protected
                    .headings
                    .iter()
                    .any(|h| h.intersection_percent(bbox) > 0.15)
                && !protected
                    .multi_line_prose
                    .iter()
                    .any(|p| p.intersection_percent(bbox) > 0.20)
        })
        .map(|bbox| AcceptedFigureRegion {
            bbox,
            origin: FigureOrigin::VectorPlot,
            alt_text: extract_figure_title(bbox, all_spans),
            caption_anchored: false,
            is_framed_card: frames.iter().any(|&f| f.is_close_to(bbox, 4.0)),
        })
        .collect()
}

fn split_coarse_seeds(
    seeds: Vec<PlotSeed>,
    prose: &[BBox],
    filtered: &FilteredPage,
    spans: &[StyledSpan],
) -> Vec<PlotSeed> {
    if prose.is_empty() {
        return seeds;
    }
    let mut result = Vec::with_capacity(seeds.len());
    for seed in seeds {
        if !(seed.is_rejected_grid || seed.is_line_art)
            || !prose
                .iter()
                .any(|p| p.intersection_percent(seed.bbox) > 0.65)
        {
            result.push(seed);
            continue;
        }
        let mut pieces = vec![seed.bbox];
        for &paragraph in prose {
            let cut = expand_bbox(paragraph, 2.0, 2.0, 2.0, 2.0);
            let mut next = Vec::new();
            for piece in pieces {
                let Some(overlap) = piece.intersect(cut) else {
                    next.push(piece);
                    continue;
                };
                for (l, b, r, t) in [
                    (piece.left.0, piece.bottom.0, overlap.left.0, piece.top.0),
                    (overlap.right.0, piece.bottom.0, piece.right.0, piece.top.0),
                    (
                        overlap.left.0,
                        piece.bottom.0,
                        overlap.right.0,
                        overlap.bottom.0,
                    ),
                    (overlap.left.0, overlap.top.0, overlap.right.0, piece.top.0),
                ] {
                    if r - l >= MIN_CORE_WIDTH && t - b >= MIN_CORE_HEIGHT {
                        next.push(BBox::new(l, b, r, t));
                    }
                }
            }
            pieces = next;
        }
        for bbox in pieces {
            if has_local_plot_evidence(bbox, filtered, spans) {
                result.push(PlotSeed { bbox, ..seed });
            }
        }
    }
    result
}

fn has_local_plot_evidence(region: BBox, filtered: &FilteredPage, spans: &[StyledSpan]) -> bool {
    let ticks = spans
        .iter()
        .filter(|s| {
            region.contains_center_of(s.bbox) && chart_guard::looks_like_tick_token(s.text.trim())
        })
        .take(3)
        .count();
    let fills = filtered
        .rects
        .iter()
        .filter(|r| {
            !r.fill_color.is_transparent()
                && !is_near_white(r.fill_color)
                && r.bbox.width().0 >= 8.0
                && r.bbox.height().0 >= 5.0
                && r.bbox.area() < region.area() * 0.6
                && r.bbox.intersection_percent(region) > 0.7
        })
        .take(5)
        .count();
    let rules = filtered
        .lines
        .iter()
        .filter(|l| l.length().0 >= 40.0 && l.bbox().intersection_percent(region) > 0.8)
        .take(5)
        .count();
    let curve = filtered.chart_line_arts.iter().any(|b| {
        (b.width().0 >= 25.0 || b.height().0 >= 25.0) && b.intersection_percent(region) > 0.7
    });
    if ticks >= 3 && (fills >= 3 || rules >= 3 || curve) {
        return true;
    }
    // Diagrams such as board positions have no numeric axes. Require both a
    // dense grid and coloured visual content with an explicit figure caption.
    rules >= 5
        && filtered.rects.iter().any(|r| {
            !r.fill_color.is_transparent()
                && !is_near_white(r.fill_color)
                && r.bbox.overlap_area(region) >= region.area() * 0.2
        })
        && spans.iter().any(|s| {
            caption::is_figure_caption_text(s.text.trim())
                && expand_bbox(region, 10.0, 26.0, 10.0, 26.0).contains_center_of(s.bbox)
        })
}

fn collect_candidate_frames_from_features(
    features: &PageFeatures<'_>,
    all_spans: &[StyledSpan],
    table_boxes: &[BBox],
) -> Vec<BBox> {
    let page_area = features.page_box.area().max(1.0);
    let mut frames: Vec<BBox> = Vec::new();
    for &frame in features
        .one_cell_frames
        .iter()
        .chain(features.rect_frames.iter())
    {
        if is_valid_card_frame(frame, page_area, all_spans, table_boxes)
            && !frames.iter().any(|b| b.is_close_to(frame, 3.0))
        {
            frames.push(frame);
        }
    }
    frames
}

#[cfg(test)]
fn collect_candidate_frames(
    filtered: &FilteredPage,
    all_spans: &[StyledSpan],
    table_boxes: &[BBox],
    hints: &TableExtractionHints,
) -> Vec<BBox> {
    let page_area = filtered.page_box.area().max(1.0);
    let mut frames: Vec<BBox> = Vec::new();
    for &frame in &hints.one_cell_frames {
        if is_valid_card_frame(frame, page_area, all_spans, table_boxes)
            && !frames.iter().any(|b| b.is_close_to(frame, 3.0))
        {
            frames.push(frame);
        }
    }
    for frame in detect_rect_frames(&filtered.lines) {
        if is_valid_card_frame(frame, page_area, all_spans, table_boxes)
            && !frames.iter().any(|b| b.is_close_to(frame, 3.0))
        {
            frames.push(frame);
        }
    }
    frames
}

fn is_valid_card_frame(
    frame: BBox,
    page_area: f32,
    all_spans: &[StyledSpan],
    table_boxes: &[BBox],
) -> bool {
    let w = frame.width().0;
    let h = frame.height().0;
    if w < MIN_FRAME_WIDTH
        || h < MIN_FRAME_HEIGHT
        || frame.area() / page_area > MAX_FIGURE_PAGE_RATIO
        || has_nearby_axis_ticks(frame, all_spans)
    {
        return false;
    }
    !table_boxes
        .iter()
        .any(|tb| tb.intersection_percent(frame) > 0.15 || frame.intersection_percent(*tb) > 0.15)
}

fn collect_plot_seeds_from_features(
    features: &PageFeatures<'_>,
    all_spans: &[StyledSpan],
    table_boxes: &[BBox],
    rejected_chart_boxes: &[BBox],
    frames: &[BBox],
) -> Vec<PlotSeed> {
    collect_plot_seeds(
        features.filtered,
        &features.used_lines,
        &features.coalesced_rects,
        all_spans,
        table_boxes,
        rejected_chart_boxes,
        frames,
    )
}

fn collect_plot_seeds(
    filtered: &FilteredPage,
    used_lines: &[bool],
    coalesced_rects: &[FilledRect],
    all_spans: &[StyledSpan],
    table_boxes: &[BBox],
    rejected_chart_boxes: &[BBox],
    frames: &[BBox],
) -> Vec<PlotSeed> {
    let page_area = filtered.page_box.area().max(1.0);
    let mut seeds = Vec::new();
    for &bbox in rejected_chart_boxes {
        if !overlaps_any_table(bbox, table_boxes) {
            seeds.push(PlotSeed {
                bbox,
                is_rejected_grid: true,
                is_line_art: false,
                is_colored_rect: false,
                is_grid_line: false,
                is_dashed_grid: false,
            });
        }
    }
    for &art in &filtered.chart_line_arts {
        if (art.width().0 > 6.0 || art.height().0 > 6.0)
            && art.area() / page_area < 0.7
            && !overlaps_any_table(art, table_boxes)
        {
            seeds.push(PlotSeed {
                bbox: art,
                is_rejected_grid: false,
                is_line_art: true,
                is_colored_rect: false,
                is_grid_line: false,
                is_dashed_grid: false,
            });
        }
    }
    let table_shading_mask = collect_table_row_shading_mask(coalesced_rects, all_spans);
    for (idx, rect) in coalesced_rects.iter().enumerate() {
        if !table_shading_mask[idx] && is_chart_fill_rect(rect, page_area, all_spans, table_boxes) {
            seeds.push(PlotSeed {
                bbox: rect.bbox,
                is_rejected_grid: false,
                is_line_art: false,
                is_colored_rect: true,
                is_grid_line: false,
                is_dashed_grid: false,
            });
        }
    }
    collect_grid_line_seeds(filtered, used_lines, table_boxes, frames, &mut seeds);
    append_aligned_grid_bridges(&mut seeds, filtered, all_spans, table_boxes);
    append_rule_bracketed_chart_bands(&mut seeds, filtered, all_spans, table_boxes);
    seeds
}

fn collect_grid_line_seeds(
    filtered: &FilteredPage,
    used_lines: &[bool],
    table_boxes: &[BBox],
    frames: &[BBox],
    seeds: &mut Vec<PlotSeed>,
) {
    let page_w = filtered.page_box.width().0.max(1.0);
    for (idx, &line) in filtered.lines.iter().enumerate() {
        if used_lines.get(idx).copied().unwrap_or(false) {
            continue;
        }
        let raw_bbox = line.bbox();
        let bbox = if filtered.page_box.is_empty() {
            raw_bbox
        } else {
            let Some(clipped) = filtered.page_box.intersect(raw_bbox) else {
                continue;
            };
            clipped
        };
        let clipped_len = bbox.width().0.max(bbox.height().0);
        if clipped_len < 12.0
            || clipped_len > page_w * 0.88
            || overlaps_any_table(bbox, table_boxes)
            || is_on_frame_border(bbox, frames)
        {
            continue;
        }
        seeds.push(PlotSeed {
            bbox,
            is_rejected_grid: false,
            is_line_art: false,
            is_colored_rect: false,
            is_grid_line: true,
            is_dashed_grid: line.is_dashed,
        });
    }
}

fn append_aligned_grid_bridges(
    seeds: &mut Vec<PlotSeed>,
    filtered: &FilteredPage,
    all_spans: &[StyledSpan],
    table_boxes: &[BBox],
) {
    let groups = group_aligned_horizontal_grids(seeds);
    let page_area = filtered.page_box.area().max(1.0);
    let mut bridges = Vec::new();
    for group in groups {
        let mut band_box = seeds[group[0]].bbox;
        let mut dashed_count = 0usize;
        for &idx in &group {
            band_box = band_box.union(seeds[idx].bbox);
            dashed_count += usize::from(seeds[idx].is_dashed_grid);
        }
        if band_box.width().0 < MIN_CORE_WIDTH
            || band_box.height().0 < MIN_CORE_HEIGHT
            || band_box.area() / page_area > MAX_FIGURE_PAGE_RATIO
            || overlaps_any_table(band_box, table_boxes)
            || has_prose_paragraphs(band_box, all_spans, 2)
        {
            continue;
        }
        if is_chart_grid_band(band_box, dashed_count, seeds, all_spans) {
            bridges.push(PlotSeed {
                bbox: band_box,
                is_rejected_grid: false,
                is_line_art: false,
                is_colored_rect: false,
                is_grid_line: false,
                is_dashed_grid: false,
            });
        }
    }
    seeds.extend(bridges);
}

fn append_rule_bracketed_chart_bands(
    seeds: &mut Vec<PlotSeed>,
    filtered: &FilteredPage,
    all_spans: &[StyledSpan],
    table_boxes: &[BBox],
) {
    let page_area = filtered.page_box.area().max(1.0);
    let groups = collect_aligned_wide_h_rules(seeds);
    let mut bridges = Vec::new();
    for group in groups {
        for pair in group.windows(2) {
            let (bot, top) = (pair[0], pair[1]);
            let height = top.center().1.0 - bot.center().1.0;
            if !(75.0..=260.0).contains(&height) {
                continue;
            }
            let mut band = bot.union(top);
            if let Some(&header_top) = group.iter().find(|r| {
                let d = r.center().1.0 - top.center().1.0;
                (8.0..=24.0).contains(&d)
            }) {
                band = band.union(header_top);
            }
            if band.area() / page_area > MAX_FIGURE_PAGE_RATIO
                || overlaps_any_table(band, table_boxes)
                || has_prose_paragraphs(band, all_spans, 2)
                || has_chart_separator_text_inside(bot, top, all_spans)
            {
                continue;
            }
            let has_curve = seeds.iter().any(|s| {
                s.is_line_art
                    && s.bbox.width().0 >= 40.0
                    && s.bbox.height().0 >= 20.0
                    && s.bbox.intersection_percent(band) > 0.6
            });
            if has_curve && count_tick_tokens_in_band(band, all_spans) >= 4 {
                bridges.push(PlotSeed {
                    bbox: band,
                    is_rejected_grid: true,
                    is_line_art: false,
                    is_colored_rect: false,
                    is_grid_line: false,
                    is_dashed_grid: false,
                });
            }
        }
    }
    seeds.extend(bridges);
}

fn collect_aligned_wide_h_rules(seeds: &[PlotSeed]) -> Vec<Vec<BBox>> {
    let mut h_rules: Vec<BBox> = seeds
        .iter()
        .filter(|s| {
            (s.is_grid_line || s.is_line_art)
                && s.bbox.width().0 >= 120.0
                && s.bbox.height().0 <= 3.5
        })
        .map(|s| s.bbox)
        .collect();
    if h_rules.len() < 2 {
        return Vec::new();
    }
    h_rules.sort_by(|a, b| a.center().1.0.total_cmp(&b.center().1.0));
    let mut groups: Vec<Vec<BBox>> = Vec::new();
    for rule in h_rules {
        if let Some(g) = groups.iter_mut().find(|g| {
            (g[0].left.0 - rule.left.0).abs() <= 5.0 && (g[0].right.0 - rule.right.0).abs() <= 5.0
        }) {
            g.push(rule);
        } else {
            groups.push(vec![rule]);
        }
    }
    groups
}

fn has_chart_separator_text_inside(bot: BBox, top: BBox, spans: &[StyledSpan]) -> bool {
    let inner = BBox::new(bot.left.0, bot.top.0 + 2.0, bot.right.0, top.bottom.0 - 2.0);
    if inner.height().0 <= 4.0 {
        return false;
    }
    group_spans_into_lines(inner, spans).iter().any(|line| {
        let t = line.text.trim();
        caption::is_source_or_note_line(t) || caption::is_figure_caption_text(t)
    })
}

fn count_tick_tokens_in_band(band: BBox, spans: &[StyledSpan]) -> usize {
    let mut count = 0usize;
    for span in spans {
        if span.is_whitespace_only() || !band.contains_center_of(span.bbox) {
            continue;
        }
        for tok in span.text.split_whitespace() {
            if chart_guard::looks_like_tick_token(tok) {
                count += 1;
            }
        }
    }
    count
}

fn group_aligned_horizontal_grids(seeds: &[PlotSeed]) -> Vec<Vec<usize>> {
    let mut aligned: Vec<Vec<usize>> = Vec::new();
    for (idx, seed) in seeds.iter().enumerate() {
        if !seed.is_grid_line || seed.bbox.width().0 < 45.0 || seed.bbox.height().0 > 3.5 {
            continue;
        }
        if let Some(group) = aligned.iter_mut().find(|g| {
            let b = seeds[g[0]].bbox;
            (b.left.0 - seed.bbox.left.0).abs() <= 4.0
                && (b.right.0 - seed.bbox.right.0).abs() <= 4.0
        }) {
            group.push(idx);
        } else {
            aligned.push(vec![idx]);
        }
    }
    let mut bands = Vec::new();
    for mut group in aligned {
        if group.len() < 3 {
            continue;
        }
        group.sort_by(|&a, &b| {
            seeds[a]
                .bbox
                .center()
                .1
                .0
                .total_cmp(&seeds[b].bbox.center().1.0)
        });
        let mut current = vec![group[0]];
        for &idx in group.iter().skip(1) {
            let prev_y = seeds[*current.last().unwrap()].bbox.center().1.0;
            let cur_y = seeds[idx].bbox.center().1.0;
            if cur_y - prev_y <= 78.0 {
                current.push(idx);
            } else {
                if current.len() >= 3 {
                    bands.push(current);
                }
                current = vec![idx];
            }
        }
        if current.len() >= 3 {
            bands.push(current);
        }
    }
    bands
}

fn is_chart_grid_band(
    band_box: BBox,
    dashed_count: usize,
    seeds: &[PlotSeed],
    all_spans: &[StyledSpan],
) -> bool {
    let probe = expand_bbox(band_box, 6.0, 8.0, 6.0, 8.0);
    let has_plot_content = seeds.iter().any(|s| {
        if s.is_colored_rect {
            return probe.overlaps(s.bbox);
        }
        if s.is_line_art {
            let is_wide = s.bbox.width().0 >= 25.0 || s.bbox.height().0 >= 25.0;
            return is_wide && probe.overlaps(s.bbox);
        }
        false
    });
    has_plot_content || (dashed_count >= 2 && has_nearby_axis_ticks(band_box, all_spans))
}

fn is_chart_fill_rect(
    rect: &FilledRect,
    page_area: f32,
    spans: &[StyledSpan],
    table_boxes: &[BBox],
) -> bool {
    if rect.color_uncertain
        || rect.fill_color.is_transparent()
        || is_near_white(rect.fill_color)
        || is_light_neutral_gray(rect.fill_color)
    {
        return false;
    }
    let w = rect.bbox.width().0;
    let h = rect.bbox.height().0;
    if w < 3.0
        || h < 3.0
        || rect.bbox.area() / page_area > 0.40
        || overlaps_any_table(rect.bbox, table_boxes)
    {
        return false;
    }
    let mut inside_chars = 0usize;
    for span in spans {
        if span.bbox.intersection_percent(rect.bbox) > 0.6 {
            inside_chars += span.text.chars().filter(|&c| !is_pdf_whitespace(c)).count();
            if inside_chars >= 30 {
                return false;
            }
        }
    }
    true
}

fn is_on_frame_border(line_box: BBox, frames: &[BBox]) -> bool {
    let is_h = line_box.width().0 > line_box.height().0 * 4.0;
    let is_v = line_box.height().0 > line_box.width().0 * 4.0;
    frames.iter().any(|f| {
        if is_h {
            let on_edge = (line_box.center().1.0 - f.top.0).abs() <= 2.5
                || (line_box.center().1.0 - f.bottom.0).abs() <= 2.5;
            on_edge && line_box.width().0 >= f.width().0 * 0.85
        } else if is_v {
            let on_edge = (line_box.center().0.0 - f.left.0).abs() <= 2.5
                || (line_box.center().0.0 - f.right.0).abs() <= 2.5;
            on_edge && line_box.height().0 >= f.height().0 * 0.85
        } else {
            false
        }
    })
}

fn cluster_and_verify_cores(
    filtered: &FilteredPage,
    coalesced_rects: &[FilledRect],
    all_spans: &[StyledSpan],
    seeds: &[PlotSeed],
    prose: &[BBox],
) -> Vec<VerifiedCore> {
    let clusters = cluster_seeds(seeds, SEED_CLUSTER_PAD, prose);
    let page_area = filtered.page_box.area().max(1.0);
    let mut cores = Vec::new();
    for cluster in clusters {
        let mut bbox = seeds[cluster[0]].bbox;
        let mut has_rejected = false;
        let mut line_art_count = 0usize;
        let mut wide_line_art_count = 0usize;
        let mut colored_rect_count = 0usize;
        let mut grid_line_count = 0usize;
        let mut dashed_grid_count = 0usize;
        for &idx in &cluster {
            let s = seeds[idx];
            bbox = bbox.union(s.bbox);
            has_rejected |= s.is_rejected_grid;
            line_art_count += usize::from(s.is_line_art);
            if s.is_line_art && (s.bbox.width().0 >= 25.0 || s.bbox.height().0 >= 25.0) {
                wide_line_art_count += 1;
            }
            colored_rect_count += usize::from(s.is_colored_rect);
            grid_line_count += usize::from(s.is_grid_line);
            dashed_grid_count += usize::from(s.is_dashed_grid);
        }
        if bbox.width().0 < MIN_CORE_WIDTH
            || bbox.height().0 < MIN_CORE_HEIGHT
            || bbox.area() / page_area > MAX_FIGURE_PAGE_RATIO
        {
            continue;
        }
        if has_prose_paragraphs(bbox, all_spans, 2)
            || looks_like_shaded_ruled_table_cluster(
                bbox,
                line_art_count,
                grid_line_count,
                &filtered.chart_line_arts,
                coalesced_rects,
                all_spans,
            )
        {
            continue;
        }
        let has_ticks = has_nearby_axis_ticks(bbox, all_spans);
        let strong_signal = has_rejected
            || chart_guard::has_chart_bar_rects_with_coalesced(bbox, coalesced_rects)
            || chart_guard::has_chart_area_polygons(bbox, &filtered.rects)
            || ((line_art_count >= 3 || colored_rect_count >= 3)
                && (has_ticks || grid_line_count >= 3))
            || (wide_line_art_count >= 1
                && grid_line_count >= 3
                && (has_ticks || dashed_grid_count >= 2))
            || (wide_line_art_count >= 1
                && bbox.width().0 >= 100.0
                && bbox.height().0 >= 60.0
                && has_ticks
                && text_area_ratio(bbox, all_spans) < 0.35)
            || (colored_rect_count >= 2 && has_ticks)
            || (grid_line_count >= 5 && has_ticks)
            || (line_art_count >= 6 && text_area_ratio(bbox, all_spans) < 0.35);
        if strong_signal {
            cores.push(VerifiedCore { bbox });
        }
    }
    cores
}

fn looks_like_shaded_ruled_table_cluster(
    bbox: BBox,
    line_art_count: usize,
    grid_line_count: usize,
    chart_line_arts: &[BBox],
    coalesced_rects: &[FilledRect],
    all_spans: &[StyledSpan],
) -> bool {
    let has_2d_curve = chart_line_arts.iter().any(|art| {
        art.width().0 >= 8.0 && art.height().0 >= 8.0 && art.intersection_percent(bbox) > 0.5
    });
    if has_2d_curve && line_art_count > 2 && grid_line_count < 2 {
        return false;
    }
    if chart_guard::has_chart_bar_rects_with_coalesced(bbox, coalesced_rects) {
        return false;
    }
    let has_full_width_header_band =
        coalesced_rects.iter().any(|r| {
            !is_near_white(r.fill_color)
                && r.bbox.intersection_percent(bbox) > 0.5
                && r.bbox.width().0 >= bbox.width().0 * 0.80
                && r.bbox.height().0 >= 7.0
                && r.bbox.height().0 <= 42.0
                && r.bbox.top.0 >= bbox.top.0 - 18.0
        }) || has_row_aligned_shaded_table_bands(bbox, coalesced_rects);
    let is_pure_ruled_tabular =
        !has_2d_curve && !chart_guard::has_nearby_figure_caption(bbox, all_spans);
    if !has_full_width_header_band && !is_pure_ruled_tabular {
        return false;
    }
    let lines = group_spans_into_lines(bbox, all_spans);
    if lines.len() < 3
        || lines
            .iter()
            .any(|l| caption::is_figure_caption_text(l.text.trim()))
    {
        return false;
    }
    let mut rows_2plus = 0usize;
    let mut rows_3plus = 0usize;
    for line in &lines {
        let mut spans: Vec<&StyledSpan> = all_spans
            .iter()
            .filter(|sp| !sp.is_whitespace_only() && sp.bbox.intersection_percent(line.bbox) > 0.5)
            .collect();
        spans.sort_by(|a, b| a.bbox.left.0.total_cmp(&b.bbox.left.0));
        let min_gap = (line.font_size * 1.4).clamp(6.0, 14.0);
        let wide_gaps = spans
            .windows(2)
            .filter(|w| w[1].bbox.left.0 - w[0].bbox.right.0 >= min_gap)
            .count();
        if wide_gaps >= 1 {
            rows_2plus += 1;
        }
        if wide_gaps >= 2 {
            rows_3plus += 1;
        }
    }
    if rows_3plus >= 3 {
        return true;
    }
    let has_saturated_fill_inside = coalesced_rects.iter().any(|r| {
        !r.color_uncertain
            && !r.fill_color.is_transparent()
            && !is_near_white(r.fill_color)
            && !is_light_neutral_gray(r.fill_color)
            && !is_light_pastel_table_fill(r.fill_color)
            && r.bbox.width().0 >= 4.0
            && r.bbox.height().0 >= 4.0
            && r.bbox.intersection_percent(bbox) > 0.5
    });
    is_pure_ruled_tabular
        && !has_saturated_fill_inside
        && (rows_3plus >= 2 || (lines.len() >= 4 && rows_2plus >= 3))
}

fn have_distinct_below_captions(left_box: BBox, right_box: BBox, all_spans: &[StyledSpan]) -> bool {
    let check_below = |bx: BBox| -> bool {
        let search = BBox::new(
            bx.left.0 - 8.0,
            bx.bottom.0 - 42.0,
            bx.right.0 + 8.0,
            bx.bottom.0 + 4.0,
        );
        let lines = group_spans_into_lines(search, all_spans);
        lines.iter().any(|l| {
            let t = l.text.trim().to_ascii_lowercase();
            t.starts_with("figure ")
                || t.starts_with("fig.")
                || t.starts_with("fig ")
                || l.text.trim().starts_with('图')
                || l.text.trim().starts_with('図')
        })
    };
    check_below(left_box) && check_below(right_box)
}

fn cluster_seeds(seeds: &[PlotSeed], pad: f32, prose: &[BBox]) -> Vec<Vec<usize>> {
    let mut visited = vec![false; seeds.len()];
    let mut clusters = Vec::new();
    for start in 0..seeds.len() {
        if visited[start] {
            continue;
        }
        visited[start] = true;
        let mut queue = vec![start];
        let mut cluster_box = seeds[start].bbox;
        let mut cursor = 0;
        while cursor < queue.len() {
            let cur = queue[cursor];
            cursor += 1;
            let expanded = expand_bbox(seeds[cur].bbox, pad, pad, pad, pad);
            for (other, seed) in seeds.iter().enumerate() {
                if !visited[other] && expanded.overlaps(seed.bbox) {
                    let union = cluster_box.union(seed.bbox);
                    if prose.iter().any(|p| p.intersection_percent(union) > 0.25) {
                        continue;
                    }
                    visited[other] = true;
                    cluster_box = union;
                    queue.push(other);
                }
            }
        }
        clusters.push(queue);
    }
    clusters
}

fn has_nearby_axis_ticks(core: BBox, spans: &[StyledSpan]) -> bool {
    let mut x_ticks = 0usize;
    let mut y_ticks_left = 0usize;
    let mut y_ticks_right = 0usize;
    for span in spans {
        let trimmed = span.text.trim();
        if trimmed.is_empty()
            || trimmed.chars().count() > 10
            || !chart_guard::looks_like_tick_token(trimmed)
        {
            continue;
        }
        let (cx, cy) = span.bbox.center();
        if cy.0 <= core.bottom.0 + 6.0
            && cy.0 >= core.bottom.0 - 26.0
            && cx.0 >= core.left.0 - 12.0
            && cx.0 <= core.right.0 + 18.0
        {
            x_ticks += 1;
        }
        if span.bbox.right.0 <= core.left.0 + 6.0
            && cx.0 >= core.left.0 - 44.0
            && cy.0 >= core.bottom.0 - 10.0
            && cy.0 <= core.top.0 + 10.0
        {
            y_ticks_left += 1;
        }
        if span.bbox.left.0 >= core.right.0 - 6.0
            && cx.0 <= core.right.0 + 52.0
            && cy.0 >= core.bottom.0 - 10.0
            && cy.0 <= core.top.0 + 10.0
        {
            y_ticks_right += 1;
        }
        if x_ticks >= 3 || y_ticks_left >= 3 || y_ticks_right >= 3 {
            return true;
        }
    }
    false
}

fn text_area_ratio(bbox: BBox, spans: &[StyledSpan]) -> f32 {
    let area = bbox.area().max(1.0);
    let mut text_area = 0.0_f32;
    for span in spans {
        if !span.is_whitespace_only() && span.bbox.intersection_percent(bbox) > 0.5 {
            text_area += span.bbox.area();
        }
    }
    (text_area / area).clamp(0.0, 1.0)
}

fn has_prose_paragraphs(region: BBox, spans: &[StyledSpan], min_lines: usize) -> bool {
    let lines = group_spans_into_column_lines(region, spans);
    if !text_guard::collect_protected_regions(&lines)
        .multi_line_prose
        .is_empty()
    {
        return true;
    }
    let mut in_note_block = false;
    let mut prev_note_y = 0.0;
    let mut prose_count = 0;
    for line in &lines {
        let trimmed = line.text.trim();
        if caption::is_source_or_note_line(trimmed) {
            in_note_block = true;
            prev_note_y = line.baseline;
            continue;
        }
        if in_note_block && (prev_note_y - line.baseline).abs() <= 16.0 {
            prev_note_y = line.baseline;
            continue;
        }
        in_note_block = false;
        if (!line.is_bold || is_prose_sentence(trimmed))
            && line.bbox.width().0 >= line.font_size * 12.0
            && is_body_prose(trimmed)
        {
            prose_count += 1;
            if prose_count >= min_lines {
                return true;
            }
        }
    }
    false
}

fn build_figure_boxes(
    filtered: &FilteredPage,
    all_spans: &[StyledSpan],
    table_boxes: &[BBox],
    frames: &[BBox],
    cores: &[VerifiedCore],
    prose: &[BBox],
) -> Vec<BBox> {
    let mut used_core = vec![false; cores.len()];
    let mut result = select_framed_figure_boxes(filtered, all_spans, frames, cores, &mut used_core);
    let free_cores: Vec<BBox> = cores
        .iter()
        .enumerate()
        .filter_map(|(i, c)| (!used_core[i]).then_some(c.bbox))
        .collect();
    let merged_groups = merge_side_by_side_cores(&free_cores, filtered, all_spans, table_boxes);
    let mut all_peers = result.clone();
    all_peers.extend(merged_groups.iter().copied());
    for (idx, &group) in merged_groups.iter().enumerate() {
        let peers: Vec<BBox> = all_peers
            .iter()
            .enumerate()
            .filter_map(|(pi, &b)| (pi != result.len() + idx).then_some(b))
            .collect();
        let expanded = clamp_expanded_box_to_prose(
            expand_frameless_figure(group, filtered, all_spans, table_boxes, &peers, prose),
            group,
            prose,
        );
        if !result
            .iter()
            .any(|b| expanded.intersection_percent(*b) > 0.5)
        {
            result.push(expanded);
        }
    }
    result.sort_by(|a, b| b.top.0.total_cmp(&a.top.0));
    result
}

fn select_framed_figure_boxes(
    filtered: &FilteredPage,
    all_spans: &[StyledSpan],
    frames: &[BBox],
    cores: &[VerifiedCore],
    used_core: &mut [bool],
) -> Vec<BBox> {
    let mut ordered_frames = frames.to_vec();
    ordered_frames.sort_by(|a, b| b.area().total_cmp(&a.area()));
    let mut result: Vec<BBox> = Vec::new();
    for frame in ordered_frames {
        let enclosed_any = cores
            .iter()
            .enumerate()
            .any(|(idx, core)| !used_core[idx] && core.bbox.intersection_percent(frame) > 0.65);
        let caption_framed = !enclosed_any
            && chart_guard::is_framed_chart_region(
                frame,
                all_spans,
                &filtered.rects,
                &filtered.chart_line_arts,
                &filtered.lines,
                &filtered.images,
            );
        if (!enclosed_any && !caption_framed) || has_prose_paragraphs(frame, all_spans, 3) {
            continue;
        }
        if result
            .iter()
            .any(|b| frame.intersection_percent(*b) > 0.5 || b.intersection_percent(frame) > 0.5)
        {
            continue;
        }
        for (idx, core) in cores.iter().enumerate() {
            if core.bbox.intersection_percent(frame) > 0.65 {
                used_core[idx] = true;
            }
        }
        result.push(frame);
    }
    result
}

fn clamp_expanded_box_to_prose(mut expanded: BBox, group: BBox, prose: &[BBox]) -> BBox {
    for p in prose {
        if !p.overlaps(expanded) {
            continue;
        }
        if p.right.0 <= group.left.0 + 1.0 {
            expanded.left.0 = expanded.left.0.max((p.right.0 + 2.0).min(group.left.0));
        } else if p.left.0 >= group.right.0 - 1.0 {
            expanded.right.0 = expanded.right.0.min((p.left.0 - 2.0).max(group.right.0));
        } else if p.top.0 <= group.bottom.0 + 1.0 {
            expanded.bottom.0 = expanded.bottom.0.max((p.top.0 + 2.0).min(group.bottom.0));
        } else if p.bottom.0 >= group.top.0 - 1.0 {
            expanded.top.0 = expanded.top.0.min((p.bottom.0 - 2.0).max(group.top.0));
        }
    }
    expanded
}

fn merge_side_by_side_cores(
    cores: &[BBox],
    filtered: &FilteredPage,
    all_spans: &[StyledSpan],
    table_boxes: &[BBox],
) -> Vec<BBox> {
    let page_w = filtered.page_box.width().0.max(595.0);
    let page_area = filtered.page_box.area().max(1.0);
    let max_gap = (page_w * 0.24).max(165.0);
    let mut merged: Vec<BBox> = cores.to_vec();
    loop {
        let mut changed = false;
        'outer: for i in 0..merged.len() {
            for j in i + 1..merged.len() {
                if can_merge_side_by_side(
                    merged[i],
                    merged[j],
                    max_gap,
                    page_area,
                    all_spans,
                    table_boxes,
                ) {
                    merged[i] = merged[i].union(merged[j]);
                    merged.remove(j);
                    changed = true;
                    break 'outer;
                }
            }
        }
        if !changed {
            break;
        }
    }
    merged
}

fn can_merge_side_by_side(
    a: BBox,
    b: BBox,
    max_gap: f32,
    page_area: f32,
    all_spans: &[StyledSpan],
    table_boxes: &[BBox],
) -> bool {
    let v_overlap = (a.top.0.min(b.top.0) - a.bottom.0.max(b.bottom.0)).max(0.0);
    let min_h = a.height().0.min(b.height().0).max(1.0);
    let (left_box, right_box) = if a.left.0 <= b.left.0 { (a, b) } else { (b, a) };
    let h_gap = (right_box.left.0 - left_box.right.0).max(0.0);
    if v_overlap / min_h < 0.35 || h_gap > max_gap {
        return false;
    }
    let candidate = a.union(b);
    if candidate.area() / page_area > MAX_FIGURE_PAGE_RATIO
        || overlaps_any_table(candidate, table_boxes)
    {
        return false;
    }
    if h_gap >= 10.0 && have_distinct_below_captions(left_box, right_box, all_spans) {
        return false;
    }
    if h_gap > 40.0 {
        let gap_box = BBox::new(
            left_box.right.0,
            candidate.bottom.0,
            right_box.left.0,
            candidate.top.0,
        );
        if has_prose_paragraphs(gap_box, all_spans, 2) {
            return false;
        }
    }
    true
}

struct FigureExpandContext<'a> {
    page_w: f32,
    all_spans: &'a [StyledSpan],
    table_boxes: &'a [BBox],
    peers: &'a [BBox],
    protected: &'a [BBox],
    clamp_l: f32,
    clamp_r: f32,
    clamp_b: f32,
}

fn expand_frameless_figure(
    core: BBox,
    filtered: &FilteredPage,
    all_spans: &[StyledSpan],
    table_boxes: &[BBox],
    peers: &[BBox],
    protected: &[BBox],
) -> BBox {
    let page_w = filtered.page_box.width().0.max(1.0);
    let (clamp_l, clamp_r) = horizontal_peer_clamp(core, peers, filtered.page_box);
    let clamp_b = bottom_barrier_clamp(core, filtered.page_box, all_spans, protected);
    let mut box_acc = absorb_axis_and_legend_labels(
        core,
        filtered,
        all_spans,
        table_boxes,
        peers,
        protected,
        clamp_l,
        clamp_r,
        clamp_b,
    );
    box_acc = absorb_rotated_y_axis_title(core, box_acc, all_spans, table_boxes, peers, clamp_l);
    let expand_ctx = FigureExpandContext {
        page_w,
        all_spans,
        table_boxes,
        peers,
        protected,
        clamp_l,
        clamp_r,
        clamp_b,
    };
    let expanded = absorb_top_bottom_figure_lines(box_acc, &expand_ctx);
    absorb_adjacent_legend_swatches(expanded, filtered, table_boxes, peers, clamp_l, clamp_r)
}

fn bottom_barrier_clamp(
    core: BBox,
    page_box: BBox,
    all_spans: &[StyledSpan],
    protected: &[BBox],
) -> f32 {
    let mut floor = page_box.bottom.0;
    for &p in protected {
        if p.top.0 <= core.bottom.0 + 2.0 && p.horizontal_overlap(core) > 8.0 {
            floor = floor.max(p.top.0 + 1.0);
        }
    }
    let probe = BBox::new(
        core.left.0 - 24.0,
        (core.bottom.0 - 65.0).max(page_box.bottom.0),
        core.right.0 + 24.0,
        core.bottom.0 + 2.0,
    );
    for line in group_spans_into_lines(probe, all_spans) {
        let t = line.text.trim();
        if line.bbox.top.0 <= core.bottom.0 + 2.0
            && line.bbox.horizontal_overlap(core) > 8.0
            && (caption::is_figure_caption_text(t) || caption::is_source_or_note_line(t))
        {
            floor = floor.max(line.bbox.top.0 + 1.0);
        }
    }
    floor
}

fn horizontal_peer_clamp(core: BBox, peers: &[BBox], page_box: BBox) -> (f32, f32) {
    let mut min_x = page_box.left.0;
    let mut max_x = page_box.right.0;
    for &peer in peers {
        let v_overlap = (core.top.0.min(peer.top.0) - core.bottom.0.max(peer.bottom.0)).max(0.0);
        let min_h = core.height().0.min(peer.height().0).max(1.0);
        if v_overlap / min_h < 0.25 {
            continue;
        }
        if peer.right.0 <= core.left.0 + 4.0 {
            min_x = min_x.max(peer.right.0 + 2.0);
        } else if peer.left.0 >= core.right.0 - 4.0 {
            max_x = max_x.min(peer.left.0 - 2.0);
        }
    }
    (min_x, max_x)
}

fn is_closer_to_peer(target: BBox, core: BBox, peers: &[BBox]) -> bool {
    let own_dist = horizontal_gap(target, core);
    for &peer in peers {
        let v_overlap = (target.top.0.min(peer.top.0 + 36.0)
            - target.bottom.0.max(peer.bottom.0 - 36.0))
        .max(0.0);
        if v_overlap <= 0.0 {
            continue;
        }
        if horizontal_gap(target, peer) + 2.0 < own_dist {
            return true;
        }
    }
    false
}

fn horizontal_gap(a: BBox, b: BBox) -> f32 {
    if a.right.0 < b.left.0 {
        b.left.0 - a.right.0
    } else if b.right.0 < a.left.0 {
        a.left.0 - b.right.0
    } else {
        0.0
    }
}

#[allow(clippy::too_many_arguments)]
fn absorb_axis_and_legend_labels(
    core: BBox,
    filtered: &FilteredPage,
    all_spans: &[StyledSpan],
    table_boxes: &[BBox],
    peers: &[BBox],
    protected: &[BBox],
    clamp_l: f32,
    clamp_r: f32,
    clamp_b: f32,
) -> BBox {
    let mut box_acc = core;
    let probe = BBox::new(
        (core.left.0 - 160.0).max(clamp_l),
        (core.bottom.0 - 36.0).max(clamp_b),
        (core.right.0 + 240.0).min(clamp_r),
        core.top.0 + 18.0,
    );
    let segments = group_spans_into_label_segments(probe, all_spans);
    for (seg_box, text) in &segments {
        if !is_valid_figure_label_segment(
            *seg_box, text, core, peers, protected, clamp_l, clamp_r, clamp_b,
        ) {
            continue;
        }
        let (cx, cy) = seg_box.center();
        let left_axis = seg_box.right.0 <= core.left.0 + 8.0
            && core.left.0 - seg_box.right.0 <= 26.0
            && seg_box.width().0 <= 150.0
            && cy.0 >= core.bottom.0 - 14.0
            && cy.0 <= core.top.0 + 14.0;
        let bottom_axis = cy.0 <= core.bottom.0 + 6.0
            && cy.0 >= (core.bottom.0 - 32.0).max(clamp_b)
            && cx.0 >= box_acc.left.0 - 20.0
            && cx.0 <= box_acc.right.0 + 75.0;
        if (left_axis || bottom_axis) && !overlaps_any_table(box_acc.union(*seg_box), table_boxes) {
            box_acc = box_acc.union(*seg_box);
        }
    }
    box_acc =
        absorb_adjacent_legend_swatches(box_acc, filtered, table_boxes, peers, clamp_l, clamp_r);
    let right_anchor = box_acc.right.0;
    for (seg_box, text) in &segments {
        if !is_valid_figure_label_segment(
            *seg_box, text, core, peers, protected, clamp_l, clamp_r, clamp_b,
        ) {
            continue;
        }
        let (_, cy) = seg_box.center();
        let right_legend = seg_box.left.0 >= core.right.0 - 8.0
            && seg_box.left.0 - right_anchor <= 52.0
            && seg_box.width().0 <= 210.0
            && cy.0 >= core.bottom.0 - 14.0
            && cy.0 <= core.top.0 + 14.0;
        if right_legend && !overlaps_any_table(box_acc.union(*seg_box), table_boxes) {
            box_acc = box_acc.union(*seg_box);
        }
    }
    box_acc
}

#[allow(clippy::too_many_arguments)]
fn is_valid_figure_label_segment(
    seg_box: BBox,
    text: &str,
    core: BBox,
    peers: &[BBox],
    protected: &[BBox],
    clamp_l: f32,
    clamp_r: f32,
    clamp_b: f32,
) -> bool {
    let trimmed = text.trim();
    !trimmed.is_empty()
        && trimmed.len() <= 64
        && seg_box.left.0 >= clamp_l - 1.0
        && seg_box.right.0 <= clamp_r + 1.0
        && seg_box.bottom.0 >= clamp_b - 1.0
        && !line_hits_protected(seg_box, protected)
        && !caption::is_source_or_note_line(trimmed)
        && !caption::is_figure_caption_text(trimmed)
        && !is_closer_to_peer(seg_box, core, peers)
        && !is_prose_sentence(trimmed)
}

fn absorb_adjacent_legend_swatches(
    mut box_acc: BBox,
    filtered: &FilteredPage,
    table_boxes: &[BBox],
    peers: &[BBox],
    clamp_l: f32,
    clamp_r: f32,
) -> BBox {
    for rect in &filtered.rects {
        if rect.color_uncertain
            || rect.fill_color.is_transparent()
            || is_near_white(rect.fill_color)
        {
            continue;
        }
        let w = rect.bbox.width().0;
        let h = rect.bbox.height().0;
        if w < 2.0 || h < 2.0 || w > 24.0 || h > 16.0 {
            continue;
        }
        let b = rect.bbox;
        let v_in = b.bottom.0 >= box_acc.bottom.0 - 4.0 && b.top.0 <= box_acc.top.0 + 4.0;
        let h_near = b.left.0 >= (box_acc.left.0 - 18.0).max(clamp_l)
            && b.right.0 <= (box_acc.right.0 + 75.0).min(clamp_r);
        if v_in
            && h_near
            && !is_closer_to_peer(b, box_acc, peers)
            && !overlaps_any_table(box_acc.union(b), table_boxes)
        {
            box_acc = box_acc.union(b);
        }
    }
    for line in &filtered.lines {
        if line.orientation != LineOrientation::Horizontal
            || line.color.is_transparent()
            || is_near_white(line.color)
            || is_light_neutral_gray(line.color)
        {
            continue;
        }
        let b = line.bbox();
        let w = b.width().0;
        let h = b.height().0;
        if !(8.0..=30.0).contains(&w) || h > 5.0 {
            continue;
        }
        let v_in = b.bottom.0 >= box_acc.bottom.0 - 6.0 && b.top.0 <= box_acc.top.0 + 6.0;
        let h_near = b.left.0 >= (box_acc.left.0 - 28.0).max(clamp_l)
            && b.right.0 <= (box_acc.right.0 + 28.0).min(clamp_r);
        if v_in
            && h_near
            && !is_closer_to_peer(b, box_acc, peers)
            && !overlaps_any_table(box_acc.union(b), table_boxes)
        {
            box_acc = box_acc.union(b);
        }
    }
    box_acc
}

fn absorb_rotated_y_axis_title(
    core: BBox,
    mut box_acc: BBox,
    all_spans: &[StyledSpan],
    table_boxes: &[BBox],
    peers: &[BBox],
    clamp_l: f32,
) -> BBox {
    for span in all_spans {
        if span.is_whitespace_only() {
            continue;
        }
        let rot = span.rotation.value() % 180.0;
        let is_vertical =
            (rot - 90.0).abs() <= 10.0 || span.bbox.height().0 > span.bbox.width().0 * 2.2;
        if !is_vertical {
            continue;
        }
        let (_, cy) = span.bbox.center();
        if span.bbox.right.0 <= box_acc.left.0 + 4.0
            && box_acc.left.0 - span.bbox.right.0 <= 30.0
            && span.bbox.left.0 >= clamp_l - 1.0
            && cy.0 >= core.bottom.0 - 14.0
            && cy.0 <= core.top.0 + 14.0
            && !is_closer_to_peer(span.bbox, core, peers)
            && !overlaps_any_table(box_acc.union(span.bbox), table_boxes)
        {
            box_acc = box_acc.union(span.bbox);
        }
    }
    box_acc
}

fn absorb_top_bottom_figure_lines(box_acc: BBox, ctx: &FigureExpandContext<'_>) -> BBox {
    let with_top = absorb_top_figure_lines(box_acc, ctx);
    absorb_bottom_figure_lines(with_top, ctx)
}

fn line_hits_protected(line_box: BBox, protected: &[BBox]) -> bool {
    protected
        .iter()
        .any(|p| line_box.intersection_percent(*p) > 0.25)
}

fn absorb_top_figure_lines(mut box_acc: BBox, ctx: &FigureExpandContext<'_>) -> BBox {
    let base_font = estimate_inner_font_size(box_acc, ctx.all_spans);
    let probe = BBox::new(
        ctx.clamp_l,
        box_acc.top.0 - 2.0,
        ctx.clamp_r,
        box_acc.top.0 + 92.0,
    );
    let lines = group_spans_into_column_lines(probe, ctx.all_spans);
    let mut above_lines: Vec<&BaseLine> = lines
        .iter()
        .filter(|line| {
            let horiz_ok = line.bbox.right.0 >= box_acc.left.0 - 24.0
                && line.bbox.left.0 <= box_acc.right.0 + 24.0;
            line.bbox.bottom.0 >= box_acc.top.0 - 2.0
                && line.bbox.intersection_percent(box_acc) <= 0.5
                && line.bbox.left.0 >= ctx.clamp_l - 1.0
                && line.bbox.right.0 <= ctx.clamp_r + 1.0
                && horiz_ok
                && !is_closer_to_peer(line.bbox, box_acc, ctx.peers)
        })
        .collect();
    above_lines.sort_by(|a, b| a.bbox.bottom.0.total_cmp(&b.bbox.bottom.0));
    let mut prev_font: Option<f32> = None;
    for (idx, line) in above_lines.iter().take(3).enumerate() {
        let trimmed = line.text.trim();
        let gap = line.bbox.bottom.0 - box_acc.top.0;
        if trimmed.is_empty()
            || gap > 28.0
            || line.bbox.width().0 >= ctx.page_w * 0.85
            || line_hits_protected(line.bbox, ctx.protected)
            || is_prose_sentence(trimmed)
            || (!line.is_bold && is_body_prose(trimmed))
            || is_trailing_prose_fragment(trimmed)
            || prev_font.is_some_and(|p| line.font_size >= p * 1.22)
            || (idx == 0
                && line.font_size >= (base_font * 1.32).max(15.0)
                && has_tight_same_size_line_above(&above_lines, idx))
            || has_unabsorbable_continuation_above(&above_lines, idx, ctx.page_w)
            || overlaps_any_table(box_acc.union(line.bbox), ctx.table_boxes)
        {
            break;
        }
        box_acc = box_acc.union(line.bbox);
        prev_font = Some(line.font_size);
    }
    box_acc
}

fn absorb_bottom_figure_lines(mut box_acc: BBox, ctx: &FigureExpandContext<'_>) -> BBox {
    let probe = BBox::new(
        (box_acc.left.0 - 24.0).max(ctx.clamp_l),
        (box_acc.bottom.0 - 48.0).max(ctx.clamp_b),
        (box_acc.right.0 + 24.0).min(ctx.clamp_r),
        box_acc.bottom.0 + 2.0,
    );
    let lines = group_spans_into_lines(probe, ctx.all_spans);
    let mut below_lines: Vec<&BaseLine> = lines
        .iter()
        .filter(|line| {
            line.bbox.top.0 <= box_acc.bottom.0 + 2.0
                && line.bbox.bottom.0 >= ctx.clamp_b - 1.0
                && line.bbox.intersection_percent(box_acc) <= 0.5
                && line.bbox.left.0 >= ctx.clamp_l - 1.0
                && line.bbox.right.0 <= ctx.clamp_r + 1.0
                && !is_closer_to_peer(line.bbox, box_acc, ctx.peers)
        })
        .collect();
    below_lines.sort_by(|a, b| b.bbox.top.0.total_cmp(&a.bbox.top.0));
    for line in below_lines {
        let trimmed = line.text.trim();
        let gap = box_acc.bottom.0 - line.bbox.top.0;
        if trimmed.is_empty()
            || gap > 24.0
            || line_hits_protected(line.bbox, ctx.protected)
            || is_copyright_stamp(trimmed)
            || caption::is_figure_caption_text(trimmed)
            || caption::is_source_or_note_line(trimmed)
            || is_prose_sentence(trimmed)
            || is_trailing_prose_fragment(trimmed)
            || (!line.is_bold && is_body_prose(trimmed))
            || trimmed.len() > 110
            || overlaps_any_table(box_acc.union(line.bbox), ctx.table_boxes)
        {
            break;
        }
        box_acc = box_acc.union(line.bbox);
    }
    box_acc
}

fn estimate_inner_font_size(region: BBox, spans: &[StyledSpan]) -> f32 {
    let mut sizes: Vec<f32> = spans
        .iter()
        .filter(|s| !s.is_whitespace_only() && region.contains_center_of(s.bbox))
        .map(|s| s.font_size.0)
        .filter(|&sz| sz > 4.0)
        .collect();
    if sizes.is_empty() {
        return 11.0;
    }
    sizes.sort_by(f32::total_cmp);
    sizes[sizes.len() / 2]
}

fn has_tight_same_size_line_above(above_lines: &[&BaseLine], idx: usize) -> bool {
    let Some(next) = above_lines.get(idx + 1) else {
        return false;
    };
    let cur = above_lines[idx];
    let gap = next.bbox.bottom.0 - cur.bbox.top.0;
    gap >= -2.0
        && gap <= cur.font_size.max(8.0) * 0.65
        && (next.font_size - cur.font_size).abs() <= 1.2
}

fn has_unabsorbable_continuation_above(above_lines: &[&BaseLine], idx: usize, page_w: f32) -> bool {
    if !has_tight_same_size_line_above(above_lines, idx) {
        return false;
    }
    let next = above_lines[idx + 1];
    idx >= 2 || next.bbox.width().0 >= page_w * 0.85 || is_prose_sentence(next.text.trim())
}

fn is_copyright_stamp(trimmed: &str) -> bool {
    let lower = trimmed.to_ascii_lowercase();
    lower.contains("cc by") || lower.starts_with("iea.") || lower.starts_with("©")
}

fn group_spans_into_label_segments(region: BBox, spans: &[StyledSpan]) -> Vec<(BBox, String)> {
    let mut inside: Vec<&StyledSpan> = spans
        .iter()
        .filter(|s| !s.is_whitespace_only() && region.contains_center_of(s.bbox))
        .collect();
    if inside.is_empty() {
        return Vec::new();
    }
    inside.sort_by(|a, b| {
        b.baseline
            .0
            .total_cmp(&a.baseline.0)
            .then_with(|| a.bbox.left.0.total_cmp(&b.bbox.left.0))
    });
    let mut rows: Vec<Vec<&StyledSpan>> = Vec::new();
    for span in inside {
        if let Some(last) = rows.last_mut() {
            let tol = last[0].font_size.0.min(span.font_size.0).max(5.0) * 0.55;
            if (last[0].baseline.0 - span.baseline.0).abs() <= tol {
                last.push(span);
                continue;
            }
        }
        rows.push(vec![span]);
    }
    let mut segments = Vec::new();
    for mut row in rows {
        row.sort_by(|a, b| a.bbox.left.0.total_cmp(&b.bbox.left.0));
        let mut seg_box = row[0].bbox;
        let mut text = row[0].text.clone();
        for span in row.into_iter().skip(1) {
            let gap = span.bbox.left.0 - seg_box.right.0;
            let split_gap = (span.font_size.0.max(8.0) * 1.45).max(12.0);
            if gap > split_gap {
                segments.push((seg_box, text));
                seg_box = span.bbox;
                text = span.text.clone();
            } else {
                if gap > span.font_size.0 * 0.18
                    && !text.ends_with(' ')
                    && !span.text.starts_with(' ')
                {
                    text.push(' ');
                }
                text.push_str(&span.text);
                seg_box = seg_box.union(span.bbox);
            }
        }
        segments.push((seg_box, text));
    }
    segments
}

fn is_light_pastel_table_fill(c: crate::model::Rgba) -> bool {
    !c.is_transparent() && !is_near_white(c) && c.r >= 175 && c.g >= 175 && c.b >= 175
}

fn collect_table_row_shading_mask(rects: &[FilledRect], spans: &[StyledSpan]) -> Vec<bool> {
    let mut mask = vec![false; rects.len()];
    let candidates: Vec<usize> = rects
        .iter()
        .enumerate()
        .filter_map(|(i, r)| {
            let h = r.bbox.height().0;
            (!r.color_uncertain
                && is_light_pastel_table_fill(r.fill_color)
                && (5.0..=72.0).contains(&h))
            .then_some(i)
        })
        .collect();
    if candidates.len() < 2 {
        return mask;
    }
    // Group candidates into horizontal rows sharing top and bottom.
    let mut row_groups: Vec<Vec<usize>> = Vec::new();
    for idx in candidates {
        let r = &rects[idx];
        if let Some(g) = row_groups.iter_mut().find(|g| {
            let f = &rects[g[0]];
            (f.bbox.top.0 - r.bbox.top.0).abs() <= 2.5
                && (f.bbox.bottom.0 - r.bbox.bottom.0).abs() <= 2.5
        }) {
            g.push(idx);
        } else {
            row_groups.push(vec![idx]);
        }
    }
    let mut row_bands: Vec<(BBox, crate::model::Rgba, Vec<usize>)> = Vec::new();
    for g in row_groups {
        let mut band = rects[g[0]].bbox;
        for &idx in &g[1..] {
            band = band.union(rects[idx].bbox);
        }
        let has_text = spans
            .iter()
            .any(|sp| !sp.is_whitespace_only() && band.contains_center_of(sp.bbox));
        if has_text && g.len() >= 3 && band.width().0 >= 120.0 {
            for &idx in &g {
                mask[idx] = true;
            }
        }
        if has_text && band.width().0 >= 120.0 {
            row_bands.push((band, rects[g[0]].fill_color, g));
        }
    }
    // Also mark zebra-stacked full-width pastel bands (even when a row is a single rect).
    for i in 0..row_bands.len() {
        let (b_i, c_i, _) = &row_bands[i];
        let peers = row_bands
            .iter()
            .filter(|(b_j, c_j, _)| {
                c_i.is_near(*c_j, 16)
                    && (b_i.left.0 - b_j.left.0).abs() <= 14.0
                    && (b_i.right.0 - b_j.right.0).abs() <= 14.0
                    && (b_i.height().0 - b_j.height().0).abs() <= 4.0
            })
            .count();
        if peers >= 2 {
            for &idx in &row_bands[i].2 {
                mask[idx] = true;
            }
        }
    }
    mask
}

fn has_row_aligned_shaded_table_bands(bbox: BBox, coalesced_rects: &[FilledRect]) -> bool {
    let mut row_bands: Vec<(f32, f32, f32, f32, usize)> = Vec::new();
    for r in coalesced_rects {
        if r.color_uncertain
            || r.fill_color.is_transparent()
            || is_near_white(r.fill_color)
            || (!is_light_neutral_gray(r.fill_color) && !is_light_pastel_table_fill(r.fill_color))
        {
            continue;
        }
        let h = r.bbox.height().0;
        if !(6.0..=36.0).contains(&h) || r.bbox.intersection_percent(bbox) <= 0.5 {
            continue;
        }
        if let Some(band) = row_bands
            .iter_mut()
            .find(|b| (b.0 - r.bbox.bottom.0).abs() <= 2.5 && (b.1 - r.bbox.top.0).abs() <= 2.5)
        {
            band.2 = band.2.min(r.bbox.left.0);
            band.3 = band.3.max(r.bbox.right.0);
            band.4 += 1;
        } else {
            row_bands.push((
                r.bbox.bottom.0,
                r.bbox.top.0,
                r.bbox.left.0,
                r.bbox.right.0,
                1,
            ));
        }
    }
    let min_w = (bbox.width().0 * 0.72).max(120.0);
    row_bands
        .iter()
        .filter(|b| b.4 >= 2 && (b.3 - b.2) >= min_w)
        .count()
        >= 2
}
