use super::{
    PageSlotMap, caption, heading, list,
    list_labels::{ListItemTextInfo, get_header_footer_intervals},
    paragraph,
    text_utils::{EPSILON, are_close},
};
use crate::model::{
    BBox, Bounded, HeaderFooter, HeaderFooterKind, LayoutNode, PageIndex, Paragraph,
    SelectedPageSlot, TextLine,
};
use std::collections::BTreeSet;

const MAX_HEADER_FOOTER_GAP: f32 = 30.0;

pub fn process_headers_and_footers(pages: &mut [Vec<LayoutNode>], page_boxes: &[Option<BBox>]) {
    let slot_map = PageSlotMap::from_pages(pages);
    process_headers_and_footers_with_slots(pages, page_boxes, &slot_map);
}

pub fn process_headers_and_footers_with_slots(
    pages: &mut [Vec<LayoutNode>],
    page_boxes: &[Option<BBox>],
    slot_map: &PageSlotMap,
) {
    if pages.len() < 2 {
        return;
    }
    let filtered_sorted: Vec<Vec<usize>> = pages
        .iter()
        .map(|page| sorted_candidate_indices(page))
        .collect();

    let footer_counts = detect_counts(pages, &filtered_sorted, false);
    let header_counts = detect_counts(pages, &filtered_sorted, true);

    for slot_idx in 0..pages.len() {
        if filtered_sorted[slot_idx].len() <= 1 {
            continue;
        }
        let slot = SelectedPageSlot::new(slot_idx);
        let page_box = page_boxes.get(slot_idx).copied().flatten();
        let header_indices = select_region_indices(
            &pages[slot_idx],
            &filtered_sorted[slot_idx],
            header_counts[slot_idx],
            page_box,
            true,
        );
        let footer_indices = select_region_indices(
            &pages[slot_idx],
            &filtered_sorted[slot_idx],
            footer_counts[slot_idx],
            page_box,
            false,
        );
        let mut taken: BTreeSet<usize> = BTreeSet::new();
        let header_indices: Vec<usize> = header_indices
            .into_iter()
            .filter(|&i| taken.insert(i))
            .collect();
        let footer_indices: Vec<usize> = footer_indices
            .into_iter()
            .filter(|&i| taken.insert(i))
            .collect();
        if taken.is_empty() {
            continue;
        }
        let page_num = slot_map
            .page_of(slot)
            .or_else(|| pages[slot_idx].first().map(LayoutNode::page))
            .unwrap_or_else(|| PageIndex::from_zero_based(slot_idx as u32));
        let updated = rebuild_page_with_hf(
            std::mem::take(&mut pages[slot_idx]),
            page_num,
            &header_indices,
            &footer_indices,
            &taken,
        );
        pages[slot_idx] = updated;
    }
}

fn sorted_candidate_indices(page: &[LayoutNode]) -> Vec<usize> {
    let mut indices: Vec<usize> = (0..page.len())
        .filter(|&i| {
            !matches!(
                page[i],
                LayoutNode::LineArt(_) | LayoutNode::HeaderFooter(_)
            )
        })
        .collect();
    indices.sort_by(|&a, &b| compare_layout_position(&page[a], &page[b]));
    indices
}

fn compare_layout_position(a: &LayoutNode, b: &LayoutNode) -> std::cmp::Ordering {
    let ba = a.bbox();
    let bb = b.bbox();
    a.page()
        .cmp(&b.page())
        .then_with(|| bb.top.0.total_cmp(&ba.top.0))
        .then_with(|| ba.left.0.total_cmp(&bb.left.0))
        .then_with(|| ba.bottom.0.total_cmp(&bb.bottom.0))
        .then_with(|| ba.right.0.total_cmp(&bb.right.0))
}

fn detect_counts(pages: &[Vec<LayoutNode>], sorted: &[Vec<usize>], is_header: bool) -> Vec<usize> {
    let mut counts = vec![0usize; pages.len()];
    let mut current_index = 0usize;
    loop {
        let mut candidates: Vec<Option<&LayoutNode>> = Vec::with_capacity(pages.len());
        for p in 0..pages.len() {
            if counts[p] != current_index {
                candidates.push(None);
                continue;
            }
            let list = &sorted[p];
            let pos = if is_header {
                (current_index < list.len()).then_some(current_index)
            } else {
                list.len().checked_sub(1 + current_index)
            };
            let cand = pos.and_then(|idx| {
                let node = &pages[p][list[idx]];
                if current_index > 0
                    && !is_adjacent_to_previous(&pages[p], list, current_index, is_header, node)
                {
                    None
                } else {
                    Some(node)
                }
            });
            candidates.push(cand);
        }
        let matched = matched_page_indices(&candidates);
        if matched.is_empty() {
            break;
        }
        for p in matched {
            counts[p] = current_index + 1;
        }
        current_index += 1;
    }
    counts
}

