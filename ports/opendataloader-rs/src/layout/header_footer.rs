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
    if pages.is_empty() {
        return;
    }
    if pages.len() == 1 {
        process_single_page_header_footer(
            &mut pages[0],
            page_boxes.first().copied().flatten(),
            slot_map,
        );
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

const SINGLE_PAGE_MIN_TEXT_NODES: usize = 6;
const SINGLE_PAGE_MIN_PAGE_CHARS: usize = 320;
const SINGLE_PAGE_MARGIN_RATIO: f32 = 0.11;
const SINGLE_PAGE_STRICT_MARGIN_RATIO: f32 = 0.085;
const SINGLE_PAGE_EXTREME_MARGIN_RATIO: f32 = 0.065;
const SINGLE_PAGE_MAX_BAND_NODES: usize = 4;

fn process_single_page_header_footer(
    page: &mut Vec<LayoutNode>,
    page_box: Option<BBox>,
    slot_map: &PageSlotMap,
) {
    let Some(bounds) = page_box else {
        return;
    };
    let page_h = bounds.height().0;
    if page_h < 200.0 {
        return;
    }
    let sorted = sorted_candidate_indices(page);
    let mut total_page_chars = 0usize;
    let text_nodes: Vec<(usize, f32)> = sorted
        .iter()
        .copied()
        .filter_map(|idx| match &page[idx] {
            LayoutNode::TextLine(line) if !line.is_whitespace_only() => {
                total_page_chars += line.text().trim().chars().count();
                Some((idx, line.font_size.0))
            }
            LayoutNode::Paragraph(p) if !p.text().trim().is_empty() => {
                total_page_chars += p.text().trim().chars().count();
                Some((idx, p.font_size().0))
            }
            LayoutNode::Heading(h) => {
                total_page_chars += h.paragraph.text().trim().chars().count();
                None
            }
            LayoutNode::List(l) => {
                total_page_chars += l.text().trim().chars().count();
                None
            }
            LayoutNode::Table(t) => {
                total_page_chars += t.text().trim().chars().count();
                None
            }
            _ => None,
        })
        .collect();
    if text_nodes.len() < SINGLE_PAGE_MIN_TEXT_NODES
        || total_page_chars < SINGLE_PAGE_MIN_PAGE_CHARS
    {
        return;
    }
    let median_fs = median_font_size(&text_nodes);
    if median_fs <= 0.0 {
        return;
    }

    let header_indices = detect_single_page_edge(page, &sorted, bounds, page_h, median_fs, true);
    let footer_indices = detect_single_page_edge(page, &sorted, bounds, page_h, median_fs, false);
    if header_indices.is_empty() && footer_indices.is_empty() {
        return;
    }
    let mut taken = BTreeSet::new();
    let header_indices: Vec<usize> = header_indices
        .into_iter()
        .filter(|&i| taken.insert(i))
        .collect();
    let footer_indices: Vec<usize> = footer_indices
        .into_iter()
        .filter(|&i| taken.insert(i))
        .collect();
    if taken.is_empty() {
        return;
    }
    let stripped_chars: usize = taken
        .iter()
        .filter_map(|&idx| single_page_node_info(&page[idx]))
        .map(|(_, text, _)| text.trim().chars().count())
        .sum();
    if stripped_chars * 4 > total_page_chars {
        return;
    }
    let page_num = slot_map
        .page_of(SelectedPageSlot::new(0))
        .or_else(|| page.first().map(LayoutNode::page))
        .unwrap_or_else(|| PageIndex::from_zero_based(0));
    *page = rebuild_page_with_hf(
        std::mem::take(page),
        page_num,
        &header_indices,
        &footer_indices,
        &taken,
    );
}

fn median_font_size(nodes: &[(usize, f32)]) -> f32 {
    let mut sizes: Vec<f32> = nodes
        .iter()
        .map(|&(_, fs)| fs)
        .filter(|&f| f > 0.0)
        .collect();
    if sizes.is_empty() {
        return 0.0;
    }
    sizes.sort_by(f32::total_cmp);
    sizes[sizes.len() / 2]
}

fn detect_single_page_edge(
    page: &[LayoutNode],
    sorted: &[usize],
    bounds: BBox,
    page_h: f32,
    median_fs: f32,
    is_header: bool,
) -> Vec<usize> {
    let margin_limit = page_h * SINGLE_PAGE_MARGIN_RATIO;
    let strict_limit = page_h * SINGLE_PAGE_STRICT_MARGIN_RATIO;
    let extreme_limit = page_h * SINGLE_PAGE_EXTREME_MARGIN_RATIO;

    let mut edge_candidates = Vec::new();
    let mut body_boundary_y: Option<f32> = None;

    let iter: Box<dyn Iterator<Item = usize> + '_> = if is_header {
        Box::new(sorted.iter().copied())
    } else {
        Box::new(sorted.iter().rev().copied())
    };

    for idx in iter {
        let node = &page[idx];
        let b = node.bbox();
        let dist_from_edge = if is_header {
            (bounds.top.0 - b.bottom.0).max(0.0)
        } else {
            (b.top.0 - bounds.bottom.0).max(0.0)
        };
        if dist_from_edge <= margin_limit && edge_candidates.len() < SINGLE_PAGE_MAX_BAND_NODES {
            if matches!(
                node,
                LayoutNode::Table(_) | LayoutNode::List(_) | LayoutNode::Image(_)
            ) {
                body_boundary_y = Some(if is_header { b.top.0 } else { b.bottom.0 });
                break;
            }
            edge_candidates.push((idx, dist_from_edge));
        } else {
            body_boundary_y = Some(if is_header { b.top.0 } else { b.bottom.0 });
            break;
        }
    }

    if edge_candidates.is_empty() {
        return Vec::new();
    }

    let mut selected = Vec::new();
    let mut has_strong_anchor = false;
    for &(idx, dist_from_edge) in &edge_candidates {
        let Some((fs, raw_text, is_bold)) = single_page_node_info(&page[idx]) else {
            continue;
        };
        let text = raw_text.trim();
        let char_count = text.chars().count();
        if text.is_empty() || char_count > 260 {
            continue;
        }
        if fs > median_fs * 1.08 {
            continue;
        }
        let b = page[idx].bbox();
        let gap_to_body = match body_boundary_y {
            Some(by) if is_header => (b.bottom.0 - by).max(0.0),
            Some(by) => (by - b.top.0).max(0.0),
            None => 0.0,
        };
        let is_page_num = is_standalone_page_number(text);
        let is_meta = is_running_metadata_text(text);
        let is_footnote_or_prose = !is_meta && looks_like_footnote_or_prose(text, char_count);
        let is_small_isolated = !is_footnote_or_prose
            && dist_from_edge <= strict_limit
            && fs <= median_fs * 0.90
            && char_count <= 110
            && gap_to_body >= (median_fs * 1.2).max(12.0);
        let is_extreme_running = !is_footnote_or_prose
            && dist_from_edge <= extreme_limit
            && !is_bold
            && fs <= median_fs * 1.02
            && char_count <= 90
            && gap_to_body >= (median_fs * 1.6).max(16.0);

        if is_page_num || is_meta || is_small_isolated || is_extreme_running {
            selected.push(idx);
            has_strong_anchor = true;
        } else if has_strong_anchor
            && !is_footnote_or_prose
            && fs <= median_fs * 0.95
            && char_count <= 140
        {
            // Companion line in the same header/footer band (e.g., second line of a citation/custody footer).
            let prev_idx = *selected.last().unwrap();
            let prev_b = page[prev_idx].bbox();
            let same_baseline = (prev_b.center().1.0 - b.center().1.0).abs() <= fs.max(6.0);
            let close_vertically = if is_header {
                (prev_b.bottom.0 - b.top.0).abs() <= fs * 1.6
            } else {
                (b.bottom.0 - prev_b.top.0).abs() <= fs * 1.6
            };
            if same_baseline || close_vertically {
                selected.push(idx);
            }
        }
    }

    // If a node in the margin was preceded by a companion line on the same baseline (e.g. left title + right page number),
    // include the companion too.
    if !selected.is_empty() {
        let mut extras = Vec::new();
        for &(idx, dist) in &edge_candidates {
            if selected.contains(&idx) || dist > strict_limit {
                continue;
            }
            let Some((fs, raw_text, _)) = single_page_node_info(&page[idx]) else {
                continue;
            };
            let text = raw_text.trim();
            let char_count = text.chars().count();
            if fs > median_fs * 1.05
                || char_count > 120
                || (!is_running_metadata_text(text)
                    && looks_like_footnote_or_prose(text, char_count))
            {
                continue;
            }
            let b = page[idx].bbox();
            let shares_line = selected.iter().any(|&s_idx| {
                let sb = page[s_idx].bbox();
                (sb.center().1.0 - b.center().1.0).abs() <= fs.max(6.0)
            });
            if shares_line {
                extras.push(idx);
            }
        }
        selected.extend(extras);
    }

    selected
}

