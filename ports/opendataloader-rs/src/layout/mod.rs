pub mod caption;
pub mod filter;
pub mod header_footer;
pub mod heading;
pub mod line;
pub mod list;
pub mod list_labels;
pub mod paragraph;
pub mod reading_order;
pub mod text_utils;

use crate::model::{
    BBox, HeaderFooter, LayoutConfig, LayoutDocument, LayoutNode, LayoutPage, NodeId, RawDocument,
    RawPage,
};
use std::{collections::HashMap, sync::mpsc, thread};

pub fn analyze_document(doc: &RawDocument, config: &LayoutConfig) -> LayoutDocument {
    let workers = resolve_worker_count(config.threads, doc.pages.len());
    let mut page_nodes = map_pages_parallel(&doc.pages, workers, |page| {
        let filtered = filter::filter_page(page, config);
        line::build_page_lines(filtered, config)
    });
    let page_boxes: Vec<Option<BBox>> = doc
        .pages
        .iter()
        .map(|page| Some(page.effective_box()))
        .collect();

    header_footer::process_headers_and_footers(&mut page_nodes, &page_boxes);
    list::process_lists(&mut page_nodes, false);

    let mut page_nodes = map_owned_parallel(page_nodes, workers, |nodes| {
        let nodes = paragraph::process_page_paragraphs(nodes);
        let mut nodes = list::process_lists_from_text_nodes(nodes);
        heading::process_headings(&mut nodes, false);
        nodes
    });

    let mut next_id = assign_document_node_ids(&mut page_nodes);

    for nodes in &mut page_nodes {
        caption::process_captions(nodes);
    }

    list::check_neighbor_lists(&mut page_nodes);
    for nodes in &mut page_nodes {
        let owned = std::mem::take(nodes);
        *nodes = list::nest_lists_below_bullet_lines(owned, &mut next_id);
    }
    heading::detect_headings_levels(&mut page_nodes);
    heading::detect_levels(&mut page_nodes);

    let page_nodes = if config.reading_order_xycut {
        map_owned_parallel(page_nodes, workers, reading_order::sort)
    } else {
        page_nodes
    };

    let pages = doc
        .pages
        .iter()
        .zip(page_nodes)
        .map(|(raw, nodes)| finalize_layout_page(raw, nodes, config.include_header_footer))
        .collect();

    LayoutDocument {
        page_count: doc.page_count,
        pages,
        has_encoding_issues: doc.has_encoding_issues,
    }
}

pub fn analyze_page(raw: &RawPage, config: &LayoutConfig) -> LayoutPage {
    let doc = RawDocument {
        page_count: 1,
        pages: vec![raw.clone()],
        has_encoding_issues: raw.stats.has_encoding_issues,
    };
    analyze_document(&doc, config).pages.pop().unwrap()
}

fn finalize_layout_page(
    raw: &RawPage,
    nodes: Vec<LayoutNode>,
    include_header_footer: bool,
) -> LayoutPage {
    if include_header_footer {
        return LayoutPage {
            index: raw.index,
            media_box: raw.effective_box(),
            nodes,
            headers_footers: Vec::new(),
            stats: raw.stats,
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
        media_box: raw.effective_box(),
        nodes: body,
        headers_footers,
        stats: raw.stats,
    }
}

pub fn assign_document_node_ids(pages: &mut [Vec<LayoutNode>]) -> usize {
    let mut next_id = 1usize;
    let mut old_to_new: HashMap<NodeId, NodeId> = HashMap::new();
    for page in pages.iter_mut() {
        assign_ids_in_slice(page, &mut next_id, &mut old_to_new);
    }
    if !old_to_new.is_empty() {
        list::remap_list_ids(pages, &old_to_new);
    }
    next_id
}

fn assign_ids_in_slice(
    nodes: &mut [LayoutNode],
    next_id: &mut usize,
    old_to_new: &mut HashMap<NodeId, NodeId>,
) {
    for node in nodes.iter_mut() {
        let new_id = NodeId(*next_id);
        *next_id += 1;
        if let LayoutNode::List(list_block) = node
            && let Some(old_id) = list_block.id
        {
            old_to_new.insert(old_id, new_id);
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

pub fn collect_page_text(nodes: &[LayoutNode]) -> String {
    nodes
        .iter()
        .map(LayoutNode::text)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}
