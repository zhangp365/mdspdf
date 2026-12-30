pub(crate) mod arbiter;
pub mod caption;
pub(crate) mod color;
pub(crate) mod conservation;
pub mod diagnostics;
pub(crate) mod features;
pub mod figure;
pub mod filter;
mod flow;
mod footer_numbers;
pub mod header_footer;
pub mod heading;
pub mod line;
pub mod list;
pub mod list_labels;
mod math_scripts;
mod notices;
pub(crate) mod numbers;
pub mod paragraph;
pub mod reading_order;
mod rotation;
pub mod table;
pub mod text_utils;
pub mod visitor;
pub mod watermark;

use crate::model::{
    BBox, HeaderFooter, HiddenTextAudit, HyphenationMode, LayoutConfig, LayoutDocument, LayoutNode,
    LayoutPage, NodeId, PageIndex, RawDocument, RawPage, SelectedPageSlot,
};
use std::{
    collections::{HashMap, HashSet},
    sync::mpsc,
    thread,
};

#[derive(Clone, Debug, Default)]
pub struct PageSlotMap {
    slot_to_page: Vec<PageIndex>,
    page_to_slot: HashMap<PageIndex, SelectedPageSlot>,
}

impl PageSlotMap {
    pub fn from_raw_pages(raw_pages: &[RawPage]) -> Self {
        let mut slot_to_page = Vec::with_capacity(raw_pages.len());
        let mut page_to_slot = HashMap::with_capacity(raw_pages.len());
        for (idx, page) in raw_pages.iter().enumerate() {
            let slot = SelectedPageSlot::new(idx);
            slot_to_page.push(page.index);
            page_to_slot.entry(page.index).or_insert(slot);
        }
        Self {
            slot_to_page,
            page_to_slot,
        }
    }

    pub fn from_pages(pages: &[Vec<LayoutNode>]) -> Self {
        let mut slot_to_page = Vec::with_capacity(pages.len());
        let mut page_to_slot = HashMap::with_capacity(pages.len());
        for (idx, nodes) in pages.iter().enumerate() {
            let page = nodes
                .first()
                .map_or_else(|| PageIndex::from_zero_based(idx as u32), LayoutNode::page);
            let slot = SelectedPageSlot::new(idx);
            slot_to_page.push(page);
            page_to_slot.entry(page).or_insert(slot);
        }
        Self {
            slot_to_page,
            page_to_slot,
        }
    }

    pub fn slot_of(&self, page: PageIndex) -> Option<SelectedPageSlot> {
        self.page_to_slot.get(&page).copied()
    }

    pub fn page_of(&self, slot: SelectedPageSlot) -> Option<PageIndex> {
        self.slot_to_page.get(slot.index()).copied()
    }

    pub fn len(&self) -> usize {
        self.slot_to_page.len()
    }

    pub fn is_empty(&self) -> bool {
        self.slot_to_page.is_empty()
    }
}

#[derive(Clone, Copy, Default)]
struct PageFilterSummary {
    hidden_text: HiddenTextAudit,
    has_dense_math: bool,
}

