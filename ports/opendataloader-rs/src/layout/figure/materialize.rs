use super::{AcceptedFigureRegion, caption_region, expand_bbox, text_guard};
use crate::{
    layout::{
        caption,
        features::{
            BaseLine, group_spans_into_column_lines, group_spans_into_lines, is_body_prose,
            is_prose_sentence,
        },
        filter::FilteredPage,
        line,
        table::chart_guard,
    },
    model::{
        BBox, Bounded, Caption, FigureNode, LayoutConfig, LayoutNode, PageIndex, Paragraph,
        StyledSpan,
    },
};
#[cfg(test)]
use std::borrow::Cow;

const MAX_ALT_TEXT_CHARS: usize = 200;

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

struct FigureSpanClassification {
    roles: Vec<FigureTextRole>,
    caption_lines: Vec<Vec<StyledSpan>>,
    caption_owners: Vec<Option<CaptionLineId>>,
}

pub(crate) fn materialize_figure_regions(
    filtered: &mut FilteredPage,
    used_lines: &mut [bool],
    table_nodes: &mut Vec<LayoutNode>,
    regions: Vec<AcceptedFigureRegion>,
    config: &LayoutConfig,
) -> Vec<LayoutNode> {
    consume_figures_and_build_nodes(filtered, used_lines, table_nodes, regions, config)
}

pub(super) fn consume_figures_and_build_nodes(
    filtered: &mut FilteredPage,
    used_lines: &mut [bool],
    table_nodes: &mut Vec<LayoutNode>,
    mut regions: Vec<AcceptedFigureRegion>,
    config: &LayoutConfig,
) -> Vec<LayoutNode> {
    if regions.is_empty() {
        return Vec::new();
    }
    absorb_adjacent_chart_axis_labels(filtered, table_nodes, &mut regions);
    let figure_boxes: Vec<BBox> = regions.iter().map(|r| r.bbox).collect();
    let mut cls = collect_nearby_caption_roles(filtered, &figure_boxes);
    classify_column_line_roles(filtered, &regions, &figure_boxes, &mut cls);
    let mut nodes = build_figure_nodes(filtered.page, regions);
    partition_spans_and_emit_captions(filtered, cls, config, &mut nodes);
    prune_consumed_figure_primitives(filtered, used_lines, table_nodes, &figure_boxes);
    nodes
}

fn absorb_adjacent_chart_axis_labels(
    filtered: &FilteredPage,
    table_nodes: &[LayoutNode],
    regions: &mut [AcceptedFigureRegion],
) {
    let column_lines = group_spans_into_column_lines(filtered.page_box, &filtered.spans);
    let (body_font, protected) =
        text_guard::collect_protected_regions_with_images(&column_lines, &[]);
    if body_font <= 0.0 {
        return;
    }
    let table_boxes: Vec<BBox> = table_nodes
        .iter()
        .filter(|n| matches!(n, LayoutNode::Table(_)))
        .map(Bounded::bbox)
        .collect();
    let page_area = filtered.page_box.area().max(1.0);
    for _ in 0..2 {
        let mut expanded_any = false;
        for line in &column_lines {
            let trimmed = line.text.trim();
            if line.font_size > body_font * 0.82
                || protected.overlaps_hard_protected(line.bbox, 0.20)
                || caption::is_figure_caption_text(trimmed)
                || caption::is_source_or_note_line(trimmed)
                || !is_chart_axis_or_legend_line(trimmed)
                || table_boxes
                    .iter()
                    .any(|tb| line.bbox.intersection_percent(*tb) > 0.1)
            {
                continue;
            }
            let Some(target_idx) = find_adjacent_chart_figure(line.bbox, regions, page_area) else {
                continue;
            };
            let expanded = regions[target_idx].bbox.union(line.bbox);
            let collides_table = table_boxes
                .iter()
                .any(|tb| expanded.intersection_percent(*tb) > 0.05);
            let collides_protected = protected.overlaps_hard_protected(expanded, 0.15);
            if !collides_table && !collides_protected {
                regions[target_idx].bbox = expanded;
                expanded_any = true;
            }
        }
        if !expanded_any {
            break;
        }
    }
}

