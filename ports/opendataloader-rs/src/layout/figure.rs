use crate::{
    layout::{
        caption,
        filter::FilteredPage,
        line,
        rotation::QuarterTurnFrame,
        table::{TableExtractionHints, chart_guard},
    },
    model::{
        BBox, Bounded, Caption, FilledRect, ImageBox, ImageFingerprint, LayoutConfig, LayoutNode,
        LineArtNode, LineOrientation, NodeId, PageIndex, PageStats, PageTextStatus, Paragraph,
        RawPage, StyledSpan, VectorLine, VisualPageKind, is_pdf_whitespace,
    },
};
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
};

mod caption_region;

const MIN_CORE_WIDTH: f32 = 55.0;
const MIN_CORE_HEIGHT: f32 = 40.0;
const SEED_CLUSTER_PAD: f32 = 12.0;
const MIN_FRAME_WIDTH: f32 = 140.0;
const MIN_FRAME_HEIGHT: f32 = 95.0;
const MAX_FIGURE_PAGE_RATIO: f32 = 0.88;
const MAX_ALT_TEXT_CHARS: usize = 200;
const MAX_LOGO_AREA_RATIO: f32 = 0.04;
const MAX_LOGO_WIDTH_PT: f32 = 140.0;
const MAX_LOGO_HEIGHT_PT: f32 = 100.0;
const MIN_LOGO_REPEAT_PAGES: usize = 3;
const MIN_VISUAL_FIGURE_SIDE_PT: f32 = 20.0;
const MIN_COMPOSITE_OVERLAY_ARTS: usize = 10;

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

/// Only validated regions may take ownership of text and drawing primitives.
struct AcceptedFigureRegion {
    bbox: BBox,
    alt_text: Option<String>,
    caption_anchored: bool,
}

#[derive(Clone, Copy)]
struct SpanId(usize);

#[derive(Clone, Copy)]
struct CaptionLineId(usize);

#[derive(Clone, Copy, PartialEq, Eq)]
enum FigureTextRole {
    Outside,
    Label,
    Caption,
    Prose,
}

pub(super) fn stats_with_rendered_figure_labels(raw: &RawPage, nodes: &[LayoutNode]) -> PageStats {
    let mut stats = raw.stats;
    if stats.text_status != PageTextStatus::EncodingCorrupted
        || stats.replacement_chars != 0
        || stats.pua_chars != 0
        || stats.control_chars != 0
    {
        return stats;
    }
    let mut rendered_errors = false;
    for span in raw.texts.iter().filter(|span| span.has_unicode_map_error) {
        if !is_rendered_by_figure(nodes, span.bbox) {
            return stats;
        }
        rendered_errors = true;
    }
    if rendered_errors {
        // Keep the encoding warning. These labels are delivered as rendered
        // pixels, so they must not replace a complete figure with a page scan.
        stats.text_status = PageTextStatus::ReadableText;
        stats.needs_ocr = false;
    }
    stats
}

fn is_rendered_by_figure(nodes: &[LayoutNode], bbox: BBox) -> bool {
    nodes.iter().any(|node| match node {
        LayoutNode::LineArt(art) => art.is_figure && art.bbox.contains_box(bbox),
        LayoutNode::List(list) => list
            .items
            .iter()
            .any(|item| is_rendered_by_figure(&item.contents, bbox)),
        LayoutNode::Table(table) => table
            .cells
            .iter()
            .any(|cell| is_rendered_by_figure(&cell.contents, bbox)),
        LayoutNode::HeaderFooter(hf) => is_rendered_by_figure(&hf.contents, bbox),
        _ => false,
    })
}

pub(crate) fn extract_page_caption_figures(
    filtered: &mut FilteredPage,
    config: &LayoutConfig,
) -> Vec<LayoutNode> {
    if !config.detect_vector_figures {
        return Vec::new();
    }
    let regions: Vec<_> = caption_region::collect_caption_figures(filtered, &filtered.spans)
        .into_iter()
        .map(|bbox| AcceptedFigureRegion {
            bbox,
            alt_text: extract_figure_title(bbox, &filtered.spans),
            caption_anchored: true,
        })
        .collect();
    if regions.is_empty() {
        return Vec::new();
    }
    let mut used_lines = vec![false; filtered.lines.len()];
    let nodes = consume_figures_and_build_nodes(
        filtered,
        &mut used_lines,
        &mut Vec::new(),
        regions,
        config,
    );
    let mut line_index = 0;
    filtered.lines.retain(|_| {
        let keep = !used_lines[line_index];
        line_index += 1;
        keep
    });
    nodes
}

pub(crate) fn extract_page_vector_figures(
    filtered: &mut FilteredPage,
    used_lines: &mut [bool],
    table_nodes: &mut Vec<LayoutNode>,
    table_boxes: &[BBox],
    hints: &TableExtractionHints,
    config: &LayoutConfig,
) -> Vec<LayoutNode> {
    if !config.detect_vector_figures {
        return Vec::new();
    }
    let all_spans = collect_all_available_spans(&filtered.spans, table_nodes);
    let frames = collect_candidate_frames(filtered, &all_spans, table_boxes, hints);
    let mut seeds = collect_plot_seeds(
        filtered,
        used_lines,
        &all_spans,
        table_boxes,
        hints,
        &frames,
    );
    if seeds.is_empty() && frames.is_empty() {
        return Vec::new();
    }
    let protected_paragraphs = protected_prose_regions(&group_spans_into_column_lines(
        filtered.page_box,
        &all_spans,
    ));
    // A rejected coarse grid or compound path may bridge prose and a real plot.
    // Discard that bridge, retaining the plot's independent bars/curves/axes.
    seeds = split_coarse_seeds(seeds, &protected_paragraphs, filtered, &all_spans);
    if seeds.is_empty() && frames.is_empty() {
        return Vec::new();
    }
    let cores = cluster_and_verify_cores(filtered, &all_spans, &seeds, &protected_paragraphs);
    if cores.is_empty() && frames.is_empty() {
        return Vec::new();
    }
    let figure_boxes = build_figure_boxes(
        filtered,
        &all_spans,
        table_boxes,
        &frames,
        &cores,
        &protected_paragraphs,
    );
    if figure_boxes.is_empty() {
        return Vec::new();
    }
    // Expansion can reach a paragraph even when the initial plot core was safe.
    // Validate again before mutating spans or table extraction results.
    let accepted: Vec<_> = figure_boxes
        .into_iter()
        .filter(|&bbox| !has_prose_paragraphs(bbox, &all_spans, 2))
        .map(|bbox| AcceptedFigureRegion {
            bbox,
            alt_text: extract_figure_title(bbox, &all_spans),
            caption_anchored: false,
        })
        .collect();
    drop(all_spans);
    consume_figures_and_build_nodes(filtered, used_lines, table_nodes, accepted, config)
}

fn collect_all_available_spans<'a>(
    remaining: &'a [StyledSpan],
    table_nodes: &[LayoutNode],
) -> Cow<'a, [StyledSpan]> {
    let mut recovered = Vec::new();
    for node in table_nodes {
        collect_node_spans(node, &mut recovered);
    }
    if recovered.is_empty() {
        Cow::Borrowed(remaining)
    } else {
        recovered.extend_from_slice(remaining);
        Cow::Owned(recovered)
    }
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

fn collect_node_spans(node: &LayoutNode, out: &mut Vec<StyledSpan>) {
    match node {
        LayoutNode::TextLine(line) => out.extend(line.spans.iter().cloned()),
        LayoutNode::Paragraph(para) => {
            for line in &para.lines {
                out.extend(line.spans.iter().cloned());
            }
        }
        LayoutNode::Heading(h) => {
            for line in &h.paragraph.lines {
                out.extend(line.spans.iter().cloned());
            }
        }
        LayoutNode::Caption(c) => {
            for line in &c.paragraph.lines {
                out.extend(line.spans.iter().cloned());
            }
        }
        LayoutNode::List(list) => {
            for item in &list.items {
                for line in &item.lines {
                    out.extend(line.spans.iter().cloned());
                }
                for child in &item.contents {
                    collect_node_spans(child, out);
                }
            }
        }
        _ => {}
    }
}

pub(crate) fn prune_document_images(
    raw_pages: &[RawPage],
    page_boxes: &[Option<BBox>],
    page_nodes: &mut [Vec<LayoutNode>],
    config: &LayoutConfig,
) {
    for nodes in page_nodes.iter_mut() {
        deduplicate_page_images(nodes);
    }
    if !config.filter_repeated_logos || raw_pages.len() < MIN_LOGO_REPEAT_PAGES {
        return;
    }
    let repeated_keys = find_repeated_logo_keys(raw_pages);
    let repeated_slots = find_repeated_margin_logo_slots(raw_pages, page_boxes);
    if repeated_keys.is_empty() && repeated_slots.is_empty() {
        return;
    }
    for (idx, nodes) in page_nodes.iter_mut().enumerate() {
        let page_box = page_boxes.get(idx).copied().flatten();
        nodes
            .retain(|node| !is_repeated_logo_node(node, page_box, &repeated_keys, &repeated_slots));
    }
}

/// 视觉页切图兜底：仅对 `is_visual_only && !needs_ocr` 的页面生效。
/// 常规位图页直接复用 export.rs 原图导出；多图拼接/叠加矢量图形的整页
/// 视觉页与无图无图表节点的全页矢量图（地图/示意图）合并/生成单个
/// `LineArtNode { is_figure: true }`，交由 export.rs 一次性渲染落盘。
/// 不改变常规图文混排页的 `MAX_FIGURE_PAGE_RATIO` 防误框保护。
pub(crate) fn ensure_visual_page_figures(
    raw_pages: &[RawPage],
    page_boxes: &[Option<BBox>],
    page_nodes: &mut [Vec<LayoutNode>],
    next_id: &mut usize,
) {
    for (idx, nodes) in page_nodes.iter_mut().enumerate() {
        let Some(raw) = raw_pages.get(idx) else {
            continue;
        };
        if !raw.stats.is_visual_only || raw.stats.needs_ocr {
            continue;
        }
        let page_box = page_boxes
            .get(idx)
            .copied()
            .flatten()
            .unwrap_or_else(|| visual_page_box(raw));
        ensure_single_visual_page(raw, page_box, nodes, next_id);
    }
}

const COMPOSITE_IMAGE_GAP_PT: f32 = 2.0;
const COMPOSITE_MIN_EDGE_OVERLAP_RATIO: f32 = 0.30;
const COMPOSITE_MIN_IMAGE_SIDE_PT: f32 = 10.0;

pub(crate) fn merge_composite_page_images(
    raw_pages: &[RawPage],
    page_boxes: &[Option<BBox>],
    page_nodes: &mut [Vec<LayoutNode>],
    next_id: &mut usize,
) {
    for (idx, nodes) in page_nodes.iter_mut().enumerate() {
        let Some(raw) = raw_pages.get(idx) else {
            continue;
        };
        if raw.stats.needs_ocr || raw.stats.is_visual_only {
            continue;
        }
        let page_box = page_boxes
            .get(idx)
            .copied()
            .flatten()
            .unwrap_or_else(|| visual_page_box(raw));
        merge_single_page_composite_images(raw.index, page_box, nodes, next_id);
    }
}