pub fn analyze_document(doc: &RawDocument, config: &LayoutConfig) -> LayoutDocument {
    let workers = resolve_worker_count(config.threads, doc.pages.len());
    let slot_map = PageSlotMap::from_raw_pages(&doc.pages);
    let mut filtered_pages: Vec<filter::FilteredPage> =
        map_pages_parallel(&doc.pages, workers, |page| {
            filter::filter_page(page, config)
        });
    if config.filter_watermarks {
        watermark::filter_repeated_body_watermark_spans(&mut filtered_pages);
    }
    let document_notices = notices::extract(&mut filtered_pages, config);
    let conservation_baselines = conservation::capture_document_baselines(&filtered_pages);
    let page_inputs: Vec<(filter::FilteredPage, crate::model::PageStats)> = filtered_pages
        .into_iter()
        .zip(doc.pages.iter().map(|page| page.stats))
        .collect();
    let built_pages: Vec<(Vec<LayoutNode>, PageFilterSummary)> =
        map_owned_parallel(page_inputs, workers, |(filtered, stats)| {
            let hidden_text = filtered.hidden_text;
            let (nodes, has_dense_math) = build_page_layout(filtered, config, &stats);
            (
                nodes,
                PageFilterSummary {
                    hidden_text,
                    has_dense_math,
                },
            )
        });
    let mut page_nodes: Vec<Vec<LayoutNode>> = Vec::with_capacity(built_pages.len());
    let mut filter_summaries: Vec<PageFilterSummary> = Vec::with_capacity(built_pages.len());
    for (nodes, summary) in built_pages {
        page_nodes.push(nodes);
        filter_summaries.push(summary);
    }
    let page_boxes: Vec<Option<BBox>> = doc
        .pages
        .iter()
        .map(|page| Some(rotation::page_box(page)))
        .collect();

    if !config.include_header_footer {
        header_footer::remove_repeated_underscore_dividers(&mut page_nodes);
    }
    header_footer::process_headers_and_footers_with_slots(&mut page_nodes, &page_boxes, &slot_map);
    if config.filter_watermarks {
        watermark::filter_repeated_body_watermarks(&mut page_nodes, &page_boxes);
    }
    figure::prune_document_images(&doc.pages, &page_boxes, &mut page_nodes, config);
    list::process_lists_with_slots(&mut page_nodes, &slot_map, false);

    let mut page_nodes = map_owned_parallel(page_nodes, workers, |nodes| {
        let nodes = paragraph::process_page_paragraphs(nodes);
        list::process_lists_from_text_nodes(nodes)
    });
    apply_document_hyphenation_mode(&mut page_nodes, config.hyphenation_mode);
    let doc_stats = build_document_text_statistics(&page_nodes, workers);
    let mut page_nodes = map_owned_parallel(page_nodes, workers, |mut nodes| {
        heading::process_headings_with_stats(&mut nodes, &doc_stats, false);
        nodes
    });

    let mut provisional_id = 1usize;
    for (slot, notice) in document_notices {
        page_nodes[slot].push(notice);
    }
    if config.detect_figures() {
        figure::merge_composite_page_images(
            &doc.pages,
            &page_boxes,
            &mut page_nodes,
            &mut provisional_id,
        );
        figure::ensure_visual_page_figures(
            &doc.pages,
            &page_boxes,
            &mut page_nodes,
            &mut provisional_id,
        );
    }

    let mut next_id = assign_document_node_ids(&mut page_nodes);
    for nodes in &mut page_nodes {
        caption::process_captions(nodes);
    }
    list::check_neighbor_lists(&mut page_nodes);
    table::bordered::check_neighbor_tables_with_page_boxes(&mut page_nodes, &page_boxes);
    for nodes in &mut page_nodes {
        let owned = std::mem::take(nodes);
        *nodes = list::nest_lists_below_bullet_lines(owned, &mut next_id);
    }
    sanitize_document_references(&mut page_nodes);
    heading::detect_headings_levels(&mut page_nodes);
    heading::detect_levels(&mut page_nodes);

    let mut page_nodes = if config.reading_order_xycut {
        map_owned_parallel(page_nodes, workers, reading_order::sort)
    } else {
        page_nodes
    };
    let conservation_stats = conservation::enforce_text_conservation(
        &mut page_nodes,
        &conservation_baselines,
        config.include_header_footer,
        &mut next_id,
    );
    if !conservation_stats.affected_slots.is_empty() {
        for &slot in &conservation_stats.affected_slots {
            heading::process_headings_with_stats(&mut page_nodes[slot], &doc_stats, false);
        }
        heading::detect_headings_levels(&mut page_nodes);
        heading::detect_levels(&mut page_nodes);
    }
    table::bordered::check_neighbor_tables_with_page_boxes(&mut page_nodes, &page_boxes);
    if config.merge_continuation_tables {
        table::bordered::merge_neighbor_tables(&mut page_nodes);
    }
    merge_continuation_code_blocks(&mut page_nodes);
    apply_document_hyphenation_mode(&mut page_nodes, config.hyphenation_mode);
    sanitize_document_references(&mut page_nodes);
    flow::link_continuations(&mut page_nodes, &page_boxes);
    let pages = finalize_document_pages(
        &doc.pages,
        page_nodes,
        &filter_summaries,
        config.include_header_footer,
    );

    LayoutDocument {
        page_count: doc.page_count,
        pages,
        has_encoding_issues: doc.has_encoding_issues,
    }
}