fn looks_like_footnote_or_prose(text: &str, char_count: usize) -> bool {
    if is_numbered_footnote_line(text, char_count) {
        return true;
    }
    if char_count >= 90 && (text.ends_with('.') || text.ends_with('。')) {
        return true;
    }
    // Multi-sentence body/disclaimer prose (e.g. "This project has been funded... This publication reflects...").
    let bytes = text.as_bytes();
    for i in 0..bytes.len().saturating_sub(2) {
        if bytes[i] == b'.' && bytes[i + 1] == b' ' && bytes[i + 2].is_ascii_uppercase() {
            // Ignore short initial/abbreviation patterns like "A. Smith" or "v. 14" by checking total length.
            if char_count >= 65 {
                return true;
            }
        }
    }
    false
}

fn is_numbered_footnote_line(text: &str, char_count: usize) -> bool {
    if char_count < 32 {
        return false;
    }
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() && i < 3 && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i == 0 || i >= bytes.len() {
        return false;
    }
    let has_dot = bytes[i] == b'.';
    if has_dot {
        i += 1;
    }
    if i >= bytes.len() || bytes[i] != b' ' {
        return false;
    }
    let rest = text[i..].trim_start();
    // Footnote body starts with a capitalized sentence word (e.g., "10. A negative effect...", "3. Our approach...")
    // rather than an all-caps running header ("132 ARTHUR J. CAPLAN").
    if has_dot {
        return rest
            .chars()
            .next()
            .is_some_and(|c| c.is_alphabetic() || ('\u{4E00}'..='\u{9FFF}').contains(&c));
    }
    let words: Vec<&str> = rest.split_whitespace().take(4).collect();
    words.len() >= 3 && words.iter().any(|w| w.chars().any(char::is_lowercase))
}

