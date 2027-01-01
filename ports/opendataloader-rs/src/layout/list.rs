use super::PageSlotMap;
use super::list_labels::{
    ListItemTextInfo, TextListInterval, get_children_list_intervals, get_list_items_intervals,
    is_double_literal, is_two_list_items_of_one_list,
};
use super::paragraph::{self, PageLines};
use super::text_utils::{
    are_close, are_close_eps, char_slice_from, get_alignment, is_labeled_line,
    merge_leading_probability_lines, starts_with_bullet,
};
use crate::model::{
    BBox, Bounded, LayoutNode, ListBlock, ListItem, NodeId, NumberingStyle, PageIndex, Paragraph,
    SelectedPageSlot, TextAlignment, TextLine, is_pdf_whitespace,
};
use std::collections::HashMap;

const LIST_ITEM_PROBABILITY: f32 = 0.7;
const FONT_TOLERANCE: f32 = 0.1;
const LIST_ITEM_BASELINE_DIFFERENCE: f32 = 1.2;
const LIST_ITEM_X_INTERVAL_RATIO: f32 = 0.3;
const MAX_LIST_INTERVAL_LOOKBACK: usize = 500;

#[derive(Clone, Copy, Debug)]
struct OwnerMeta {
    list_id: NodeId,
    numbering_style: NumberingStyle,
    left_x: f32,
}

#[derive(Clone, Copy, Debug)]
struct PageTextLine {
    bbox: BBox,
    baseline: f32,
    font_size: f32,
    min_word_weight: f32,
    max_word_weight: f32,
    has_word: bool,
    content_index: usize,
}

impl PageTextLine {
    fn from_line(line: &TextLine, content_index: usize) -> Option<Self> {
        if line.is_hidden || line.is_empty() {
            return None;
        }
        let mut min_w = f32::INFINITY;
        let mut max_w = f32::NEG_INFINITY;
        let mut has_word = false;
        for span in &line.spans {
            if !span.is_whitespace_only()
                && !span.is_empty()
                && span.text.chars().any(char::is_alphanumeric)
            {
                min_w = min_w.min(span.font_weight);
                max_w = max_w.max(span.font_weight);
                has_word = true;
            }
        }
        Some(Self {
            bbox: line.bbox,
            baseline: line.baseline.0,
            font_size: line.font_size.0,
            min_word_weight: min_w,
            max_word_weight: max_w,
            has_word,
            content_index,
        })
    }

    fn is_larger_or_heavier_than(&self, other: &Self) -> bool {
        if self.font_size > other.font_size
            && !are_close_eps(self.font_size, other.font_size, FONT_TOLERANCE)
        {
            return true;
        }
        self.has_word
            && other.has_word
            && self.min_word_weight > other.max_word_weight
            && !are_close_eps(self.min_word_weight, other.max_word_weight, FONT_TOLERANCE)
    }

    fn continues_from(&self, above: &Self) -> bool {
        let diff = above.baseline - self.baseline;
        if (above.font_size - self.font_size).abs() > 3.97 || self.font_size <= 0.0 {
            return false;
        }
        let ratio = diff / self.font_size;
        super::text_utils::uniform_probability([0.7, 2.2], ratio, 1.0) >= LIST_ITEM_PROBABILITY
    }
}

struct PageText {
    lines: Vec<PageTextLine>,
}

impl PageText {
    fn from_nodes(nodes: &[LayoutNode]) -> Self {
        let mut lines = Vec::new();
        for (idx, node) in nodes.iter().enumerate() {
            collect_page_text_node(node, idx, &mut lines);
        }
        lines.sort_by(|a, b| b.baseline.total_cmp(&a.baseline));
        Self { lines }
    }

    fn from_slots(slots: &[Option<LayoutNode>]) -> Self {
        let mut lines = Vec::new();
        for (idx, slot) in slots.iter().enumerate() {
            if let Some(node) = slot {
                collect_page_text_node(node, idx, &mut lines);
            }
        }
        lines.sort_by(|a, b| b.baseline.total_cmp(&a.baseline));
        Self { lines }
    }

    fn first_line_below(&self, baseline: f32) -> usize {
        let mut low = 0;
        let mut high = self.lines.len();
        while low < high {
            let mid = (low + high) / 2;
            if self.lines[mid].baseline < baseline {
                high = mid;
            } else {
                low = mid + 1;
            }
        }
        low
    }
}

fn collect_page_text_node(node: &LayoutNode, idx: usize, out: &mut Vec<PageTextLine>) {
    match node {
        LayoutNode::TextLine(line) => {
            if let Some(entry) = PageTextLine::from_line(line, idx) {
                out.push(entry);
            }
        }
        LayoutNode::Paragraph(para) if !para.is_code_block => {
            for line in &para.lines {
                if let Some(entry) = PageTextLine::from_line(line, idx) {
                    out.push(entry);
                }
            }
        }
        LayoutNode::Heading(heading) => {
            for line in &heading.paragraph.lines {
                if let Some(entry) = PageTextLine::from_line(line, idx) {
                    out.push(entry);
                }
            }
        }
        LayoutNode::List(list) => {
            for item in &list.items {
                for line in &item.lines {
                    if let Some(entry) = PageTextLine::from_line(line, idx) {
                        out.push(entry);
                    }
                }
                for child in &item.contents {
                    collect_page_text_node(child, idx, out);
                }
            }
        }
        _ => {}
    }
}

pub fn process_lists(pages: &mut [Vec<LayoutNode>], is_table_cell: bool) {
    let slot_map = PageSlotMap::from_pages(pages);
    process_lists_with_slots(pages, &slot_map, is_table_cell);
}

pub fn process_lists_with_slots(
    pages: &mut [Vec<LayoutNode>],
    slot_map: &PageSlotMap,
    is_table_cell: bool,
) {
    let mut next_temp_id = 1usize;
    let raw_intervals = get_text_label_list_intervals(pages, slot_map, is_table_cell);
    let intervals: Vec<TextListInterval> = raw_intervals
        .into_iter()
        .filter(|interval| {
            is_correct_list(interval)
                && !is_chinese_section_heading_sequence(interval, pages, slot_map, is_table_cell)
        })
        .collect();
    let pages_lines: Vec<Option<PageLines>> = pages
        .iter()
        .map(|page| (!is_table_cell && !intervals.is_empty()).then(|| PageLines::from_nodes(page)))
        .collect();
    mark_list_lines(pages, &intervals, slot_map, is_table_cell);

    let mut page_slots: Vec<Vec<Option<LayoutNode>>> = pages
        .iter_mut()
        .map(|page| std::mem::take(page).into_iter().map(Some).collect())
        .collect();
    let mut pages_owners: Vec<Vec<Option<OwnerMeta>>> = page_slots
        .iter()
        .map(|slots| vec![None; slots.len()])
        .collect();

    {
        let mut ctx = ListBuildCtx {
            is_table_cell,
            slot_map,
            page_slots: &mut page_slots,
            pages_lines: &pages_lines,
            pages_owners: &mut pages_owners,
            next_temp_id: &mut next_temp_id,
        };
        for mut interval in intervals {
            interval.set_common_suffix_length();
            build_lists_for_interval(&interval, &mut ctx);
        }
    }

    process_line_art_bullet_lists(&mut page_slots, &pages_lines, &mut next_temp_id);

    for (page, slots) in pages.iter_mut().zip(page_slots) {
        *page = slots.into_iter().flatten().collect();
    }
}

fn mark_list_lines(
    pages: &mut [Vec<LayoutNode>],
    intervals: &[TextListInterval],
    slot_map: &PageSlotMap,
    is_table_cell: bool,
) {
    for interval in intervals {
        for info in &interval.items {
            let Some(slot) = resolve_slot(slot_map, info.page, is_table_cell) else {
                continue;
            };
            if let Some(LayoutNode::TextLine(line)) = pages
                .get_mut(slot.index())
                .and_then(|p| p.get_mut(info.index))
            {
                line.is_list_line = true;
            }
        }
    }
}

fn resolve_slot(
    slot_map: &PageSlotMap,
    page: PageIndex,
    is_table_cell: bool,
) -> Option<SelectedPageSlot> {
    if is_table_cell {
        (!slot_map.is_empty()).then_some(SelectedPageSlot::new(0))
    } else {
        slot_map.slot_of(page)
    }
}

struct ListBuildCtx<'a> {
    is_table_cell: bool,
    slot_map: &'a PageSlotMap,
    page_slots: &'a mut [Vec<Option<LayoutNode>>],
    pages_lines: &'a [Option<PageLines>],
    pages_owners: &'a mut [Vec<Option<OwnerMeta>>],
    next_temp_id: &'a mut usize,
}

