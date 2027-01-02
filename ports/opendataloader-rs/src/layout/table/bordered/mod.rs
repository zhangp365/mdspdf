use super::{TableBordersCollection, split};
use crate::model::{
    BBox, FilledRect, ImageNode, LayoutConfig, LayoutNode, LinkAnnot, NodeId, PageIndex,
    StyledSpan, TextLine, VectorLine,
};
use std::collections::HashMap;

mod cell_assign;
mod coarse_rows;
mod continuation;
mod currency;
mod header_detect;
mod normalize;
mod special_tables;

pub(crate) use cell_assign::{collect_table_span_buckets, insert_by_vertical_center};
pub(crate) use continuation::repeated_margin_header_rows;
pub use continuation::{
    check_neighbor_tables, check_neighbor_tables_with_page_boxes, merge_neighbor_tables,
};
pub use header_detect::detect_header_rows;
pub(super) use header_detect::is_numeric_value;
pub use normalize::normalize_table_structure;
pub(crate) use normalize::normalize_table_structure_with_buckets;
pub use special_tables::detect_special_tables;

const MAX_NESTED_TABLE_DEPTH: usize = 10;

#[derive(Clone, Debug)]
pub enum TableInputItem {
    Span(StyledSpan),
    TextLine(TextLine),
    Image(ImageNode),
    LineArt(BBox),
    Line(VectorLine),
}

impl TableInputItem {
    pub fn bbox(&self) -> BBox {
        match self {
            Self::Span(span) => span.bbox,
            Self::TextLine(line) => line.bbox,
            Self::Image(img) => img.image.bbox,
            Self::LineArt(bbox) => *bbox,
            Self::Line(vl) => vl.bbox(),
        }
    }

    pub fn is_meaningful(&self) -> bool {
        match self {
            Self::Span(span) => !span.is_empty() && !span.is_whitespace_only(),
            Self::TextLine(line) => !line.is_empty() && !line.is_whitespace_only(),
            Self::Image(_) => true,
            Self::LineArt(_) | Self::Line(_) => false,
        }
    }

    pub(super) fn is_text(&self) -> bool {
        matches!(self, Self::Span(_) | Self::TextLine(_))
    }
}

#[derive(Clone, Copy)]
pub struct TableProcessContext<'a> {
    pub page: PageIndex,
    pub rects: &'a [FilledRect],
    pub links: &'a [LinkAnnot],
    pub config: &'a LayoutConfig,
    pub demote_one_cell: bool,
}

#[derive(Clone, Debug)]
pub struct TableProcessOutput {
    pub emitted_nodes: Vec<LayoutNode>,
    pub remaining_items: Vec<TableInputItem>,
    pub consumed_line_indices: Vec<usize>,
}

pub fn process_table_borders(
    items: Vec<TableInputItem>,
    collection: &mut TableBordersCollection,
    ctx: &TableProcessContext<'_>,
) -> TableProcessOutput {
    process_table_borders_with_depth(items, collection, ctx, 0)
}

pub(super) fn process_table_borders_with_depth(
    items: Vec<TableInputItem>,
    collection: &mut TableBordersCollection,
    ctx: &TableProcessContext<'_>,
    depth: usize,
) -> TableProcessOutput {
    if collection.is_empty() || depth >= MAX_NESTED_TABLE_DEPTH {
        return TableProcessOutput {
            emitted_nodes: Vec::new(),
            remaining_items: items,
            consumed_line_indices: Vec::new(),
        };
    }
    let table_count = collection.len();
    let mut touched_order: Vec<usize> = Vec::new();
    let mut touched_flags = vec![false; table_count];
    let mut cell_buckets: Vec<Vec<Vec<TableInputItem>>> = collection
        .entries()
        .iter()
        .map(|entry| vec![Vec::new(); entry.table.cells.len()])
        .collect();
    let mut table_raw_items: Vec<Vec<TableInputItem>> = vec![Vec::new(); table_count];
    let mut remaining_items = Vec::with_capacity(items.len());

    for item in items {
        cell_assign::dispatch_item_to_tables(
            item,
            collection,
            &mut touched_flags,
            &mut touched_order,
            &mut cell_buckets,
            &mut table_raw_items,
            &mut remaining_items,
        );
    }
    cell_assign::recover_continuation_labels(
        collection,
        &mut remaining_items,
        &mut cell_buckets,
        &mut table_raw_items,
    );
    if touched_order.is_empty() {
        return TableProcessOutput {
            emitted_nodes: Vec::new(),
            remaining_items,
            consumed_line_indices: Vec::new(),
        };
    }
    let extracted = cell_assign::extract_touched_entries(
        collection,
        &touched_order,
        cell_buckets,
        table_raw_items,
    );
    let (emitted_nodes, consumed_line_indices) =
        finalize_extracted_tables(extracted, collection, ctx, depth);
    TableProcessOutput {
        emitted_nodes,
        remaining_items,
        consumed_line_indices,
    }
}

fn finalize_extracted_tables(
    extracted: Vec<cell_assign::ExtractedTableData>,
    collection: &mut TableBordersCollection,
    ctx: &TableProcessContext<'_>,
    depth: usize,
) -> (Vec<LayoutNode>, Vec<usize>) {
    let mut emitted_nodes = Vec::with_capacity(extracted.len());
    let mut consumed_line_indices = Vec::new();
    for entry in extracted {
        consumed_line_indices.extend(entry.used_line_indices);
        let finalized = cell_assign::finalize_single_table(
            entry.table,
            &entry.double_rule_ys,
            entry.refinement,
            entry.buckets,
            &entry.raw_items,
            collection,
            ctx,
            depth,
            &mut consumed_line_indices,
        );
        if depth == 0 && !finalized.is_one_cell_table() {
            for node in split::split_finalized_table(finalized) {
                match node {
                    LayoutNode::Table(sub) => {
                        cell_assign::emit_or_demote_table(
                            sub,
                            ctx.demote_one_cell,
                            &mut emitted_nodes,
                        );
                    }
                    other => emitted_nodes.push(other),
                }
            }
        } else {
            cell_assign::emit_or_demote_table(finalized, ctx.demote_one_cell, &mut emitted_nodes);
        }
    }
    (emitted_nodes, consumed_line_indices)
}

pub fn remap_table_ids(pages: &mut [Vec<LayoutNode>], id_map: &HashMap<NodeId, NodeId>) {
    for page in pages.iter_mut() {
        remap_table_ids_in_slice(page, id_map);
    }
}

fn remap_table_ids_in_slice(nodes: &mut [LayoutNode], id_map: &HashMap<NodeId, NodeId>) {
    for node in nodes.iter_mut() {
        match node {
            LayoutNode::Table(table) => {
                table.previous_table_id = table
                    .previous_table_id
                    .and_then(|prev| id_map.get(&prev).copied());
                table.next_table_id = table
                    .next_table_id
                    .and_then(|next| id_map.get(&next).copied());
                for cell in &mut table.cells {
                    remap_table_ids_in_slice(&mut cell.contents, id_map);
                }
            }
            LayoutNode::List(list) => {
                for item in &mut list.items {
                    remap_table_ids_in_slice(&mut item.contents, id_map);
                }
            }
            LayoutNode::HeaderFooter(hf) => remap_table_ids_in_slice(&mut hf.contents, id_map),
            _ => {}
        }
    }
}
