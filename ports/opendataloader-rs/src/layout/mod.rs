pub mod filter;
pub mod line;
pub mod paragraph;
pub mod reading_order;
pub mod text_utils;

use crate::model::{LayoutConfig, LayoutDocument, LayoutNode, LayoutPage, RawDocument, RawPage};
use std::{sync::mpsc, thread};

pub fn analyze_document(doc: &RawDocument, config: &LayoutConfig) -> LayoutDocument {
    let workers = resolve_worker_count(config.threads, doc.pages.len());
    let pages = map_pages_parallel(&doc.pages, workers, |page| analyze_page(page, config));
    LayoutDocument {
        page_count: doc.page_count,
        pages,
        has_encoding_issues: doc.has_encoding_issues,
    }
}

pub fn analyze_page(raw: &RawPage, config: &LayoutConfig) -> LayoutPage {
    let filtered = filter::filter_page(raw, config);
    let nodes = line::build_page_lines(filtered, config);
    let nodes = paragraph::process_page_paragraphs(nodes);
    let nodes = if config.reading_order_xycut {
        reading_order::sort(nodes)
    } else {
        nodes
    };
    LayoutPage {
        index: raw.index,
        media_box: raw.effective_box(),
        nodes,
        stats: raw.stats,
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

pub fn collect_page_text(nodes: &[LayoutNode]) -> String {
    nodes
        .iter()
        .map(LayoutNode::text)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}