fn merge_continuation_code_blocks(page_nodes: &mut [Vec<LayoutNode>]) {
    if page_nodes.len() < 2 {
        return;
    }
    let mut page_idx = 0usize;
    while page_idx + 1 < page_nodes.len() {
        let Some(prev_idx) = page_nodes[page_idx]
            .iter()
            .rposition(|n| !matches!(n, LayoutNode::HeaderFooter(_)))
        else {
            page_idx += 1;
            continue;
        };
        let Some(next_idx) = page_nodes[page_idx + 1]
            .iter()
            .position(|n| !matches!(n, LayoutNode::HeaderFooter(_)))
        else {
            page_idx += 1;
            continue;
        };
        let can_merge = matches!(
            (&page_nodes[page_idx][prev_idx], &page_nodes[page_idx + 1][next_idx]),
            (LayoutNode::Paragraph(prev), LayoutNode::Paragraph(next))
                if prev.is_code_block
                    && next.is_code_block
                    && (prev.bbox.horizontal_overlap(next.bbox) > 0.0
                        || (prev.bbox.left.0 - next.bbox.left.0).abs() <= 40.0)
                    && (prev.font_size().0 - next.font_size().0).abs()
                        <= (prev.font_size().0.max(next.font_size().0) * 0.35).max(2.5)
        );
        if !can_merge {
            page_idx += 1;
            continue;
        }
        let LayoutNode::Paragraph(next_para) = page_nodes[page_idx + 1].remove(next_idx) else {
            page_idx += 1;
            continue;
        };
        if let LayoutNode::Paragraph(prev_para) = &mut page_nodes[page_idx][prev_idx] {
            prev_para.push_lines(next_para.lines);
        }
        if page_nodes[page_idx + 1]
            .iter()
            .any(|n| !matches!(n, LayoutNode::HeaderFooter(_)))
        {
            page_idx += 1;
        }
    }
}

fn build_page_layout(
    mut filtered: filter::FilteredPage,
    config: &LayoutConfig,
    stats: &crate::model::PageStats,
) -> (Vec<LayoutNode>, bool) {
    let corner_footer = footer_numbers::detach(&mut filtered);
    let prepared = features::prepare_page_decorations_and_grids(&mut filtered, config);
    let (accepted, mut used_lines, base_lines, text_roles, has_dense_math) = {
        let page_features = features::PageFeatures::from_prepared(&filtered, prepared);
        let accepted = arbiter::propose_and_arbitrate_page(&page_features, config);
        (
            accepted,
            page_features.used_lines,
            page_features.base_lines,
            page_features.text_roles,
            page_features.has_dense_math,
        )
    };
    let skip_overlay_absorb = stats.has_ocr_text_layer || stats.needs_ocr || stats.is_visual_only;
    let mut nodes = arbiter::materialize_page(
        &mut filtered,
        &mut used_lines,
        &base_lines,
        &text_roles,
        accepted,
        config,
        stats.has_ocr_text_layer,
        skip_overlay_absorb,
    );
    nodes.extend(corner_footer);
    (nodes, has_dense_math)
}

fn build_document_text_statistics(
    page_nodes: &[Vec<LayoutNode>],
    workers: usize,
) -> heading::TextNodeStatistics {
    let page_stats = map_pages_parallel(page_nodes, workers, |nodes| {
        heading::collect_page_statistics(nodes)
    });
    let mut doc_stats = heading::TextNodeStatistics::default();
    for stats in &page_stats {
        doc_stats.merge(stats);
    }
    doc_stats.finalize();
    doc_stats
}

fn finalize_document_pages(
    raw_pages: &[RawPage],
    page_nodes: Vec<Vec<LayoutNode>>,
    summaries: &[PageFilterSummary],
    include_header_footer: bool,
) -> Vec<LayoutPage> {
    let mut pages: Vec<LayoutPage> = raw_pages
        .iter()
        .zip(page_nodes)
        .zip(summaries.iter().copied())
        .map(|((raw, nodes), summary)| {
            finalize_layout_page(raw, nodes, summary, include_header_footer)
        })
        .collect();
    if !include_header_footer {
        let mut body_pages: Vec<Vec<LayoutNode>> = pages
            .iter_mut()
            .map(|p| std::mem::take(&mut p.nodes))
            .collect();
        sanitize_document_references(&mut body_pages);
        for (page, nodes) in pages.iter_mut().zip(body_pages) {
            page.nodes = nodes;
        }
    }
    pages
}