fn is_adjacent_to_previous(
    page: &[LayoutNode],
    sorted: &[usize],
    current_index: usize,
    is_header: bool,
    candidate: &LayoutNode,
) -> bool {
    let prev_pos = if is_header {
        current_index.checked_sub(1)
    } else {
        sorted.len().checked_sub(current_index)
    };
    let Some(prev_idx) = prev_pos.and_then(|p| sorted.get(p).copied()) else {
        return true;
    };
    let prev = &page[prev_idx];
    let gap = if is_header {
        prev.bbox().bottom.0 - candidate.bbox().top.0
    } else {
        candidate.bbox().bottom.0 - prev.bbox().top.0
    };
    gap <= MAX_HEADER_FOOTER_GAP
}

fn matched_page_indices(candidates: &[Option<&LayoutNode>]) -> Vec<usize> {
    let mut flags = vec![false; candidates.len()];
    for p in 0..candidates.len().saturating_sub(1) {
        if let (Some(a), Some(b)) = (candidates[p], candidates[p + 1]) {
            let step = page_step(a.page(), b.page(), 1);
            if are_possible_headers_or_footers(a, b, step) {
                flags[p] = true;
                flags[p + 1] = true;
            }
        }
    }
    for p in 0..candidates.len().saturating_sub(2) {
        if let (Some(a), Some(b)) = (candidates[p], candidates[p + 2]) {
            let step = page_step(a.page(), b.page(), 2);
            if are_possible_headers_or_footers(a, b, step) {
                flags[p] = true;
                flags[p + 2] = true;
            }
        }
    }
    flags
        .into_iter()
        .enumerate()
        .filter_map(|(i, matched)| matched.then_some(i))
        .collect()
}

fn page_step(first: PageIndex, second: PageIndex, fallback: i32) -> i32 {
    let diff = second.zero_based() as i64 - first.zero_based() as i64;
    if diff > 0 && diff <= i32::MAX as i64 {
        diff as i32
    } else {
        fallback
    }
}

fn select_region_indices(
    page: &[LayoutNode],
    sorted: &[usize],
    count: usize,
    page_box: Option<BBox>,
    is_header: bool,
) -> Vec<usize> {
    if count == 0 {
        return Vec::new();
    }
    let slice = if is_header {
        &sorted[..count.min(sorted.len())]
    } else {
        &sorted[sorted.len().saturating_sub(count)..]
    };
    let Some(bounds) = page_box else {
        return slice.to_vec();
    };
    let height = bounds.height().0;
    slice
        .iter()
        .copied()
        .filter(|&idx| {
            let b = page[idx].bbox();
            if is_header {
                b.bottom.0 >= bounds.bottom.0 + height * 2.0 / 3.0
            } else {
                b.top.0 <= bounds.bottom.0 + height / 3.0
            }
        })
        .collect()
}

fn rebuild_page_with_hf(
    page: Vec<LayoutNode>,
    page_index: PageIndex,
    header_indices: &[usize],
    footer_indices: &[usize],
    taken: &BTreeSet<usize>,
) -> Vec<LayoutNode> {
    let mut slots: Vec<Option<LayoutNode>> = page.into_iter().map(Some).collect();
    let header_nodes: Vec<LayoutNode> = header_indices
        .iter()
        .filter_map(|&idx| slots[idx].take())
        .collect();
    let footer_nodes: Vec<LayoutNode> = footer_indices
        .iter()
        .filter_map(|&idx| slots[idx].take())
        .collect();

    let mut result = Vec::with_capacity(slots.len());
    if !header_nodes.is_empty() {
        result.push(LayoutNode::HeaderFooter(build_header_footer(
            page_index,
            HeaderFooterKind::Header,
            header_nodes,
        )));
    }
    for (idx, slot) in slots.into_iter().enumerate() {
        if !taken.contains(&idx)
            && let Some(node) = slot
        {
            result.push(node);
        }
    }
    if !footer_nodes.is_empty() {
        result.push(LayoutNode::HeaderFooter(build_header_footer(
            page_index,
            HeaderFooterKind::Footer,
            footer_nodes,
        )));
    }
    result
}

