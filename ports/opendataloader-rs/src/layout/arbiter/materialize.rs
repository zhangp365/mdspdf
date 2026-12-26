use super::proposal::{ProposalKind, RegionProposal, RotatedTableBundle};
use crate::{
    layout::{
        features::{BaseLine, ProvisionalTextRole},
        figure::{self, AcceptedFigureRegion},
        filter::FilteredPage,
        line,
        table::{self, TableBorderEntry, TableBordersCollection},
    },
    model::{
        BBox, FigureNode, FigureOrigin, ImageOrigin, ImageSlot, LayoutConfig, LayoutNode,
        is_pdf_whitespace,
    },
};

struct PartitionedProposals {
    rotated_tables: Vec<RotatedTableBundle>,
    upright_tables: Vec<TableBorderEntry>,
    raster_figures: Vec<(BBox, ImageSlot)>,
    vector_figures: Vec<AcceptedFigureRegion>,
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn materialize_page(
    filtered: &mut FilteredPage,
    used_lines: &mut [bool],
    base_lines: &[BaseLine],
    text_roles: &[ProvisionalTextRole],
    accepted: Vec<RegionProposal>,
    config: &LayoutConfig,
    has_ocr_text_layer: bool,
    skip_overlay_absorb: bool,
) -> Vec<LayoutNode> {
    let partitioned = partition_proposals(accepted);
    strip_raster_background_images(filtered);
    let mut consumed_spans = vec![false; filtered.spans.len()];
    let mut consumed_images = vec![false; filtered.images.len()];
    let mut consumed_line_arts = vec![false; filtered.line_arts.len()];
    let (mut table_nodes, mut structured_table_boxes) = apply_rotated_bundles(
        partitioned.rotated_tables,
        used_lines,
        &mut consumed_spans,
        &mut consumed_images,
        &mut consumed_line_arts,
    );
    for entry in &partitioned.upright_tables {
        if !entry.table.is_one_cell_table() {
            structured_table_boxes.push(entry.table.bbox);
        }
    }
    if !skip_overlay_absorb && !partitioned.raster_figures.is_empty() {
        mark_raster_overlay_label_spans(
            filtered.page_box,
            base_lines,
            text_roles,
            &partitioned.raster_figures,
            &structured_table_boxes,
            &mut consumed_spans,
        );
    }
    retain_unconsumed(&mut filtered.spans, &consumed_spans);
    retain_unconsumed(&mut filtered.images, &consumed_images);
    retain_unconsumed(&mut filtered.line_arts, &consumed_line_arts);

    table_nodes.extend(materialize_upright_tables(
        filtered,
        used_lines,
        partitioned.upright_tables,
        config,
    ));
    let mut figure_nodes = build_raster_figure_nodes(filtered.page, partitioned.raster_figures);
    figure_nodes.extend(figure::materialize_figure_regions(
        filtered,
        used_lines,
        &mut table_nodes,
        partitioned.vector_figures,
        config,
    ));
    let table_boxes: Vec<BBox> = table_nodes
        .iter()
        .filter_map(|node| match node {
            LayoutNode::Table(table) if !table.is_text_block() => Some(table.bbox),
            _ => None,
        })
        .collect();
    let owned_filtered = take_filtered_page(filtered);
    let mut nodes = line::build_page_lines_with_context(
        owned_filtered,
        used_lines,
        &table_boxes,
        config,
        has_ocr_text_layer,
    );
    nodes = table::bordered::detect_special_tables(nodes, config);
    for table_node in table_nodes {
        table::bordered::insert_by_vertical_center(&mut nodes, table_node);
    }
    for figure_node in figure_nodes {
        table::bordered::insert_by_vertical_center(&mut nodes, figure_node);
    }
    nodes
}

fn apply_rotated_bundles(
    bundles: Vec<RotatedTableBundle>,
    used_lines: &mut [bool],
    consumed_spans: &mut [bool],
    consumed_images: &mut [bool],
    consumed_line_arts: &mut [bool],
) -> (Vec<LayoutNode>, Vec<BBox>) {
    let mut table_nodes = Vec::new();
    let mut table_boxes = Vec::new();
    for bundle in bundles {
        mark_indices(consumed_spans, &bundle.consumed_spans);
        mark_indices(used_lines, &bundle.consumed_lines);
        mark_indices(consumed_images, &bundle.consumed_images);
        mark_indices(consumed_line_arts, &bundle.consumed_line_arts);
        for node in &bundle.nodes {
            if let LayoutNode::Table(t) = node
                && !t.is_text_block()
            {
                table_boxes.push(t.bbox);
            }
        }
        table_nodes.extend(bundle.nodes);
    }
    (table_nodes, table_boxes)
}

fn mark_indices(flags: &mut [bool], indices: &[usize]) {
    for &idx in indices {
        if let Some(slot) = flags.get_mut(idx) {
            *slot = true;
        }
    }
}

fn take_filtered_page(filtered: &mut FilteredPage) -> FilteredPage {
    std::mem::replace(
        filtered,
        FilteredPage {
            page: filtered.page,
            page_box: filtered.page_box,
            spans: Vec::new(),
            lines: Vec::new(),
            rects: Vec::new(),
            line_arts: Vec::new(),
            chart_line_arts: Vec::new(),
            images: Vec::new(),
            raster_candidates: Vec::new(),
            links: Vec::new(),
            replacement_char_ratio: 0.0,
            hidden_text: filtered.hidden_text,
            has_dense_math: filtered.has_dense_math,
        },
    )
}

fn partition_proposals(accepted: Vec<RegionProposal>) -> PartitionedProposals {
    let mut out = PartitionedProposals {
        rotated_tables: Vec::new(),
        upright_tables: Vec::new(),
        raster_figures: Vec::new(),
        vector_figures: Vec::new(),
    };
    for proposal in accepted {
        match proposal.kind {
            ProposalKind::Table(table) => {
                if let Some(bundle) = table.rotated {
                    out.rotated_tables.push(bundle);
                } else if let Some(entry) = table.entry {
                    out.upright_tables.push(entry);
                }
            }
            ProposalKind::Figure(fig) => match fig.origin {
                FigureOrigin::RasterSubCrop { source_slot } => {
                    out.raster_figures.push((proposal.bbox, source_slot));
                }
                _ => out.vector_figures.push(AcceptedFigureRegion {
                    bbox: proposal.bbox,
                    origin: fig.origin,
                    alt_text: fig.alt_text,
                    caption_anchored: fig.caption_anchored,
                    is_framed_card: fig.is_framed_card,
                }),
            },
        }
    }
    out
}

fn strip_raster_background_images(filtered: &mut FilteredPage) {
    let strip_slots: Vec<ImageSlot> = filtered
        .raster_candidates
        .iter()
        .filter(|cand| cand.should_strip_source)
        .filter_map(|cand| cand.source_slot)
        .collect();
    filtered.images.retain(|img| {
        img.origin != ImageOrigin::RasterSubCrop
            && img
                .object_slot
                .is_none_or(|slot| !strip_slots.contains(&slot))
    });
}

fn mark_raster_overlay_label_spans(
    page_box: BBox,
    base_lines: &[BaseLine],
    text_roles: &[ProvisionalTextRole],
    raster_figures: &[(BBox, ImageSlot)],
    table_boxes: &[BBox],
    consumed_spans: &mut [bool],
) {
    let page_area = page_box.area().max(1.0);
    let crop_boxes: Vec<BBox> = raster_figures
        .iter()
        .map(|&(bbox, _)| bbox)
        .filter(|bbox| {
            bbox.area() < page_area * 0.75 && bbox.width().0 >= 60.0 && bbox.height().0 >= 60.0
        })
        .collect();
    if crop_boxes.is_empty() {
        return;
    }
    let mut clusters: Vec<(BBox, f32, usize, usize, Vec<usize>)> = Vec::new();
    for (idx, (line, &role)) in base_lines.iter().zip(text_roles.iter()).enumerate() {
        if !matches!(role, ProvisionalTextRole::ShortLabel) {
            continue;
        }
        if table_boxes
            .iter()
            .any(|&tb| line.bbox.intersection_percent(tb) > 0.25)
        {
            continue;
        }
        let inside_crop = crop_boxes.iter().any(|&crop| {
            crop.contains_center_of(line.bbox) && line.bbox.intersection_percent(crop) >= 0.85
        });
        if !inside_crop {
            continue;
        }
        let chars = line.text.chars().filter(|c| !is_pdf_whitespace(*c)).count();
        if chars == 0 || chars > 120 {
            continue;
        }
        if let Some(cluster) = clusters.iter_mut().find(|c| {
            let dy = (c.1 - line.baseline).abs();
            dy <= line.font_size.max(8.0) * 2.0 && c.0.horizontal_overlap(line.bbox) > 0.0
        }) {
            cluster.0 = cluster.0.union(line.bbox);
            cluster.1 = line.baseline;
            cluster.2 += 1;
            cluster.3 += chars;
            cluster.4.push(idx);
        } else {
            clusters.push((line.bbox, line.baseline, 1, chars, vec![idx]));
        }
    }
    for (_, _, line_count, char_count, line_indices) in clusters {
        if line_count > 3 || char_count > 120 {
            continue;
        }
        for line_idx in line_indices {
            for &span_idx in &base_lines[line_idx].span_indices {
                if let Some(slot) = consumed_spans.get_mut(span_idx.0) {
                    *slot = true;
                }
            }
        }
    }
}

fn materialize_upright_tables(
    filtered: &mut FilteredPage,
    used_lines: &mut [bool],
    entries: Vec<TableBorderEntry>,
    config: &LayoutConfig,
) -> Vec<LayoutNode> {
    if entries.is_empty() {
        return Vec::new();
    }
    let mut collection = TableBordersCollection::new();
    for entry in entries {
        collection.push_non_overlapping_entry(entry);
    }
    if collection.is_empty() {
        return Vec::new();
    }
    let items = table::pack_filtered_items(filtered);
    let ctx = table::bordered::TableProcessContext {
        page: filtered.page,
        rects: &filtered.rects,
        links: &filtered.links,
        config,
        demote_one_cell: true,
    };
    let output = table::bordered::process_table_borders(items, &mut collection, &ctx);
    for idx in output.consumed_line_indices {
        if let Some(slot) = used_lines.get_mut(idx) {
            *slot = true;
        }
    }
    table::mark_table_interior_lines(&output.emitted_nodes, &filtered.lines, used_lines);
    table::unpack_remaining_items(output.remaining_items, filtered);
    output.emitted_nodes
}

fn build_raster_figure_nodes(
    page: crate::model::PageIndex,
    raster_figures: Vec<(BBox, ImageSlot)>,
) -> Vec<LayoutNode> {
    raster_figures
        .into_iter()
        .map(|(bbox, source_slot)| {
            LayoutNode::Figure(FigureNode::new_cropped(
                page,
                bbox,
                FigureOrigin::RasterSubCrop { source_slot },
            ))
        })
        .collect()
}

fn retain_unconsumed<T>(items: &mut Vec<T>, consumed: &[bool]) {
    let mut idx = 0usize;
    items.retain(|_| {
        let keep = !consumed.get(idx).copied().unwrap_or(false);
        idx += 1;
        keep
    });
}