fn merge_single_page_composite_images(
    page: PageIndex,
    page_box: BBox,
    nodes: &mut Vec<LayoutNode>,
    next_id: &mut usize,
) {
    let page_area = page_box.area().max(1.0);
    let candidates: Vec<(usize, BBox)> = nodes
        .iter()
        .enumerate()
        .filter_map(|(idx, node)| match node {
            LayoutNode::Image(img)
                if img.image.bbox.width().0 >= COMPOSITE_MIN_IMAGE_SIDE_PT
                    && img.image.bbox.height().0 >= COMPOSITE_MIN_IMAGE_SIDE_PT
                    && img.image.bbox.area() <= page_area * 0.85 =>
            {
                Some((idx, img.image.bbox))
            }
            _ => None,
        })
        .collect();
    if candidates.len() < 2 {
        return;
    }
    let clusters = cluster_adjacent_images(&candidates);
    let mut remove_node_indices = vec![false; nodes.len()];
    let mut insertions: Vec<(usize, BBox)> = Vec::new();
    for cluster in clusters {
        if cluster.len() < 2 {
            continue;
        }
        let Some(union_box) = cluster
            .iter()
            .map(|&ci| candidates[ci].1)
            .reduce(BBox::union)
        else {
            continue;
        };
        let crop = union_box.intersect(page_box).unwrap_or(union_box);
        if crop.width().0 < MIN_VISUAL_FIGURE_SIDE_PT
            || crop.height().0 < MIN_VISUAL_FIGURE_SIDE_PT
            || composite_swallows_body_content(crop, nodes)
        {
            continue;
        }
        let first_idx = cluster
            .iter()
            .map(|&ci| candidates[ci].0)
            .min()
            .unwrap_or(0);
        for &ci in &cluster {
            remove_node_indices[candidates[ci].0] = true;
        }
        let expanded = BBox::new(
            crop.left.0 - COMPOSITE_IMAGE_GAP_PT,
            crop.bottom.0 - COMPOSITE_IMAGE_GAP_PT,
            crop.right.0 + COMPOSITE_IMAGE_GAP_PT,
            crop.top.0 + COMPOSITE_IMAGE_GAP_PT,
        );
        for (node_idx, node) in nodes.iter().enumerate() {
            if let LayoutNode::Image(img) = node
                && expanded.contains_center_of(img.image.bbox)
                && img.image.bbox.area() <= crop.area() * 0.95
            {
                remove_node_indices[node_idx] = true;
            }
        }
        insertions.push((first_idx, crop));
    }
    if insertions.is_empty() {
        return;
    }
    insertions.sort_by_key(|(pos, _)| *pos);
    let mut next_ins = 0usize;
    let mut rebuilt = Vec::with_capacity(nodes.len());
    for (idx, node) in std::mem::take(nodes).into_iter().enumerate() {
        while next_ins < insertions.len() && insertions[next_ins].0 == idx {
            let bbox = insertions[next_ins].1;
            rebuilt.push(LayoutNode::LineArt(LineArtNode {
                id: Some(NodeId(*next_id)),
                page,
                bbox,
                rules: Vec::new(),
                is_figure: true,
                alt_text: None,
                asset_file: None,
            }));
            *next_id += 1;
            next_ins += 1;
        }
        if !remove_node_indices[idx] {
            rebuilt.push(node);
        }
    }
    *nodes = rebuilt;
}

fn cluster_adjacent_images(candidates: &[(usize, BBox)]) -> Vec<Vec<usize>> {
    let n = candidates.len();
    let mut parent: Vec<usize> = (0..n).collect();
    for i in 0..n {
        for j in (i + 1)..n {
            if images_are_tiled_or_overlapping(candidates[i].1, candidates[j].1) {
                let mut ra = i;
                while parent[ra] != ra {
                    parent[ra] = parent[parent[ra]];
                    ra = parent[ra];
                }
                let mut rb = j;
                while parent[rb] != rb {
                    parent[rb] = parent[parent[rb]];
                    rb = parent[rb];
                }
                if ra != rb {
                    parent[rb] = ra;
                }
            }
        }
    }
    let mut groups: Vec<Vec<usize>> = vec![Vec::new(); n];
    for i in 0..n {
        let mut r = i;
        while parent[r] != r {
            r = parent[r];
        }
        groups[r].push(i);
    }
    groups.into_iter().filter(|g| !g.is_empty()).collect()
}

fn images_are_tiled_or_overlapping(a: BBox, b: BBox) -> bool {
    if a.overlap_area(b) > 0.0 {
        return true;
    }
    let dx = (a.left.0.max(b.left.0) - a.right.0.min(b.right.0)).max(0.0);
    let dy = (a.bottom.0.max(b.bottom.0) - a.top.0.min(b.top.0)).max(0.0);
    if dx > COMPOSITE_IMAGE_GAP_PT || dy > COMPOSITE_IMAGE_GAP_PT {
        return false;
    }
    let overlap_x = (a.right.0.min(b.right.0) - a.left.0.max(b.left.0)).max(0.0);
    let overlap_y = (a.top.0.min(b.top.0) - a.bottom.0.max(b.bottom.0)).max(0.0);
    let min_w = a.width().0.min(b.width().0).max(1.0);
    let min_h = a.height().0.min(b.height().0).max(1.0);
    let vertical_edge_match =
        dx <= COMPOSITE_IMAGE_GAP_PT && overlap_y >= min_h * COMPOSITE_MIN_EDGE_OVERLAP_RATIO;
    let horizontal_edge_match =
        dy <= COMPOSITE_IMAGE_GAP_PT && overlap_x >= min_w * COMPOSITE_MIN_EDGE_OVERLAP_RATIO;
    vertical_edge_match || horizontal_edge_match
}

fn composite_swallows_body_content(crop: BBox, nodes: &[LayoutNode]) -> bool {
    for node in nodes {
        match node {
            LayoutNode::Table(table) if !table.is_text_block() => {
                if crop.overlap_area(table.bbox) > table.bbox.area() * 0.10 {
                    return true;
                }
            }
            LayoutNode::Paragraph(para) => {
                if crop.contains_center_of(para.bbox)
                    && (para.lines.len() >= 2 || para.text().trim().chars().count() >= 40)
                {
                    return true;
                }
            }
            LayoutNode::List(list) if crop.contains_center_of(list.bbox) => {
                return true;
            }
            _ => {}
        }
    }
    false
}

pub(crate) fn absorb_overlay_labels_in_cropped_images(
    raw_pages: &[RawPage],
    page_nodes: &mut [Vec<LayoutNode>],
) {
    for (idx, nodes) in page_nodes.iter_mut().enumerate() {
        if raw_pages.get(idx).is_some_and(|raw| {
            raw.stats.has_ocr_text_layer || raw.stats.needs_ocr || raw.stats.is_visual_only
        }) {
            continue;
        }
        let crop_boxes: Vec<BBox> = nodes
            .iter()
            .filter_map(|node| match node {
                LayoutNode::Image(img)
                    if img.image.fingerprint.is_none()
                        && img.image.object_slot.is_some()
                        && img.image.area_ratio < 0.75
                        && img.image.bbox.width().0 >= 60.0
                        && img.image.bbox.height().0 >= 60.0 =>
                {
                    Some(img.image.bbox)
                }
                _ => None,
            })
            .collect();
        if crop_boxes.is_empty() {
            continue;
        }
        nodes.retain(|node| !is_overlay_label_inside_crops(node, &crop_boxes));
    }
}

fn is_overlay_label_inside_crops(node: &LayoutNode, crop_boxes: &[BBox]) -> bool {
    let (bbox, line_count, char_count) = match node {
        LayoutNode::Paragraph(para) if !para.is_code_block => {
            let chars = para
                .text()
                .chars()
                .filter(|c| !is_pdf_whitespace(*c))
                .count();
            (para.bbox, para.lines.len(), chars)
        }
        LayoutNode::Heading(heading) => {
            let chars = heading
                .paragraph
                .text()
                .chars()
                .filter(|c| !is_pdf_whitespace(*c))
                .count();
            (heading.bbox(), heading.paragraph.lines.len(), chars)
        }
        LayoutNode::TextLine(line) => {
            let chars = line
                .text()
                .chars()
                .filter(|c| !is_pdf_whitespace(*c))
                .count();
            (line.bbox, 1, chars)
        }
        _ => return false,
    };
    if line_count > 3 || char_count == 0 || char_count > 120 {
        return false;
    }
    crop_boxes
        .iter()
        .any(|&crop| crop.contains_center_of(bbox) && bbox.intersection_percent(crop) >= 0.85)
}

fn visual_page_box(raw: &RawPage) -> BBox {
    let frame = QuarterTurnFrame::for_page(raw);
    frame.forward_bbox(raw.effective_box())
}

fn ensure_single_visual_page(
    raw: &RawPage,
    page_box: BBox,
    nodes: &mut Vec<LayoutNode>,
    next_id: &mut usize,
) {
    if contains_figure_line_art(nodes) {
        return;
    }
    let has_image = contains_image_node(nodes);
    let composite = matches!(
        raw.stats.text_status,
        PageTextStatus::VisualOnly(VisualPageKind::FullPageRaster)
    ) && (raw.images.len() >= 2
        || raw.line_arts.len() >= MIN_COMPOSITE_OVERLAY_ARTS);
    if !composite && has_image {
        return;
    }
    let Some(bbox) = visual_content_union(raw) else {
        return;
    };
    if bbox.width().value() < MIN_VISUAL_FIGURE_SIDE_PT
        || bbox.height().value() < MIN_VISUAL_FIGURE_SIDE_PT
    {
        return;
    }
    let crop = bbox.intersect(page_box).unwrap_or(bbox);
    if crop.width().value() < MIN_VISUAL_FIGURE_SIDE_PT
        || crop.height().value() < MIN_VISUAL_FIGURE_SIDE_PT
    {
        return;
    }
    if composite && has_image {
        remove_image_nodes(nodes);
    }
    insert_visual_figure_node(raw.index, crop, nodes, next_id);
}

fn contains_image_node(nodes: &[LayoutNode]) -> bool {
    nodes.iter().any(|node| match node {
        LayoutNode::Image(_) => true,
        LayoutNode::List(list) => list
            .items
            .iter()
            .any(|item| contains_image_node(&item.contents)),
        LayoutNode::Table(table) => table
            .cells
            .iter()
            .any(|cell| contains_image_node(&cell.contents)),
        LayoutNode::HeaderFooter(hf) => contains_image_node(&hf.contents),
        _ => false,
    })
}