impl ListBuildCtx<'_> {
    fn slot_of(&self, page: PageIndex) -> Option<SelectedPageSlot> {
        resolve_slot(self.slot_map, page, self.is_table_cell)
    }

    fn emit_part(
        &mut self,
        interval: &TextListInterval,
        range: (usize, usize),
        slot: SelectedPageSlot,
        last_item_end: Option<usize>,
        prev_link: Option<(SelectedPageSlot, usize, NodeId)>,
    ) -> Option<(SelectedPageSlot, usize, NodeId)> {
        let page_idx = slot.index();
        let list_id = NodeId(*self.next_temp_id);
        *self.next_temp_id += 1;
        let page_lines = self.pages_lines.get(page_idx).and_then(Option::as_ref);
        let (slot_idx, mut list) = calculate_list(
            interval,
            range.0,
            range.1,
            &mut self.page_slots[page_idx],
            page_lines,
            Some(&mut self.pages_owners[page_idx]),
            last_item_end,
            list_id,
        )?;
        for item in &mut list.items {
            item.contents =
                process_list_item_content(std::mem::take(&mut item.contents), page_lines);
        }
        if let Some((prev_page_slot, prev_slot, prev_id)) = prev_link {
            list.previous_list_id = Some(prev_id);
            if let Some(Some(LayoutNode::List(prev_list))) = self
                .page_slots
                .get_mut(prev_page_slot.index())
                .and_then(|s| s.get_mut(prev_slot))
            {
                prev_list.next_list_id = Some(list_id);
            }
        }
        self.page_slots[page_idx][slot_idx] = Some(LayoutNode::List(list));
        Some((slot, slot_idx, list_id))
    }
}

fn build_lists_for_interval(interval: &TextListInterval, ctx: &mut ListBuildCtx<'_>) {
    let Some(first) = interval.items.first() else {
        return;
    };
    let mut current_page = first.page;
    let mut start = 0usize;
    let mut prev_link: Option<(SelectedPageSlot, usize, NodeId)> = None;

    for i in 0..interval.items.len() {
        let Some(slot) = ctx.slot_of(current_page) else {
            current_page = interval.items[i].page;
            start = i;
            prev_link = None;
            continue;
        };
        if interval.items[i].page != current_page {
            if start < i {
                prev_link = ctx.emit_part(interval, (start, i - 1), slot, None, prev_link);
            }
            if interval.items[i].page.zero_based() != current_page.zero_based() + 1 {
                prev_link = None;
            }
            current_page = interval.items[i].page;
            start = i;
        } else if start < i {
            let owner_idx = find_other_list_owner(
                interval,
                i,
                &ctx.page_slots[slot.index()],
                &ctx.pages_owners[slot.index()],
            );
            if let Some(other_idx) = owner_idx {
                let _ = ctx.emit_part(interval, (start, i - 1), slot, Some(other_idx), prev_link);
                prev_link = None;
                start = i + 1;
            }
        }
    }
    if start < interval.items.len()
        && let Some(slot) = ctx.slot_of(current_page)
    {
        let _ = ctx.emit_part(
            interval,
            (start, interval.items.len() - 1),
            slot,
            None,
            prev_link,
        );
    }
}

fn process_list_item_content(
    contents: Vec<LayoutNode>,
    page_lines: Option<&PageLines>,
) -> Vec<LayoutNode> {
    let nodes = paragraph::process_with_page_lines(contents, page_lines);
    let nodes = process_lists_from_text_nodes(nodes);
    let mut wrapped = vec![nodes];
    check_neighbor_lists(&mut wrapped);
    wrapped.pop().unwrap_or_default()
}

fn get_text_label_list_intervals(
    pages: &[Vec<LayoutNode>],
    slot_map: &PageSlotMap,
    is_table_cell: bool,
) -> Vec<TextListInterval> {
    let mut intervals: Vec<TextListInterval> = Vec::new();
    let mut timeline: Vec<usize> = Vec::new();
    for page in pages {
        for (i, node) in page.iter().enumerate() {
            let LayoutNode::TextLine(line) = node else {
                continue;
            };
            let value = line.text();
            if value.is_empty()
                || line.is_hidden
                || super::caption::is_table_caption_text(&value)
                || is_hyphen_continuation_line(page, line, &value)
            {
                continue;
            }
            let info = create_list_item_text_info(i, line, value);
            match_list_item(&mut intervals, &mut timeline, info);
        }
    }
    let mut result = Vec::new();
    let mut page_texts: HashMap<SelectedPageSlot, PageText> = HashMap::new();
    for interval in intervals {
        if interval.items.len() <= 1 {
            continue;
        }
        let parts =
            split_at_breaks_in_pages(&interval, pages, slot_map, is_table_cell, &mut page_texts);
        for part in parts {
            if part.items.len() > 1 {
                result.push(part);
            }
        }
    }
    result.reverse();
    result
}

fn is_hyphen_continuation_line(page: &[LayoutNode], line: &TextLine, text: &str) -> bool {
    if !is_hyphen_continuation_start(text) {
        return false;
    }
    let Some(above) = nearest_overlapping_line_above(page, line) else {
        return false;
    };
    merge_leading_probability_lines(above, line) >= LIST_ITEM_PROBABILITY
        && ends_with_hyphen_break(above)
}

fn is_hyphen_continuation_line_in_slots(
    slots: &[Option<LayoutNode>],
    line: &TextLine,
    text: &str,
) -> bool {
    if !is_hyphen_continuation_start(text) {
        return false;
    }
    let mut nearest: Option<&TextLine> = None;
    for node in slots.iter().flatten() {
        let LayoutNode::TextLine(cand) = node else {
            continue;
        };
        if cand.is_hidden
            || cand.is_empty()
            || cand.baseline.0 <= line.baseline.0
            || !cand.bbox.are_horizontally_overlapping(line.bbox)
        {
            continue;
        }
        if nearest.is_none_or(|prev| cand.baseline.0 < prev.baseline.0) {
            nearest = Some(cand);
        }
    }
    let Some(above) = nearest else {
        return false;
    };
    merge_leading_probability_lines(above, line) >= LIST_ITEM_PROBABILITY
        && ends_with_hyphen_break(above)
}

fn is_hyphen_continuation_start(text: &str) -> bool {
    let mut chars = text.trim_start_matches(is_pdf_whitespace).chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_ascii_lowercase() {
        return false;
    }
    chars.next().is_some_and(|ch| {
        ch.is_ascii_alphabetic() || matches!(ch, ',' | ';' | ':' | '\'' | '’' | '-')
    })
}

fn nearest_overlapping_line_above<'a>(
    page: &'a [LayoutNode],
    line: &TextLine,
) -> Option<&'a TextLine> {
    let mut nearest: Option<&TextLine> = None;
    for node in page {
        let LayoutNode::TextLine(cand) = node else {
            continue;
        };
        if cand.is_hidden
            || cand.is_empty()
            || cand.baseline.0 <= line.baseline.0
            || !cand.bbox.are_horizontally_overlapping(line.bbox)
        {
            continue;
        }
        if nearest.is_none_or(|prev| cand.baseline.0 < prev.baseline.0) {
            nearest = Some(cand);
        }
    }
    nearest
}

fn ends_with_hyphen_break(line: &TextLine) -> bool {
    if line.ends_with_pdf_hyphen() {
        return true;
    }
    let text = line.text();
    let trimmed = text.trim_end_matches(is_pdf_whitespace);
    if trimmed.ends_with('\u{00AD}') {
        return true;
    }
    trimmed
        .strip_suffix('-')
        .and_then(|stem| stem.chars().next_back())
        .is_some_and(|ch| ch.is_ascii_alphabetic())
}

fn match_list_item(
    intervals: &mut Vec<TextListInterval>,
    timeline: &mut Vec<usize>,
    info: ListItemTextInfo,
) {
    let max_x_gap = max_x_gap(info.line.font_size.0);
    let mut is_single = true;
    let mut should_have_same_left = false;
    let mut should_have_same_left_diff = false;
    let mut is_unordered = true;
    let mut prev_left_diff: Option<f32> = None;
    let min_idx = timeline.len().saturating_sub(MAX_LIST_INTERVAL_LOOKBACK);
    for idx in (min_idx..timeline.len()).rev() {
        let interval_id = timeline[idx];
        let prev = intervals[interval_id].last_item().unwrap();
        if info.page.zero_based() > prev.page.zero_based().saturating_add(1) {
            continue;
        }
        if info.page == prev.page && info.line.bbox.top.0 > prev.line.bbox.top.0 {
            break;
        }
        let left_diff = info.line.bbox.left.0 - prev.line.bbox.left.0;
        let same_left = are_close_eps(left_diff, 0.0, max_x_gap);
        if are_close_eps(left_diff, 0.0, 4.0 * max_x_gap)
            && is_two_list_items_of_one_list(
                &mut intervals[interval_id],
                &info,
                !same_left,
                is_unordered,
            )
        {
            timeline.push(interval_id);
            is_single = false;
            break;
        }
        if should_have_same_left_diff && prev_left_diff.is_some_and(|d| !are_close(d, left_diff)) {
            break;
        }
        if left_diff > max_x_gap {
            is_unordered = false;
            should_have_same_left_diff = true;
        }
        prev_left_diff = Some(left_diff);
        if same_left {
            should_have_same_left = true;
        } else if should_have_same_left {
            is_unordered = false;
        }
        let interval_ref = &intervals[interval_id];
        if interval_ref.items.len() > 1 && same_left && !interval_ref.numbering_style.is_unordered()
        {
            is_unordered = false;
        }
    }
    if is_single {
        let id = intervals.len();
        intervals.push(TextListInterval::single(info));
        timeline.push(id);
    }
}