fn find_adjacent_chart_figure(
    line_box: BBox,
    regions: &[AcceptedFigureRegion],
    page_area: f32,
) -> Option<usize> {
    let mut best: Option<(usize, f32)> = None;
    for (idx, region) in regions.iter().enumerate() {
        let fb = region.bbox;
        if fb.area() >= page_area * 0.70 || fb.contains_center_of(line_box) {
            continue;
        }
        let h_overlap = fb.right.0.min(line_box.right.0) - fb.left.0.max(line_box.left.0);
        let v_overlap = fb.top.0.min(line_box.top.0) - fb.bottom.0.max(line_box.bottom.0);
        let h_gap = (line_box.left.0 - fb.right.0)
            .max(fb.left.0 - line_box.right.0)
            .max(0.0);
        let v_gap = (line_box.bottom.0 - fb.top.0)
            .max(fb.bottom.0 - line_box.top.0)
            .max(0.0);
        let near_vertical = h_overlap > -12.0 && h_gap <= 12.0 && v_gap <= 24.0;
        let near_horizontal = v_overlap > -12.0 && v_gap <= 12.0 && h_gap <= 28.0;
        if !near_vertical && !near_horizontal {
            continue;
        }
        let dist = h_gap + v_gap;
        if best.is_none_or(|(_, d)| dist < d) {
            best = Some((idx, dist));
        }
    }
    best.map(|(idx, _)| idx)
}

fn is_chart_axis_or_legend_line(trimmed: &str) -> bool {
    if trimmed.is_empty() || trimmed.chars().count() > 64 {
        return false;
    }
    if trimmed.contains("左轴")
        || trimmed.contains("右轴")
        || ((trimmed.contains("（%）") || trimmed.contains("(%)") || trimmed.contains("，%）"))
            && !trimmed.ends_with(['。', '.', '；', ';']))
    {
        return true;
    }
    let tokens: Vec<&str> = trimmed.split_whitespace().collect();
    !tokens.is_empty()
        && tokens.iter().all(|tok| {
            tok.chars().any(|c| c.is_ascii_digit())
                && tok.chars().all(|c| {
                    c.is_ascii_digit() || matches!(c, '/' | '-' | '.' | '%' | ',' | '+' | '−')
                })
        })
}

fn collect_nearby_caption_roles(
    filtered: &FilteredPage,
    figure_boxes: &[BBox],
) -> FigureSpanClassification {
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
    FigureSpanClassification {
        roles,
        caption_lines,
        caption_owners,
    }
}

fn classify_column_line_roles(
    filtered: &FilteredPage,
    regions: &[AcceptedFigureRegion],
    figure_boxes: &[BBox],
    cls: &mut FigureSpanClassification,
) {
    let column_lines = group_spans_into_column_lines(filtered.page_box, &filtered.spans);
    let page_area = filtered.page_box.area().max(1.0);
    let figure_image_boxes: Vec<BBox> = filtered
        .images
        .iter()
        .filter(|img| {
            img.bbox.area() < page_area * 0.70
                && img.bbox.width().0 >= 40.0
                && img.bbox.height().0 >= 30.0
        })
        .map(|img| img.bbox)
        .collect();
    let (body_font, protected) =
        text_guard::collect_protected_regions_with_images(&column_lines, &figure_image_boxes);
    for line in column_lines {
        let is_small_in_image = line.font_size < body_font * 0.80
            && figure_image_boxes.iter().any(|img| {
                img.contains_center_of(line.bbox) && line.bbox.intersection_percent(*img) > 0.7
            });
        let is_hard_protected =
            !is_small_in_image && protected.overlaps_hard_protected(line.bbox, 0.25);
        let atomic_diagram = regions.iter().any(|region| {
            matches!(
                region.origin,
                crate::model::FigureOrigin::TechnicalDiagram
                    | crate::model::FigureOrigin::MathFormula
            ) && line.bbox.intersection_percent(region.bbox) >= 0.95
        });
        let role = if is_small_in_image || (atomic_diagram && !is_hard_protected) {
            FigureTextRole::Label
        } else {
            determine_line_figure_role(&line, is_hard_protected, regions)
        };
        assign_line_spans_role(
            &line,
            role,
            is_hard_protected,
            &filtered.spans,
            regions,
            figure_boxes,
            cls,
        );
    }
}

fn determine_line_figure_role(
    line: &BaseLine,
    is_hard_protected: bool,
    regions: &[AcceptedFigureRegion],
) -> FigureTextRole {
    let trimmed = line.text.trim();
    let is_card_internal_source = caption::is_source_or_note_line(trimmed)
        && !caption::is_figure_caption_text(trimmed)
        && regions.iter().any(|region| {
            region.is_framed_card
                && !region.caption_anchored
                && region.bbox.contains_center_of(line.bbox)
        });
    if is_card_internal_source {
        FigureTextRole::Label
    } else if caption::is_figure_caption_text(trimmed) || caption::is_source_or_note_line(trimmed) {
        FigureTextRole::Caption
    } else if is_hard_protected
        || ((!line.is_bold || is_prose_sentence(trimmed)) && is_body_prose(trimmed))
    {
        FigureTextRole::Prose
    } else {
        FigureTextRole::Label
    }
}