pub fn analyze_page(raw: &RawPage, config: &LayoutConfig) -> LayoutPage {
    let doc = RawDocument {
        page_count: raw.index.one_based().max(1),
        pages: vec![raw.clone()],
        has_encoding_issues: raw.stats.has_encoding_issues,
    };
    analyze_document(&doc, config).pages.pop().unwrap()
}

fn finalize_layout_page(
    raw: &RawPage,
    nodes: Vec<LayoutNode>,
    summary: PageFilterSummary,
    include_header_footer: bool,
) -> LayoutPage {
    let stats = figure::stats_with_rendered_figure_labels(raw, &nodes);
    if include_header_footer {
        return LayoutPage {
            index: raw.index,
            media_box: rotation::page_box(raw),
            nodes,
            headers_footers: Vec::new(),
            stats,
            hidden_text: summary.hidden_text,
            has_dense_math: summary.has_dense_math,
        };
    }
    let mut body = Vec::with_capacity(nodes.len());
    let mut headers_footers: Vec<HeaderFooter> = Vec::new();
    for node in nodes {
        match node {
            LayoutNode::HeaderFooter(hf) => headers_footers.push(hf),
            other => body.push(other),
        }
    }
    LayoutPage {
        index: raw.index,
        media_box: rotation::page_box(raw),
        nodes: body,
        headers_footers,
        stats,
        hidden_text: summary.hidden_text,
        has_dense_math: summary.has_dense_math,
    }
}

pub fn assign_document_node_ids(pages: &mut [Vec<LayoutNode>]) -> usize {
    let mut next_id = 1usize;
    let mut old_to_new: HashMap<NodeId, NodeId> = HashMap::new();
    for page in pages.iter_mut() {
        assign_ids_in_slice(page, &mut next_id, &mut old_to_new);
    }
    list::remap_list_ids(pages, &old_to_new);
    table::bordered::remap_table_ids(pages, &old_to_new);
    sanitize_document_references(pages);
    next_id
}

pub fn sanitize_document_references(pages: &mut [Vec<LayoutNode>]) {
    let mut list_links: HashMap<NodeId, (Option<NodeId>, Option<NodeId>)> = HashMap::new();
    let mut table_links: HashMap<NodeId, (Option<NodeId>, Option<NodeId>)> = HashMap::new();
    let mut visual_ids: HashSet<NodeId> = HashSet::new();
    for page in pages.iter() {
        collect_reference_targets(page, &mut list_links, &mut table_links, &mut visual_ids);
    }
    for page in pages.iter_mut() {
        prune_invalid_references(page, &list_links, &table_links, &visual_ids);
    }
}

fn collect_reference_targets(
    nodes: &[LayoutNode],
    list_links: &mut HashMap<NodeId, (Option<NodeId>, Option<NodeId>)>,
    table_links: &mut HashMap<NodeId, (Option<NodeId>, Option<NodeId>)>,
    visual_ids: &mut HashSet<NodeId>,
) {
    for node in nodes {
        match node {
            LayoutNode::List(list) => {
                if let Some(id) = list.id {
                    list_links.insert(id, (list.previous_list_id, list.next_list_id));
                }
                for item in &list.items {
                    collect_reference_targets(&item.contents, list_links, table_links, visual_ids);
                }
            }
            LayoutNode::Table(table) => {
                if let Some(id) = table.id {
                    visual_ids.insert(id);
                    table_links.insert(id, (table.previous_table_id, table.next_table_id));
                }
                for cell in &table.cells {
                    collect_reference_targets(&cell.contents, list_links, table_links, visual_ids);
                }
            }
            LayoutNode::HeaderFooter(hf) => {
                collect_reference_targets(&hf.contents, list_links, table_links, visual_ids);
            }
            LayoutNode::Image(img) => {
                if let Some(id) = img.id {
                    visual_ids.insert(id);
                }
            }
            LayoutNode::Figure(fig) => {
                if let Some(id) = fig.id {
                    visual_ids.insert(id);
                }
            }
            LayoutNode::LineArt(art) => {
                if let Some(id) = art.id {
                    visual_ids.insert(id);
                }
            }
            _ => {}
        }
    }
}