fn create_list_item_text_info(index: usize, line: &TextLine, value: String) -> ListItemTextInfo {
    if let Some(stripped_chars) = korean_attachment_prefix_chars(&value) {
        let mut adjusted = line.clone();
        if let Some(new_left) = line.symbol_start_x(stripped_chars) {
            adjusted.bbox.left.0 = new_left;
        }
        let rest = char_slice_from(&value, stripped_chars).to_string();
        return ListItemTextInfo::new(index, adjusted, rest, true);
    }
    ListItemTextInfo::new(index, line.clone(), value, true)
}

fn korean_attachment_prefix_chars(value: &str) -> Option<usize> {
    let mut chars = value.chars();
    if chars.next()? != '붙' {
        return None;
    }
    let mut count = 1usize;
    let mut rest = chars.as_str();
    while let Some(c) = rest.chars().next() {
        if is_pdf_whitespace(c) {
            count += 1;
            rest = &rest[c.len_utf8()..];
        } else {
            break;
        }
    }
    if rest.chars().next()? != '임' {
        return None;
    }
    count += 1;
    rest = &rest['임'.len_utf8()..];
    while let Some(c) = rest.chars().next() {
        if is_pdf_whitespace(c) {
            count += 1;
            rest = &rest[c.len_utf8()..];
        } else {
            break;
        }
    }
    (!rest.is_empty()).then_some(count)
}

fn split_at_breaks_in_pages(
    interval: &TextListInterval,
    pages: &[Vec<LayoutNode>],
    slot_map: &PageSlotMap,
    is_table_cell: bool,
    cache: &mut HashMap<SelectedPageSlot, PageText>,
) -> Vec<TextListInterval> {
    let bullets = interval.numbering_style.is_unordered();
    let infos = &interval.items;
    let mut parts = Vec::new();
    let mut start = 0usize;
    for i in 1..infos.len() {
        let above = &infos[i - 1];
        let below = &infos[i];
        if above.page != below.page {
            continue;
        }
        let Some(slot) = resolve_slot(slot_map, below.page, is_table_cell) else {
            continue;
        };
        let page_nodes = &pages[slot.index()];
        let text = cache
            .entry(slot)
            .or_insert_with(|| PageText::from_nodes(page_nodes));
        let separated_by_table = !is_table_cell
            && page_nodes.iter().any(|node| match node {
                LayoutNode::Table(table) if !table.is_text_block() => {
                    let cy = table.bbox.center().1.0;
                    cy < above.line.bbox.bottom.0 && cy > below.line.bbox.top.0
                }
                _ => false,
            });
        if separated_by_table || is_break_between_pair(text, bullets, above, below) {
            parts.push(TextListInterval::new(
                infos[start..i].to_vec(),
                interval.numbering_style,
            ));
            start = i;
        }
    }
    if start == 0 {
        return vec![interval.clone()];
    }
    parts.push(TextListInterval::new(
        infos[start..].to_vec(),
        interval.numbering_style,
    ));
    parts
}

fn split_at_breaks_on_page(
    interval: &TextListInterval,
    page_text: &PageText,
) -> Vec<TextListInterval> {
    let bullets = interval.numbering_style.is_unordered();
    let infos = &interval.items;
    let mut parts = Vec::new();
    let mut start = 0usize;
    for i in 1..infos.len() {
        let above = &infos[i - 1];
        let below = &infos[i];
        if above.page == below.page && is_break_between_pair(page_text, bullets, above, below) {
            parts.push(TextListInterval::new(
                infos[start..i].to_vec(),
                interval.numbering_style,
            ));
            start = i;
        }
    }
    if start == 0 {
        return vec![interval.clone()];
    }
    parts.push(TextListInterval::new(
        infos[start..].to_vec(),
        interval.numbering_style,
    ));
    parts
}

fn is_break_between_pair(
    text: &PageText,
    bullets: bool,
    above: &ListItemTextInfo,
    below: &ListItemTextInfo,
) -> bool {
    if bullets {
        has_title_between(&text.lines, &above.line, &below.line)
    } else {
        has_text_outside_the_items_between(text, &above.line, above.index, &below.line, below.index)
    }
}

fn has_text_outside_the_items_between(
    text: &PageText,
    item_line: &TextLine,
    item_index: usize,
    next_item_line: &TextLine,
    next_item_index: usize,
) -> bool {
    let gap = max_x_gap(item_line.font_size.0);
    let mut idx = text.first_line_below(item_line.baseline.0);
    while idx < text.lines.len() && text.lines[idx].baseline > next_item_line.baseline.0 {
        let line = text.lines[idx];
        idx += 1;
        if line.bbox.left.0 >= item_line.bbox.right.0
            || line.bbox.right.0 <= item_line.bbox.left.0
            || line.bbox.left.0 >= item_line.bbox.left.0 + gap
        {
            continue;
        }
        if line.content_index < item_index || line.content_index > next_item_index {
            return true;
        }
    }
    false
}

fn has_title_between(
    lines: &[PageTextLine],
    item_line: &TextLine,
    next_item_line: &TextLine,
) -> bool {
    let Some(item_entry) = PageTextLine::from_line(item_line, 0) else {
        return false;
    };
    let gap = max_x_gap(item_line.font_size.0);
    let mut line_above = item_entry;
    let mut idx = first_line_below_slice(lines, item_line.baseline.0);
    while idx < lines.len() && lines[idx].baseline > next_item_line.baseline.0 {
        let line = lines[idx];
        idx += 1;
        if line.bbox.left.0 >= item_line.bbox.right.0 || line.bbox.right.0 <= item_line.bbox.left.0
        {
            continue;
        }
        if line.bbox.left.0 < item_line.bbox.left.0 + gap
            && !line.continues_from(&line_above)
            && line.is_larger_or_heavier_than(&item_entry)
        {
            return true;
        }
        line_above = line;
    }
    false
}

fn first_line_below_slice(lines: &[PageTextLine], baseline: f32) -> usize {
    let mut low = 0;
    let mut high = lines.len();
    while low < high {
        let mid = (low + high) / 2;
        if lines[mid].baseline < baseline {
            high = mid;
        } else {
            low = mid + 1;
        }
    }
    low
}

fn find_other_list_owner(
    interval: &TextListInterval,
    item_pos: usize,
    page_slots: &[Option<LayoutNode>],
    owners: &[Option<OwnerMeta>],
) -> Option<usize> {
    let item_idx = interval.items[item_pos].index;
    if page_slots[item_idx].is_some() {
        return None;
    }
    let owner = owners[item_idx]?;
    if owner.numbering_style == interval.numbering_style {
        return None;
    }
    let line_before = &interval.items[item_pos - 1].line;
    if owner.left_x > line_before.bbox.left.0 + max_x_gap(line_before.font_size.0) {
        return None;
    }
    let start_idx = interval.items[item_pos - 1].index + 1;
    for (idx, slot) in page_slots.iter().enumerate().take(item_idx).skip(start_idx) {
        if let Some(LayoutNode::List(list)) = slot
            && list.id == Some(owner.list_id)
        {
            return Some(idx);
        }
    }
    None
}

#[allow(clippy::too_many_arguments)]
fn calculate_list(
    interval: &TextListInterval,
    start_idx: usize,
    end_idx: usize,
    page_slots: &mut [Option<LayoutNode>],
    page_lines: Option<&PageLines>,
    mut owners: Option<&mut [Option<OwnerMeta>]>,
    last_item_end: Option<usize>,
    list_id: NodeId,
) -> Option<(usize, ListBlock)> {
    let page = interval.items[start_idx].page;
    let mut list = ListBlock::new(page, interval.numbering_style);
    list.id = Some(list_id);
    list.common_prefix = interval.common_prefix();
    let right_x = column_right_x(interval, start_idx, end_idx, page_slots);
    let mut first_slot: Option<usize> = None;

    for idx in start_idx..=end_idx {
        let info = &interval.items[idx];
        let Some(mut item) = take_slot_as_list_item(page_slots, info.index) else {
            continue;
        };
        if first_slot.is_none() {
            first_slot = Some(info.index);
        }
        item.label_length = info.label_length();
        let owner_meta = OwnerMeta {
            list_id,
            numbering_style: list.numbering_style,
            left_x: item.bbox.left.0,
        };
        let next_idx = if idx != end_idx {
            interval.items[idx + 1].index
        } else {
            page_slots.len()
        };
        fill_list_item_body(
            idx != end_idx,
            info.index + 1,
            next_idx,
            last_item_end,
            page_slots,
            &mut item,
            right_x,
            page_lines,
            owner_meta,
            owners.as_deref_mut(),
        );
        list.push_item(item);
    }
    if list.items.is_empty() {
        return None;
    }
    let owner_meta = OwnerMeta {
        list_id,
        numbering_style: list.numbering_style,
        left_x: list.bbox.left.0,
    };
    append_lists_that_go_on(&mut list, page_slots, owner_meta, owners);
    first_slot.map(|slot| (slot, list))
}

