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
use std::collections::{BTreeSet, HashMap};

const MAX_HEADER_FOOTER_GAP: f32 = 30.0;
const REPEATED_MARGIN_RATIO: f32 = 0.14;
const REPEATED_MARGIN_TOLERANCE_PT: f32 = 3.0;
const DISPLAY_HEADING_MIN_FONT_PT: f32 = 16.0;
const DISPLAY_HEADING_BODY_FONT_RATIO: f32 = 1.45;

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
struct DividerLength(usize);

pub(crate) fn remove_repeated_underscore_dividers(pages: &mut [Vec<LayoutNode>]) {
    if pages.len() < 3 {
        return;
    }
    let mut repeated = HashMap::new();
    let mut page_counts = HashMap::new();
    for page in pages.iter() {
        page_counts.clear();
        for divider in page.iter().filter_map(underscore_divider_length) {
            *page_counts.entry(divider).or_insert(0) += 1;
        }
        for (&divider, &count) in &page_counts {
            if count >= 2 {
                *repeated.entry(divider).or_insert(0) += 1;
            }
        }
    }
    repeated.retain(|_, pages| *pages >= 3);
    if repeated.is_empty() {
        return;
    }
    for page in pages {
        page_counts.clear();
        for divider in page.iter().filter_map(underscore_divider_length) {
            *page_counts.entry(divider).or_insert(0) += 1;
        }
        page.retain(|node| {
            !underscore_divider_length(node).is_some_and(|divider| {
                repeated.contains_key(&divider) && page_counts[&divider] >= 2
            })
        });
    }
}

fn underscore_divider_length(node: &LayoutNode) -> Option<DividerLength> {
    let LayoutNode::TextLine(line) = node else {
        return None;
    };
    let mut length = 0;
    for span in &line.spans {
        for byte in span.text.trim().bytes() {
            if byte != b'_' {
                return None;
            }
            length += 1;
        }
    }
    (length >= 8).then_some(DividerLength(length))
}

struct MarginOccurrence {
    slot: usize,
    index: usize,
    bbox: BBox,
}

#[derive(Default)]
struct RepeatedMarginNodes {
    headers: Vec<usize>,
    footers: Vec<usize>,
}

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
    let divider_slots = find_repeated_divider_slots(pages);
    let filtered_sorted: Vec<Vec<usize>> = pages
        .iter()
        .map(|page| sorted_candidate_indices(page))
        .collect();

    let doc_body_fs = document_median_font_size(pages);
    let footer_counts = detect_counts(pages, &filtered_sorted, false, doc_body_fs);
    let header_counts = detect_counts(pages, &filtered_sorted, true, doc_body_fs);
    let repeated = find_repeated_margin_nodes(pages, page_boxes, doc_body_fs);

    for slot_idx in 0..pages.len() {
        if filtered_sorted[slot_idx].len() <= 1 {
            continue;
        }
        let slot = SelectedPageSlot::new(slot_idx);
        let page_box = page_boxes.get(slot_idx).copied().flatten();
        let mut header_indices = select_region_indices(
            &pages[slot_idx],
            &filtered_sorted[slot_idx],
            header_counts[slot_idx],
            page_box,
            true,
        );
        let mut footer_indices = select_region_indices(
            &pages[slot_idx],
            &filtered_sorted[slot_idx],
            footer_counts[slot_idx],
            page_box,
            false,
        );
        if let Some(bounds) = page_box {
            append_multipage_explicit_margin_nodes(
                &pages[slot_idx],
                &filtered_sorted[slot_idx],
                bounds,
                doc_body_fs,
                &mut header_indices,
                &mut footer_indices,
            );
        }
        header_indices.extend(&repeated[slot_idx].headers);
        footer_indices.extend(&repeated[slot_idx].footers);
        header_indices.retain(|&idx| !is_section_qualifier(&pages[slot_idx], idx));
        for indices in [&mut header_indices, &mut footer_indices] {
            indices.sort_by(|&a, &b| {
                compare_layout_position(&pages[slot_idx][a], &pages[slot_idx][b])
            });
        }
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
    apply_repeated_divider_slots(pages, &divider_slots, slot_map);
}

fn is_section_qualifier(nodes: &[LayoutNode], index: usize) -> bool {
    let LayoutNode::TextLine(line) = &nodes[index] else {
        return false;
    };
    let text = line.text();
    let text = text.trim();
    if !text.starts_with(['(', '（']) || !text.ends_with([')', '）']) || text.chars().count() > 48
    {
        return false;
    }
    nodes.iter().enumerate().any(|(i, other)| {
        if i == index {
            return false;
        }
        let LayoutNode::TextLine(title) = other else {
            return false;
        };
        let gap = title.bbox.bottom.0 - line.bbox.top.0;
        gap >= -line.font_size.0 * 0.25
            && gap <= line.font_size.0 * 3.0
            && (title.bbox.left.0 - line.bbox.left.0).abs() <= line.font_size.0
            && title.font_size.0 >= line.font_size.0
            && !title.text().trim_start().starts_with(['(', '（'])
    })
}

fn document_median_font_size(pages: &[Vec<LayoutNode>]) -> Option<f32> {
    let mut sizes: Vec<f32> = Vec::new();
    for page in pages {
        for node in page {
            match node {
                LayoutNode::TextLine(line)
                    if !line.is_whitespace_only() && line.font_size.0 > 0.0 =>
                {
                    sizes.push(line.font_size.0);
                }
                LayoutNode::Paragraph(para)
                    if !para.text().trim().is_empty() && para.font_size().0 > 0.0 =>
                {
                    sizes.push(para.font_size().0);
                }
                _ => {}
            }
        }
    }
    if sizes.is_empty() {
        return None;
    }
    sizes.sort_by(f32::total_cmp);
    Some(sizes[sizes.len() / 2])
}

fn is_display_heading_node(node: &LayoutNode, doc_body_fs: Option<f32>) -> bool {
    let Some((fs, text, _, _)) = extract_hf_text_info(node) else {
        return false;
    };
    let trimmed = text.trim();
    if trimmed.is_empty() || is_explicit_page_number(trimmed) || is_standalone_page_number(trimmed)
    {
        return false;
    }
    let threshold = doc_body_fs.map_or(18.0, |body| {
        (body * DISPLAY_HEADING_BODY_FONT_RATIO).max(DISPLAY_HEADING_MIN_FONT_PT)
    });
    fs >= threshold
}

type MarginGroupMap = HashMap<(bool, bool, bool, String), Vec<Vec<MarginOccurrence>>>;

fn find_repeated_margin_nodes(
    pages: &[Vec<LayoutNode>],
    page_boxes: &[Option<BBox>],
    doc_body_fs: Option<f32>,
) -> Vec<RepeatedMarginNodes> {
    let mut result: Vec<_> = (0..pages.len())
        .map(|_| RepeatedMarginNodes::default())
        .collect();
    if pages.len() < 2 {
        return result;
    }
    let groups = collect_repeated_margin_groups(pages, page_boxes, doc_body_fs);
    let total_pages = pages.len();
    let min_repeat = if total_pages == 2 { 2 } else { 3 };
    for ((header, is_table, is_display, _), by_position) in groups {
        for group in by_position.into_iter().filter(|group| {
            group.len() >= min_repeat
                && (!is_display
                    || (total_pages >= 4
                        && group.len() >= 4
                        && group.len() * 10 >= total_pages * 3))
        }) {
            for occurrence in group.into_iter().skip(usize::from(is_table)) {
                let page = &mut result[occurrence.slot];
                if header {
                    page.headers.push(occurrence.index);
                } else {
                    page.footers.push(occurrence.index);
                }
            }
        }
    }
    collect_url_anchored_margin_nodes(pages, page_boxes, doc_body_fs, &mut result);
    collect_repeated_margin_page_numbers(pages, page_boxes, &mut result);
    collect_short_doc_running_heads_and_folios(pages, page_boxes, doc_body_fs, &mut result);
    collect_repeated_side_margin_nodes(pages, page_boxes, &mut result);
    result
}

fn collect_repeated_margin_groups(
    pages: &[Vec<LayoutNode>],
    page_boxes: &[Option<BBox>],
    doc_body_fs: Option<f32>,
) -> MarginGroupMap {
    let mut groups: MarginGroupMap = HashMap::new();
    for (slot, nodes) in pages.iter().enumerate() {
        let Some(page_box) = page_boxes.get(slot).copied().flatten() else {
            continue;
        };
        let margin = page_box.height().0 * REPEATED_MARGIN_RATIO;
        let display_margin = page_box.height().0 * 0.115;
        let page_w = page_box.width().0;
        for (index, node) in nodes.iter().enumerate() {
            let bbox = node.bbox();
            let header = bbox.bottom.0 >= page_box.top.0 - margin;
            let footer = bbox.top.0 <= page_box.bottom.0 + margin;
            if !header && !footer {
                continue;
            }
            let (is_table, is_display, text) = match node {
                LayoutNode::Table(table) if table.row_count() <= 3 => {
                    (true, false, margin_table_text(table))
                }
                LayoutNode::TextLine(line) => {
                    let is_disp = is_display_heading_node(node, doc_body_fs);
                    if is_disp {
                        let in_outer = (header && bbox.bottom.0 >= page_box.top.0 - display_margin)
                            || (footer && bbox.top.0 <= page_box.bottom.0 + display_margin);
                        let raw = line.text();
                        let trimmed = raw.trim();
                        if !in_outer || line.font_size.0 > 28.0 || trimmed.chars().count() > 40 {
                            continue;
                        }
                        (false, true, trimmed.to_owned())
                    } else {
                        (false, false, normalize_repeated_margin_text(&line.text()))
                    }
                }
                _ => continue,
            };
            if text.trim().is_empty() {
                continue;
            }
            let relative = relative_margin_box(bbox, page_box);
            let by_position = groups
                .entry((header, is_table, is_display, text))
                .or_default();
            let occurrence = MarginOccurrence {
                slot,
                index,
                bbox: relative,
            };
            if let Some(group) = by_position
                .iter_mut()
                .find(|group| is_same_or_mirrored_margin_box(group[0].bbox, relative, page_w))
            {
                if group.last().is_some_and(|previous| previous.slot != slot) {
                    group.push(occurrence);
                }
            } else {
                by_position.push(vec![occurrence]);
            }
        }
    }
    groups
}