fn contains_figure_line_art(nodes: &[LayoutNode]) -> bool {
    nodes.iter().any(|node| match node {
        LayoutNode::LineArt(art) => art.is_figure,
        LayoutNode::List(list) => list
            .items
            .iter()
            .any(|item| contains_figure_line_art(&item.contents)),
        LayoutNode::Table(table) => table
            .cells
            .iter()
            .any(|cell| contains_figure_line_art(&cell.contents)),
        LayoutNode::HeaderFooter(hf) => contains_figure_line_art(&hf.contents),
        _ => false,
    })
}

fn remove_image_nodes(nodes: &mut Vec<LayoutNode>) {
    nodes.retain(|node| !matches!(node, LayoutNode::Image(_)));
    for node in nodes.iter_mut() {
        match node {
            LayoutNode::List(list) => {
                for item in &mut list.items {
                    remove_image_nodes(&mut item.contents);
                }
            }
            LayoutNode::Table(table) => {
                for cell in &mut table.cells {
                    remove_image_nodes(&mut cell.contents);
                }
            }
            LayoutNode::HeaderFooter(hf) => remove_image_nodes(&mut hf.contents),
            _ => {}
        }
    }
}

/// 聚合页面所有非空图形边界（位图 ∪ 矢量路径 ∪ 线条 ∪ 填充矩形，
/// 与页面有效区域求交），并转换到版面直立的坐标系。
fn visual_content_union(raw: &RawPage) -> Option<BBox> {
    let frame = QuarterTurnFrame::for_page(raw);
    let page_box = raw.effective_box();
    let mut acc: Option<BBox> = None;
    for image in &raw.images {
        acc = union_visible_box(acc, image.bbox, page_box);
    }
    for art in &raw.line_arts {
        acc = union_visible_box(acc, *art, page_box);
    }
    for line in &raw.lines {
        acc = union_visible_box(acc, line.bbox(), page_box);
    }
    for rect in &raw.rects {
        acc = union_visible_box(acc, rect.bbox, page_box);
    }
    acc.map(|bbox| frame.forward_bbox(bbox))
}

fn union_visible_box(acc: Option<BBox>, source: BBox, page_box: BBox) -> Option<BBox> {
    let Some(rect) = source.intersect(page_box) else {
        return acc;
    };
    Some(match acc {
        Some(acc) => acc.union(rect),
        None => rect,
    })
}

fn insert_visual_figure_node(
    page: PageIndex,
    bbox: BBox,
    nodes: &mut Vec<LayoutNode>,
    next_id: &mut usize,
) {
    let node = LayoutNode::LineArt(LineArtNode {
        id: Some(NodeId(*next_id)),
        page,
        bbox,
        rules: Vec::new(),
        is_figure: true,
        alt_text: None,
        asset_file: None,
    });
    *next_id += 1;
    let mid_y = bbox.center().1.0;
    let insert_pos = nodes
        .iter()
        .position(|node| node.bbox().center().1.0 < mid_y)
        .unwrap_or(nodes.len());
    nodes.insert(insert_pos, node);
}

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

pub(crate) fn detect_rect_frames(lines: &[VectorLine]) -> Vec<BBox> {
    let mut horizontals: Vec<VectorLine> = Vec::new();
    let mut verticals: Vec<VectorLine> = Vec::new();
    for &line in lines {
        match line.orientation {
            LineOrientation::Horizontal if line.length().0 >= MIN_FRAME_WIDTH => {
                horizontals.push(line);
            }
            LineOrientation::Vertical if line.length().0 >= MIN_FRAME_HEIGHT => {
                verticals.push(line);
            }
            _ => {}
        }
    }
    let mut frames = Vec::new();
    for (i, top) in horizontals.iter().enumerate() {
        let top_y = top.start.1.0;
        let x0 = top.start.0.0.min(top.end.0.0);
        let x1 = top.start.0.0.max(top.end.0.0);
        for bot in horizontals.iter().skip(i + 1) {
            let bot_y = bot.start.1.0;
            let bx0 = bot.start.0.0.min(bot.end.0.0);
            let bx1 = bot.start.0.0.max(bot.end.0.0);
            let (y_lo, y_hi) = if bot_y < top_y {
                (bot_y, top_y)
            } else {
                (top_y, bot_y)
            };
            if y_hi - y_lo < MIN_FRAME_HEIGHT || (x0 - bx0).abs() > 4.0 || (x1 - bx1).abs() > 4.0 {
                continue;
            }
            let has_left = verticals.iter().any(|v| {
                let vx = v.start.0.0;
                let vy0 = v.start.1.0.min(v.end.1.0);
                let vy1 = v.start.1.0.max(v.end.1.0);
                (vx - x0).abs() <= 4.0 && vy0 <= y_lo + 4.0 && vy1 >= y_hi - 4.0
            });
            let has_right = verticals.iter().any(|v| {
                let vx = v.start.0.0;
                let vy0 = v.start.1.0.min(v.end.1.0);
                let vy1 = v.start.1.0.max(v.end.1.0);
                (vx - x1).abs() <= 4.0 && vy0 <= y_lo + 4.0 && vy1 >= y_hi - 4.0
            });
            if has_left && has_right {
                frames.push(BBox::new(x0.min(bx0), y_lo, x1.max(bx1), y_hi));
            }
        }
    }
    frames
}