fn build_header_footer(
    page: PageIndex,
    kind: HeaderFooterKind,
    raw_contents: Vec<LayoutNode>,
) -> HeaderFooter {
    let mut contents = paragraph::process_paragraphs(raw_contents);
    contents = list::process_lists_from_text_nodes(contents);
    heading::process_headings(&mut contents, false);
    caption::process_captions(&mut contents);
    let bbox = contents
        .iter()
        .map(Bounded::bbox)
        .reduce(BBox::union)
        .unwrap_or_default();
    HeaderFooter {
        id: None,
        page,
        kind,
        bbox,
        contents,
    }
}

fn are_possible_headers_or_footers(a: &LayoutNode, b: &LayoutNode, increment: i32) -> bool {
    if let (Some((fs_a, text_a, line_a, single_a)), Some((fs_b, text_b, line_b, single_b))) =
        (extract_hf_text_info(a), extract_hf_text_info(b))
    {
        if !a.bbox().overlaps(b.bbox()) || !are_close(fs_a, fs_b) {
            return false;
        }
        if text_a == text_b {
            return true;
        }
        if is_matching_page_number_template(&text_a, &text_b, increment) {
            return true;
        }
        let Some((la, lb)) = line_a.zip(line_b) else {
            return false;
        };
        let infos = vec![
            ListItemTextInfo::new(0, la.clone(), la.text().trim().to_string(), single_a),
            ListItemTextInfo::new(1, lb.clone(), lb.text().trim().to_string(), single_b),
        ];
        return get_header_footer_intervals(&infos, increment).len() == 1;
    }
    if let (LayoutNode::Table(ta), LayoutNode::Table(tb)) = (a, b) {
        return ta.bbox.is_close_to(tb.bbox, EPSILON) && ta.text() == tb.text();
    }
    if matches!(a, LayoutNode::Table(_)) || matches!(b, LayoutNode::Table(_)) {
        return false;
    }
    a.bbox().is_close_to(b.bbox(), EPSILON)
}

fn extract_hf_text_info(node: &LayoutNode) -> Option<(f32, String, Option<&TextLine>, bool)> {
    match node {
        LayoutNode::TextLine(line) => {
            let text = line.text();
            let non_space = (!line.is_whitespace_only()).then_some(line);
            Some((line.font_size.0, text, non_space, true))
        }
        LayoutNode::Paragraph(para) => Some(extract_para_hf_info(para)),
        LayoutNode::Heading(heading) => Some(extract_para_hf_info(&heading.paragraph)),
        _ => None,
    }
}

fn extract_para_hf_info(para: &Paragraph) -> (f32, String, Option<&TextLine>, bool) {
    let first = para.first_non_space_line();
    let single = para.nth_non_space_line(1).is_none();
    (para.font_size().0, para.text(), first, single)
}

fn is_matching_page_number_template(a: &str, b: &str, increment: i32) -> bool {
    let (tmpl_a, nums_a) = normalize_page_template(a);
    let (tmpl_b, nums_b) = normalize_page_template(b);
    if tmpl_a != tmpl_b || nums_a.is_empty() || nums_a.len() != nums_b.len() {
        return false;
    }
    let mut incremented = 0usize;
    for (&na, &nb) in nums_a.iter().zip(nums_b.iter()) {
        if nb == na + increment {
            incremented += 1;
        } else if nb != na {
            return false;
        }
    }
    incremented == 1
}

fn normalize_page_template(text: &str) -> (String, Vec<i32>) {
    let mut template = String::with_capacity(text.len());
    let mut nums = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let ch = text[i..].chars().next().unwrap();
        if ch.is_whitespace() {
            i += ch.len_utf8();
            continue;
        }
        if ch.is_ascii_digit() {
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            if let Ok(val) = text[start..i].parse::<i32>() {
                nums.push(val);
            }
            template.push('#');
        } else {
            template.push(ch);
            i += ch.len_utf8();
        }
    }
    (template, nums)
}