fn take_slot_as_list_item(slots: &mut [Option<LayoutNode>], idx: usize) -> Option<ListItem> {
    let object = slots[idx].take()?;
    match object {
        LayoutNode::Paragraph(para) => ListItem::from_lines(para.lines),
        LayoutNode::Heading(heading) => ListItem::from_lines(heading.paragraph.lines),
        LayoutNode::TextLine(line) => Some(ListItem::from_line(line)),
        other => {
            slots[idx] = Some(other);
            None
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn fill_list_item_body(
    has_next_item: bool,
    start_idx: usize,
    next_idx: usize,
    last_item_end: Option<usize>,
    page_slots: &mut [Option<LayoutNode>],
    item: &mut ListItem,
    right_x: f32,
    page_lines: Option<&PageLines>,
    owner_meta: OwnerMeta,
    owners: Option<&mut [Option<OwnerMeta>]>,
) {
    if has_next_item {
        add_content_to_list_item(
            start_idx, next_idx, page_slots, item, right_x, owner_meta, owners,
        );
    } else if let Some(limit) = last_item_end {
        add_content_to_list_item(
            start_idx, limit, page_slots, item, right_x, owner_meta, owners,
        );
    } else {
        add_content_to_last_page_list_item(
            start_idx, next_idx, page_slots, item, right_x, page_lines, owner_meta, owners,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn add_content_to_list_item(
    start_idx: usize,
    end_idx: usize,
    page_slots: &mut [Option<LayoutNode>],
    item: &mut ListItem,
    right_x: f32,
    owner: OwnerMeta,
    mut owners: Option<&mut [Option<OwnerMeta>]>,
) {
    let mut accepting_lines = true;
    let mut prev_line: Option<TextLine> = None;
    let mut line_above: Option<TextLine> = None;
    for idx in start_idx..end_idx {
        let Some(content) = page_slots[idx].as_ref() else {
            continue;
        };
        if is_above_list_item(item, content) || continues_line(line_above.as_ref(), content) {
            line_above = match content {
                LayoutNode::TextLine(line) => Some(line.clone()),
                _ => None,
            };
            continue;
        }
        line_above = None;
        let taken = page_slots[idx].take().unwrap();
        if let Some(owners_ref) = owners.as_deref_mut() {
            owners_ref[idx] = Some(owner);
        }
        match taken {
            LayoutNode::TextLine(curr_line) => {
                if let Some(prev) = prev_line.replace(curr_line) {
                    let next_ref = prev_line.as_ref();
                    if accepting_lines && is_list_item_line(item, &prev, next_ref, right_x) {
                        item.push_line(prev);
                    } else {
                        accepting_lines = false;
                        item.contents.push(LayoutNode::TextLine(prev));
                    }
                }
            }
            other => {
                if let Some(prev) = prev_line.take() {
                    if accepting_lines && is_list_item_line(item, &prev, None, right_x) {
                        item.push_line(prev);
                    } else {
                        accepting_lines = false;
                        item.contents.push(LayoutNode::TextLine(prev));
                    }
                }
                item.contents.push(other);
            }
        }
    }
    if let Some(prev) = prev_line {
        if accepting_lines && is_list_item_line(item, &prev, None, right_x) {
            item.push_line(prev);
        } else {
            item.contents.push(LayoutNode::TextLine(prev));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn add_content_to_last_page_list_item(
    start_idx: usize,
    end_idx: usize,
    page_slots: &mut [Option<LayoutNode>],
    item: &mut ListItem,
    right_x: f32,
    page_lines: Option<&PageLines>,
    owner: OwnerMeta,
    mut owners: Option<&mut [Option<OwnerMeta>]>,
) {
    let mut prev_idx: Option<usize> = None;
    for idx in start_idx..end_idx {
        let Some(LayoutNode::TextLine(_)) = page_slots[idx] else {
            continue;
        };
        if let Some(p_idx) = prev_idx {
            let can_add = match (page_slots[p_idx].as_ref(), page_slots[idx].as_ref()) {
                (Some(LayoutNode::TextLine(prev)), Some(LayoutNode::TextLine(next))) => {
                    is_last_item_line(item, prev, Some(next), right_x, page_lines)
                }
                _ => false,
            };
            if can_add {
                if let Some(LayoutNode::TextLine(prev)) = page_slots[p_idx].take() {
                    item.push_line(prev);
                    if let Some(owners_ref) = owners.as_deref_mut() {
                        owners_ref[p_idx] = Some(owner);
                    }
                }
            } else {
                prev_idx = None;
                break;
            }
        }
        prev_idx = Some(idx);
    }
    if let Some(p_idx) = prev_idx {
        let can_add = match page_slots[p_idx].as_ref() {
            Some(LayoutNode::TextLine(prev)) => {
                is_last_item_line(item, prev, None, right_x, page_lines)
            }
            _ => false,
        };
        if can_add && let Some(LayoutNode::TextLine(prev)) = page_slots[p_idx].take() {
            item.push_line(prev);
            if let Some(owners_ref) = owners {
                owners_ref[p_idx] = Some(owner);
            }
        }
    }
}

fn is_above_list_item(item: &ListItem, node: &LayoutNode) -> bool {
    item.first_line()
        .is_some_and(|first| node.bbox().bottom.0 > first.bbox.top.0)
}

fn continues_line(line: Option<&TextLine>, node: &LayoutNode) -> bool {
    match (line, node) {
        (Some(prev), LayoutNode::TextLine(next)) => {
            merge_leading_probability_lines(prev, next) >= LIST_ITEM_PROBABILITY
        }
        _ => false,
    }
}

fn is_last_item_line(
    item: &ListItem,
    line: &TextLine,
    next_line: Option<&TextLine>,
    right_x: f32,
    page_lines: Option<&PageLines>,
) -> bool {
    let empty_between = page_lines
        .zip(item.last_line())
        .is_some_and(|(pl, last)| pl.is_empty_line_between(last, line));
    !empty_between && is_list_item_line(item, line, next_line, right_x)
}

fn is_list_item_line(
    item: &ListItem,
    current: &TextLine,
    next: Option<&TextLine>,
    right_x: f32,
) -> bool {
    let Some(list_line) = item.last_line() else {
        return false;
    };
    if paragraph::is_toc_entry_line(list_line)
        || (paragraph::is_toc_entry_line(current)
            && !paragraph::looks_like_toc_wrap_prefix(list_line, current))
    {
        return false;
    }
    if merge_leading_probability_lines(list_line, current) < LIST_ITEM_PROBABILITY {
        return false;
    }
    if let Some(next_line) = next
        && (list_line.baseline.0 - current.baseline.0).abs()
            > LIST_ITEM_BASELINE_DIFFERENCE * (current.baseline.0 - next_line.baseline.0).abs()
    {
        return false;
    }
    if item.lines.len() == 1 && is_heading_style_boundary(list_line, current) {
        return false;
    }
    if item.lines.len() > 1 {
        let align = get_alignment(list_line, current);
        if !matches!(align, Some(TextAlignment::Justify | TextAlignment::Left)) {
            return false;
        }
    } else if current.bbox.left.0 < list_line.bbox.left.0 - max_x_gap(list_line.font_size.0) {
        return false;
    }
    if is_labeled_line(current) && !wraps_item_text(item, list_line, current, right_x) {
        return false;
    }
    !current.is_list_line
}

fn wraps_item_text(item: &ListItem, line_above: &TextLine, line: &TextLine, right_x: f32) -> bool {
    let Some(text_start) = item_text_start_x(item) else {
        return false;
    };
    let gap = max_x_gap(line.font_size.0);
    if (line.bbox.left.0 - text_start).abs() > gap {
        return false;
    }
    let Some(word_end) = first_word_end_x(line) else {
        return false;
    };
    line_above.bbox.right.0 + gap + word_end - line.bbox.left.0 > right_x
}

fn item_text_start_x(item: &ListItem) -> Option<f32> {
    if item.label_length == 0 {
        return None;
    }
    let first = item.first_line()?;
    let text = first.text();
    let chars: Vec<char> = text.chars().collect();
    let mut idx = item.label_length;
    while idx < chars.len() && is_pdf_whitespace(chars[idx]) {
        idx += 1;
    }
    (idx < chars.len())
        .then(|| first.symbol_start_x(idx))
        .flatten()
}

fn first_word_end_x(line: &TextLine) -> Option<f32> {
    let text = line.text();
    let chars: Vec<char> = text.chars().collect();
    let mut start = 0;
    while start < chars.len() && is_pdf_whitespace(chars[start]) {
        start += 1;
    }
    let mut end = start;
    while end < chars.len() && !is_pdf_whitespace(chars[end]) {
        end += 1;
    }
    (end > start).then(|| line.symbol_end_x(end - 1)).flatten()
}

fn column_right_x(
    interval: &TextListInterval,
    start_idx: usize,
    end_idx: usize,
    page_slots: &[Option<LayoutNode>],
) -> f32 {
    let mut left_x = f32::INFINITY;
    let mut right_x = f32::NEG_INFINITY;
    for idx in start_idx..=end_idx {
        if let Some(node) = &page_slots[interval.items[idx].index] {
            let b = node.bbox();
            left_x = left_x.min(b.left.0);
            right_x = right_x.max(b.right.0);
        }
    }
    let mut col_right = right_x;
    for node in page_slots.iter().flatten() {
        if matches!(
            node,
            LayoutNode::TextLine(_)
                | LayoutNode::Paragraph(_)
                | LayoutNode::Heading(_)
                | LayoutNode::List(_)
        ) {
            let b = node.bbox();
            if b.left.0 < right_x && b.right.0 > left_x {
                col_right = col_right.max(b.right.0);
            }
        }
    }
    col_right
}

fn append_lists_that_go_on(
    list: &mut ListBlock,
    page_slots: &mut [Option<LayoutNode>],
    owner: OwnerMeta,
    mut owners: Option<&mut [Option<OwnerMeta>]>,
) {
    if list.items.is_empty() || list.numbering_style.is_unordered() {
        return;
    }
    while let Some(next_list) = take_continuing_nested_list(list) {
        if let (Some(last_item), Some(next_first)) = (list.items.last_mut(), next_list.first_item())
        {
            take_content_between(
                last_item,
                next_first,
                list.bbox,
                page_slots,
                owner,
                owners.as_deref_mut(),
            );
        }
        list.extend_from(next_list);
    }
}

fn take_continuing_nested_list(list: &mut ListBlock) -> Option<ListBlock> {
    let mut found_pos: Option<(usize, usize)> = None;
    for (item_idx, item) in list.items.iter().enumerate() {
        for (child_idx, child) in item.contents.iter().enumerate() {
            if let LayoutNode::List(other) = child
                && goes_on_with_numbers(list, other)
            {
                found_pos = Some((item_idx, child_idx));
                break;
            }
        }
        if found_pos.is_some() {
            break;
        }
    }
    let (item_idx, child_idx) = found_pos?;
    match list.items[item_idx].contents.remove(child_idx) {
        LayoutNode::List(other) => Some(other),
        _ => None,
    }
}

fn goes_on_with_numbers(list: &ListBlock, other: &ListBlock) -> bool {
    if other.items.is_empty() || list.numbering_style != other.numbering_style {
        return false;
    }
    let (Some(last_line), Some(other_first)) = (
        list.last_item().and_then(ListItem::last_line),
        other.first_item().and_then(ListItem::first_line),
    ) else {
        return false;
    };
    (other.bbox.left.0 - list.bbox.left.0).abs() <= max_x_gap(other_first.font_size.0)
        && other_first.baseline.0 < last_line.baseline.0
        && is_neighbor_lists(list, other, None)
}

fn take_content_between(
    item: &mut ListItem,
    next_item: &ListItem,
    list_bbox: BBox,
    page_slots: &mut [Option<LayoutNode>],
    owner: OwnerMeta,
    mut owners: Option<&mut [Option<OwnerMeta>]>,
) {
    let (Some(item_line), Some(next_line), Some(first_line)) =
        (item.last_line(), next_item.first_line(), item.first_line())
    else {
        return;
    };
    let above_baseline = item_line.baseline.0;
    let below_baseline = next_line.baseline.0;
    let below_top = next_line.bbox.top.0;
    let gap = max_x_gap(first_line.font_size.0);
    for idx in 0..page_slots.len() {
        let should_take = page_slots[idx].as_ref().is_some_and(|node| {
            let b = node.bbox();
            is_between_bounds(node, above_baseline, below_baseline, below_top)
                && b.left.0 > list_bbox.left.0 + gap
                && b.left.0 < list_bbox.right.0
        });
        if should_take && let Some(node) = page_slots[idx].take() {
            item.contents.push(node);
            if let Some(owners_ref) = owners.as_deref_mut() {
                owners_ref[idx] = Some(owner);
            }
        }
    }
}

fn is_between_bounds(
    node: &LayoutNode,
    above_baseline: f32,
    below_baseline: f32,
    below_top: f32,
) -> bool {
    let (first, last) = match node {
        LayoutNode::TextLine(line) => (Some(line), Some(line)),
        LayoutNode::Paragraph(para) => (para.first_line(), para.last_line()),
        LayoutNode::Heading(heading) => (
            heading.paragraph.first_line(),
            heading.paragraph.last_line(),
        ),
        LayoutNode::List(list) => (
            list.first_item().and_then(ListItem::first_line),
            list.last_item().and_then(ListItem::last_line),
        ),
        LayoutNode::Image(img) => {
            return img.image.bbox.top.0 < above_baseline && img.image.bbox.bottom.0 > below_top;
        }
        _ => return false,
    };
    first
        .zip(last)
        .is_some_and(|(f, l)| f.baseline.0 < above_baseline && l.baseline.0 > below_baseline)
}

fn process_line_art_bullet_lists(
    page_slots: &mut [Vec<Option<LayoutNode>>],
    pages_lines: &[Option<PageLines>],
    next_temp_id: &mut usize,
) {
    for (page_idx, slots) in page_slots.iter_mut().enumerate() {
        let runs = collect_line_art_bullet_runs(slots);
        let page_lines = pages_lines.get(page_idx).and_then(Option::as_ref);
        for run in runs.into_iter().rev() {
            if run.len() < 2 {
                continue;
            }
            let items: Vec<ListItemTextInfo> = run
                .iter()
                .filter_map(|&idx| match slots[idx].as_ref() {
                    Some(LayoutNode::TextLine(line)) => {
                        Some(ListItemTextInfo::new(idx, line.clone(), line.text(), true))
                    }
                    _ => None,
                })
                .collect();
            if items.len() < 2 {
                continue;
            }
            let interval = TextListInterval::new(items, NumberingStyle::Unordered);
            let list_id = NodeId(*next_temp_id);
            *next_temp_id += 1;
            if let Some((first_slot, mut list)) = calculate_list(
                &interval,
                0,
                interval.items.len() - 1,
                slots,
                page_lines,
                None,
                None,
                list_id,
            ) {
                for item in &mut list.items {
                    item.label_length = 0;
                    item.contents =
                        process_list_item_content(std::mem::take(&mut item.contents), page_lines);
                }
                slots[first_slot] = Some(LayoutNode::List(list));
            }
        }
    }
}

fn collect_line_art_bullet_runs(slots: &[Option<LayoutNode>]) -> Vec<Vec<usize>> {
    let mut runs: Vec<(BBox, f32, f32, Vec<usize>)> = Vec::new();
    for (idx, slot) in slots.iter().enumerate() {
        let Some(LayoutNode::TextLine(line)) = slot else {
            continue;
        };
        let Some(bullet) = line.connected_bullet else {
            continue;
        };
        let value = line.text();
        if line.is_hidden
            || line.is_empty()
            || is_hyphen_continuation_line_in_slots(slots, line, &value)
        {
            continue;
        }
        let gap = max_x_gap(line.font_size.0);
        let mut matched = false;
        for (b, left, last_top, idxs) in runs.iter_mut().rev() {
            if are_close_eps(b.width().0, bullet.width().0, 1.5)
                && are_close_eps(b.height().0, bullet.height().0, 1.5)
                && are_close_eps(*left, line.bbox.left.0, gap)
                && line.bbox.top.0 < *last_top
            {
                *last_top = line.bbox.top.0;
                idxs.push(idx);
                matched = true;
                break;
            }
        }
        if !matched {
            runs.push((bullet, line.bbox.left.0, line.bbox.top.0, vec![idx]));
        }
    }
    runs.into_iter()
        .map(|(_, _, _, idxs)| idxs)
        .filter(|idxs| idxs.len() >= 2)
        .collect()
}

pub fn process_lists_from_text_nodes(contents: Vec<LayoutNode>) -> Vec<LayoutNode> {
    let mut text_indices = Vec::new();
    let mut item_infos = Vec::new();

    for (idx, node) in contents.iter().enumerate() {
        let para = match node {
            LayoutNode::Paragraph(p) if !p.is_code_block => p,
            LayoutNode::Heading(h) => &h.paragraph,
            _ => continue,
        };
        let local_idx = text_indices.len();
        text_indices.push(idx);
        if para.is_space_only() {
            continue;
        }
        if let Some(first) = para.first_non_space_line() {
            if super::caption::is_table_caption_text(&first.text()) {
                continue;
            }
            let has_one = para.nth_non_space_line(1).is_none();
            item_infos.push(ListItemTextInfo::new(
                local_idx,
                first.clone(),
                first.text(),
                has_one,
            ));
        }
    }
    if item_infos.len() < 2 {
        return contents;
    }
    let raw_intervals = get_list_items_intervals(&item_infos);
    let intervals = get_children_list_intervals(raw_intervals);
    if intervals.is_empty() {
        return contents;
    }

    let page_text = PageText::from_nodes(&contents);
    let mut slots: Vec<Option<LayoutNode>> = contents.into_iter().map(Some).collect();
    let mut next_id = 1usize;
    for mut interval in intervals {
        for item in &mut interval.items {
            item.index = text_indices[item.index];
        }
        let parts = split_at_breaks_on_page(&interval, &page_text);
        let split_count = parts.len();
        for mut part in parts {
            if (split_count > 1 && part.items.len() < 2) || !is_correct_list(&part) {
                continue;
            }
            part.set_common_suffix_length();
            let list_id = NodeId(next_id);
            next_id += 1;
            if let Some((first_slot, list)) = calculate_list(
                &part,
                0,
                part.items.len() - 1,
                &mut slots,
                None,
                None,
                None,
                list_id,
            ) {
                slots[first_slot] = Some(LayoutNode::List(list));
            }
        }
    }
    slots.into_iter().flatten().collect()
}

pub fn nest_lists_below_bullet_lines(
    contents: Vec<LayoutNode>,
    next_id: &mut usize,
) -> Vec<LayoutNode> {
    let mut slots: Vec<Option<LayoutNode>> = contents.into_iter().map(Some).collect();
    let mut previous_idx: Option<usize> = None;
    let mut parent_slot: Option<usize> = None;
    let mut last_child_bbox: Option<(BBox, f32)> = None;

    for idx in 0..slots.len() {
        let Some(current) = slots[idx].as_ref() else {
            continue;
        };
        let prev_ref = previous_idx.and_then(|p| slots[p].as_ref());
        if is_line_of_text(current, prev_ref) {
            continue;
        }
        if let (LayoutNode::List(list), Some(p_slot), Some((prev_bbox, _))) =
            (current, parent_slot, last_child_bbox)
            && is_next_child_list(prev_bbox, list)
        {
            let child_bbox = list.bbox;
            let child_fs = list.font_size().map_or(0.0, |f| f.0);
            let taken = slots[idx].take().unwrap();
            if let Some(LayoutNode::List(parent)) = slots[p_slot].as_mut()
                && let Some(item) = parent.items.first_mut()
            {
                item.contents.push(taken);
            }
            last_child_bbox = Some((child_bbox, child_fs));
            continue;
        }
        parent_slot = None;
        last_child_bbox = None;
        if let (LayoutNode::List(list), Some(p_idx)) = (current, previous_idx) {
            let can_nest = matches!(
                slots[p_idx].as_ref(),
                Some(LayoutNode::Paragraph(para)) if is_parent_bullet_line(para, list)
            );
            if can_nest {
                let child_bbox = list.bbox;
                let child_fs = list.font_size().map_or(0.0, |f| f.0);
                let child_list = match slots[idx].take().unwrap() {
                    LayoutNode::List(l) => l,
                    _ => unreachable!(),
                };
                let para = match slots[p_idx].take().unwrap() {
                    LayoutNode::Paragraph(p) => p,
                    _ => unreachable!(),
                };
                let parent = create_parent_list(para, child_list, next_id);
                slots[p_idx] = Some(LayoutNode::List(parent));
                parent_slot = Some(p_idx);
                last_child_bbox = Some((child_bbox, child_fs));
                continue;
            }
        }
        previous_idx = Some(idx);
    }
    slots.into_iter().flatten().collect()
}

fn is_next_child_list(prev_bbox: BBox, list: &ListBlock) -> bool {
    let Some(first_line) = list.first_item().and_then(ListItem::first_line) else {
        return false;
    };
    let font_size = first_line.font_size.0;
    let gap = prev_bbox.bottom.0 - list.bbox.top.0;
    let x_tol = max_x_gap(font_size);
    gap >= -x_tol && gap <= font_size && (list.bbox.left.0 - prev_bbox.left.0).abs() <= x_tol
}

fn is_line_of_text(node: &LayoutNode, previous: Option<&LayoutNode>) -> bool {
    let (LayoutNode::LineArt(art), Some(LayoutNode::Paragraph(para))) = (node, previous) else {
        return false;
    };
    let tol = max_x_gap(para.font_size().0);
    art.bbox.left.0 >= para.bbox.left.0 - tol
        && art.bbox.right.0 <= para.bbox.right.0 + tol
        && art.bbox.bottom.0 >= para.bbox.bottom.0 - tol
        && art.bbox.top.0 <= para.bbox.top.0 + tol
}

fn is_parent_bullet_line(para: &Paragraph, list: &ListBlock) -> bool {
    let Some(line) = para.first_line() else {
        return false;
    };
    let Some(list_line) = list.first_item().and_then(ListItem::first_line) else {
        return false;
    };
    if !starts_with_bullet(line) {
        return false;
    }
    let font_size = line.font_size.0;
    let gap_x = max_x_gap(font_size);
    let text_idx = bullet_label_len(line);
    let text = line.text();
    if (list_line.font_size.0 - font_size).abs() > gap_x || text_idx >= text.chars().count() {
        return false;
    }
    let Some(text_start_x) = line.symbol_start_x(text_idx) else {
        return false;
    };
    let v_gap = para.bbox.bottom.0 - list.bbox.top.0;
    v_gap >= -gap_x
        && v_gap <= font_size
        && list.bbox.left.0 > para.bbox.left.0 + gap_x
        && list.bbox.left.0 >= text_start_x - gap_x
}

fn bullet_label_len(line: &TextLine) -> usize {
    let chars: Vec<char> = line.text().chars().collect();
    let mut idx = if line.connected_bullet.is_some() {
        0
    } else {
        1
    };
    while idx < chars.len() && is_pdf_whitespace(chars[idx]) {
        idx += 1;
    }
    idx
}

fn create_parent_list(para: Paragraph, child: ListBlock, next_id: &mut usize) -> ListBlock {
    let page = para.page;
    let para_id = para.id;
    let mut item = ListItem::from_lines(para.lines).unwrap();
    item.label_length = item.first_line().map_or(0, bullet_label_len);
    item.id = Some(NodeId(*next_id));
    *next_id += 1;
    item.contents.push(LayoutNode::List(child));

    let mut parent = ListBlock::new(page, NumberingStyle::Unordered);
    parent.id = para_id;
    parent.push_item(item);
    parent
}

pub fn check_neighbor_lists(pages: &mut [Vec<LayoutNode>]) {
    let mut page_slots: Vec<Vec<Option<LayoutNode>>> = pages
        .iter_mut()
        .map(|page| std::mem::take(page).into_iter().map(Some).collect())
        .collect();
    let mut prev_pos: Option<(usize, usize)> = None;
    let mut middle_pos: Option<(usize, usize)> = None;

    for page_idx in 0..page_slots.len() {
        let mut page_text: Option<PageText> = None;
        for slot_idx in 0..page_slots[page_idx].len() {
            let is_list = matches!(page_slots[page_idx][slot_idx], Some(LayoutNode::List(_)));
            if is_list {
                let merged_into_prev = try_merge_or_connect_neighbor(
                    &mut page_slots,
                    prev_pos,
                    middle_pos,
                    (page_idx, slot_idx),
                    &mut page_text,
                );
                if !merged_into_prev {
                    prev_pos = Some((page_idx, slot_idx));
                }
                middle_pos = None;
                continue;
            }
            let Some(node) = page_slots[page_idx][slot_idx].as_ref() else {
                continue;
            };
            if node.is_header_or_footer()
                || matches!(
                    node,
                    LayoutNode::LineArt(_) | LayoutNode::Figure(_) | LayoutNode::Image(_)
                )
            {
                continue;
            }
            if middle_pos.is_none()
                && matches!(node, LayoutNode::Paragraph(_) | LayoutNode::Heading(_))
            {
                middle_pos = Some((page_idx, slot_idx));
            } else {
                middle_pos = None;
                prev_pos = None;
            }
        }
    }

    for (page, slots) in pages.iter_mut().zip(page_slots) {
        *page = slots.into_iter().flatten().collect();
    }
}

fn try_merge_or_connect_neighbor(
    page_slots: &mut [Vec<Option<LayoutNode>>],
    prev_pos: Option<(usize, usize)>,
    middle_pos: Option<(usize, usize)>,
    curr_pos: (usize, usize),
    page_text: &mut Option<PageText>,
) -> bool {
    let Some((pp, ps)) = prev_pos else {
        return false;
    };
    let (cp, cs) = curr_pos;
    let (Some(LayoutNode::List(prev_list)), Some(LayoutNode::List(curr_list))) =
        (page_slots[pp][ps].as_ref(), page_slots[cp][cs].as_ref())
    else {
        return false;
    };
    if prev_list.page != curr_list.page
        && curr_list.page.zero_based() != prev_list.page.zero_based().saturating_add(1)
    {
        return false;
    }
    let middle_para = middle_pos.and_then(|(mp, ms)| extract_para(page_slots[mp][ms].as_ref()));

    if prev_list.next_list_id.is_none() && curr_list.previous_list_id.is_none() {
        let same_neighbors = is_neighbor_lists(prev_list, curr_list, middle_para);
        let has_break = if same_neighbors {
            is_break_between_lists(&page_slots[cp], page_text, prev_list, ps, curr_list, cs)
        } else {
            false
        };
        if !same_neighbors || has_break {
            return false;
        }
        if let Some((mp, ms)) = middle_pos {
            attach_middle_content(page_slots, (pp, ps), (cp, cs), (mp, ms));
        }
        let can_merge_same_page = match (page_slots[pp][ps].as_ref(), page_slots[cp][cs].as_ref()) {
            (Some(LayoutNode::List(p)), Some(LayoutNode::List(c))) => {
                p.page == c.page && p.bbox.are_horizontally_overlapping(c.bbox)
            }
            _ => false,
        };
        if can_merge_same_page {
            merge_same_page_lists(page_slots, (pp, ps), (cp, cs));
            return true;
        }
        connect_lists(page_slots, (pp, ps), (cp, cs));
        return false;
    }

    if prev_list.next_list_id.is_some()
        && prev_list.next_list_id == curr_list.id
        && let (Some((mp, ms)), Some(para)) = (middle_pos, middle_para)
        && is_middle_content_part_of_list(prev_list, para, curr_list)
    {
        attach_middle_content(page_slots, (pp, ps), (cp, cs), (mp, ms));
    }
    false
}

fn merge_same_page_lists(
    page_slots: &mut [Vec<Option<LayoutNode>>],
    prev_pos: (usize, usize),
    curr_pos: (usize, usize),
) {
    let (pp, ps) = prev_pos;
    let (cp, cs) = curr_pos;
    let mut merged_redirect: Option<(NodeId, NodeId, NodeId)> = None;
    if let Some(LayoutNode::List(curr_owned)) = page_slots[cp][cs].take()
        && let Some(LayoutNode::List(prev_mut)) = page_slots[pp][ps].as_mut()
    {
        let old_id = curr_owned.id;
        let inherited_next = curr_owned.next_list_id;
        prev_mut.extend_from(curr_owned);
        if let (Some(next_id), Some(prev_id)) = (inherited_next, prev_mut.id) {
            prev_mut.next_list_id = Some(next_id);
            if let Some(curr_id) = old_id {
                merged_redirect = Some((next_id, curr_id, prev_id));
            }
        }
    }
    if let Some((target_next, old_prev, new_prev)) = merged_redirect {
        redirect_previous_list_id(page_slots, target_next, old_prev, new_prev);
    }
}

fn connect_lists(
    page_slots: &mut [Vec<Option<LayoutNode>>],
    prev_pos: (usize, usize),
    curr_pos: (usize, usize),
) {
    let prev_id = page_slots[prev_pos.0][prev_pos.1]
        .as_ref()
        .and_then(LayoutNode::id);
    let curr_id = page_slots[curr_pos.0][curr_pos.1]
        .as_ref()
        .and_then(LayoutNode::id);
    if let Some(LayoutNode::List(prev_list)) = page_slots[prev_pos.0][prev_pos.1].as_mut() {
        prev_list.next_list_id = curr_id;
    }
    if let Some(LayoutNode::List(curr_list)) = page_slots[curr_pos.0][curr_pos.1].as_mut() {
        curr_list.previous_list_id = prev_id;
    }
}

fn attach_middle_content(
    page_slots: &mut [Vec<Option<LayoutNode>>],
    prev_pos: (usize, usize),
    curr_pos: (usize, usize),
    mid_pos: (usize, usize),
) {
    let action = match (
        page_slots[prev_pos.0][prev_pos.1].as_ref(),
        page_slots[curr_pos.0][curr_pos.1].as_ref(),
        extract_para(page_slots[mid_pos.0][mid_pos.1].as_ref()),
    ) {
        (Some(LayoutNode::List(prev)), Some(LayoutNode::List(curr)), Some(mid)) => {
            let append_prev = prev.last_item().is_some_and(|last| {
                last.page == mid.page && last.bbox.are_horizontally_overlapping(mid.bbox)
            });
            if append_prev {
                1u8
            } else if mid.bbox.top.0 > curr.bbox.top.0 {
                2u8
            } else {
                0u8
            }
        }
        _ => 0u8,
    };
    if action == 0 {
        return;
    }
    let Some(taken) = page_slots[mid_pos.0][mid_pos.1].take() else {
        return;
    };
    let para = match taken {
        LayoutNode::Paragraph(p) => p,
        LayoutNode::Heading(h) => h.paragraph,
        other => {
            page_slots[mid_pos.0][mid_pos.1] = Some(other);
            return;
        }
    };
    if action == 1 {
        if let Some(LayoutNode::List(prev)) = page_slots[prev_pos.0][prev_pos.1].as_mut() {
            let mid_bbox = para.bbox;
            if let Some(last) = prev.last_item_mut() {
                last.push_lines(para.lines);
            }
            prev.bbox = prev.bbox.union(mid_bbox);
        }
    } else if let Some(LayoutNode::List(curr)) = page_slots[curr_pos.0][curr_pos.1].as_mut() {
        let mid_id = para.id;
        if let Some(mut item) = ListItem::from_lines(para.lines) {
            item.id = mid_id;
            curr.insert_item(0, item);
        }
    }
}

fn extract_para(node: Option<&LayoutNode>) -> Option<&Paragraph> {
    match node {
        Some(LayoutNode::Paragraph(p)) => Some(p),
        Some(LayoutNode::Heading(h)) => Some(&h.paragraph),
        _ => None,
    }
}

fn is_break_between_lists(
    page_slots: &[Option<LayoutNode>],
    cache: &mut Option<PageText>,
    prev: &ListBlock,
    prev_idx: usize,
    curr: &ListBlock,
    curr_idx: usize,
) -> bool {
    if prev.items.is_empty()
        || curr.items.is_empty()
        || prev.page != curr.page
        || prev.numbering_style != curr.numbering_style
    {
        return false;
    }
    let (Some(item_line), Some(next_item_line)) = (
        prev.last_item().and_then(ListItem::first_line),
        curr.first_item().and_then(ListItem::first_line),
    ) else {
        return false;
    };
    let text = cache.get_or_insert_with(|| PageText::from_slots(page_slots));
    if prev.numbering_style.is_unordered() {
        has_title_between(&text.lines, item_line, next_item_line)
    } else {
        has_text_outside_the_items_between(text, item_line, prev_idx, next_item_line, curr_idx)
    }
}

pub fn is_neighbor_lists(
    previous: &ListBlock,
    current: &ListBlock,
    middle: Option<&Paragraph>,
) -> bool {
    let infos = neighbor_list_item_infos(previous, current);
    if infos.len() < 2 {
        return false;
    }
    let intervals = get_list_items_intervals(&infos);
    if intervals.len() != 1 || intervals[0].items.len() != infos.len() {
        return false;
    }
    middle.is_none_or(|para| is_middle_content_part_of_list(previous, para, current))
}

fn is_middle_content_part_of_list(
    previous: &ListBlock,
    middle: &Paragraph,
    current: &ListBlock,
) -> bool {
    if starts_text_between_bullet_lists(previous, middle, current) {
        return false;
    }
    if middle.bbox.left.0 < current.bbox.left.0 || middle.page != current.page {
        return false;
    }
    for item in &current.items {
        if item.lines.len() > 1 {
            let tol = max_x_gap(item.font_size().0.max(middle.font_size().0));
            if !are_close_eps(item.lines[1].bbox.left.0, middle.bbox.left.0, tol) {
                return false;
            }
            break;
        }
    }
    true
}

fn starts_text_between_bullet_lists(
    previous: &ListBlock,
    middle: &Paragraph,
    current: &ListBlock,
) -> bool {
    if !previous.numbering_style.is_unordered() || !current.numbering_style.is_unordered() {
        return false;
    }
    let (Some(last_item), Some(mid_first)) = (previous.last_item(), middle.first_line()) else {
        return false;
    };
    if last_item.page != middle.page {
        return false;
    }
    let (Some(item_first), Some(item_last)) = (last_item.first_line(), last_item.last_line())
    else {
        return false;
    };
    let (Some(mid_entry), Some(item_entry)) = (
        PageTextLine::from_line(mid_first, 0),
        PageTextLine::from_line(item_first, 0),
    ) else {
        return false;
    };
    mid_first.bbox.left.0 < item_first.bbox.left.0 + max_x_gap(item_first.font_size.0)
        && merge_leading_probability_lines(item_last, mid_first) < LIST_ITEM_PROBABILITY
        && mid_entry.is_larger_or_heavier_than(&item_entry)
}

fn neighbor_list_item_infos(previous: &ListBlock, current: &ListBlock) -> Vec<ListItemTextInfo> {
    let mut infos = Vec::with_capacity(4);
    if previous.items.len() > 1
        && let Some(item) = previous.items.get(previous.items.len() - 2)
    {
        push_list_item_info(&mut infos, 0, item);
    }
    if let Some(item) = previous.last_item() {
        push_list_item_info(&mut infos, 1, item);
    }
    if let Some(item) = current.first_item() {
        push_list_item_info(&mut infos, 2, item);
    }
    if current.items.len() > 1
        && let Some(item) = current.items.get(1)
    {
        push_list_item_info(&mut infos, 3, item);
    }
    infos
}

fn push_list_item_info(out: &mut Vec<ListItemTextInfo>, index: usize, item: &ListItem) {
    if let Some(line) = item.first_line() {
        out.push(ListItemTextInfo::new(
            index,
            line.clone(),
            line.text(),
            item.lines.len() == 1,
        ));
    }
}

fn is_correct_list(interval: &TextListInterval) -> bool {
    if interval
        .items
        .iter()
        .all(|info| is_double_literal(&info.line.text()))
    {
        return false;
    }
    if interval
        .items
        .iter()
        .any(|info| paragraph::is_toc_entry_line(&info.line))
    {
        return false;
    }
    if is_footnote_like_interval(interval)
        || is_bare_roman_heading_interval(interval)
        || is_repeated_word_prefix_prose_interval(interval)
    {
        return false;
    }
    true
}

fn is_footnote_like_interval(interval: &TextListInterval) -> bool {
    if interval.items.is_empty() {
        return false;
    }
    let fn_count = interval
        .items
        .iter()
        .filter(|info| {
            let Some(first) = info.line.spans.iter().find(|s| !s.is_whitespace_only()) else {
                return false;
            };
            let t = first.text.trim();
            let is_sup_marker = first.format == crate::model::TextFormat::Superscript
                && !t.is_empty()
                && ((t.len() <= 3 && t.bytes().all(|b| b.is_ascii_digit()))
                    || (t.chars().count() <= 6
                        && t.chars().all(|c| matches!(c, '*' | '†' | '‡' | '§' | '¶'))));
            let is_circled = t
                .chars()
                .next()
                .is_some_and(|c| ('\u{2460}'..='\u{2473}').contains(&c));
            is_sup_marker || is_circled
        })
        .count();
    if fn_count * 2 >= interval.items.len() {
        return true;
    }
    // Reject escalating asterisk footnote markers ("*", "**", "***", ...).
    let mut star_counts: Vec<usize> = Vec::with_capacity(interval.items.len());
    for info in &interval.items {
        let trimmed = info.line.text();
        let leading_stars = trimmed
            .trim_start()
            .chars()
            .take_while(|&c| c == '*')
            .count();
        if leading_stars >= 1 {
            star_counts.push(leading_stars);
        }
    }
    star_counts.len() >= 2
        && star_counts.len() == interval.items.len()
        && star_counts.iter().any(|&c| c >= 2)
}

fn is_bare_roman_heading_interval(interval: &TextListInterval) -> bool {
    if !matches!(
        interval.numbering_style,
        NumberingStyle::RomanUpper | NumberingStyle::Roman
    ) || interval.items.len() < 2
    {
        return false;
    }
    let has_punct_affix = interval.items.iter().any(|item| {
        item.prefix.as_deref().is_some_and(|p| !p.trim().is_empty())
            || item
                .suffix
                .as_deref()
                .is_some_and(|s| s.chars().any(|c| matches!(c, '.' | ')' | ':' | '-' | '–')))
    });
    if has_punct_affix {
        return false;
    }
    let heading_like = interval
        .items
        .iter()
        .filter(|item| {
            let trimmed = item.line.text();
            let trimmed = trimmed.trim();
            let single_token = !trimmed.contains(char::is_whitespace);
            single_token || (line_is_all_bold(&item.line) && trimmed.chars().count() <= 40)
        })
        .count();
    heading_like * 2 >= interval.items.len()
}

fn is_repeated_word_prefix_prose_interval(interval: &TextListInterval) -> bool {
    if interval.items.len() < 2 {
        return false;
    }
    let Some(prefix) = interval.common_prefix() else {
        return false;
    };
    let trimmed_prefix = prefix.trim();
    if trimmed_prefix.chars().count() < 3 || !trimmed_prefix.chars().all(|c| c.is_alphabetic()) {
        return false;
    }
    // Named prose paragraphs sharing a word prefix (e.g., "Patient 2: ...", "Patient 3: ...")
    // where items have a colon/period after the number and are multi-line prose, not list items.
    let multi_line_prose = interval
        .items
        .iter()
        .filter(|item| {
            let has_colon = item
                .suffix
                .as_deref()
                .is_some_and(|s| s.trim_start().starts_with(':'));
            !item.has_one_line && has_colon
        })
        .count();
    multi_line_prose * 2 >= interval.items.len()
}

fn line_is_all_bold(line: &TextLine) -> bool {
    let mut has_non_space = false;
    for span in &line.spans {
        if !span.is_whitespace_only() {
            has_non_space = true;
            if !span.is_bold {
                return false;
            }
        }
    }
    has_non_space
}

fn is_heading_style_boundary(above: &TextLine, below: &TextLine) -> bool {
    if paragraph::is_numbered_heading_body_boundary(above, below) {
        return true;
    }
    let above_bold = line_is_all_bold(above);
    let below_bold = line_is_all_bold(below);
    let size_drop = above.font_size.0 > below.font_size.0 + 0.5;
    let bold_drop = above_bold && !below_bold;
    if !size_drop && !bold_drop {
        return false;
    }
    let text = above.text();
    let trimmed = text.trim();
    trimmed.chars().count() <= 45 && !trimmed.ends_with(['。', '；', '，', ',', '.', ';'])
}

fn is_chinese_section_heading_sequence(
    interval: &TextListInterval,
    pages: &[Vec<LayoutNode>],
    slot_map: &PageSlotMap,
    is_table_cell: bool,
) -> bool {
    if is_table_cell
        || interval.numbering_style != NumberingStyle::Chinese
        || interval.items.len() < 2
    {
        return false;
    }
    let mut styled_or_section_count = 0usize;
    for (pos, item) in interval.items.iter().enumerate() {
        let text = item.line.text();
        let trimmed = text.trim();
        if trimmed.chars().count() > 45
            || trimmed.ends_with(['。', '；', '！', '？', '：', ':', '.', ';'])
        {
            return false;
        }
        let Some(slot) = resolve_slot(slot_map, item.page, false) else {
            continue;
        };
        let Some(nodes) = pages.get(slot.index()) else {
            continue;
        };
        let stop_idx = interval
            .items
            .get(pos + 1)
            .filter(|next| next.page == item.page)
            .map_or(nodes.len(), |next| next.index);
        if has_section_body_following(nodes, item.index, stop_idx, &item.line) {
            styled_or_section_count += 1;
        }
    }
    styled_or_section_count * 2 >= interval.items.len()
}

fn has_section_body_following(
    nodes: &[LayoutNode],
    item_idx: usize,
    stop_idx: usize,
    heading_line: &TextLine,
) -> bool {
    let mut body_lines = 0usize;
    let mut first_body: Option<&TextLine> = None;
    for node in &nodes[(item_idx + 1).min(stop_idx)..stop_idx.min(nodes.len())] {
        let LayoutNode::TextLine(line) = node else {
            continue;
        };
        if first_body.is_none() {
            first_body = Some(line);
        }
        body_lines += 1;
        if body_lines >= 2 {
            break;
        }
    }
    let Some(next) = first_body else {
        return false;
    };
    if is_heading_style_boundary(heading_line, next) {
        return true;
    }
    let indented_body =
        next.bbox.left.0 > heading_line.bbox.left.0 + heading_line.font_size.0 * 1.2;
    let short_heading = heading_line.bbox.width().0 < next.bbox.width().0 * 0.75;
    body_lines >= 2 && indented_body && short_heading
}

fn max_x_gap(font_size: f32) -> f32 {
    font_size * LIST_ITEM_X_INTERVAL_RATIO
}

fn redirect_previous_list_id(
    page_slots: &mut [Vec<Option<LayoutNode>>],
    target_list_id: NodeId,
    old_prev: NodeId,
    new_prev: NodeId,
) {
    for page in page_slots.iter_mut() {
        for slot in page.iter_mut() {
            if let Some(LayoutNode::List(list)) = slot
                && list.id == Some(target_list_id)
                && list.previous_list_id == Some(old_prev)
            {
                list.previous_list_id = Some(new_prev);
            }
        }
    }
}

pub fn remap_list_ids(pages: &mut [Vec<LayoutNode>], id_map: &HashMap<NodeId, NodeId>) {
    for page in pages.iter_mut() {
        remap_list_ids_in_slice(page, id_map);
    }
}

fn remap_list_ids_in_slice(nodes: &mut [LayoutNode], id_map: &HashMap<NodeId, NodeId>) {
    for node in nodes.iter_mut() {
        match node {
            LayoutNode::List(list) => {
                list.previous_list_id = list
                    .previous_list_id
                    .and_then(|prev| id_map.get(&prev).copied());
                list.next_list_id = list
                    .next_list_id
                    .and_then(|next| id_map.get(&next).copied());
                for item in &mut list.items {
                    remap_list_ids_in_slice(&mut item.contents, id_map);
                }
            }
            LayoutNode::Table(table) => {
                for cell in &mut table.cells {
                    remap_list_ids_in_slice(&mut cell.contents, id_map);
                }
            }
            LayoutNode::HeaderFooter(hf) => remap_list_ids_in_slice(&mut hf.contents, id_map),
            _ => {}
        }
    }
}

pub fn page_has_list(nodes: &[LayoutNode]) -> bool {
    nodes.iter().any(|n| matches!(n, LayoutNode::List(_)))
}

pub fn first_list_page(list: &ListBlock) -> PageIndex {
    list.page
}