fn relative_margin_box(bbox: BBox, page_box: BBox) -> BBox {
    BBox::new(
        bbox.left.0 - page_box.left.0,
        bbox.bottom.0 - page_box.bottom.0,
        bbox.right.0 - page_box.left.0,
        bbox.top.0 - page_box.bottom.0,
    )
}

struct MarginPageNumHit {
    slot: usize,
    index: usize,
    num: u32,
    bbox: BBox,
}

fn collect_repeated_margin_page_numbers(
    pages: &[Vec<LayoutNode>],
    page_boxes: &[Option<BBox>],
    result: &mut [RepeatedMarginNodes],
) {
    let mut groups: HashMap<(bool, bool), Vec<Vec<MarginPageNumHit>>> = HashMap::new();
    for (slot, nodes) in pages.iter().enumerate() {
        let Some(page_box) = page_boxes.get(slot).copied().flatten() else {
            continue;
        };
        let margin = page_box.height().0 * 0.12;
        let page_w = page_box.width().0;
        for (index, node) in nodes.iter().enumerate() {
            let Some((num, is_roman)) = standalone_margin_page_number(node) else {
                continue;
            };
            let bbox = node.bbox();
            let header = bbox.bottom.0 >= page_box.top.0 - margin;
            let footer = bbox.top.0 <= page_box.bottom.0 + margin;
            if !header && !footer {
                continue;
            }
            let relative = relative_margin_box(bbox, page_box);
            let hit = MarginPageNumHit {
                slot,
                index,
                num,
                bbox: relative,
            };
            let by_pos = groups.entry((header, is_roman)).or_default();
            if let Some(group) = by_pos
                .iter_mut()
                .find(|g| is_same_or_mirrored_margin_box(g[0].bbox, relative, page_w))
            {
                if group.last().is_some_and(|prev| prev.slot != slot) {
                    group.push(hit);
                }
            } else {
                by_pos.push(vec![hit]);
            }
        }
    }
    for ((header, is_roman), by_pos) in groups {
        for group in by_pos
            .into_iter()
            .filter(|g| is_monotonic_page_number_group(g, is_roman))
        {
            for hit in group {
                let page = &mut result[hit.slot];
                if header {
                    page.headers.push(hit.index);
                } else {
                    page.footers.push(hit.index);
                }
            }
        }
    }
}

fn collect_short_doc_running_heads_and_folios(
    pages: &[Vec<LayoutNode>],
    page_boxes: &[Option<BBox>],
    doc_body_fs: Option<f32>,
    result: &mut [RepeatedMarginNodes],
) {
    let body_fs = doc_body_fs.unwrap_or(10.0);
    for (slot, nodes) in pages.iter().enumerate() {
        let Some(page_box) = page_boxes.get(slot).copied().flatten() else {
            continue;
        };
        let outer_margin = page_box.height().0 * 0.105;
        let expected_page = (slot + 1) as u32;
        for (index, node) in nodes.iter().enumerate() {
            let LayoutNode::TextLine(line) = node else {
                continue;
            };
            let bbox = line.bbox;
            let in_top = bbox.bottom.0 >= page_box.top.0 - outer_margin;
            let in_bottom = bbox.top.0 <= page_box.bottom.0 + outer_margin;
            if !in_top && !in_bottom {
                continue;
            }
            if line.font_size.0 > body_fs * 1.05 {
                continue;
            }
            let raw = line.text();
            let trimmed = raw.trim();
            if trimmed.is_empty() || trimmed.chars().count() > 90 {
                continue;
            }
            // 1. Standalone page number in outer margin (e.g. "1", "—2—", "48").
            if let Some((num, _)) = standalone_margin_page_number(node) {
                let is_dash_wrapped =
                    trimmed.starts_with(['—', '–', '-']) && trimmed.ends_with(['—', '–', '-']);
                if is_dash_wrapped
                    || num == expected_page
                    || (in_bottom && (1..=999).contains(&num))
                {
                    let target = &mut result[slot];
                    if in_top {
                        target.headers.push(index);
                    } else {
                        target.footers.push(index);
                    }
                    continue;
                }
            }
            // 2. Running header/footer smaller than body with explicit page number or pagination marker.
            if line.font_size.0 <= body_fs * 0.96
                && looks_like_running_head_with_folio(trimmed, expected_page, pages.len() as u32)
            {
                let target = &mut result[slot];
                if in_top {
                    target.headers.push(index);
                } else {
                    target.footers.push(index);
                }
            }
        }
    }
}

fn looks_like_running_head_with_folio(trimmed: &str, expected_page: u32, total_pages: u32) -> bool {
    let lower = trimmed.to_ascii_lowercase();
    // Explicit "Seite 2 von 2", "Page 2 of 4", "2/4"
    if lower.contains("seite ") && lower.contains(" von ") {
        return true;
    }
    if lower.contains("page ") && lower.contains(" of ") {
        return true;
    }
    if let Some(last_tok) = trimmed.split_whitespace().last()
        && let Some((a, b)) = last_tok.split_once('/')
        && let (Ok(cur), Ok(tot)) = (a.parse::<u32>(), b.parse::<u32>())
        && cur >= 1
        && cur <= tot
        && tot == total_pages
    {
        return true;
    }
    let tokens: Vec<&str> = trimmed.split_whitespace().collect();
    if tokens.len() < 2 {
        return false;
    }
    let first_num = tokens[0].parse::<u32>().ok();
    let last_num = tokens[tokens.len() - 1].parse::<u32>().ok();
    let has_matching_edge_folio = first_num == Some(expected_page)
        || last_num == Some(expected_page)
        || (first_num.is_some_and(|n| (1..=999).contains(&n)) && tokens.len() <= 8)
        || (last_num.is_some_and(|n| (1..=999).contains(&n)) && tokens.len() <= 14);
    if !has_matching_edge_folio {
        return false;
    }
    // Avoid filtering normal section headings like "1 Introduction" or "2.1 Methods":
    // Running heads with folios typically have ALL-CAPS text, middle-dot separators, or trailing folio.
    let body_part = if last_num.is_some() {
        &tokens[..tokens.len() - 1]
    } else {
        &tokens[1..]
    };
    let body_str = body_part.join(" ");
    let alpha_chars: Vec<char> = body_str.chars().filter(|c| c.is_alphabetic()).collect();
    if alpha_chars.is_empty() {
        return false;
    }
    let upper_count = alpha_chars.iter().filter(|c| c.is_uppercase()).count();
    let has_cjk = alpha_chars
        .iter()
        .any(|&c| super::text_utils::is_cjk_ideograph(c));
    let all_caps = upper_count * 10 >= alpha_chars.len() * 8 && alpha_chars.len() >= 3;
    let has_separator = body_str.contains('·') || body_str.contains('—') || body_str.contains('|');
    (last_num.is_some() && (all_caps || has_cjk || has_separator))
        || (first_num.is_some() && (all_caps || has_separator))
}

fn standalone_margin_page_number(node: &LayoutNode) -> Option<(u32, bool)> {
    let LayoutNode::TextLine(line) = node else {
        return None;
    };
    let text = line.text();
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.len() > 6 {
        return None;
    }
    let unwrapped = trimmed
        .trim_matches(|c: char| matches!(c, '-' | '–' | '—' | '·' | '•' | ' '))
        .trim();
    if !unwrapped.is_empty()
        && unwrapped.len() <= 4
        && unwrapped.bytes().all(|b| b.is_ascii_digit())
    {
        return unwrapped.parse::<u32>().ok().map(|n| (n, false));
    }
    parse_lowercase_roman_page_num(trimmed).map(|n| (n, true))
}

fn parse_lowercase_roman_page_num(trimmed: &str) -> Option<u32> {
    if !trimmed
        .bytes()
        .all(|b| matches!(b, b'i' | b'v' | b'x' | b'l'))
        || !is_valid_roman_numeral(trimmed)
    {
        return None;
    }
    let val = |b: u8| -> i32 {
        match b {
            b'i' => 1,
            b'v' => 5,
            b'x' => 10,
            b'l' => 50,
            _ => 0,
        }
    };
    let bytes = trimmed.as_bytes();
    let mut total = 0i32;
    for i in 0..bytes.len() {
        let cur = val(bytes[i]);
        let next = bytes.get(i + 1).copied().map_or(0, val);
        if cur < next {
            total -= cur;
        } else {
            total += cur;
        }
    }
    u32::try_from(total).ok().filter(|&n| (1..=49).contains(&n))
}