fn collect_plot_seeds(
    filtered: &FilteredPage,
    used_lines: &[bool],
    all_spans: &[StyledSpan],
    table_boxes: &[BBox],
    hints: &TableExtractionHints,
    frames: &[BBox],
) -> Vec<PlotSeed> {
    let page_area = filtered.page_box.area().max(1.0);
    let mut seeds = Vec::new();
    for &bbox in &hints.rejected_chart_boxes {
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
    let coalesced_rects = chart_guard::coalesce_adjacent_same_color_rects(&filtered.rects);
    for rect in &coalesced_rects {
        if is_chart_fill_rect(rect, page_area, all_spans, table_boxes) {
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
        if has_prose_paragraphs(bbox, all_spans, 2) {
            continue;
        }
        let has_ticks = has_nearby_axis_ticks(bbox, all_spans);
        let strong_signal = has_rejected
            || chart_guard::has_chart_bar_rects(bbox, &filtered.rects)
            || chart_guard::has_chart_area_polygons(bbox, &filtered.rects)
            || ((line_art_count >= 3 || colored_rect_count >= 3)
                && (has_ticks || grid_line_count >= 3))
            || (wide_line_art_count >= 1
                && grid_line_count >= 3
                && (has_ticks || dashed_grid_count >= 2))
            || (colored_rect_count >= 2 && has_ticks)
            || (grid_line_count >= 5 && has_ticks)
            || (line_art_count >= 6 && text_area_ratio(bbox, all_spans) < 0.35);
        if strong_signal {
            cores.push(VerifiedCore { bbox });
        }
    }
    cores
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
    let mut y_ticks = 0usize;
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
            && cx.0 <= core.right.0 + 12.0
        {
            x_ticks += 1;
        }
        if span.bbox.right.0 <= core.left.0 + 6.0
            && cx.0 >= core.left.0 - 44.0
            && cy.0 >= core.bottom.0 - 10.0
            && cy.0 <= core.top.0 + 10.0
        {
            y_ticks += 1;
        }
        if x_ticks >= 3 || y_ticks >= 3 {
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

fn is_cjk_character(c: char) -> bool {
    matches!(c, '\u{3400}'..='\u{9fff}' | '\u{f900}'..='\u{faff}')
}

fn narrow_prose_regions(lines: &[GroupedLine]) -> Vec<BBox> {
    struct ProseRun {
        bbox: BBox,
        baseline: f32,
        font_size: f32,
        lines: usize,
        chars: usize,
        punctuation: bool,
    }
    let mut runs: Vec<ProseRun> = Vec::new();
    let mut in_note_block = false;
    let mut prev_note_y = 0.0_f32;
    for line in lines {
        let trimmed = line.text.trim();
        if is_source_or_note_line(trimmed) {
            in_note_block = true;
            prev_note_y = line.baseline;
            continue;
        }
        if in_note_block && (prev_note_y - line.baseline).abs() <= 16.0 {
            prev_note_y = line.baseline;
            continue;
        }
        in_note_block = false;
        if line.is_bold || trimmed.is_ascii() {
            continue;
        }
        let char_count = trimmed.chars().count();
        let cjk = trimmed.chars().filter(|&c| is_cjk_character(c)).count();
        if !line.is_bold
            && cjk >= 6
            && cjk * 2 >= char_count
            && line.bbox.width().0 >= line.font_size * 5.0
            && !caption::is_figure_caption_text(trimmed)
        {
            let punctuation = trimmed.contains(['，', '。', '；', '！', '？']);
            if let Some(run) = runs.iter_mut().find(|r| {
                let gap = r.baseline - line.baseline;
                gap > 0.0
                    && gap <= line.font_size.max(r.font_size) * 2.2
                    && (r.bbox.left.0 - line.bbox.left.0).abs() <= line.font_size * 1.2
                    && (r.font_size - line.font_size).abs() <= 1.2
            }) {
                run.baseline = line.baseline;
                run.bbox = run.bbox.union(line.bbox);
                run.lines += 1;
                run.chars += cjk;
                run.punctuation |= punctuation;
            } else {
                runs.push(ProseRun {
                    bbox: line.bbox,
                    baseline: line.baseline,
                    font_size: line.font_size,
                    lines: 1,
                    chars: cjk,
                    punctuation,
                });
            }
        }
    }
    runs.into_iter()
        .filter(|r| r.lines >= 3 && r.chars >= 30 && r.punctuation)
        .map(|r| r.bbox)
        .collect()
}

fn protected_prose_regions(lines: &[GroupedLine]) -> Vec<BBox> {
    let mut regions = narrow_prose_regions(lines);
    let mut note_baseline = None;
    for line in lines {
        let text = line.text.trim();
        if is_source_or_note_line(text)
            || note_baseline.is_some_and(|y: f32| (y - line.baseline).abs() <= 16.0)
        {
            note_baseline = Some(line.baseline);
            continue;
        }
        note_baseline = None;
        if (!line.is_bold || is_prose_sentence(text))
            && line.bbox.width().0 >= line.font_size * 12.0
            && is_body_prose(text)
        {
            regions.push(line.bbox);
        }
    }
    regions
}

fn has_prose_paragraphs(region: BBox, spans: &[StyledSpan], min_lines: usize) -> bool {
    let lines = group_spans_into_column_lines(region, spans);
    if !narrow_prose_regions(&lines).is_empty() {
        return true;
    }
    let mut in_note_block = false;
    let mut prev_note_y = 0.0;
    let mut prose_count = 0;
    for line in &lines {
        let trimmed = line.text.trim();
        if is_source_or_note_line(trimmed) {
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
    let mut ordered_frames = frames.to_vec();
    ordered_frames.sort_by(|a, b| b.area().total_cmp(&a.area()));
    let mut used_core = vec![false; cores.len()];
    let mut result: Vec<BBox> = Vec::new();
    for frame in ordered_frames {
        let mut enclosed_any = false;
        for (idx, core) in cores.iter().enumerate() {
            if !used_core[idx] && core.bbox.intersection_percent(frame) > 0.65 {
                enclosed_any = true;
            }
        }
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
        let mut expanded = expand_frameless_figure(group, filtered, all_spans, table_boxes, &peers);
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

fn expand_frameless_figure(
    core: BBox,
    filtered: &FilteredPage,
    all_spans: &[StyledSpan],
    table_boxes: &[BBox],
    peers: &[BBox],
) -> BBox {
    let page_w = filtered.page_box.width().0.max(1.0);
    let (clamp_l, clamp_r) = horizontal_peer_clamp(core, peers, filtered.page_box);
    let mut box_acc = absorb_axis_and_legend_labels(
        core,
        filtered,
        all_spans,
        table_boxes,
        peers,
        clamp_l,
        clamp_r,
    );
    box_acc = absorb_rotated_y_axis_title(core, box_acc, all_spans, table_boxes, peers, clamp_l);
    let expanded = absorb_top_bottom_figure_lines(
        box_acc,
        page_w,
        all_spans,
        table_boxes,
        peers,
        clamp_l,
        clamp_r,
    );
    absorb_adjacent_legend_swatches(expanded, filtered, table_boxes, peers, clamp_l, clamp_r)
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

fn absorb_axis_and_legend_labels(
    core: BBox,
    filtered: &FilteredPage,
    all_spans: &[StyledSpan],
    table_boxes: &[BBox],
    peers: &[BBox],
    clamp_l: f32,
    clamp_r: f32,
) -> BBox {
    let mut box_acc = core;
    let probe = BBox::new(
        (core.left.0 - 160.0).max(clamp_l),
        core.bottom.0 - 36.0,
        (core.right.0 + 240.0).min(clamp_r),
        core.top.0 + 18.0,
    );
    let segments = group_spans_into_label_segments(probe, all_spans);
    for (seg_box, text) in &segments {
        if !is_valid_figure_label_segment(*seg_box, text, core, peers, clamp_l, clamp_r) {
            continue;
        }
        let (cx, cy) = seg_box.center();
        let left_axis = seg_box.right.0 <= core.left.0 + 8.0
            && core.left.0 - seg_box.right.0 <= 26.0
            && seg_box.width().0 <= 150.0
            && cy.0 >= core.bottom.0 - 14.0
            && cy.0 <= core.top.0 + 14.0;
        let bottom_axis = cy.0 <= core.bottom.0 + 6.0
            && cy.0 >= core.bottom.0 - 32.0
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
        if !is_valid_figure_label_segment(*seg_box, text, core, peers, clamp_l, clamp_r) {
            continue;
        }
        let (_, cy) = seg_box.center();
        let right_legend = seg_box.left.0 >= core.right.0 - 8.0
            && seg_box.left.0 - right_anchor <= 45.0
            && seg_box.width().0 <= 210.0
            && cy.0 >= core.bottom.0 - 14.0
            && cy.0 <= core.top.0 + 14.0;
        if right_legend && !overlaps_any_table(box_acc.union(*seg_box), table_boxes) {
            box_acc = box_acc.union(*seg_box);
        }
    }
    box_acc
}

fn is_valid_figure_label_segment(
    seg_box: BBox,
    text: &str,
    core: BBox,
    peers: &[BBox],
    clamp_l: f32,
    clamp_r: f32,
) -> bool {
    let trimmed = text.trim();
    !trimmed.is_empty()
        && trimmed.len() <= 64
        && seg_box.left.0 >= clamp_l - 1.0
        && seg_box.right.0 <= clamp_r + 1.0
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

fn absorb_top_bottom_figure_lines(
    box_acc: BBox,
    page_w: f32,
    all_spans: &[StyledSpan],
    table_boxes: &[BBox],
    peers: &[BBox],
    clamp_l: f32,
    clamp_r: f32,
) -> BBox {
    let with_top = absorb_top_figure_lines(
        box_acc,
        page_w,
        all_spans,
        table_boxes,
        peers,
        clamp_l,
        clamp_r,
    );
    absorb_bottom_figure_lines(with_top, all_spans, table_boxes, peers, clamp_l, clamp_r)
}

fn absorb_top_figure_lines(
    mut box_acc: BBox,
    page_w: f32,
    all_spans: &[StyledSpan],
    table_boxes: &[BBox],
    peers: &[BBox],
    clamp_l: f32,
    clamp_r: f32,
) -> BBox {
    let base_font = estimate_inner_font_size(box_acc, all_spans);
    let probe = BBox::new(clamp_l, box_acc.top.0 - 2.0, clamp_r, box_acc.top.0 + 92.0);
    let lines = group_spans_into_column_lines(probe, all_spans);
    let mut above_lines: Vec<&GroupedLine> = lines
        .iter()
        .filter(|line| {
            let horiz_ok = line.bbox.right.0 >= box_acc.left.0 - 24.0
                && line.bbox.left.0 <= box_acc.right.0 + 24.0;
            line.bbox.bottom.0 >= box_acc.top.0 - 2.0
                && line.bbox.intersection_percent(box_acc) <= 0.5
                && line.bbox.left.0 >= clamp_l - 1.0
                && line.bbox.right.0 <= clamp_r + 1.0
                && horiz_ok
                && !is_closer_to_peer(line.bbox, box_acc, peers)
        })
        .collect();
    above_lines.sort_by(|a, b| a.bbox.bottom.0.total_cmp(&b.bbox.bottom.0));
    let mut prev_font: Option<f32> = None;
    for (idx, line) in above_lines.iter().take(3).enumerate() {
        let trimmed = line.text.trim();
        let gap = line.bbox.bottom.0 - box_acc.top.0;
        if trimmed.is_empty()
            || gap > 28.0
            || line.bbox.width().0 >= page_w * 0.85
            || is_prose_sentence(trimmed)
            || (!line.is_bold && is_body_prose(trimmed))
            || is_trailing_prose_fragment(trimmed)
            || prev_font.is_some_and(|p| line.font_size >= p * 1.22)
            || (idx == 0
                && line.font_size >= (base_font * 1.32).max(15.0)
                && has_tight_same_size_line_above(&above_lines, idx))
            || has_unabsorbable_continuation_above(&above_lines, idx, page_w)
            || overlaps_any_table(box_acc.union(line.bbox), table_boxes)
        {
            break;
        }
        box_acc = box_acc.union(line.bbox);
        prev_font = Some(line.font_size);
    }
    box_acc
}

fn absorb_bottom_figure_lines(
    mut box_acc: BBox,
    all_spans: &[StyledSpan],
    table_boxes: &[BBox],
    peers: &[BBox],
    clamp_l: f32,
    clamp_r: f32,
) -> BBox {
    let probe = BBox::new(
        (box_acc.left.0 - 24.0).max(clamp_l),
        box_acc.bottom.0 - 48.0,
        (box_acc.right.0 + 24.0).min(clamp_r),
        box_acc.bottom.0 + 2.0,
    );
    let lines = group_spans_into_lines(probe, all_spans);
    let mut below_lines: Vec<&GroupedLine> = lines
        .iter()
        .filter(|line| {
            line.bbox.top.0 <= box_acc.bottom.0 + 2.0
                && line.bbox.intersection_percent(box_acc) <= 0.5
                && line.bbox.left.0 >= clamp_l - 1.0
                && line.bbox.right.0 <= clamp_r + 1.0
                && !is_closer_to_peer(line.bbox, box_acc, peers)
        })
        .collect();
    below_lines.sort_by(|a, b| b.bbox.top.0.total_cmp(&a.bbox.top.0));
    for line in below_lines {
        let trimmed = line.text.trim();
        let gap = box_acc.bottom.0 - line.bbox.top.0;
        if trimmed.is_empty()
            || gap > 24.0
            || is_copyright_stamp(trimmed)
            || is_source_or_note_line(trimmed)
            || is_prose_sentence(trimmed)
            || (!line.is_bold && is_body_prose(trimmed))
            || trimmed.len() > 110
            || overlaps_any_table(box_acc.union(line.bbox), table_boxes)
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

fn has_tight_same_size_line_above(above_lines: &[&GroupedLine], idx: usize) -> bool {
    let Some(next) = above_lines.get(idx + 1) else {
        return false;
    };
    let cur = above_lines[idx];
    let gap = next.bbox.bottom.0 - cur.bbox.top.0;
    gap >= -2.0
        && gap <= cur.font_size.max(8.0) * 0.65
        && (next.font_size - cur.font_size).abs() <= 1.2
}

fn has_unabsorbable_continuation_above(
    above_lines: &[&GroupedLine],
    idx: usize,
    page_w: f32,
) -> bool {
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

fn consume_figures_and_build_nodes(
    filtered: &mut FilteredPage,
    used_lines: &mut [bool],
    table_nodes: &mut Vec<LayoutNode>,
    regions: Vec<AcceptedFigureRegion>,
    config: &LayoutConfig,
) -> Vec<LayoutNode> {
    if regions.is_empty() {
        return Vec::new();
    }
    let figure_boxes: Vec<_> = regions.iter().map(|r| r.bbox).collect();
    let mut roles = vec![FigureTextRole::Outside; filtered.spans.len()];
    let mut caption_lines: Vec<Vec<StyledSpan>> = Vec::new();
    let mut caption_owners = vec![None; filtered.spans.len()];
    for bbox in caption_region::figure_caption_boxes(filtered.page_box, &filtered.spans) {
        let nearby = figure_boxes.iter().any(|figure| {
            let gap = (bbox.bottom.0 - figure.top.0).max(figure.bottom.0 - bbox.top.0);
            bbox.right.0 > figure.left.0
                && bbox.left.0 < figure.right.0
                && gap <= bbox.height().0.max(10.0) * 3.0
        });
        if !nearby {
            continue;
        }
        let owner = CaptionLineId(caption_lines.len());
        caption_lines.push(Vec::new());
        for (index, span) in filtered.spans.iter().enumerate() {
            if bbox.contains_center_of(span.bbox) && caption_owners[index].is_none() {
                caption_owners[index] = Some(owner);
                roles[index] = FigureTextRole::Caption;
            }
        }
    }
    for line in group_spans_into_column_lines(filtered.page_box, &filtered.spans) {
        let role = if caption::is_figure_caption_text(line.text.trim())
            || is_source_or_note_line(line.text.trim())
        {
            FigureTextRole::Caption
        } else if (!line.is_bold || is_prose_sentence(line.text.trim()))
            && is_body_prose(line.text.trim())
        {
            FigureTextRole::Prose
        } else {
            FigureTextRole::Label
        };
        let mut caption_id = None;
        for (idx, span) in filtered.spans.iter().enumerate() {
            if caption_owners[idx].is_some() {
                continue;
            }
            let id = SpanId(idx);
            if line.bbox.contains_center_of(span.bbox)
                && figure_boxes
                    .iter()
                    .any(|&fb| expand_bbox(fb, 2.0, 2.0, 2.0, 2.0).contains_center_of(span.bbox))
            {
                roles[id.0] = if role == FigureTextRole::Prose
                    && regions.iter().any(|region| {
                        region.caption_anchored && region.bbox.contains_center_of(span.bbox)
                    }) {
                    FigureTextRole::Label
                } else {
                    role
                };
                if role == FigureTextRole::Caption {
                    let owner = *caption_id.get_or_insert_with(|| {
                        let owner = CaptionLineId(caption_lines.len());
                        caption_lines.push(Vec::new());
                        owner
                    });
                    caption_owners[id.0] = Some(owner);
                }
            }
        }
    }
    let mut nodes = Vec::with_capacity(figure_boxes.len());
    for AcceptedFigureRegion { bbox, alt_text, .. } in regions {
        nodes.push(LayoutNode::LineArt(LineArtNode {
            id: None,
            page: filtered.page,
            bbox,
            rules: Vec::new(),
            is_figure: true,
            alt_text,
            asset_file: None,
        }));
    }
    filtered.spans = std::mem::take(&mut filtered.spans)
        .into_iter()
        .enumerate()
        .filter_map(|(idx, span)| {
            if let Some(owner) = caption_owners[idx] {
                caption_lines[owner.0].push(span);
                None
            } else if roles[idx] == FigureTextRole::Label {
                None
            } else {
                Some(span)
            }
        })
        .collect();
    // Caption font/numbering must not influence body heading and list inference.
    for mut spans in caption_lines {
        spans.sort_by(|a, b| {
            b.baseline
                .0
                .total_cmp(&a.baseline.0)
                .then_with(|| a.bbox.left.0.total_cmp(&b.bbox.left.0))
        });
        let lines = line::process_text_lines(filtered.page, spans, &[], &[], config);
        if let Some(paragraph) = Paragraph::from_lines(lines) {
            nodes.push(LayoutNode::Caption(Caption::from_paragraph(
                paragraph, None,
            )));
        }
    }
    filtered.images.retain(|img| {
        !figure_boxes.iter().any(|&fb| {
            img.bbox
                .intersection_percent(expand_bbox(fb, 2.0, 2.0, 2.0, 2.0))
                > 0.70
        })
    });
    filtered
        .rects
        .retain(|rect| !figure_boxes.iter().any(|bbox| bbox.contains_box(rect.bbox)));
    filtered
        .line_arts
        .retain(|art| !figure_boxes.iter().any(|bbox| bbox.contains_box(*art)));
    filtered
        .chart_line_arts
        .retain(|art| !figure_boxes.iter().any(|bbox| bbox.contains_box(*art)));
    table_nodes.retain(|node| match node {
        LayoutNode::Table(_) => true,
        LayoutNode::Image(img) => !figure_boxes.iter().any(|&fb| {
            img.image
                .bbox
                .intersection_percent(expand_bbox(fb, 2.0, 2.0, 2.0, 2.0))
                > 0.70
        }),
        other => {
            if matches!(other, LayoutNode::Caption(_)) || is_body_prose(&other.text()) {
                return true;
            }
            let b = other.bbox();
            !figure_boxes
                .iter()
                .any(|&fb| expand_bbox(fb, 2.0, 2.0, 2.0, 2.0).contains_center_of(b))
        }
    });
    for (idx, line) in filtered.lines.iter().enumerate() {
        let lb = line.bbox();
        if figure_boxes
            .iter()
            .any(|&fb| expand_bbox(fb, 2.0, 2.0, 2.0, 2.0).contains_center_of(lb))
            && let Some(slot) = used_lines.get_mut(idx)
        {
            *slot = true;
        }
    }
    nodes
}

fn is_body_prose(text: &str) -> bool {
    let text = text.trim();
    if caption::is_figure_caption_text(text) || is_source_or_note_line(text) {
        return false;
    }
    let chars = text.chars().count();
    let cjk = text
        .chars()
        .filter(|&c| matches!(c, '\u{3400}'..='\u{9fff}' | '\u{f900}'..='\u{faff}'))
        .count();
    let alpha = text.chars().filter(|c| c.is_alphabetic()).count();
    let spaces = text.chars().filter(|c| c.is_whitespace()).count();
    // Chinese prose has no word spaces. Count characters rather than UTF-8 bytes.
    (cjk * 2 >= chars
        && (cjk >= 36 || (cjk >= 18 && text.contains(['，', '。', '；', '！', '？']))))
        || (chars >= 48 && alpha * 10 >= chars * 6 && spaces >= 6)
}

struct GroupedLine {
    bbox: BBox,
    baseline: f32,
    font_size: f32,
    is_bold: bool,
    text: String,
    segments: Vec<String>,
}

fn group_spans_into_column_lines(region: BBox, spans: &[StyledSpan]) -> Vec<GroupedLine> {
    let rows = group_spans_into_rows(region, spans);
    let mut out = Vec::with_capacity(rows.len());
    for mut row in rows {
        row.sort_by(|a, b| a.bbox.left.0.total_cmp(&b.bbox.left.0));
        let mut chunk: Vec<&StyledSpan> = vec![row[0]];
        let mut prev_right = row[0].bbox.right.0;
        for span in row.into_iter().skip(1) {
            let split_gap = (span.font_size.0.max(8.0) * 2.0).max(20.0);
            if span.bbox.left.0 - prev_right > split_gap {
                out.push(build_grouped_line(std::mem::take(&mut chunk)));
            }
            prev_right = prev_right.max(span.bbox.right.0);
            chunk.push(span);
        }
        if !chunk.is_empty() {
            out.push(build_grouped_line(chunk));
        }
    }
    out
}

fn group_spans_into_lines(region: BBox, spans: &[StyledSpan]) -> Vec<GroupedLine> {
    group_spans_into_rows(region, spans)
        .into_iter()
        .map(build_grouped_line)
        .collect()
}

fn group_spans_into_rows(region: BBox, spans: &[StyledSpan]) -> Vec<Vec<&StyledSpan>> {
    let mut inside: Vec<&StyledSpan> = spans
        .iter()
        .filter(|s| {
            !s.is_whitespace_only()
                && expand_bbox(region, 2.0, 2.0, 2.0, 2.0).contains_center_of(s.bbox)
        })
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
            let ref_span = last[0];
            let tol = ref_span.font_size.0.min(span.font_size.0).max(5.0) * 0.55;
            // Rotated word labels share an origin row without forming prose.
            if ref_span.rotation.0.to_radians().sin().abs() < 0.1
                && span.rotation.0.to_radians().sin().abs() < 0.1
                && (ref_span.baseline.0 - span.baseline.0).abs() <= tol
            {
                last.push(span);
                continue;
            }
        }
        rows.push(vec![span]);
    }
    rows
}

fn build_grouped_line(mut row: Vec<&StyledSpan>) -> GroupedLine {
    row.sort_by(|a, b| a.bbox.left.0.total_cmp(&b.bbox.left.0));
    let mut bbox = row[0].bbox;
    let mut text = String::new();
    let mut segments: Vec<String> = Vec::new();
    let mut current_seg = String::new();
    let mut prev_right: Option<f32> = None;
    let mut bold_chars = 0usize;
    let mut total_chars = 0usize;
    let mut max_size = 0.0_f32;
    for span in &row {
        bbox = bbox.union(span.bbox);
        max_size = max_size.max(span.font_size.0);
        let chars = span.text.chars().filter(|&c| !is_pdf_whitespace(c)).count();
        total_chars += chars;
        if span.is_bold {
            bold_chars += chars;
        }
        if let Some(pr) = prev_right {
            let gap = span.bbox.left.0 - pr;
            if gap > span.font_size.0.max(8.0) * 2.5 && !current_seg.trim().is_empty() {
                segments.push(current_seg.trim().to_string());
                current_seg.clear();
            } else if gap > span.font_size.0 * 0.18
                && !current_seg.ends_with(' ')
                && !span.text.starts_with(' ')
            {
                current_seg.push(' ');
            }
            if gap > span.font_size.0 * 0.18 && !text.ends_with(' ') && !span.text.starts_with(' ')
            {
                text.push(' ');
            }
        }
        text.push_str(&span.text);
        current_seg.push_str(&span.text);
        prev_right = Some(span.bbox.right.0);
    }
    if !current_seg.trim().is_empty() {
        segments.push(current_seg.trim().to_string());
    }
    GroupedLine {
        bbox,
        baseline: row[0].baseline.0,
        font_size: max_size,
        is_bold: total_chars > 0 && bold_chars * 2 >= total_chars,
        text,
        segments,
    }
}

fn extract_figure_title(region: BBox, spans: &[StyledSpan]) -> Option<String> {
    let lines = group_spans_into_lines(region, spans);
    let top_cutoff = region.top.0 - region.height().0 * 0.35;
    let candidates: Vec<&GroupedLine> = lines
        .iter()
        .filter(|line| {
            let trimmed = line.text.trim();
            line.bbox.bottom.0 >= top_cutoff
                && !trimmed.is_empty()
                && trimmed.chars().count() >= 3
                && !chart_guard::looks_like_tick_token(trimmed)
                && !is_source_or_note_line(trimmed)
                && !caption::is_figure_caption_text(trimmed)
        })
        .collect();
    let first = candidates.first()?;
    if first.segments.len() >= 2 && first.segments.iter().all(|s| s.chars().count() >= 4) {
        return Some(clean_alt_text(&first.segments.join(" / ")));
    }
    let mut parts = vec![first.text.trim().to_string()];
    let mut prev = *first;
    for next in candidates.iter().skip(1).take(2) {
        let gap = prev.baseline - next.baseline;
        let same_style =
            prev.is_bold == next.is_bold && (prev.font_size - next.font_size).abs() <= 1.5;
        if gap > 0.0
            && gap <= prev.font_size.max(8.0) * 1.6
            && same_style
            && next.segments.len() == 1
        {
            parts.push(next.text.trim().to_string());
            prev = *next;
        } else {
            break;
        }
    }
    Some(clean_alt_text(&parts.join(" ")))
}

fn clean_alt_text(raw: &str) -> String {
    let collapsed: String = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() <= MAX_ALT_TEXT_CHARS {
        collapsed
    } else {
        collapsed.chars().take(MAX_ALT_TEXT_CHARS).collect()
    }
}

fn deduplicate_page_images(nodes: &mut Vec<LayoutNode>) {
    let mut kept_indices: Vec<usize> = Vec::new();
    let mut drop_mask = vec![false; nodes.len()];
    for (idx, node) in nodes.iter().enumerate() {
        let LayoutNode::Image(img) = node else {
            continue;
        };
        let mut replaced = false;
        for slot in &mut kept_indices {
            let LayoutNode::Image(prev) = &nodes[*slot] else {
                continue;
            };
            if images_heavily_overlap(prev.image.bbox, img.image.bbox) {
                let cur_score = (
                    img.image.paint_order.value(),
                    u64::from(img.image.pixel_width) * u64::from(img.image.pixel_height),
                );
                let prev_score = (
                    prev.image.paint_order.value(),
                    u64::from(prev.image.pixel_width) * u64::from(prev.image.pixel_height),
                );
                if cur_score > prev_score {
                    drop_mask[*slot] = true;
                    *slot = idx;
                } else {
                    drop_mask[idx] = true;
                }
                replaced = true;
                break;
            }
        }
        if !replaced {
            kept_indices.push(idx);
        }
    }
    let mut cursor = 0usize;
    nodes.retain(|_| {
        let keep = !drop_mask[cursor];
        cursor += 1;
        keep
    });
}

fn images_heavily_overlap(a: BBox, b: BBox) -> bool {
    let inter = a.overlap_area(b);
    if inter <= 0.0 {
        return false;
    }
    let min_area = a.area().min(b.area()).max(1.0);
    let union_area = (a.area() + b.area() - inter).max(1.0);
    inter / min_area >= 0.85 && inter / union_area >= 0.80
}

type LogoKey = (ImageFingerprint, u32, u32);

#[derive(Clone, Copy)]
struct MarginLogoSlot {
    is_header: bool,
    mirror_x: f32,
    edge_y: f32,
    width: f32,
    height: f32,
}

impl MarginLogoSlot {
    fn from_image(img: &ImageBox, page_box: BBox) -> Option<Self> {
        let b = img.bbox;
        if img.area_ratio >= MAX_LOGO_AREA_RATIO
            || b.width().0 >= MAX_LOGO_WIDTH_PT
            || b.height().0 >= MAX_LOGO_HEIGHT_PT
        {
            return None;
        }
        let page_h = page_box.height().0;
        let page_w = page_box.width().0;
        if page_h <= 100.0 || page_w <= 100.0 {
            return None;
        }
        let band = page_h * 0.14;
        let dist_top = (page_box.top.0 - b.top.0).max(0.0);
        let dist_bot = (b.bottom.0 - page_box.bottom.0).max(0.0);
        let (is_header, edge_y) = if b.bottom.0 >= page_box.top.0 - band {
            (true, dist_top)
        } else if b.top.0 <= page_box.bottom.0 + band {
            (false, dist_bot)
        } else {
            return None;
        };
        let left_margin = (b.left.0 - page_box.left.0).max(0.0);
        let right_margin = (page_box.right.0 - b.right.0).max(0.0);
        Some(Self {
            is_header,
            mirror_x: left_margin.min(right_margin),
            edge_y,
            width: b.width().0,
            height: b.height().0,
        })
    }

    fn matches(self, other: Self) -> bool {
        self.is_header == other.is_header
            && (self.mirror_x - other.mirror_x).abs() <= 10.0
            && (self.edge_y - other.edge_y).abs() <= 12.0
            && (self.width - other.width).abs() <= 6.0
            && (self.height - other.height).abs() <= 6.0
    }
}

fn find_repeated_margin_logo_slots(
    raw_pages: &[RawPage],
    page_boxes: &[Option<BBox>],
) -> Vec<MarginLogoSlot> {
    let mut clusters: Vec<(MarginLogoSlot, usize)> = Vec::new();
    for (idx, page) in raw_pages.iter().enumerate() {
        let Some(page_box) = page_boxes.get(idx).copied().flatten() else {
            continue;
        };
        let mut hit_clusters = vec![false; clusters.len()];
        for img in &page.images {
            let Some(slot) = MarginLogoSlot::from_image(img, page_box) else {
                continue;
            };
            if let Some(ci) = clusters.iter().position(|(rep, _)| rep.matches(slot)) {
                if !hit_clusters[ci] {
                    hit_clusters[ci] = true;
                    clusters[ci].1 += 1;
                }
            } else {
                clusters.push((slot, 1));
                hit_clusters.push(true);
            }
        }
    }
    clusters
        .into_iter()
        .filter_map(|(slot, count)| (count >= MIN_LOGO_REPEAT_PAGES).then_some(slot))
        .collect()
}

fn find_repeated_logo_keys(raw_pages: &[RawPage]) -> HashSet<LogoKey> {
    let mut page_hits: HashMap<LogoKey, usize> = HashMap::new();
    for page in raw_pages {
        let mut seen_on_page: HashSet<LogoKey> = HashSet::new();
        for img in &page.images {
            if let Some(key) = small_logo_key_from_box(img) {
                seen_on_page.insert(key);
            }
        }
        for key in seen_on_page {
            *page_hits.entry(key).or_insert(0) += 1;
        }
    }
    page_hits
        .into_iter()
        .filter_map(|(key, count)| (count >= MIN_LOGO_REPEAT_PAGES).then_some(key))
        .collect()
}

fn small_logo_key_from_box(img: &ImageBox) -> Option<LogoKey> {
    let b = img.bbox;
    if img.area_ratio >= MAX_LOGO_AREA_RATIO
        || b.width().0 >= MAX_LOGO_WIDTH_PT
        || b.height().0 >= MAX_LOGO_HEIGHT_PT
    {
        return None;
    }
    let fp = img.fingerprint?;
    Some((fp, img.pixel_width, img.pixel_height))
}

fn is_repeated_logo_node(
    node: &LayoutNode,
    page_box: Option<BBox>,
    repeated: &HashSet<LogoKey>,
    repeated_slots: &[MarginLogoSlot],
) -> bool {
    let LayoutNode::Image(img) = node else {
        return false;
    };
    if small_logo_key_from_box(&img.image).is_some_and(|key| repeated.contains(&key)) {
        return true;
    }
    page_box
        .and_then(|pb| MarginLogoSlot::from_image(&img.image, pb))
        .is_some_and(|slot| repeated_slots.iter().any(|rep| rep.matches(slot)))
}

fn overlaps_any_table(bbox: BBox, table_boxes: &[BBox]) -> bool {
    table_boxes
        .iter()
        .any(|&tb| bbox.intersection_percent(tb) > 0.2 || tb.intersection_percent(bbox) > 0.2)
}

fn expand_bbox(bbox: BBox, left: f32, bottom: f32, right: f32, top: f32) -> BBox {
    BBox::new(
        bbox.left.0 - left,
        bbox.bottom.0 - bottom,
        bbox.right.0 + right,
        bbox.top.0 + top,
    )
}

fn is_source_or_note_line(text: &str) -> bool {
    let text = text.trim_start();
    if [
        "资料来源",
        "数据来源",
        "来源：",
        "来源:",
        "注：",
        "注:",
        "备注：",
        "备注:",
    ]
    .iter()
    .any(|prefix| text.starts_with(prefix))
    {
        return true;
    }
    let lower = text.to_ascii_lowercase();
    lower.starts_with("data source:")
        || lower.starts_with("source:")
        || lower.starts_with("sources:")
        || lower.starts_with("note:")
        || lower.starts_with("notes:")
}

fn is_prose_sentence(text: &str) -> bool {
    text.len() >= 55 && (text.ends_with('.') || text.contains(". "))
}

fn is_trailing_prose_fragment(text: &str) -> bool {
    let trimmed = text.trim();
    if !(trimmed.ends_with('.') || trimmed.ends_with('。')) {
        return false;
    }
    let starts_lower = trimmed
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_lowercase());
    starts_lower || trimmed.split_whitespace().count() >= 4
}

fn is_near_white(color: crate::model::Rgba) -> bool {
    color.r >= 248 && color.g >= 248 && color.b >= 248
}

fn is_light_neutral_gray(color: crate::model::Rgba) -> bool {
    let min_c = color.r.min(color.g).min(color.b);
    let max_c = color.r.max(color.g).max(color.b);
    min_c >= 224 && max_c.saturating_sub(min_c) <= 8
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        FillGeometry, FontSize, ImageNode, LooseBBox, PageIndex, PageStats, PageTextStatus,
        PaintOrder, Pt, Rgba, RotationDeg, TextFormat, TextRenderMode,
    };

    fn make_span(
        left: f32,
        bottom: f32,
        right: f32,
        top: f32,
        size: f32,
        text: &str,
    ) -> StyledSpan {
        let bbox = BBox::new(left, bottom, right, top);
        StyledSpan {
            text: text.to_string(),
            bbox,
            loose_bbox: LooseBBox::new(bbox),
            origin_x: Pt(left),
            baseline: Pt(bottom + 2.0),
            font_name: "Arial-BoldMT".to_string(),
            font_size: FontSize(size),
            font_weight: 700.0,
            is_bold: true,
            is_italic: false,
            is_monospace: false,
            rotation: RotationDeg(0.0),
            fill_color: Rgba::new(0, 0, 0, 255),
            stroke_color: None,
            render_mode: TextRenderMode::Fill,
            paint_order: PaintOrder::new(0),
            format: TextFormat::Normal,
            is_strikethrough: false,
            is_underlined: false,
            is_hidden: false,
            uri: None,
            symbol_ends: Vec::new(),
            glyph_boxes: Vec::new(),
            preceded_by_space: false,
            followed_by_space: false,
            ends_with_pdf_hyphen: false,
        }
    }

    fn make_hgrid(x0: f32, x1: f32, y: f32, is_dashed: bool) -> VectorLine {
        VectorLine {
            start: (Pt(x0), Pt(y)),
            end: (Pt(x1), Pt(y)),
            thickness: Pt(1.0),
            orientation: LineOrientation::Horizontal,
            color: Rgba::new(120, 120, 120, 255),
            is_dashed,
            is_stroked: true,
        }
    }

    fn push_panel_grid(lines: &mut Vec<VectorLine>, x0: f32, x1: f32) {
        lines.push(make_hgrid(x0, x1, 217.0, false));
        for y in [264.0, 312.0, 360.0, 408.0] {
            lines.push(make_hgrid(x0, x1, y, true));
        }
    }

    fn make_three_panel_line_chart_page() -> FilteredPage {
        let mut lines = Vec::new();
        push_panel_grid(&mut lines, 103.0, 293.0);
        push_panel_grid(&mut lines, 328.0, 518.0);
        push_panel_grid(&mut lines, 579.0, 747.0);
        let chart_line_arts = vec![
            BBox::new(103.0, 278.0, 293.0, 322.0),
            BBox::new(103.0, 285.0, 293.0, 364.0),
            BBox::new(328.0, 264.0, 518.0, 300.0),
            BBox::new(328.0, 305.0, 518.0, 381.0),
            BBox::new(579.0, 230.0, 747.0, 404.0),
            BBox::new(579.0, 233.0, 747.0, 354.0),
        ];
        let spans = vec![
            make_span(
                57.0,
                497.0,
                750.0,
                512.0,
                16.0,
                "Europe outpaced the United States",
            ),
            make_span(
                57.0,
                478.0,
                420.0,
                493.0,
                16.0,
                "in 2022, with rising momentum",
            ),
            make_span(
                161.0,
                451.0,
                682.0,
                463.0,
                12.0,
                "Early- and growth-stage energy deals",
            ),
            make_span(
                202.0,
                437.0,
                641.0,
                449.0,
                12.0,
                "and expected first growth deal value, 2010-2024",
            ),
            make_span(130.0, 415.0, 260.0, 426.0, 11.0, "Early-stage deal share"),
            make_span(72.0, 260.0, 96.0, 270.0, 11.0, "20%"),
            make_span(72.0, 308.0, 96.0, 318.0, 11.0, "40%"),
            make_span(72.0, 356.0, 96.0, 366.0, 11.0, "60%"),
            make_span(72.0, 404.0, 96.0, 414.0, 11.0, "80%"),
            make_span(100.0, 200.0, 128.0, 210.0, 11.0, "2010"),
            make_span(160.0, 200.0, 188.0, 210.0, 11.0, "2015"),
            make_span(220.0, 200.0, 248.0, 210.0, 11.0, "2020"),
            make_span(265.0, 200.0, 293.0, 210.0, 11.0, "2024"),
        ];
        FilteredPage {
            page: PageIndex::from_zero_based(0),
            page_box: BBox::new(0.0, 0.0, 842.0, 595.0),
            spans,
            lines,
            rects: Vec::new(),
            line_arts: Vec::new(),
            chart_line_arts,
            images: Vec::new(),
            links: Vec::new(),
            replacement_char_ratio: 0.0,
            hidden_text: crate::model::HiddenTextAudit::default(),
            has_dense_math: false,
        }
    }

    #[test]
    fn a_chart_below_chinese_body_keeps_its_caption_without_absorbing_the_body() {
        let mut filtered = make_three_panel_line_chart_page();
        filtered.spans.drain(..5);
        filtered.spans.push(make_span(
            100.0,
            420.0,
            500.0,
            432.0,
            10.0,
            "图23：中国企业投资交易数量",
        ));
        for (i, text) in [
            "受全球疫情及市场变化影响，企业投资数量相比往年明显下降，",
            "随着市场逐步恢复，企业投资热度回升，交易数量再次增加。",
        ]
        .iter()
        .enumerate()
        {
            let y = 446.0 + i as f32 * 14.0;
            let mut span = make_span(100.0, y, 390.0, y + 10.0, 9.0, text);
            span.is_bold = false;
            filtered.spans.push(span);
        }
        let mut used = vec![false; filtered.lines.len()];
        let config = LayoutConfig {
            detect_vector_figures: true,
            ..Default::default()
        };
        let figures = extract_page_vector_figures(
            &mut filtered,
            &mut used,
            &mut Vec::new(),
            &[],
            &TableExtractionHints::default(),
            &config,
        );
        assert!(
            figures
                .iter()
                .any(|n| matches!(n, LayoutNode::LineArt(a) if a.is_figure))
        );
        assert!(
            figures.iter().any(
                |n| matches!(n, LayoutNode::Caption(c) if c.paragraph.text().contains("图23"))
            )
        );
        assert_eq!(
            filtered
                .spans
                .iter()
                .filter(|s| s.text.contains("企业投资"))
                .count(),
            2
        );
    }

    #[test]
    fn prose_barriers_preserve_a_neighbouring_histogram_and_an_unticked_grid_diagram() {
        for numeric_axes in [true, false] {
            let mut filtered = make_three_panel_line_chart_page();
            filtered.lines.clear();
            filtered.chart_line_arts.clear();
            filtered.spans.clear();
            for (i, text) in [
                "Quantum dots can be designed with much higher prescribed",
                "diffusion coefficients by adjusting their hydrodynamic radius",
                "through modification of their surface layer and particle size.",
                "Different particle colours identify their diffusion coefficients.",
            ]
            .iter()
            .enumerate()
            {
                let y = 380.0 - i as f32 * 14.0;
                let mut span = make_span(80.0, y, 220.0, y + 10.0, 9.0, text);
                span.is_bold = false;
                filtered.spans.push(span);
            }
            let rect = |bbox| FilledRect {
                bbox,
                fill_color: Rgba::new(180, 40, 130, 255),
                paint_order: PaintOrder::default(),
                is_exact_rect: true,
                color_uncertain: false,
                is_clipped_non_rect: false,
                geometry: FillGeometry::ExactRect,
            };
            if numeric_axes {
                for (i, text) in ["10", "20", "30"].iter().enumerate() {
                    let x = 250.0 + i as f32 * 40.0;
                    filtered
                        .spans
                        .push(make_span(x, 405.0, x + 12.0, 415.0, 8.0, text));
                    filtered
                        .rects
                        .push(rect(BBox::new(x, 300.0, x + 20.0, 390.0)));
                }
            } else {
                filtered
                    .rects
                    .push(rect(BBox::new(250.0, 260.0, 390.0, 380.0)));
                for i in 0..=6 {
                    filtered
                        .lines
                        .push(make_hgrid(250.0, 390.0, 260.0 + i as f32 * 20.0, false));
                }
                filtered
                    .spans
                    .push(make_span(250.0, 240.0, 390.0, 250.0, 9.0, "图2：棋盘位置"));
            }
            let hints = TableExtractionHints {
                rejected_chart_boxes: vec![BBox::new(60.0, 230.0, 410.0, 430.0)],
                ..Default::default()
            };
            let config = LayoutConfig {
                detect_vector_figures: true,
                ..Default::default()
            };
            let mut used = vec![false; filtered.lines.len()];
            let figures = extract_page_vector_figures(
                &mut filtered,
                &mut used,
                &mut Vec::new(),
                &[],
                &hints,
                &config,
            );
            assert!(
                figures.iter().any(
                    |n| matches!(n, LayoutNode::LineArt(a) if a.is_figure && a.bbox.left.0 >= 220.0)
                ),
                "numeric_axes={numeric_axes}"
            );
            assert!(
                filtered
                    .spans
                    .iter()
                    .any(|s| s.text.starts_with("through modification"))
            );
        }
    }

    #[test]
    fn a_plot_beside_wrapped_prose_survives_a_coarse_grid_bridge() {
        let mut filtered = make_three_panel_line_chart_page();
        filtered.lines.clear();
        filtered.chart_line_arts.clear();
        filtered.spans = [
            "荷花种类繁多，花色",
            "丰富且形态各异，可",
            "应用于园林水景中，",
            "并营造自然景观效果。",
        ]
        .iter()
        .enumerate()
        .map(|(i, text)| {
            let y = 380.0 - i as f32 * 14.0;
            let mut span = make_span(100.0, y, 190.0, y + 10.0, 9.0, text);
            span.is_bold = false;
            span
        })
        .collect();
        for (i, text) in ["10", "20", "30"].iter().enumerate() {
            let x = 244.0 + i as f32 * 40.0;
            filtered
                .spans
                .push(make_span(x, 405.0, x + 12.0, 415.0, 8.0, text));
            filtered.rects.push(FilledRect {
                bbox: BBox::new(x - 4.0, 320.0, x + 20.0, 380.0 + i as f32 * 10.0),
                fill_color: Rgba::new(30, 120, 200, 255),
                paint_order: PaintOrder::default(),
                is_exact_rect: true,
                color_uncertain: false,
                is_clipped_non_rect: false,
                geometry: FillGeometry::ExactRect,
            });
        }
        let hints = TableExtractionHints {
            rejected_chart_boxes: vec![BBox::new(80.0, 300.0, 400.0, 430.0)],
            ..Default::default()
        };
        let cfg = LayoutConfig {
            detect_vector_figures: true,
            ..LayoutConfig::default()
        };
        let figures =
            extract_page_vector_figures(&mut filtered, &mut [], &mut Vec::new(), &[], &hints, &cfg);
        assert!(
            figures.iter().any(
                |n| matches!(n,LayoutNode::LineArt(a) if a.is_figure && a.bbox.left.0 >=190.0)
            )
        );
        assert!(
            filtered
                .spans
                .iter()
                .any(|s| s.text == "应用于园林水景中，")
        );
    }

    #[test]
    fn wrapped_chinese_sidebar_is_not_a_plot_even_when_each_line_is_short() {
        let mut filtered = make_three_panel_line_chart_page();
        filtered.lines.clear();
        filtered.chart_line_arts.clear();
        filtered.spans = [
            "荷花种类繁多，花色",
            "丰富且形态各异，可",
            "应用于园林水景中，",
            "并营造自然景观效果。",
        ]
        .iter()
        .enumerate()
        .map(|(i, text)| {
            let y = 380.0 - i as f32 * 14.0;
            let mut span = make_span(100.0, y, 190.0, y + 10.0, 9.0, text);
            span.is_bold = false;
            span
        })
        .collect();
        let hints = TableExtractionHints {
            rejected_chart_boxes: vec![BBox::new(80.0, 300.0, 220.0, 410.0)],
            ..Default::default()
        };
        let cfg = LayoutConfig {
            detect_vector_figures: true,
            ..LayoutConfig::default()
        };
        let figures =
            extract_page_vector_figures(&mut filtered, &mut [], &mut Vec::new(), &[], &hints, &cfg);
        assert!(figures.is_empty());
        assert_eq!(filtered.spans.len(), 4);
    }

    #[test]
    fn wrapped_caption_stays_in_order_beside_a_same_baseline_quote() {
        let mut filtered = make_three_panel_line_chart_page();
        filtered.spans = vec![
            make_span(
                70.0,
                700.0,
                290.0,
                710.0,
                10.0,
                "Figure 7: Respondents' reaction to",
            ),
            make_span(
                350.0,
                699.7,
                550.0,
                709.7,
                10.0,
                "An independent quotation in the right column.",
            ),
            make_span(
                70.0,
                685.0,
                290.0,
                695.0,
                10.0,
                "the statement about the ongoing experiment.",
            ),
            make_span(70.0, 670.0, 250.0, 680.0, 10.0, "The final caption line."),
        ];
        filtered.page_box = BBox::new(0.0, 0.0, 612.0, 792.0);
        let nodes = consume_figures_and_build_nodes(
            &mut filtered,
            &mut [],
            &mut Vec::new(),
            vec![AcceptedFigureRegion {
                bbox: BBox::new(60.0, 400.0, 300.0, 675.0),
                alt_text: None,
                caption_anchored: false,
            }],
            &LayoutConfig::default(),
        );
        let caption = nodes
            .iter()
            .find_map(|node| match node {
                LayoutNode::Caption(caption) => Some(caption.paragraph.text()),
                _ => None,
            })
            .unwrap();
        assert_eq!(
            caption,
            "Figure 7: Respondents' reaction to the statement about the ongoing experiment. The final caption line."
        );
        assert_eq!(filtered.spans.len(), 1);
        assert!(
            filtered.spans[0]
                .text
                .starts_with("An independent quotation")
        );
    }

    #[test]
    fn extracted_caption_preserves_spaces_between_pdf_spans() {
        let mut filtered = make_three_panel_line_chart_page();
        filtered.spans = vec![
            make_span(100.0, 420.0, 135.0, 432.0, 10.0, "Figure"),
            make_span(143.0, 420.0, 153.0, 432.0, 10.0, "1:"),
            make_span(161.0, 420.0, 240.0, 432.0, 10.0, "Energy demand"),
        ];
        let mut used = vec![false; filtered.lines.len()];
        let nodes = consume_figures_and_build_nodes(
            &mut filtered,
            &mut used,
            &mut Vec::new(),
            vec![AcceptedFigureRegion {
                bbox: BBox::new(70.0, 200.0, 400.0, 450.0),
                alt_text: None,
                caption_anchored: false,
            }],
            &LayoutConfig::default(),
        );
        let text = nodes
            .iter()
            .find_map(|n| {
                if let LayoutNode::Caption(_) = n {
                    Some(n.text())
                } else {
                    None
                }
            })
            .unwrap();
        assert_eq!(text, "Figure 1: Energy demand");
    }

    #[test]
    fn figure_caption_and_chinese_source_are_kept_as_text() {
        let mut filtered = make_three_panel_line_chart_page();
        filtered.spans = vec![
            make_span(100.0, 420.0, 350.0, 432.0, 10.0, "图1：区域能源需求"),
            make_span(100.0, 210.0, 350.0, 222.0, 8.0, "资料来源：统计年鉴"),
            make_span(100.0, 300.0, 125.0, 312.0, 8.0, "100"),
        ];
        let bbox = BBox::new(70.0, 200.0, 400.0, 450.0);
        let alt_text = extract_figure_title(bbox, &filtered.spans);
        assert!(alt_text.is_none());
        let mut used = vec![false; filtered.lines.len()];
        let nodes = consume_figures_and_build_nodes(
            &mut filtered,
            &mut used,
            &mut Vec::new(),
            vec![AcceptedFigureRegion {
                bbox,
                alt_text,
                caption_anchored: false,
            }],
            &LayoutConfig::default(),
        );
        assert_eq!(
            nodes
                .iter()
                .filter(|n| matches!(n, LayoutNode::Caption(_)))
                .map(LayoutNode::text)
                .collect::<Vec<_>>(),
            vec!["图1：区域能源需求", "资料来源：统计年鉴"]
        );
        let mut pages = vec![nodes];
        crate::layout::assign_document_node_ids(&mut pages);
        caption::process_captions(&mut pages[0]);
        let figure_id = pages[0].iter().find_map(|n| {
            if let LayoutNode::LineArt(a) = n {
                a.id
            } else {
                None
            }
        });
        assert!(
            pages[0]
                .iter()
                .all(|n| !matches!(n, LayoutNode::Caption(c) if c.linked_content_id != figure_id))
        );
    }

    #[test]
    fn a_long_bold_chart_title_is_not_a_body_paragraph() {
        let mut filtered = make_three_panel_line_chart_page();
        filtered.spans[2].text =
            "Organization for Economic Cooperation and Development (OECD)".into();
        filtered.spans[3].text = "commercial inventories of crude oil and other liquids".into();
        let mut used = vec![false; filtered.lines.len()];
        let config = LayoutConfig {
            detect_vector_figures: true,
            ..LayoutConfig::default()
        };
        let figures = extract_page_vector_figures(
            &mut filtered,
            &mut used,
            &mut Vec::new(),
            &[],
            &TableExtractionHints::default(),
            &config,
        );
        assert_eq!(figures.len(), 1);
    }

    #[test]
    fn side_by_side_line_charts_merge_and_keep_page_heading_outside() {
        let mut filtered = make_three_panel_line_chart_page();
        let mut used_lines = vec![false; filtered.lines.len()];
        let mut table_nodes = Vec::new();
        let config = LayoutConfig {
            detect_vector_figures: true,
            ..LayoutConfig::default()
        };
        let figures = extract_page_vector_figures(
            &mut filtered,
            &mut used_lines,
            &mut table_nodes,
            &[],
            &TableExtractionHints::default(),
            &config,
        );
        assert_eq!(figures.len(), 1);
        let LayoutNode::LineArt(fig) = &figures[0] else {
            panic!("expected LineArt figure");
        };
        assert!(fig.bbox.left.0 <= 105.0 && fig.bbox.right.0 >= 745.0);
        assert!(fig.bbox.top.0 >= 460.0 && fig.bbox.top.0 < 475.0);
        assert!(
            filtered
                .spans
                .iter()
                .any(|s| s.text.contains("in 2022, with rising momentum"))
        );
    }

    fn make_raw_page_with_stats(index: u32, stats: PageStats) -> RawPage {
        RawPage {
            index: PageIndex::from_zero_based(index),
            media_box: BBox::new(0.0, 0.0, 600.0, 800.0),
            crop_box: None,
            rotation: crate::model::RotationDeg::ZERO,
            texts: Vec::new(),
            lines: Vec::new(),
            rects: Vec::new(),
            line_arts: Vec::new(),
            images: Vec::new(),
            links: Vec::new(),
            stats,
        }
    }

    fn make_visual_stats(kind: VisualPageKind) -> PageStats {
        PageStats {
            text_status: PageTextStatus::VisualOnly(kind),
            needs_ocr: true,
            is_visual_only: true,
            ..PageStats::default()
        }
    }

    fn make_readable_stats(chars: usize) -> PageStats {
        PageStats {
            text_status: PageTextStatus::ReadableText,
            valid_chars: crate::model::ValidCharCount(chars),
            non_whitespace_chars: chars,
            visible_non_whitespace_chars: chars,
            ..PageStats::default()
        }
    }

    fn make_full_page_image(bottom: f32, top: f32) -> ImageBox {
        ImageBox {
            bbox: BBox::new(0.0, bottom, 600.0, top),
            pixel_width: 64,
            pixel_height: 64,
            area_ratio: (top - bottom) / 800.0,
            has_transparency: false,
            paint_order: PaintOrder::default(),
            object_slot: None,
            fingerprint: None,
        }
    }

    #[test]
    fn visual_only_pages_get_figure_fallback_nodes() {
        let mut pages: Vec<RawPage> = (0..3)
            .map(|idx| make_raw_page_with_stats(idx, make_readable_stats(300)))
            .collect();
        let mut map_page =
            make_raw_page_with_stats(3, make_visual_stats(VisualPageKind::VectorGraphic));
        // 全页矢量图：220 条散布图元，覆盖超过 90% 页面且无坐标轴特征。
        map_page.line_arts = (0..220)
            .map(|i| {
                let x = 8.0 + ((i * 29) % 576) as f32;
                let y = 8.0 + ((i * 53) % 776) as f32;
                BBox::new(x, y, x + 8.0, y + 7.0)
            })
            .collect();
        pages.push(map_page);
        let mut doc = crate::model::RawDocument {
            page_count: 4,
            pages,
            has_encoding_issues: false,
        };
        assert_eq!(
            crate::scan::reconcile_document_readability(&mut doc),
            crate::model::DocumentReadabilityKind::BornDigital
        );
        let cfg = LayoutConfig {
            detect_vector_figures: true,
            ..LayoutConfig::default()
        };
        let layout = crate::layout::analyze_document(&doc, &cfg);
        let visual = &layout.pages[3];
        assert!(visual.stats.is_visual_only);
        assert!(!visual.stats.needs_ocr);
        let figures: Vec<&LineArtNode> = visual
            .nodes
            .iter()
            .filter_map(|n| match n {
                LayoutNode::LineArt(art) if art.is_figure => Some(art),
                _ => None,
            })
            .collect();
        assert_eq!(figures.len(), 1, "视觉页应恰好兜底一个全页切图节点");
        assert!(figures[0].bbox.area() / visual.media_box.area() > 0.90);
        for idx in 0..3 {
            assert!(
                !layout.pages[idx]
                    .nodes
                    .iter()
                    .any(|n| matches!(n, LayoutNode::LineArt(a) if a.is_figure)),
                "正文页不应被兜底切图"
            );
        }
    }

    #[test]
    fn visual_figure_fallback_respects_needs_ocr_and_existing_images() {
        let mut blocked =
            make_raw_page_with_stats(0, make_visual_stats(VisualPageKind::FullPageRaster));
        blocked.stats.needs_ocr = true;
        blocked.images = vec![make_full_page_image(0.0, 800.0)];
        let pages = vec![blocked];
        let mut nodes = vec![Vec::new()];
        let mut next_id = 100usize;
        ensure_visual_page_figures(&pages, &[None::<BBox>], &mut nodes, &mut next_id);
        assert!(nodes[0].is_empty(), "needs_ocr 视觉页不得生成兜底切图节点");

        // 常规单图视觉页：已有 Image 节点时直接复用，不再叠加整页合成节点。
        let mut single_image =
            make_raw_page_with_stats(0, make_visual_stats(VisualPageKind::FullPageRaster));
        single_image.stats.needs_ocr = false;
        single_image.images = vec![make_full_page_image(0.0, 800.0)];
        let image_node = |id: usize, image: ImageBox| {
            LayoutNode::Image(ImageNode {
                id: Some(crate::model::NodeId(id)),
                page: PageIndex::from_zero_based(0),
                image,
                alt_text: None,
                asset_file: None,
            })
        };
        let pages = vec![single_image];
        let mut nodes = vec![vec![image_node(1, make_full_page_image(0.0, 800.0))]];
        let mut next_id = 100usize;
        ensure_visual_page_figures(&pages, &[None::<BBox>], &mut nodes, &mut next_id);
        assert_eq!(nodes[0].len(), 1, "已有可导出位图时不得叠加兜底节点");
        assert!(matches!(nodes[0][0], LayoutNode::Image(_)));

        // 多图拼接封面：移除碎图并合成单个整页 LineArt(is_figure)。
        let mut composite =
            make_raw_page_with_stats(0, make_visual_stats(VisualPageKind::FullPageRaster));
        composite.stats.needs_ocr = false;
        composite.images = vec![
            make_full_page_image(400.0, 800.0),
            make_full_page_image(0.0, 400.0),
        ];
        let pages = vec![composite];
        let mut nodes = vec![vec![
            image_node(1, make_full_page_image(400.0, 800.0)),
            image_node(2, make_full_page_image(0.0, 400.0)),
        ]];
        let mut next_id = 100usize;
        ensure_visual_page_figures(&pages, &[None::<BBox>], &mut nodes, &mut next_id);
        assert_eq!(nodes[0].len(), 1, "多图拼接封面应合并为单个合成切图");
        let LayoutNode::LineArt(art) = &nodes[0][0] else {
            panic!("expected composite LineArt");
        };
        assert!(art.is_figure);
        assert!((art.bbox.area() / (600.0 * 800.0) - 1.0).abs() < 1e-3);
    }
}