fn prune_bidirectional_links(
    self_id: Option<NodeId>,
    prev_slot: &mut Option<NodeId>,
    next_slot: &mut Option<NodeId>,
    links: &HashMap<NodeId, (Option<NodeId>, Option<NodeId>)>,
) {
    *prev_slot = prev_slot.filter(|&prev| {
        self_id.is_some_and(|cur| {
            prev != cur && links.get(&prev).is_some_and(|&(_, next)| next == Some(cur))
        })
    });
    *next_slot = next_slot.filter(|&next| {
        self_id.is_some_and(|cur| {
            next != cur && links.get(&next).is_some_and(|&(prev, _)| prev == Some(cur))
        })
    });
}

fn prune_invalid_references(
    nodes: &mut [LayoutNode],
    list_links: &HashMap<NodeId, (Option<NodeId>, Option<NodeId>)>,
    table_links: &HashMap<NodeId, (Option<NodeId>, Option<NodeId>)>,
    visual_ids: &HashSet<NodeId>,
) {
    for node in nodes.iter_mut() {
        match node {
            LayoutNode::List(list) => {
                prune_bidirectional_links(
                    list.id,
                    &mut list.previous_list_id,
                    &mut list.next_list_id,
                    list_links,
                );
                for item in &mut list.items {
                    prune_invalid_references(
                        &mut item.contents,
                        list_links,
                        table_links,
                        visual_ids,
                    );
                }
            }
            LayoutNode::Table(table) => {
                prune_bidirectional_links(
                    table.id,
                    &mut table.previous_table_id,
                    &mut table.next_table_id,
                    table_links,
                );
                for cell in &mut table.cells {
                    prune_invalid_references(
                        &mut cell.contents,
                        list_links,
                        table_links,
                        visual_ids,
                    );
                }
            }
            LayoutNode::Caption(caption) => {
                caption.linked_content_id = caption
                    .linked_content_id
                    .filter(|id| visual_ids.contains(id));
            }
            LayoutNode::HeaderFooter(hf) => {
                prune_invalid_references(&mut hf.contents, list_links, table_links, visual_ids);
            }
            _ => {}
        }
    }
}

fn assign_ids_in_slice(
    nodes: &mut [LayoutNode],
    next_id: &mut usize,
    old_to_new: &mut HashMap<NodeId, NodeId>,
) {
    for node in nodes.iter_mut() {
        let new_id = NodeId(*next_id);
        *next_id += 1;
        match node {
            LayoutNode::List(list_block) => {
                if let Some(old_id) = list_block.id {
                    old_to_new.insert(old_id, new_id);
                }
            }
            LayoutNode::Table(table_block) => {
                if let Some(old_id) = table_block.id {
                    old_to_new.insert(old_id, new_id);
                }
            }
            _ => {}
        }
        node.set_id(new_id);
        match node {
            LayoutNode::List(list_block) => {
                for item in &mut list_block.items {
                    item.id = Some(NodeId(*next_id));
                    *next_id += 1;
                    assign_ids_in_slice(&mut item.contents, next_id, old_to_new);
                }
            }
            LayoutNode::Table(table_block) => {
                for row in &mut table_block.rows {
                    row.id = Some(NodeId(*next_id));
                    *next_id += 1;
                }
                for cell in &mut table_block.cells {
                    cell.id = Some(NodeId(*next_id));
                    *next_id += 1;
                    assign_ids_in_slice(&mut cell.contents, next_id, old_to_new);
                }
            }
            LayoutNode::HeaderFooter(hf) => {
                assign_ids_in_slice(&mut hf.contents, next_id, old_to_new);
            }
            _ => {}
        }
    }
}