fn is_monotonic_page_number_group(group: &[MarginPageNumHit], is_roman: bool) -> bool {
    let min_len = if is_roman { 2 } else { 3 };
    if group.len() < min_len {
        return false;
    }
    let pairs = group.len() - 1;
    let matched = group
        .windows(2)
        .filter(|w| {
            let slot_diff = (w[1].slot as i64) - (w[0].slot as i64);
            let num_diff = (w[1].num as i64) - (w[0].num as i64);
            num_diff > 0 && (num_diff - slot_diff).abs() <= 1
        })
        .count();
    matched * 10 >= pairs * 6
}

struct SideMarginHit {
    slot: usize,
    index: usize,
    rel_x_center: f32,
    norm_text: String,
}

fn collect_repeated_side_margin_nodes(
    pages: &[Vec<LayoutNode>],
    page_boxes: &[Option<BBox>],
    result: &mut [RepeatedMarginNodes],
) {
    let total_pages = pages.len();
    if total_pages < 3 {
        return;
    }
    let bands = group_vertical_side_margin_hits(pages, page_boxes);
    for by_x in bands.into_values() {
        for band in by_x {
            if is_repeated_side_margin_band(&band, total_pages) {
                for hit in band {
                    result[hit.slot].footers.push(hit.index);
                }
            }
        }
    }
}

fn group_vertical_side_margin_hits(
    pages: &[Vec<LayoutNode>],
    page_boxes: &[Option<BBox>],
) -> HashMap<bool, Vec<Vec<SideMarginHit>>> {
    let mut bands: HashMap<bool, Vec<Vec<SideMarginHit>>> = HashMap::new();
    for (slot, nodes) in pages.iter().enumerate() {
        let Some(page_box) = page_boxes.get(slot).copied().flatten() else {
            continue;
        };
        let side_w = page_box.width().0 * 0.08;
        for (index, node) in nodes.iter().enumerate() {
            let LayoutNode::TextLine(line) = node else {
                continue;
            };
            let bbox = line.bbox;
            let on_left = bbox.right.0 <= page_box.left.0 + side_w;
            let on_right = bbox.left.0 >= page_box.right.0 - side_w;
            if (!on_left && !on_right) || !is_vertical_margin_line(line) {
                continue;
            }
            let norm_text = normalize_repeated_margin_text(&line.text());
            if norm_text.is_empty() {
                continue;
            }
            let rel_x_center = bbox.center().0.0 - page_box.left.0;
            let hit = SideMarginHit {
                slot,
                index,
                rel_x_center,
                norm_text,
            };
            let by_x = bands.entry(on_left).or_default();
            if let Some(band) = by_x
                .iter_mut()
                .find(|b| (b[0].rel_x_center - rel_x_center).abs() <= 8.0)
            {
                band.push(hit);
            } else {
                by_x.push(vec![hit]);
            }
        }
    }
    bands
}

fn is_repeated_side_margin_band(band: &[SideMarginHit], total_pages: usize) -> bool {
    let distinct_pages: BTreeSet<usize> = band.iter().map(|h| h.slot).collect();
    if distinct_pages.len() < 3 || distinct_pages.len() * 4 < total_pages {
        return false;
    }
    let mut text_pages: HashMap<&str, BTreeSet<usize>> = HashMap::new();
    for hit in band {
        text_pages
            .entry(hit.norm_text.as_str())
            .or_default()
            .insert(hit.slot);
    }
    text_pages
        .values()
        .any(|slots| slots.len() >= 3 && slots.len() * 4 >= total_pages)
}

fn is_vertical_margin_line(line: &TextLine) -> bool {
    let rot = line.rotation.0.rem_euclid(180.0);
    (rot - 90.0).abs() <= 15.0 || line.bbox.height().0 > line.bbox.width().0 * 2.0
}

struct UrlMarginHit {
    slot: usize,
    index: usize,
    rel_y: f32,
}

fn collect_url_anchored_margin_nodes(
    pages: &[Vec<LayoutNode>],
    page_boxes: &[Option<BBox>],
    doc_body_fs: Option<f32>,
    result: &mut [RepeatedMarginNodes],
) {
    let mut url_groups: HashMap<(bool, String), Vec<UrlMarginHit>> = HashMap::new();
    for (slot, nodes) in pages.iter().enumerate() {
        let Some(page_box) = page_boxes.get(slot).copied().flatten() else {
            continue;
        };
        let margin = page_box.height().0 * REPEATED_MARGIN_RATIO;
        for (index, node) in nodes.iter().enumerate() {
            let LayoutNode::TextLine(line) = node else {
                continue;
            };
            if is_display_heading_node(node, doc_body_fs) {
                continue;
            }
            let bbox = line.bbox;
            let header = bbox.bottom.0 >= page_box.top.0 - margin;
            let footer = bbox.top.0 <= page_box.bottom.0 + margin;
            if !header && !footer {
                continue;
            }
            if let Some(domain) = extract_margin_domain_anchor(&line.text()) {
                let rel_y = bbox.bottom.0 - page_box.bottom.0;
                url_groups
                    .entry((header, domain))
                    .or_default()
                    .push(UrlMarginHit { slot, index, rel_y });
            }
        }
    }
    for ((header, _), occs) in url_groups {
        let distinct_pages: BTreeSet<usize> = occs.iter().map(|hit| hit.slot).collect();
        if distinct_pages.len() < 3 {
            continue;
        }
        let ref_y = occs[0].rel_y;
        for hit in occs {
            if (hit.rel_y - ref_y).abs() <= 16.0 {
                let page = &mut result[hit.slot];
                if header {
                    page.headers.push(hit.index);
                } else {
                    page.footers.push(hit.index);
                }
            }
        }
    }
}

fn extract_margin_domain_anchor(raw: &str) -> Option<String> {
    for token in raw.split_whitespace() {
        let clean = token
            .trim_matches(|c: char| matches!(c, '(' | ')' | '[' | ']' | ',' | ';' | '<' | '>'))
            .to_ascii_lowercase();
        if let Some(rest) = clean
            .strip_prefix("https://")
            .or_else(|| clean.strip_prefix("http://"))
            .or_else(|| clean.starts_with("www.").then_some(clean.as_str()))
        {
            let host = rest.split('/').next().unwrap_or("");
            if host.len() >= 6 && host.contains('.') {
                return Some(host.to_owned());
            }
        }
    }
    None
}

fn normalize_repeated_margin_text(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let tokens: Vec<&str> = trimmed.split_whitespace().collect();
    if tokens.len() <= 1 {
        return trimmed.to_owned();
    }
    let non_digit_chars: usize = trimmed
        .chars()
        .filter(|c| !c.is_ascii_digit() && !c.is_whitespace())
        .count();
    let has_fraction = [tokens[0], tokens[tokens.len() - 1]]
        .iter()
        .any(|token| page_fraction_total(token).is_some());
    if non_digit_chars < 8 && !has_fraction {
        return trimmed.to_owned();
    }
    let mut normalized = String::with_capacity(trimmed.len());
    for (idx, tok) in tokens.iter().enumerate() {
        if idx > 0 {
            normalized.push(' ');
        }
        let at_edge = idx == 0 || idx + 1 == tokens.len();
        if at_edge && let Some(total) = page_fraction_total(tok) {
            normalized.push_str("#/");
            normalized.push_str(total);
            continue;
        }
        let is_page_num = is_short_page_int(tok)
            && (idx == 0
                || idx + 1 == tokens.len()
                || tokens.get(idx.wrapping_sub(1)).is_some_and(|prev| {
                    is_page_prefix_token(prev) || *prev == "|" || *prev == "–" || *prev == "-"
                }));
        if is_page_num {
            normalized.push('#');
        } else {
            normalized.push_str(tok);
        }
    }
    normalized
}

fn page_fraction_total(token: &str) -> Option<&str> {
    let (current, total) = token.split_once('/')?;
    if current.is_empty() || current.len() > 4 || total.is_empty() || total.len() > 4 {
        return None;
    }
    let current: u32 = current.parse().ok()?;
    let total_number: u32 = total.parse().ok()?;
    (current > 0 && current <= total_number && total_number > 1).then_some(total)
}

fn is_page_prefix_token(token: &str) -> bool {
    let lower = token.to_ascii_lowercase();
    lower == "page"
        || lower == "p."
        || lower.ends_with("-page")
        || lower.ends_with("_page")
        || lower.ends_with("-p.")
}

fn is_same_or_mirrored_margin_box(a: BBox, b: BBox, page_w: f32) -> bool {
    if a.is_close_to(b, REPEATED_MARGIN_TOLERANCE_PT) {
        return true;
    }
    if (a.bottom.0 - b.bottom.0).abs() > REPEATED_MARGIN_TOLERANCE_PT
        || (a.top.0 - b.top.0).abs() > REPEATED_MARGIN_TOLERANCE_PT
    {
        return false;
    }
    let mirrored_left = page_w - b.right.0;
    let mirrored_right = page_w - b.left.0;
    (a.left.0 - mirrored_left).abs() <= REPEATED_MARGIN_TOLERANCE_PT * 4.0
        && (a.right.0 - mirrored_right).abs() <= REPEATED_MARGIN_TOLERANCE_PT * 4.0
}