fn assign_line_spans_role(
    line: &BaseLine,
    role: FigureTextRole,
    is_hard_protected: bool,
    spans: &[StyledSpan],
    regions: &[AcceptedFigureRegion],
    figure_boxes: &[BBox],
    cls: &mut FigureSpanClassification,
) {
    let mut caption_id = None;
    for (idx, span) in spans.iter().enumerate() {
        if cls.caption_owners[idx].is_some() {
            continue;
        }
        let id = SpanId(idx);
        let in_figure = line.bbox.contains_center_of(span.bbox)
            && figure_boxes
                .iter()
                .any(|&fb| expand_bbox(fb, 2.0, 2.0, 2.0, 2.0).contains_center_of(span.bbox));
        if !in_figure {
            continue;
        }
        let in_captioned = regions
            .iter()
            .any(|r| r.caption_anchored && r.bbox.contains_center_of(span.bbox));
        cls.roles[id.0] = if role == FigureTextRole::Prose && !is_hard_protected && in_captioned {
            FigureTextRole::Label
        } else {
            role
        };
        if role == FigureTextRole::Caption {
            let owner = *caption_id.get_or_insert_with(|| {
                let owner = CaptionLineId(cls.caption_lines.len());
                cls.caption_lines.push(Vec::new());
                owner
            });
            cls.caption_owners[id.0] = Some(owner);
        }
    }
}

fn build_figure_nodes(page: PageIndex, regions: Vec<AcceptedFigureRegion>) -> Vec<LayoutNode> {
    let mut nodes = Vec::with_capacity(regions.len());
    for AcceptedFigureRegion {
        bbox,
        origin,
        alt_text,
        ..
    } in regions
    {
        let mut fig = FigureNode::new_cropped(page, bbox, origin);
        fig.alt_text = alt_text;
        nodes.push(LayoutNode::Figure(fig));
    }
    nodes
}

fn partition_spans_and_emit_captions(
    filtered: &mut FilteredPage,
    mut cls: FigureSpanClassification,
    config: &LayoutConfig,
    nodes: &mut Vec<LayoutNode>,
) {
    filtered.spans = std::mem::take(&mut filtered.spans)
        .into_iter()
        .enumerate()
        .filter_map(|(idx, span)| {
            if let Some(owner) = cls.caption_owners[idx] {
                cls.caption_lines[owner.0].push(span);
                None
            } else if cls.roles[idx] == FigureTextRole::Label {
                None
            } else {
                Some(span)
            }
        })
        .collect();
    for mut spans in cls.caption_lines {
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
}

fn prune_consumed_figure_primitives(
    filtered: &mut FilteredPage,
    used_lines: &mut [bool],
    table_nodes: &mut Vec<LayoutNode>,
    figure_boxes: &[BBox],
) {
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
            if matches!(other, LayoutNode::Caption(_) | LayoutNode::Heading(_))
                || is_body_prose(&other.text())
            {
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
}

pub(crate) fn extract_figure_title(region: BBox, spans: &[StyledSpan]) -> Option<String> {
    let lines = group_spans_into_lines(region, spans);
    let top_cutoff = region.top.0 - region.height().0 * 0.35;
    let candidates: Vec<&BaseLine> = lines
        .iter()
        .filter(|line| {
            let trimmed = line.text.trim();
            line.bbox.bottom.0 >= top_cutoff
                && !trimmed.is_empty()
                && trimmed.chars().count() >= 3
                && !chart_guard::looks_like_tick_token(trimmed)
                && !caption::is_source_or_note_line(trimmed)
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

#[cfg(test)]
pub(super) fn collect_all_available_spans<'a>(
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

#[cfg(test)]
fn collect_node_spans(node: &LayoutNode, out: &mut Vec<StyledSpan>) {
    match node {
        LayoutNode::TextLine(line) => out.extend(line.spans.iter().cloned()),
        LayoutNode::Paragraph(para) => {
            for line in &para.lines {
                out.extend(line.spans.iter().cloned());
            }
        }
        LayoutNode::Heading(heading) => {
            for line in &heading.paragraph.lines {
                out.extend(line.spans.iter().cloned());
            }
        }
        LayoutNode::Caption(caption) => {
            for line in &caption.paragraph.lines {
                out.extend(line.spans.iter().cloned());
            }
        }
        LayoutNode::List(list) => {
            for item in &list.items {
                for child in &item.contents {
                    collect_node_spans(child, out);
                }
            }
        }
        LayoutNode::HeaderFooter(hf) => {
            for child in &hf.contents {
                collect_node_spans(child, out);
            }
        }
        _ => {}
    }
}