pub(crate) fn resolve_worker_count(requested: usize, page_count: usize) -> usize {
    if page_count <= 1 {
        return 1;
    }
    let threads = if requested == 0 {
        thread::available_parallelism()
            .map(usize::from)
            .unwrap_or(1)
    } else {
        requested
    };
    threads.clamp(1, page_count)
}

pub(crate) fn map_pages_parallel<T, U, F>(items: &[T], workers: usize, work: F) -> Vec<U>
where
    T: Sync,
    U: Send,
    F: Fn(&T) -> U + Sync,
{
    if items.len() <= 1 || workers <= 1 {
        return items.iter().map(&work).collect();
    }
    let chunk_size = items.len().div_ceil(workers);
    let mut slots: Vec<Option<U>> = (0..items.len()).map(|_| None).collect();
    thread::scope(|scope| {
        let (tx, rx) = mpsc::channel();
        for (chunk_idx, chunk) in items.chunks(chunk_size).enumerate() {
            let offset = chunk_idx * chunk_size;
            let worker_tx = tx.clone();
            let work_ref = &work;
            scope.spawn(move || {
                for (local_idx, item) in chunk.iter().enumerate() {
                    let result = work_ref(item);
                    let _ = worker_tx.send((offset + local_idx, result));
                }
            });
        }
        drop(tx);
        for (idx, value) in rx {
            slots[idx] = Some(value);
        }
    });
    slots.into_iter().map(Option::unwrap).collect()
}

fn map_owned_parallel<T, U, F>(items: Vec<T>, workers: usize, work: F) -> Vec<U>
where
    T: Send,
    U: Send,
    F: Fn(T) -> U + Sync,
{
    if items.len() <= 1 || workers <= 1 {
        return items.into_iter().map(&work).collect();
    }
    let count = items.len();
    let chunk_size = count.div_ceil(workers);
    let mut slots: Vec<Option<U>> = (0..count).map(|_| None).collect();
    let mut iter = items.into_iter().enumerate();
    let mut chunks: Vec<Vec<(usize, T)>> = Vec::new();
    loop {
        let chunk: Vec<(usize, T)> = iter.by_ref().take(chunk_size).collect();
        if chunk.is_empty() {
            break;
        }
        chunks.push(chunk);
    }
    thread::scope(|scope| {
        let (tx, rx) = mpsc::channel();
        for chunk in chunks {
            let worker_tx = tx.clone();
            let work_ref = &work;
            scope.spawn(move || {
                for (idx, item) in chunk {
                    let _ = worker_tx.send((idx, work_ref(item)));
                }
            });
        }
        drop(tx);
        for (idx, value) in rx {
            slots[idx] = Some(value);
        }
    });
    slots.into_iter().map(Option::unwrap).collect()
}

fn apply_document_hyphenation_mode(pages: &mut [Vec<LayoutNode>], mode: HyphenationMode) {
    if mode == HyphenationMode::Smart {
        return;
    }
    for page in pages.iter_mut() {
        apply_nodes_hyphenation_mode(page, mode);
    }
}

fn apply_nodes_hyphenation_mode(nodes: &mut [LayoutNode], mode: HyphenationMode) {
    struct HyphenationApplier(HyphenationMode);
    impl visitor::LayoutNodeVisitorMut for HyphenationApplier {
        fn visit_node_mut(&mut self, node: &mut LayoutNode) -> visitor::VisitControl {
            match node {
                LayoutNode::Paragraph(para) => para.hyphenation = self.0,
                LayoutNode::Heading(heading) => heading.paragraph.hyphenation = self.0,
                LayoutNode::Caption(caption) => caption.paragraph.hyphenation = self.0,
                LayoutNode::List(list) => {
                    for item in &mut list.items {
                        item.hyphenation = self.0;
                    }
                }
                _ => {}
            }
            visitor::VisitControl::Continue
        }
    }
    visitor::walk_nodes_mut(nodes, true, &mut HyphenationApplier(mode));
}

pub fn collect_page_text(nodes: &[LayoutNode]) -> String {
    nodes
        .iter()
        .map(LayoutNode::text)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}

pub fn collect_page_text_with_policy(
    nodes: &[LayoutNode],
    policy: &dyn text_utils::HyphenationPolicy,
) -> String {
    nodes
        .iter()
        .map(|node| node.text_with_policy(policy))
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}