fn margin_table_text(table: &crate::model::Table) -> String {
    use std::fmt::Write as _;
    let mut signature = String::new();
    for cell in &table.cells {
        let content = cell.text();
        let text = if is_table_pagination(&content) {
            ""
        } else {
            &content
        };
        let _ = write!(
            signature,
            "{},{},{},{}:{}:{}",
            cell.row,
            cell.col,
            cell.row_span,
            cell.col_span,
            text.len(),
            text
        );
    }
    signature
}

fn is_table_pagination(text: &str) -> bool {
    let mut words = text.split_whitespace();
    let is_number = |word: &str| word.bytes().all(|byte| byte.is_ascii_digit());
    words
        .next()
        .is_some_and(|word| word.eq_ignore_ascii_case("page"))
        && words.next().is_some_and(is_number)
        && (words.next().is_none_or(|word| {
            word.eq_ignore_ascii_case("of") && words.next().is_some_and(is_number)
        }))
        && words.next().is_none()
}

fn sorted_candidate_indices(page: &[LayoutNode]) -> Vec<usize> {
    let mut indices: Vec<usize> = (0..page.len())
        .filter(|&i| {
            !matches!(
                page[i],
                LayoutNode::LineArt(_) | LayoutNode::Figure(_) | LayoutNode::HeaderFooter(_)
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

fn detect_counts(
    pages: &[Vec<LayoutNode>],
    sorted: &[Vec<usize>],
    is_header: bool,
    doc_body_fs: Option<f32>,
) -> Vec<usize> {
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
                if is_display_heading_node(node, doc_body_fs)
                    || (current_index > 0
                        && !is_adjacent_to_previous(
                            &pages[p],
                            list,
                            current_index,
                            is_header,
                            node,
                        ))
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
    for gap in [1usize, 2, 3, 4, 5, 6] {
        for p in 0..candidates.len().saturating_sub(gap) {
            if gap > 2 && flags[p] && flags[p + gap] {
                continue;
            }
            if let (Some(a), Some(b)) = (candidates[p], candidates[p + gap]) {
                let step = page_step(a.page(), b.page(), gap as i32);
                if are_possible_headers_or_footers(a, b, step) {
                    flags[p] = true;
                    flags[p + gap] = true;
                }
            }
        }
    }
    flags
        .into_iter()
        .enumerate()
        .filter_map(|(i, matched)| matched.then_some(i))
        .collect()
}

fn find_repeated_divider_slots(pages: &[Vec<LayoutNode>]) -> Vec<usize> {
    if pages.len() < 12 {
        return Vec::new();
    }
    let mut groups: HashMap<String, Vec<usize>> = HashMap::new();
    for (idx, nodes) in pages.iter().enumerate() {
        if let Some(sig) = divider_page_signature(nodes) {
            groups.entry(sig).or_default().push(idx);
        }
    }
    let mut result = Vec::new();
    for indices in groups.into_values() {
        if indices.len() >= 3 && indices.len() * 4 <= pages.len() {
            result.extend(indices);
        }
    }
    result
}

fn apply_repeated_divider_slots(
    pages: &mut [Vec<LayoutNode>],
    slots: &[usize],
    slot_map: &PageSlotMap,
) {
    for &slot_idx in slots {
        let slot = SelectedPageSlot::new(slot_idx);
        let page_num = slot_map
            .page_of(slot)
            .or_else(|| pages[slot_idx].first().map(LayoutNode::page))
            .unwrap_or_else(|| PageIndex::from_zero_based(slot_idx as u32));
        let raw = std::mem::take(&mut pages[slot_idx]);
        if !raw.is_empty() {
            pages[slot_idx].push(LayoutNode::HeaderFooter(build_header_footer(
                page_num,
                HeaderFooterKind::Header,
                raw,
            )));
        }
    }
}

fn divider_page_signature(nodes: &[LayoutNode]) -> Option<String> {
    let mut text_blocks = 0usize;
    let mut parts: Vec<String> = Vec::new();
    for node in nodes {
        match node {
            LayoutNode::Table(_) | LayoutNode::List(_) => return None,
            LayoutNode::LineArt(_)
            | LayoutNode::Figure(_)
            | LayoutNode::Image(_)
            | LayoutNode::HeaderFooter(_) => {}
            other => {
                let (_, raw, _, _) = extract_hf_text_info(other)?;
                let trimmed = raw.trim();
                if trimmed.is_empty() {
                    continue;
                }
                text_blocks += 1;
                if text_blocks > 8 {
                    return None;
                }
                parts.push(trimmed.to_string());
            }
        }
    }
    if text_blocks == 0 {
        return None;
    }
    let joined = parts.join("\n");
    let non_ws: String = joined.chars().filter(|c| !c.is_whitespace()).collect();
    let len = non_ws.chars().count();
    if !(8..=200).contains(&len) {
        return None;
    }
    Some(non_ws)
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
        if !are_close(fs_a, fs_b) {
            return false;
        }
        if has_reference_number_or_date(&text_a) || has_reference_number_or_date(&text_b) {
            return false;
        }
        let overlaps = a.bbox().overlaps(b.bbox());
        if !overlaps {
            return same_vertical_band(a.bbox(), b.bbox())
                && is_matching_mirrored_running_hf(&text_a, &text_b, increment);
        }
        if text_a == text_b {
            return true;
        }
        if is_matching_page_number_template(&text_a, &text_b, increment)
            || is_matching_mirrored_running_hf(&text_a, &text_b, increment)
        {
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
    matches!((a, b), (LayoutNode::Image(_), LayoutNode::Image(_)))
        && a.bbox().is_close_to(b.bbox(), EPSILON)
}

fn has_reference_number_or_date(text: &str) -> bool {
    const MONTHS: &[&str] = &[
        "jan",
        "january",
        "feb",
        "february",
        "mar",
        "march",
        "apr",
        "april",
        "may",
        "jun",
        "june",
        "jul",
        "july",
        "aug",
        "august",
        "sep",
        "sept",
        "september",
        "oct",
        "october",
        "nov",
        "november",
        "dec",
        "december",
    ];
    let mut has_month = false;
    let mut has_year = false;
    for word in text.split_whitespace() {
        let word = word.trim_matches(|ch: char| !ch.is_alphanumeric());
        if is_page_fraction_token(word) {
            continue;
        }
        let bytes = word.as_bytes();
        if bytes.windows(3).any(|seq| {
            seq[0].is_ascii_digit() && matches!(seq[1], b'-' | b'/') && seq[2].is_ascii_digit()
        }) || (bytes.iter().any(u8::is_ascii_alphabetic)
            && bytes
                .windows(4)
                .any(|digits| digits.iter().all(u8::is_ascii_digit)))
        {
            return true;
        }
        has_month |= MONTHS.iter().any(|month| word.eq_ignore_ascii_case(month));
        has_year |= bytes.len() == 4 && bytes.iter().all(u8::is_ascii_digit);
    }
    has_month && has_year
}

fn is_page_fraction_token(word: &str) -> bool {
    let Some((num_str, den_str)) = word.split_once('/') else {
        return false;
    };
    if den_str.contains('/')
        || num_str.is_empty()
        || den_str.is_empty()
        || num_str.len() > 4
        || den_str.len() > 4
        || !num_str.bytes().all(|b| b.is_ascii_digit())
        || !den_str.bytes().all(|b| b.is_ascii_digit())
    {
        return false;
    }
    match (num_str.parse::<u32>(), den_str.parse::<u32>()) {
        (Ok(num), Ok(den)) => num >= 1 && den >= 2 && num <= den,
        _ => false,
    }
}

fn same_vertical_band(a: BBox, b: BBox) -> bool {
    let min_h = a.height().0.min(b.height().0).max(1.0);
    let v_overlap = (a.top.0.min(b.top.0) - a.bottom.0.max(b.bottom.0)).max(0.0);
    v_overlap >= min_h * 0.45
}

fn is_matching_mirrored_running_hf(a: &str, b: &str, increment: i32) -> bool {
    let Some((label_a, num_a)) = strip_edge_page_number(a) else {
        return false;
    };
    let Some((label_b, num_b)) = strip_edge_page_number(b) else {
        return false;
    };
    label_a.chars().count() >= 4 && label_a == label_b && num_b == num_a + increment
}

fn strip_edge_page_number(text: &str) -> Option<(String, i32)> {
    let compact: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    if compact.is_empty() {
        return None;
    }
    let lead_digits = compact.bytes().take_while(u8::is_ascii_digit).count();
    if lead_digits > 0
        && lead_digits <= 4
        && lead_digits < compact.len()
        && let Ok(num) = compact[..lead_digits].parse::<i32>()
    {
        return Some((compact[lead_digits..].to_string(), num));
    }
    let trail_digits = compact.bytes().rev().take_while(u8::is_ascii_digit).count();
    if trail_digits > 0 && trail_digits <= 4 && trail_digits < compact.len() {
        let split = compact.len() - trail_digits;
        if let Ok(num) = compact[split..].parse::<i32>() {
            return Some((compact[..split].to_string(), num));
        }
    }
    strip_edge_roman_page_number(&compact)
}

fn strip_edge_roman_page_number(compact: &str) -> Option<(String, i32)> {
    let lead_roman = compact
        .bytes()
        .take_while(|b| matches!(b, b'I' | b'V' | b'X' | b'i' | b'v' | b'x'))
        .count();
    if lead_roman > 0
        && lead_roman <= 6
        && lead_roman < compact.len()
        && let Some(num) = parse_small_roman(&compact[..lead_roman])
    {
        return Some((compact[lead_roman..].to_string(), num));
    }
    let trail_roman = compact
        .bytes()
        .rev()
        .take_while(|b| matches!(b, b'I' | b'V' | b'X' | b'i' | b'v' | b'x'))
        .count();
    if trail_roman > 0 && trail_roman <= 6 && trail_roman < compact.len() {
        let split = compact.len() - trail_roman;
        if let Some(num) = parse_small_roman(&compact[split..]) {
            return Some((compact[..split].to_string(), num));
        }
    }
    None
}

fn parse_small_roman(token: &str) -> Option<i32> {
    match token.to_ascii_uppercase().as_str() {
        "I" => Some(1),
        "II" => Some(2),
        "III" => Some(3),
        "IV" => Some(4),
        "V" => Some(5),
        "VI" => Some(6),
        "VII" => Some(7),
        "VIII" => Some(8),
        "IX" => Some(9),
        "X" => Some(10),
        "XI" => Some(11),
        "XII" => Some(12),
        "XIII" => Some(13),
        "XIV" => Some(14),
        "XV" => Some(15),
        "XVI" => Some(16),
        "XVII" => Some(17),
        "XVIII" => Some(18),
        "XIX" => Some(19),
        "XX" => Some(20),
        _ => None,
    }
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
const SINGLE_PAGE_STRONG_MIN_NODES: usize = 3;
const SINGLE_PAGE_STRONG_MIN_CHARS: usize = 60;
const SINGLE_PAGE_MARGIN_RATIO: f32 = 0.11;
const SINGLE_PAGE_STRICT_MARGIN_RATIO: f32 = 0.092;
const SINGLE_PAGE_EXTREME_MARGIN_RATIO: f32 = 0.065;
const SINGLE_PAGE_JOURNAL_FOOTER_RATIO: f32 = 0.13;
const SINGLE_PAGE_MAX_BAND_NODES: usize = 8;

struct SinglePageStats {
    total_chars: usize,
    text_node_count: usize,
    median_fs: f32,
}

impl SinglePageStats {
    fn allow_heuristic(&self) -> bool {
        self.text_node_count >= SINGLE_PAGE_MIN_TEXT_NODES
            && self.total_chars >= SINGLE_PAGE_MIN_PAGE_CHARS
    }
}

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
    let Some(stats) = collect_single_page_stats(page, &sorted) else {
        return;
    };

    let header_indices = detect_single_page_edge(page, &sorted, bounds, page_h, &stats, true);
    let footer_indices = detect_single_page_edge(page, &sorted, bounds, page_h, &stats, false);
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
    let has_micro_legal = taken.iter().any(|&idx| {
        single_page_node_info(&page[idx]).is_some_and(|(fs, text, _)| {
            fs <= stats.median_fs * 0.65 && is_running_metadata_text(text.trim())
        })
    });
    let max_strip_divisor = if has_micro_legal { 2 } else { 4 };
    if stripped_chars * max_strip_divisor > stats.total_chars {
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

fn collect_single_page_stats(page: &[LayoutNode], sorted: &[usize]) -> Option<SinglePageStats> {
    let mut total_chars = 0usize;
    let mut text_nodes = Vec::new();
    for &idx in sorted {
        match &page[idx] {
            LayoutNode::TextLine(line) if !line.is_whitespace_only() => {
                total_chars += line.text().trim().chars().count();
                text_nodes.push((idx, line.font_size.0));
            }
            LayoutNode::Paragraph(p) if !p.text().trim().is_empty() => {
                total_chars += p.text().trim().chars().count();
                text_nodes.push((idx, p.font_size().0));
            }
            LayoutNode::Heading(h) => {
                total_chars += h.paragraph.text().trim().chars().count();
            }
            LayoutNode::List(l) => {
                total_chars += l.text().trim().chars().count();
            }
            LayoutNode::Table(t) => {
                total_chars += t.text().trim().chars().count();
            }
            _ => {}
        }
    }
    if text_nodes.len() < SINGLE_PAGE_STRONG_MIN_NODES || total_chars < SINGLE_PAGE_STRONG_MIN_CHARS
    {
        return None;
    }
    let median_fs = median_font_size(&text_nodes);
    if median_fs <= 0.0 {
        return None;
    }
    Some(SinglePageStats {
        total_chars,
        text_node_count: text_nodes.len(),
        median_fs,
    })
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

fn is_skippable_edge_image(
    node: &LayoutNode,
    bounds: BBox,
    margin_limit: f32,
    is_header: bool,
) -> bool {
    let b = match node {
        LayoutNode::Image(img) => img.image.bbox,
        LayoutNode::Figure(fig) => fig.bbox,
        _ => return false,
    };
    let full_page_bg =
        b.width().0 >= bounds.width().0 * 0.72 && b.height().0 >= bounds.height().0 * 0.72;
    if full_page_bg {
        return true;
    }
    let dist_from_edge = if is_header {
        (bounds.top.0 - b.bottom.0).max(0.0)
    } else {
        (b.top.0 - bounds.bottom.0).max(0.0)
    };
    dist_from_edge <= margin_limit
}

fn collect_single_page_edge_candidates(
    page: &[LayoutNode],
    sorted: &[usize],
    bounds: BBox,
    margin_limit: f32,
    is_header: bool,
) -> (Vec<(usize, f32)>, Option<f32>, Option<f32>) {
    let mut edge_candidates = Vec::new();
    let mut body_boundary_y: Option<f32> = None;
    let mut text_body_boundary_y: Option<f32> = None;

    let mut ordered = sorted.to_vec();
    if !is_header {
        ordered.reverse();
    }

    for idx in ordered {
        let node = &page[idx];
        if is_skippable_edge_image(node, bounds, margin_limit, is_header) {
            continue;
        }
        let b = node.bbox();
        let dist_from_edge = if is_header {
            (bounds.top.0 - b.bottom.0).max(0.0)
        } else {
            (b.top.0 - bounds.bottom.0).max(0.0)
        };
        if dist_from_edge <= margin_limit && edge_candidates.len() < SINGLE_PAGE_MAX_BAND_NODES {
            if matches!(
                node,
                LayoutNode::Table(_)
                    | LayoutNode::List(_)
                    | LayoutNode::Image(_)
                    | LayoutNode::Figure(_)
            ) {
                body_boundary_y.get_or_insert(if is_header { b.top.0 } else { b.bottom.0 });
                break;
            }
            edge_candidates.push((idx, dist_from_edge));
        } else {
            let edge_y = if is_header { b.top.0 } else { b.bottom.0 };
            body_boundary_y.get_or_insert(edge_y);
            if single_page_node_info(node).is_some() {
                text_body_boundary_y = Some(edge_y);
                break;
            }
        }
    }
    if text_body_boundary_y.is_none() {
        text_body_boundary_y = body_boundary_y;
    }
    (edge_candidates, body_boundary_y, text_body_boundary_y)
}

fn detect_single_page_edge(
    page: &[LayoutNode],
    sorted: &[usize],
    bounds: BBox,
    page_h: f32,
    stats: &SinglePageStats,
    is_header: bool,
) -> Vec<usize> {
    let margin_limit = page_h * SINGLE_PAGE_MARGIN_RATIO;
    let strict_limit = page_h * SINGLE_PAGE_STRICT_MARGIN_RATIO;
    let extreme_limit = page_h * SINGLE_PAGE_EXTREME_MARGIN_RATIO;
    let (edge_candidates, body_boundary_y, text_body_boundary_y) =
        collect_single_page_edge_candidates(page, sorted, bounds, margin_limit, is_header);
    if edge_candidates.is_empty() {
        return Vec::new();
    }

    let mut selected = select_primary_edge_nodes(
        page,
        &edge_candidates,
        body_boundary_y,
        text_body_boundary_y,
        strict_limit,
        extreme_limit,
        stats,
        is_header,
    );
    if selected.is_empty() && is_header && stats.allow_heuristic() {
        selected = detect_all_caps_institution_header(
            page,
            &edge_candidates,
            body_boundary_y,
            stats.median_fs,
        );
    }
    if !is_header && stats.allow_heuristic() {
        extend_journal_citation_footer_block(page, sorted, bounds, page_h, stats, &mut selected);
    }
    append_same_line_companions(page, &edge_candidates, &mut selected, strict_limit, stats);
    if !is_header {
        selected.retain(|&idx| !continues_numbered_footnote(&page[idx], page));
    }
    selected
}

fn continues_numbered_footnote(node: &LayoutNode, page: &[LayoutNode]) -> bool {
    let Some((fs, _, _)) = single_page_node_info(node) else {
        return false;
    };
    let bbox = node.bbox();
    page.iter().any(|previous| {
        let previous_box = previous.bbox();
        let gap = previous_box.bottom.0 - bbox.top.0;
        if previous_box.top.0 <= bbox.top.0
            || !(-fs * 0.25..=fs * 0.8).contains(&gap)
            || !(previous_box.left.0 - fs * 0.25..=previous_box.left.0 + fs * 3.0)
                .contains(&bbox.left.0)
        {
            return false;
        }
        let Some((previous_fs, text, _)) = single_page_node_info(previous) else {
            return false;
        };
        let text = text.trim();
        (previous_fs - fs).abs() <= fs * 0.1
            && is_numbered_footnote_line(text, text.chars().count())
            && !text.ends_with(['.', '!', '?', '。', '！', '？'])
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EdgeMatchKind {
    Strong,
    Companion,
    None,
}

struct EdgeEvalContext<'a> {
    dist_from_edge: f32,
    gap_to_body: f32,
    gap_to_text: f32,
    next_gap: f32,
    strict_limit: f32,
    extreme_limit: f32,
    stats: &'a SinglePageStats,
    is_header: bool,
    has_strong_anchor: bool,
    prev_selected_bbox: Option<BBox>,
}

#[allow(clippy::too_many_arguments)]
fn select_primary_edge_nodes(
    page: &[LayoutNode],
    edge_candidates: &[(usize, f32)],
    body_boundary_y: Option<f32>,
    text_body_boundary_y: Option<f32>,
    strict_limit: f32,
    extreme_limit: f32,
    stats: &SinglePageStats,
    is_header: bool,
) -> Vec<usize> {
    let mut selected: Vec<usize> = Vec::new();
    let mut has_strong_anchor = false;

    for (pos, &(idx, dist_from_edge)) in edge_candidates.iter().enumerate() {
        let b = page[idx].bbox();
        let gap_to_body = edge_gap(b, body_boundary_y, is_header);
        let gap_to_text = edge_gap(b, text_body_boundary_y, is_header);
        let next_gap =
            next_candidate_gap(page, edge_candidates, pos, b, is_header).unwrap_or(gap_to_body);
        let ctx = EdgeEvalContext {
            dist_from_edge,
            gap_to_body,
            gap_to_text,
            next_gap,
            strict_limit,
            extreme_limit,
            stats,
            is_header,
            has_strong_anchor,
            prev_selected_bbox: selected.last().map(|&i| page[i].bbox()),
        };
        match classify_single_page_edge_node(&page[idx], &ctx) {
            EdgeMatchKind::Strong => {
                selected.push(idx);
                has_strong_anchor = true;
            }
            EdgeMatchKind::Companion => selected.push(idx),
            EdgeMatchKind::None => {}
        }
    }
    selected
}

fn classify_single_page_edge_node(node: &LayoutNode, ctx: &EdgeEvalContext<'_>) -> EdgeMatchKind {
    let Some((fs, raw_text, is_bold)) = single_page_node_info(node) else {
        return EdgeMatchKind::None;
    };
    let median_fs = ctx.stats.median_fs;
    let allow_meta = ctx.stats.allow_heuristic();
    let text = raw_text.trim();
    let char_count = text.chars().count();
    let is_micro_legal = !ctx.is_header
        && fs <= median_fs * 0.78
        && char_count <= 700
        && is_legal_disclaimer_footer(text);
    if text.is_empty() || (!is_micro_legal && char_count > 260) {
        return EdgeMatchKind::None;
    }
    let is_meta = allow_meta
        && is_running_metadata_text(text)
        && !is_numbered_footnote_line(text, char_count)
        && fs <= (median_fs * 1.5).max(14.5)
        && (!is_bare_url_line(text)
            || ctx.has_strong_anchor
            || ctx.gap_to_body >= (median_fs * 1.1).max(10.0));
    let is_journal = allow_meta
        && is_journal_citation_edge_line(text, char_count)
        && !is_numbered_footnote_line(text, char_count)
        && ctx.dist_from_edge <= ctx.strict_limit
        && fs <= (median_fs * 1.25).max(median_fs + 1.5);
    let is_footnote_or_prose = !is_meta
        && !is_journal
        && !is_micro_legal
        && looks_like_footnote_or_prose(text, char_count);
    if is_meta
        || is_journal
        || is_strong_single_page_edge_node(
            text,
            char_count,
            fs,
            is_bold,
            is_micro_legal,
            is_footnote_or_prose,
            ctx,
        )
    {
        return EdgeMatchKind::Strong;
    }
    if is_companion_edge_node(node, fs, char_count, is_footnote_or_prose, ctx) {
        return EdgeMatchKind::Companion;
    }
    EdgeMatchKind::None
}

fn is_companion_edge_node(
    node: &LayoutNode,
    fs: f32,
    char_count: usize,
    is_footnote_or_prose: bool,
    ctx: &EdgeEvalContext<'_>,
) -> bool {
    ctx.has_strong_anchor
        && ctx.stats.allow_heuristic()
        && !is_footnote_or_prose
        && ctx.dist_from_edge <= ctx.strict_limit
        && fs <= ctx.stats.median_fs * 0.92
        && char_count <= 130
        && ctx.prev_selected_bbox.is_some_and(|prev_b| {
            is_companion_vertical_neighbor_bbox(prev_b, node.bbox(), fs, ctx.is_header)
        })
        && ctx.next_gap <= fs * 1.8
}

fn is_strong_single_page_edge_node(
    text: &str,
    char_count: usize,
    fs: f32,
    is_bold: bool,
    is_micro_legal: bool,
    is_footnote_or_prose: bool,
    ctx: &EdgeEvalContext<'_>,
) -> bool {
    let median_fs = ctx.stats.median_fs;
    let allow_heuristic = ctx.stats.allow_heuristic();
    let is_explicit_page_num = is_explicit_page_number(text) && fs <= median_fs * 1.65;
    let is_page_num = is_explicit_page_num
        || (allow_heuristic
            && is_standalone_page_number(text)
            && fs <= median_fs * 1.65
            && (ctx.dist_from_edge <= ctx.strict_limit || ctx.gap_to_body >= median_fs * 1.2));
    let has_roman_prefix = text
        .split_whitespace()
        .next()
        .is_some_and(|tok| tok.len() >= 2 && is_valid_roman_numeral(tok));
    let is_cjk_extreme_numbered =
        ctx.dist_from_edge <= ctx.extreme_limit && is_two_token_cjk_numbered_edge(text);
    let numbered_gap_min = if has_roman_prefix && fs <= median_fs * 0.95 {
        (median_fs * 0.85).max(7.0)
    } else if is_cjk_extreme_numbered {
        (median_fs * 0.90).max(8.0)
    } else {
        (median_fs * 1.35).max(12.0)
    };
    let numbered_fs_max = if is_cjk_extreme_numbered {
        (median_fs * 1.25).max(median_fs + 2.0)
    } else {
        (median_fs * 1.15).max(median_fs + 1.2)
    };
    let is_numbered_running = allow_heuristic
        && !is_footnote_or_prose
        && is_edge_page_numbered_running_line(
            text,
            char_count,
            ctx.dist_from_edge <= ctx.extreme_limit,
        )
        && ctx.dist_from_edge <= ctx.strict_limit
        && fs <= numbered_fs_max
        && ctx.gap_to_body >= numbered_gap_min;
    let is_small_isolated = allow_heuristic
        && !is_footnote_or_prose
        && ctx.dist_from_edge <= ctx.strict_limit
        && fs <= median_fs * 0.90
        && char_count <= 110
        && (ctx.gap_to_body >= (median_fs * 1.2).max(12.0)
            || (ctx.dist_from_edge <= ctx.extreme_limit
                && ctx.gap_to_text >= (median_fs * 2.5).max(28.0)));
    let is_extreme_running = allow_heuristic
        && !is_footnote_or_prose
        && ctx.dist_from_edge <= ctx.extreme_limit
        && !is_bold
        && fs <= median_fs * 1.04
        && char_count <= 90
        && ctx.gap_to_body >= (median_fs * 1.6).max(16.0);
    let is_legend_strip = !ctx.is_header
        && allow_heuristic
        && ctx.dist_from_edge <= ctx.extreme_limit
        && fs <= median_fs * 0.88
        && text.matches('•').count() >= 2;
    is_page_num
        || is_numbered_running
        || (allow_heuristic && is_micro_legal)
        || is_small_isolated
        || is_extreme_running
        || is_legend_strip
        || (ctx.has_strong_anchor && is_decorative_rule_text(text))
}

fn edge_gap(b: BBox, boundary_y: Option<f32>, is_header: bool) -> f32 {
    match boundary_y {
        Some(by) if is_header => (b.bottom.0 - by).max(0.0),
        Some(by) => (by - b.top.0).max(0.0),
        None => 0.0,
    }
}

fn next_candidate_gap(
    page: &[LayoutNode],
    edge_candidates: &[(usize, f32)],
    pos: usize,
    b: BBox,
    is_header: bool,
) -> Option<f32> {
    let &(next_idx, _) = edge_candidates.get(pos + 1)?;
    let nb = page[next_idx].bbox();
    let gap = if is_header {
        (b.bottom.0 - nb.top.0).max(0.0)
    } else {
        (nb.bottom.0 - b.top.0).max(0.0)
    };
    Some(gap)
}

fn is_companion_vertical_neighbor_bbox(prev_b: BBox, b: BBox, fs: f32, is_header: bool) -> bool {
    let same_baseline = (prev_b.center().1.0 - b.center().1.0).abs() <= fs.max(6.0);
    let close_vertically = if is_header {
        (prev_b.bottom.0 - b.top.0).abs() <= fs * 1.5
    } else {
        (b.bottom.0 - prev_b.top.0).abs() <= fs * 1.5
    };
    same_baseline || close_vertically
}

fn extend_journal_citation_footer_block(
    page: &[LayoutNode],
    sorted: &[usize],
    bounds: BBox,
    page_h: f32,
    stats: &SinglePageStats,
    selected: &mut Vec<usize>,
) {
    let limit = page_h * SINGLE_PAGE_JOURNAL_FOOTER_RATIO;
    let band = collect_bottom_journal_band(page, sorted, bounds, limit);
    let Some(anchor_pos) = band.iter().position(|&idx| {
        single_page_node_info(&page[idx]).is_some_and(|(fs, text, _)| {
            let trimmed = text.trim();
            let cc = trimmed.chars().count();
            fs <= stats.median_fs * 0.88
                && !is_numbered_footnote_line(trimmed, cc)
                && is_journal_citation_edge_line(trimmed, cc)
        })
    }) else {
        return;
    };
    for &idx in &band[..=anchor_pos] {
        if !selected.contains(&idx)
            && single_page_node_info(&page[idx]).is_some_and(|(fs, text, _)| {
                let trimmed = text.trim();
                fs <= stats.median_fs * 0.90
                    && !is_numbered_footnote_line(trimmed, trimmed.chars().count())
            })
        {
            selected.push(idx);
        }
    }
    let mut prev_box = page[band[anchor_pos]].bbox();
    for &idx in &band[anchor_pos + 1..] {
        let Some((fs, text, _)) = single_page_node_info(&page[idx]) else {
            break;
        };
        let trimmed = text.trim();
        let cc = trimmed.chars().count();
        if fs > stats.median_fs * 0.88
            || cc > 140
            || is_numbered_footnote_line(trimmed, cc)
            || !is_companion_vertical_neighbor_bbox(prev_box, page[idx].bbox(), fs, false)
        {
            break;
        }
        if !selected.contains(&idx) {
            selected.push(idx);
        }
        prev_box = page[idx].bbox();
    }
}

fn collect_bottom_journal_band(
    page: &[LayoutNode],
    sorted: &[usize],
    bounds: BBox,
    limit: f32,
) -> Vec<usize> {
    let mut band = Vec::new();
    for &idx in sorted.iter().rev() {
        let node = &page[idx];
        if is_skippable_edge_image(node, bounds, limit, false) {
            continue;
        }
        let dist = (node.bbox().top.0 - bounds.bottom.0).max(0.0);
        if dist > limit || band.len() >= SINGLE_PAGE_MAX_BAND_NODES {
            break;
        }
        if matches!(
            node,
            LayoutNode::Table(_)
                | LayoutNode::List(_)
                | LayoutNode::Image(_)
                | LayoutNode::Figure(_)
        ) {
            break;
        }
        band.push(idx);
    }
    band
}

fn detect_all_caps_institution_header(
    page: &[LayoutNode],
    edge_candidates: &[(usize, f32)],
    body_boundary_y: Option<f32>,
    median_fs: f32,
) -> Vec<usize> {
    let mut group = Vec::new();
    for &(idx, _) in edge_candidates {
        let Some((fs, raw_text, _)) = single_page_node_info(&page[idx]) else {
            continue;
        };
        let text = raw_text.trim();
        let chars = text.chars().count();
        if fs > median_fs * 0.88
            || !(4..=72).contains(&chars)
            || !looks_mostly_uppercase_header(text)
        {
            break;
        }
        group.push(idx);
    }
    if group.len() < 2 {
        return Vec::new();
    }
    let last_b = page[*group.last().unwrap()].bbox();
    if edge_gap(last_b, body_boundary_y, true) >= (median_fs * 2.4).max(28.0) {
        group
    } else {
        Vec::new()
    }
}

fn looks_mostly_uppercase_header(text: &str) -> bool {
    let mut upper = 0usize;
    let mut alpha = 0usize;
    for ch in text.chars() {
        if ch.is_alphabetic() {
            alpha += 1;
            if ch.is_uppercase() {
                upper += 1;
            }
        }
    }
    alpha >= 4 && upper * 5 >= alpha * 4
}

fn append_same_line_companions(
    page: &[LayoutNode],
    edge_candidates: &[(usize, f32)],
    selected: &mut Vec<usize>,
    strict_limit: f32,
    stats: &SinglePageStats,
) {
    if selected.is_empty() {
        return;
    }
    let median_fs = stats.median_fs;
    let mut extras = Vec::new();
    for &(idx, dist) in edge_candidates {
        if selected.contains(&idx) || dist > strict_limit {
            continue;
        }
        let Some((fs, raw_text, _)) = single_page_node_info(&page[idx]) else {
            continue;
        };
        let text = raw_text.trim();
        let char_count = text.chars().count();
        if fs > (median_fs * 1.15).max(median_fs + 1.2)
            || char_count > 140
            || (!is_running_metadata_text(text)
                && !is_decorative_rule_text(text)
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

fn looks_like_footnote_or_prose(text: &str, char_count: usize) -> bool {
    if is_numbered_footnote_line(text, char_count) {
        return true;
    }
    if char_count >= 90 && (text.ends_with('.') || text.ends_with('。')) {
        return true;
    }
    if char_count >= 65 && has_multi_sentence_period(text) {
        return true;
    }
    false
}

fn has_multi_sentence_period(text: &str) -> bool {
    let bytes = text.as_bytes();
    for i in 0..bytes.len().saturating_sub(2) {
        if bytes[i] == b'.' && bytes[i + 1] == b' ' && bytes[i + 2].is_ascii_uppercase() {
            let mut back = i;
            let mut lower_run = 0usize;
            while back > 0 && bytes[back - 1].is_ascii_lowercase() {
                back -= 1;
                lower_run += 1;
            }
            if lower_run >= 4 {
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
    let num: u32 = text[..i].parse().unwrap_or(999);
    let has_dot = bytes[i] == b'.';
    if has_dot {
        i += 1;
    }
    if i >= bytes.len() || bytes[i] != b' ' {
        return false;
    }
    if !has_dot && num >= 100 && !text.ends_with('.') {
        return false;
    }
    let rest = text[i..].trim_start();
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

fn is_valid_roman_numeral(token: &str) -> bool {
    if token.is_empty() || token.len() > 7 {
        return false;
    }
    let all_lower = token.bytes().all(|b| b.is_ascii_lowercase());
    let all_upper = token.bytes().all(|b| b.is_ascii_uppercase());
    if !all_lower && !all_upper {
        return false;
    }
    let lower = token.to_ascii_lowercase();
    if lower.len() == 1 && !all_lower {
        return false;
    }
    let mut rem = lower.as_str();
    for (pat, limit) in [
        ("c", 3),
        ("xc", 1),
        ("l", 1),
        ("xl", 1),
        ("x", 3),
        ("ix", 1),
        ("v", 1),
        ("iv", 1),
        ("i", 3),
    ] {
        let mut count = 0;
        while count < limit {
            if let Some(rest) = rem.strip_prefix(pat) {
                rem = rest;
                count += 1;
            } else {
                break;
            }
        }
    }
    rem.is_empty()
}

fn is_standalone_page_number(text: &str) -> bool {
    let trimmed = text.trim().trim_matches(|c: char| {
        matches!(
            c,
            '-' | '–' | '—' | '|' | '·' | '•' | '♦' | '[' | ']' | '(' | ')' | ' ' | '\t'
        )
    });
    if trimmed.is_empty() || trimmed.chars().count() > 28 {
        return false;
    }
    if trimmed.chars().all(|c| c.is_ascii_digit()) && trimmed.len() <= 5 {
        return true;
    }
    if trimmed.len() >= 2 && is_valid_roman_numeral(trimmed) {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    for prefix in ["page ", "página ", "pagina ", "seite ", "p. ", "p.", "pp. "] {
        if let Some(rest) = lower.strip_prefix(prefix) {
            let rest = rest.trim();
            if rest.chars().next().is_some_and(|c| c.is_ascii_digit()) {
                return true;
            }
        }
    }
    if trimmed.starts_with('第')
        && trimmed.ends_with('页')
        && trimmed.chars().any(|c| c.is_ascii_digit())
    {
        return true;
    }
    let bytes = trimmed.as_bytes();
    if bytes.len() <= 6
        && bytes.len() >= 2
        && bytes[0].is_ascii_alphabetic()
        && bytes[1..].iter().all(u8::is_ascii_digit)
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

fn is_bare_url_line(text: &str) -> bool {
    let lower = text.trim().to_ascii_lowercase();
    (lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("www."))
        && !lower.contains(' ')
}

fn is_explicit_page_number(text: &str) -> bool {
    let trimmed = text.trim();
    let lower = trimmed.to_ascii_lowercase();
    if ["page ", "página ", "pagina ", "seite "]
        .iter()
        .any(|p| lower.starts_with(p))
        && trimmed.chars().any(|c| c.is_ascii_digit())
    {
        return true;
    }
    if trimmed.starts_with('第')
        && trimmed.ends_with('页')
        && trimmed.chars().any(|c| c.is_ascii_digit())
    {
        return true;
    }
    if let Some((a, b)) = trimmed.split_once('/') {
        let (a, b) = (a.trim(), b.trim());
        return !a.is_empty()
            && !b.is_empty()
            && a.len() <= 3
            && b.len() <= 3
            && a.chars().all(|c| c.is_ascii_digit())
            && b.chars().all(|c| c.is_ascii_digit());
    }
    false
}

fn is_two_token_cjk_numbered_edge(text: &str) -> bool {
    let mut parts = text.split_whitespace();
    let (Some(first), Some(second), None) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    let first_cjk = first
        .chars()
        .filter(|&c| ('\u{4E00}'..='\u{9FFF}').contains(&c))
        .count();
    first_cjk >= 4 && is_short_page_int(second)
}

fn is_two_token_cjk_range_folio(text: &str) -> bool {
    let mut parts = text.split_whitespace();
    let (Some(a), Some(b), None) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    let is_cjk_range = |tok: &str| {
        let cjk = tok
            .chars()
            .filter(|&c| ('\u{4E00}'..='\u{9FFF}').contains(&c))
            .count();
        cjk >= 2
            && tok
                .chars()
                .any(|c| matches!(c, '—' | '–' | '-' | '~' | '～'))
    };
    (is_short_page_int(a) && is_cjk_range(b)) || (is_cjk_range(a) && is_short_page_int(b))
}

fn is_edge_page_numbered_running_line(text: &str, char_count: usize, is_extreme: bool) -> bool {
    if !(5..=130).contains(&char_count) || text.ends_with(['.', '?', '!', ',', ';', ':', '。']) {
        return false;
    }
    if is_two_token_cjk_range_folio(text) {
        return true;
    }
    if char_count < 8 {
        return false;
    }
    if is_extreme && is_two_token_cjk_numbered_edge(text) {
        return true;
    }
    let tokens: Vec<&str> = text.split_whitespace().collect();
    if tokens.len() < 3 {
        return false;
    }
    let first = tokens[0];
    if first.len() >= 2 && is_valid_roman_numeral(first) {
        return true;
    }
    if (is_extreme || has_four_digit_year(text))
        && is_short_page_int(first)
        && !text[first.len()..].trim_start().starts_with('.')
    {
        return true;
    }
    let last = tokens[tokens.len() - 1];
    let prev_lower = tokens[tokens.len() - 2].to_ascii_lowercase();
    let prose_before_num = matches!(
        prev_lower.as_str(),
        "of" | "in"
            | "to"
            | "for"
            | "at"
            | "by"
            | "on"
            | "and"
            | "or"
            | "the"
            | "a"
            | "an"
            | "table"
            | "figure"
            | "fig."
            | "section"
            | "chapter"
            | "part"
            | "step"
            | "no."
    );
    if is_short_page_int(last)
        && !prose_before_num
        && (text.contains('|') || has_four_digit_year(text) || (is_extreme && tokens.len() <= 14))
    {
        return true;
    }
    false
}

fn is_short_page_int(token: &str) -> bool {
    if token.is_empty() || token.len() > 4 || !token.chars().all(|c| c.is_ascii_digit()) {
        return false;
    }
    let val: u32 = token.parse().unwrap_or(0);
    val >= 1 && !(1900..=2099).contains(&val)
}

fn has_four_digit_year(text: &str) -> bool {
    let bytes = text.as_bytes();
    for w in bytes.windows(4) {
        if w.iter().all(u8::is_ascii_digit)
            && let Ok(s) = std::str::from_utf8(w)
            && let Ok(y) = s.parse::<u32>()
            && (1900..=2099).contains(&y)
        {
            return true;
        }
    }
    false
}

fn is_journal_citation_edge_line(text: &str, char_count: usize) -> bool {
    if !(12..=160).contains(&char_count) {
        return false;
    }
    let lower = text.to_ascii_lowercase();
    if lower.contains("xxx (xxxx)") || lower.contains("xxx–xxx") || lower.contains("xxx-xxx") {
        return true;
    }
    if !has_four_digit_year(text) {
        return false;
    }
    const JOURNAL_CUES: &[&str] = &[
        "vol.",
        "v. ",
        "nº",
        "no.",
        "n. ",
        "pp.",
        "páginas",
        "septiembre-octubre",
    ];
    if JOURNAL_CUES.iter().any(|cue| lower.contains(cue)) {
        return true;
    }
    has_page_range_token(text)
        && [
            "january ",
            "february ",
            "march ",
            "april ",
            "may ",
            "june ",
            "july ",
            "august ",
            "september ",
            "october ",
            "november ",
            "december ",
        ]
        .iter()
        .any(|m| lower.contains(m))
}

fn has_page_range_token(text: &str) -> bool {
    text.split_whitespace().any(|tok| {
        let clean = tok.trim_matches(|c: char| matches!(c, ',' | ';' | '(' | ')' | '.'));
        clean
            .split_once('-')
            .or_else(|| clean.split_once('–'))
            .is_some_and(|(a, b)| {
                !a.is_empty()
                    && !b.is_empty()
                    && a.len() <= 4
                    && b.len() <= 4
                    && a.chars().all(|c| c.is_ascii_digit())
                    && b.chars().all(|c| c.is_ascii_digit())
            })
    })
}

fn looks_like_patent_number(text: &str) -> bool {
    let parts: Vec<&str> = text.split_whitespace().collect();
    if parts.len() != 3 {
        return false;
    }
    let prefix_ok = matches!(parts[0], "US" | "EP" | "WO" | "CN" | "JP" | "DE");
    let digits = parts[1].chars().filter(char::is_ascii_digit).count();
    let num_ok = digits >= 5
        && parts[1]
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, ',' | '/' | '-'));
    let kind_ok = parts[2].len() == 2
        && parts[2].as_bytes()[0].is_ascii_uppercase()
        && parts[2].as_bytes()[1].is_ascii_digit();
    prefix_ok && num_ok && kind_ok
}

fn is_legal_disclaimer_footer(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("equal opportunity")
        || lower.contains("affirmative action")
        || lower.contains("regardless of race")
        || lower.contains("cooperative extension")
        || lower.contains("produced by communications")
}

fn is_decorative_rule_text(text: &str) -> bool {
    text.len() >= 10
        && text
            .chars()
            .all(|c| matches!(c, '_' | '-' | '─' | '—' | '='))
}

fn append_multipage_explicit_margin_nodes(
    page: &[LayoutNode],
    sorted_indices: &[usize],
    bounds: BBox,
    doc_body_fs: Option<f32>,
    header_indices: &mut Vec<usize>,
    footer_indices: &mut Vec<usize>,
) {
    let page_h = bounds.height().0;
    if page_h < 200.0 {
        return;
    }
    let body_fs = doc_body_fs.unwrap_or(11.0);
    let top_cut = bounds.top.0 - page_h * SINGLE_PAGE_MARGIN_RATIO;
    let bot_cut = bounds.bottom.0 + page_h * SINGLE_PAGE_MARGIN_RATIO;
    for &idx in sorted_indices {
        let Some((fs, text, _, single_line)) = extract_hf_text_info(&page[idx]) else {
            continue;
        };
        if !single_line {
            continue;
        }
        let trimmed = text.trim();
        let char_count = trimmed.chars().count();
        if !(5..=160).contains(&char_count) {
            continue;
        }
        let bbox = page[idx].bbox();
        let in_top = bbox.bottom.0 >= top_cut;
        let in_bot = bbox.top.0 <= bot_cut;
        if !in_top && !in_bot {
            continue;
        }
        let is_cjk_dict_folio = in_top && is_two_token_cjk_range_folio(trimmed);
        let is_year_folio_head = in_top
            && fs <= body_fs * 1.05
            && is_edge_page_numbered_running_line(trimmed, char_count, false);
        let is_meta_footer = in_bot && fs <= body_fs * 0.96 && is_running_metadata_text(trimmed);
        if is_cjk_dict_folio || is_year_folio_head {
            header_indices.push(idx);
        } else if is_meta_footer {
            footer_indices.push(idx);
        }
    }
}

fn is_running_metadata_text(text: &str) -> bool {
    if looks_like_patent_number(text) {
        return true;
    }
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
        "issn",
        "isbn",
        "certificado de publicaci",
        "custodiado por",
        "order #",
        "order date:",
        "confidential",
        "article in press",
        "fecha de revisión",
        "fecha de revision",
        "journal homepage:",
        "open access article",
        "open access ·",
        "creativecommons.org",
        "cc by ",
        "cc-by",
        "re-set from ",
        "published by elsevier",
        "18 usc ",
        "equal opportunity",
    ];
    PATTERNS.iter().any(|pat| lower.contains(pat))
}