fn single_page_node_info(node: &LayoutNode) -> Option<(f32, String, bool)> {
    match node {
        LayoutNode::TextLine(line) => Some((
            line.font_size.0,
            line.text(),
            line.spans.iter().any(|s| s.is_bold),
        )),
        LayoutNode::Paragraph(para) => Some((
            para.font_size().0,
            para.text(),
            para.lines
                .iter()
                .flat_map(|l| l.spans.iter())
                .any(|s| s.is_bold),
        )),
        _ => None,
    }
}

fn is_standalone_page_number(text: &str) -> bool {
    let trimmed = text.trim().trim_matches(|c: char| {
        matches!(
            c,
            '-' | '–' | '—' | '|' | '·' | '•' | '♦' | '[' | ']' | '(' | ')' | ' ' | '\t'
        )
    });
    if trimmed.is_empty() || trimmed.chars().count() > 24 {
        return false;
    }
    if trimmed.chars().all(|c| c.is_ascii_digit()) && trimmed.len() <= 5 {
        return true;
    }
    // Roman numerals (i..xxxix / I..XXXIX), excluding single "I" or "V" ambiguity only if >1 char or lowercase
    if trimmed.len() >= 2
        && trimmed.len() <= 7
        && trimmed
            .chars()
            .all(|c| matches!(c, 'i' | 'v' | 'x' | 'l' | 'c' | 'I' | 'V' | 'X' | 'L' | 'C'))
    {
        return true;
    }
    // Section-page or supplement page like "S77", "1-1", "A-12", "12 / 34"
    let lower = trimmed.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("page ") {
        let rest = rest.trim();
        if rest.chars().next().is_some_and(|c| c.is_ascii_digit()) {
            return true;
        }
    }
    if lower.starts_with("p.") && lower[2..].trim().chars().all(|c| c.is_ascii_digit()) {
        return true;
    }
    if trimmed.starts_with('第')
        && trimmed.ends_with('页')
        && trimmed.chars().any(|c| c.is_ascii_digit())
    {
        return true;
    }
    // Pattern like "S77", "e12", "1-1", "A-4", "3/10"
    let bytes = trimmed.as_bytes();
    if bytes.len() <= 6
        && bytes[0].is_ascii_alphabetic()
        && bytes[1..].iter().all(u8::is_ascii_digit)
        && bytes.len() >= 2
    {
        return true;
    }
    if let Some((a, b)) = trimmed.split_once('-').or_else(|| trimmed.split_once('/')) {
        let (a, b) = (a.trim(), b.trim());
        if !a.is_empty()
            && !b.is_empty()
            && a.len() <= 4
            && b.len() <= 4
            && a.chars().all(|c| c.is_ascii_digit())
            && b.chars().all(|c| c.is_ascii_digit())
        {
            return true;
        }
    }
    false
}

fn is_running_metadata_text(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    const PATTERNS: &[&str] = &[
        "copyright",
        "©",
        "all rights reserved",
        "please cite this article",
        "single-user license",
        "downloaded from",
        "http://",
        "https://",
        "www.",
        "doi:",
        "dx.doi.org",
        "issn ",
        "isbn ",
        "certificado de publicaci",
        "custodiado por",
        "order #",
        "order date:",
        "confidential",
        "article in press",
    ];
    PATTERNS.iter().any(|pat| lower.contains(pat))
}
