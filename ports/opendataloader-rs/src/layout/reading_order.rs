use crate::model::{
    BBox, Bounded, HeaderFooterKind, LayoutNode, LineArtNode, LineOrientation, VectorLine,
};

pub const DEFAULT_BETA: f32 = 1.3;
pub const DEFAULT_DENSITY_THRESHOLD: f32 = 0.9;
pub const OVERLAP_THRESHOLD: f32 = 0.1;
pub const MIN_OVERLAP_COUNT: usize = 2;
pub const MIN_GAP_THRESHOLD: f32 = 5.0;
pub const NARROW_ELEMENT_WIDTH_RATIO: f32 = 0.1;
pub const MAX_GAP_BETWEEN_PARAGRAPHS: f32 = 2.0;
pub const MAX_RULE_WIDTH: f32 = 2.0;
pub const RULE_TOUCH_TOLERANCE: f32 = 1.0;
pub const MAX_RULES_OF_LINE_ART: usize = 16;
const MIN_CROSS_LAYOUT_REGION_WIDTH_RATIO: f32 = 0.55;
const BAND_DIVIDER_VERTICAL_TOLERANCE: f32 = 1.0;
const GUTTER_EDGE_TOLERANCE: f32 = 1e-6;

#[derive(Clone, Copy, Debug)]
struct CutInfo {
    position: f32,
    gap: f32,
}

impl CutInfo {
    const ZERO: Self = Self {
        position: 0.0,
        gap: 0.0,
    };

    fn start(self) -> f32 {
        self.position - self.gap * 0.5
    }

    fn end(self) -> f32 {
        self.position + self.gap * 0.5
    }
}

#[derive(Clone, Copy)]
struct SortItem {
    bbox: BBox,
    top_baseline: Option<f32>,
    font_size: Option<f32>,
    toc_page_number: Option<u32>,
    is_heading: bool,
    is_line_art: bool,
    is_image: bool,
    origin: usize,
}

fn parse_short_page_number(node: &LayoutNode) -> Option<u32> {
    if !matches!(node, LayoutNode::Paragraph(_)) {
        return None;
    }
    let text = node.text();
    let t = text.trim();
    if !(1..=3).contains(&t.len()) || !t.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    t.parse::<u32>().ok().filter(|&n| n >= 1)
}

impl SortItem {
    fn from_node(node: &LayoutNode, origin: usize) -> Self {
        let top_baseline = node_top_baseline(node);
        Self {
            bbox: node.bbox(),
            top_baseline,
            font_size: node.font_size().map(|f| f.0),
            toc_page_number: parse_short_page_number(node),
            is_heading: matches!(node, LayoutNode::Heading(_)),
            is_line_art: matches!(node, LayoutNode::LineArt(_)),
            is_image: matches!(node, LayoutNode::Image(_) | LayoutNode::Figure(_)),
            origin,
        }
    }

    fn rule_proxy(bbox: BBox, origin: usize) -> Self {
        Self {
            bbox,
            top_baseline: None,
            font_size: None,
            toc_page_number: None,
            is_heading: false,
            is_line_art: true,
            is_image: false,
            origin,
        }
    }

    fn center_x(self) -> f32 {
        self.bbox.center().0.0
    }

    fn center_y(self) -> f32 {
        self.bbox.center().1.0
    }
}

pub fn sort(nodes: Vec<LayoutNode>) -> Vec<LayoutNode> {
    sort_with_params(nodes, DEFAULT_BETA, DEFAULT_DENSITY_THRESHOLD)
}

pub fn sort_with_params(
    nodes: Vec<LayoutNode>,
    beta: f32,
    density_threshold: f32,
) -> Vec<LayoutNode> {
    if nodes.len() <= 1 {
        return nodes;
    }
    let mut headers = Vec::new();
    let mut footers = Vec::new();
    let mut body = Vec::new();
    for node in nodes {
        match &node {
            LayoutNode::HeaderFooter(hf) if hf.kind == HeaderFooterKind::Header => {
                headers.push(node);
            }
            LayoutNode::HeaderFooter(hf) if hf.kind == HeaderFooterKind::Footer => {
                footers.push(node);
            }
            _ => body.push(node),
        }
    }
    let (main_body, footnotes) = partition_bottom_footnotes(body);
    if headers.is_empty() && footers.is_empty() && footnotes.is_empty() {
        return sort_body(main_body, beta, density_threshold);
    }
    let (main_body, trailing_bottom) = split_nodes_below_footnotes(main_body, &footnotes);
    let mut result = sort_nodes_by_y_then_x(headers);
    result.extend(sort_body(main_body, beta, density_threshold));
    result.extend(sort_body(footnotes, beta, density_threshold));
    result.extend(sort_nodes_by_y_then_x(trailing_bottom));
    result.extend(sort_nodes_by_y_then_x(footers));
    result
}

fn split_nodes_below_footnotes(
    main_body: Vec<LayoutNode>,
    footnotes: &[LayoutNode],
) -> (Vec<LayoutNode>, Vec<LayoutNode>) {
    if footnotes.is_empty() {
        return (main_body, Vec::new());
    }
    let min_fn_bottom = footnotes
        .iter()
        .map(|n| n.bbox().bottom.0)
        .fold(f32::INFINITY, f32::min);
    let mut above = Vec::with_capacity(main_body.len());
    let mut below = Vec::new();
    for node in main_body {
        if node.bbox().top.0 <= min_fn_bottom + 2.0 {
            below.push(node);
        } else {
            above.push(node);
        }
    }
    (above, below)
}

fn partition_bottom_footnotes(body: Vec<LayoutNode>) -> (Vec<LayoutNode>, Vec<LayoutNode>) {
    let mut body_sizes: Vec<f32> = body
        .iter()
        .filter_map(|node| match node {
            LayoutNode::Paragraph(p) if !is_footnote_paragraph(p) => Some(p.font_size().0),
            _ => None,
        })
        .filter(|&fs| fs > 0.0)
        .collect();
    if body_sizes.is_empty() {
        return (body, Vec::new());
    }
    body_sizes.sort_by(f32::total_cmp);
    let median_fs = body_sizes[body_sizes.len() / 2];

    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for node in &body {
        let bb = node.bbox();
        min_y = min_y.min(bb.bottom.0);
        max_y = max_y.max(bb.top.0);
    }
    let span_y = (max_y - min_y).max(1.0);
    let bottom_band_top = min_y + span_y * 0.55;

    let mut main_body = Vec::with_capacity(body.len());
    let mut footnotes = Vec::new();
    for node in body {
        if is_bottom_footnote_node(&node, median_fs, bottom_band_top) {
            footnotes.push(node);
        } else {
            main_body.push(node);
        }
    }
    (main_body, footnotes)
}

fn is_bottom_footnote_node(node: &LayoutNode, body_median_fs: f32, bottom_band_top: f32) -> bool {
    if node.bbox().top.0 > bottom_band_top {
        return false;
    }
    match node {
        LayoutNode::Paragraph(p) => {
            is_footnote_paragraph(p) && p.font_size().0 <= body_median_fs * 0.92
        }
        LayoutNode::List(list) => {
            !list.items.is_empty()
                && list
                    .items
                    .iter()
                    .all(|item| item.first_line().is_some_and(starts_with_footnote_marker))
                && list
                    .font_size()
                    .is_some_and(|fs| fs.0 <= body_median_fs * 0.92)
        }
        _ => false,
    }
}

fn is_footnote_paragraph(para: &crate::model::Paragraph) -> bool {
    para.first_line().is_some_and(starts_with_footnote_marker)
}

fn starts_with_footnote_marker(line: &crate::model::TextLine) -> bool {
    let mut non_ws = line.spans.iter().filter(|s| !s.is_whitespace_only());
    let Some(first) = non_ws.next() else {
        return false;
    };
    if first.format != crate::model::TextFormat::Superscript {
        return false;
    }
    let marker = first.text.trim();
    let valid_marker = ((1..=3).contains(&marker.len())
        && marker.bytes().all(|b| b.is_ascii_digit()))
        || (marker.len() == 1 && marker.as_bytes()[0].is_ascii_lowercase())
        || (!marker.is_empty()
            && marker.chars().count() <= 6
            && marker
                .chars()
                .all(|c| matches!(c, '*' | '†' | '‡' | '§' | '¶')));
    valid_marker && non_ws.next().is_some()
}

fn sort_body(nodes: Vec<LayoutNode>, beta: f32, density_threshold: f32) -> Vec<LayoutNode> {
    if nodes.len() <= 1 {
        return nodes;
    }
    let items = expand_items(&nodes);
    let all_indices: Vec<usize> = (0..items.len()).collect();
    let cross_mask = identify_cross_layout_mask(&items, beta);
    let mut cross_indices = Vec::new();
    let mut remaining_indices = Vec::new();
    for idx in all_indices {
        if cross_mask[idx] {
            cross_indices.push(idx);
        } else {
            remaining_indices.push(idx);
        }
    }
    let ordered_item_indices = if remaining_indices.is_empty() {
        sort_indices_by_y_then_x((0..items.len()).collect(), &items)
    } else if cross_indices.is_empty() {
        let density = compute_items_density_ratio(&remaining_indices, &items);
        let prefer_horizontal = density > density_threshold;
        recursive_segment(remaining_indices, &items, prefer_horizontal)
    } else {
        sort_with_cross_layout_bands(remaining_indices, cross_indices, &items, density_threshold)
    };
    let ordered = reconstruct_nodes(nodes, &items, &ordered_item_indices);
    stabilize_floating_order(ordered)
}

fn stabilize_floating_order(mut nodes: Vec<LayoutNode>) -> Vec<LayoutNode> {
    reattach_separated_table_captions(&mut nodes);
    defer_mid_sentence_floating_figures(&mut nodes);
    nodes
}

fn reattach_separated_table_captions(nodes: &mut Vec<LayoutNode>) {
    let mut moved = true;
    let mut guard = 0;
    while moved && guard < nodes.len() {
        moved = false;
        guard += 1;
        for cap_idx in 0..nodes.len() {
            let LayoutNode::Caption(cap) = &nodes[cap_idx] else {
                continue;
            };
            let Some(linked_id) = cap.linked_content_id else {
                continue;
            };
            let Some(tbl_idx) = nodes.iter().position(|n| match n {
                LayoutNode::Table(t) => t.id == Some(linked_id),
                _ => false,
            }) else {
                continue;
            };
            if cap_idx.abs_diff(tbl_idx) <= 1 {
                continue;
            }
            let cap_below = cap.bbox().center().1.0 < nodes[tbl_idx].bbox().center().1.0;
            let cap_node = nodes.remove(cap_idx);
            let new_tbl_idx = if cap_idx < tbl_idx {
                tbl_idx - 1
            } else {
                tbl_idx
            };
            let insert_at = if cap_below {
                (new_tbl_idx + 1).min(nodes.len())
            } else {
                new_tbl_idx
            };
            nodes.insert(insert_at, cap_node);
            moved = true;
            break;
        }
    }
}

fn defer_mid_sentence_floating_figures(nodes: &mut [LayoutNode]) {
    let mut idx = 1usize;
    while idx + 1 < nodes.len() {
        let is_floating_img = matches!(nodes[idx], LayoutNode::Image(_) | LayoutNode::Figure(_));
        if !is_floating_img {
            idx += 1;
            continue;
        }
        let (LayoutNode::Paragraph(prev), LayoutNode::Paragraph(next)) =
            (&nodes[idx - 1], &nodes[idx + 1])
        else {
            idx += 1;
            continue;
        };
        let same_col = (prev.bbox.left.0 - next.bbox.left.0).abs() <= 24.0
            && prev.bbox.bottom.0 >= next.bbox.top.0 - 4.0
            && prev.bbox.bottom.0 - next.bbox.top.0 <= prev.font_size().0.max(10.0) * 3.0;
        let prev_text = prev.text();
        let next_text = next.text();
        let prev_open = prev_text
            .trim_end()
            .chars()
            .last()
            .is_some_and(|c| !matches!(c, '.' | '!' | '?' | ':' | '。' | '！' | '？' | '：'));
        let next_cont = next_text
            .trim_start()
            .chars()
            .next()
            .is_some_and(char::is_lowercase);
        if same_col && prev_open && next_cont {
            nodes.swap(idx, idx + 1);
            idx += 2;
        } else {
            idx += 1;
        }
    }
}

struct CrossBand {
    top: f32,
    bottom: f32,
    indices: Vec<usize>,
}

impl CrossBand {
    fn center_y(&self) -> f32 {
        (self.top + self.bottom) * 0.5
    }
}

fn sort_with_cross_layout_bands(
    remaining: Vec<usize>,
    cross: Vec<usize>,
    items: &[SortItem],
    density_threshold: f32,
) -> Vec<usize> {
    let mut dividers = Vec::new();
    let mut floating = Vec::new();
    for idx in cross {
        if is_clean_horizontal_band_divider(idx, &remaining, items) {
            dividers.push(idx);
        } else {
            floating.push(idx);
        }
    }
    if dividers.is_empty() {
        let density = compute_items_density_ratio(&remaining, items);
        let sorted_main = recursive_segment(remaining, items, density > density_threshold);
        return merge_cross_layout_indices(sorted_main, floating, items);
    }
    let mut bands = group_cross_bands(dividers, items);
    let mut sections: Vec<Vec<usize>> = (0..=bands.len()).map(|_| Vec::new()).collect();
    for idx in remaining {
        let cy = items[idx].center_y();
        if let Some(band) = bands.iter_mut().find(|band| {
            cy <= band.top + BAND_DIVIDER_VERTICAL_TOLERANCE
                && cy >= band.bottom - BAND_DIVIDER_VERTICAL_TOLERANCE
        }) {
            band.indices.push(idx);
        } else {
            let slot = bands
                .iter()
                .position(|band| cy > band.center_y())
                .unwrap_or(bands.len());
            sections[slot].push(idx);
        }
    }
    let mut ordered = Vec::with_capacity(items.len());
    for (slot, section) in sections.into_iter().enumerate() {
        if !section.is_empty() {
            let density = compute_items_density_ratio(&section, items);
            ordered.extend(recursive_segment(
                section,
                items,
                density > density_threshold,
            ));
        }
        if let Some(band) = bands.get(slot) {
            ordered.extend(sort_indices_by_y_then_x(band.indices.clone(), items));
        }
    }
    merge_cross_layout_indices(ordered, floating, items)
}

fn is_clean_horizontal_band_divider(
    cross_idx: usize,
    remaining: &[usize],
    items: &[SortItem],
) -> bool {
    let c = items[cross_idx].bbox;
    let mut enclosed = Vec::new();
    for &idx in remaining {
        let item = items[idx];
        if item.is_line_art {
            continue;
        }
        let r = item.bbox;
        if r.top.0 > c.top.0 + BAND_DIVIDER_VERTICAL_TOLERANCE
            && r.bottom.0 < c.bottom.0 - BAND_DIVIDER_VERTICAL_TOLERANCE
        {
            return false;
        }
        let cy = item.center_y();
        if cy <= c.top.0 + BAND_DIVIDER_VERTICAL_TOLERANCE
            && cy >= c.bottom.0 - BAND_DIVIDER_VERTICAL_TOLERANCE
        {
            enclosed.push(r);
        }
    }
    for i in 0..enclosed.len() {
        for other in &enclosed[i + 1..] {
            if enclosed[i].bottom.0 >= other.top.0 - GUTTER_EDGE_TOLERANCE
                || other.bottom.0 >= enclosed[i].top.0 - GUTTER_EDGE_TOLERANCE
            {
                return false;
            }
        }
    }
    true
}

fn group_cross_bands(dividers: Vec<usize>, items: &[SortItem]) -> Vec<CrossBand> {
    let sorted = sort_indices_by_y_then_x(dividers, items);
    let mut bands: Vec<CrossBand> = Vec::new();
    for idx in sorted {
        let bbox = items[idx].bbox;
        if let Some(prev) = bands.last_mut()
            && bbox.top.0 > prev.bottom - BAND_DIVIDER_VERTICAL_TOLERANCE
        {
            prev.top = prev.top.max(bbox.top.0);
            prev.bottom = prev.bottom.min(bbox.bottom.0);
            prev.indices.push(idx);
        } else {
            bands.push(CrossBand {
                top: bbox.top.0,
                bottom: bbox.bottom.0,
                indices: vec![idx],
            });
        }
    }
    bands
}

fn expand_items(nodes: &[LayoutNode]) -> Vec<SortItem> {
    let mut items = Vec::with_capacity(nodes.len());
    for (origin, node) in nodes.iter().enumerate() {
        if let LayoutNode::LineArt(art) = node {
            let rules = find_rules_of_line_art(art);
            if !rules.is_empty() {
                for rule_box in rules {
                    items.push(SortItem::rule_proxy(rule_box, origin));
                }
                continue;
            }
        }
        items.push(SortItem::from_node(node, origin));
    }
    items
}

fn reconstruct_nodes(
    nodes: Vec<LayoutNode>,
    items: &[SortItem],
    ordered_item_indices: &[usize],
) -> Vec<LayoutNode> {
    let mut slots: Vec<Option<LayoutNode>> = nodes.into_iter().map(Some).collect();
    let mut result = Vec::with_capacity(slots.len());
    for &item_idx in ordered_item_indices {
        let origin = items[item_idx].origin;
        if let Some(node) = slots[origin].take() {
            result.push(node);
        }
    }
    result
}

fn find_rules_of_line_art(art: &LineArtNode) -> Vec<BBox> {
    if art.rules.len() < 2 || art.rules.len() > MAX_RULES_OF_LINE_ART {
        return Vec::new();
    }
    let mut rules: Vec<BBox> = Vec::with_capacity(art.rules.len());
    let mut around: Option<BBox> = None;
    for line in &art.rules {
        if !is_thin_axis_rule(line) {
            return Vec::new();
        }
        let rbox = line.bbox();
        if rules.iter().any(|&existing| boxes_are_near(existing, rbox)) {
            return Vec::new();
        }
        rules.push(rbox);
        around = Some(around.map_or(rbox, |acc| acc.union(rbox)));
    }
    if around.is_some_and(|acc| boxes_are_same(acc, art.bbox)) {
        rules
    } else {
        Vec::new()
    }
}

fn is_thin_axis_rule(line: &VectorLine) -> bool {
    matches!(
        line.orientation,
        LineOrientation::Horizontal | LineOrientation::Vertical
    ) && line.thickness.0 <= MAX_RULE_WIDTH
}

fn boxes_are_near(first: BBox, second: BBox) -> bool {
    first.left.0 <= second.right.0 + RULE_TOUCH_TOLERANCE
        && second.left.0 <= first.right.0 + RULE_TOUCH_TOLERANCE
        && first.bottom.0 <= second.top.0 + RULE_TOUCH_TOLERANCE
        && second.bottom.0 <= first.top.0 + RULE_TOUCH_TOLERANCE
}

fn boxes_are_same(first: BBox, second: BBox) -> bool {
    (first.left.0 - second.left.0).abs() <= RULE_TOUCH_TOLERANCE
        && (first.right.0 - second.right.0).abs() <= RULE_TOUCH_TOLERANCE
        && (first.bottom.0 - second.bottom.0).abs() <= RULE_TOUCH_TOLERANCE
        && (first.top.0 - second.top.0).abs() <= RULE_TOUCH_TOLERANCE
}

pub fn identify_cross_layout_indices(nodes: &[LayoutNode], beta: f32) -> Vec<usize> {
    let items: Vec<SortItem> = nodes
        .iter()
        .enumerate()
        .map(|(i, n)| SortItem::from_node(n, i))
        .collect();
    let mask = identify_cross_layout_mask(&items, beta);
    mask.into_iter()
        .enumerate()
        .filter_map(|(i, hit)| hit.then_some(i))
        .collect()
}

fn identify_cross_layout_mask(items: &[SortItem], beta: f32) -> Vec<bool> {
    let mut mask = vec![false; items.len()];
    if items.len() < 3 || !beta.is_finite() || beta <= 0.0 {
        return mask;
    }
    let all_indices: Vec<usize> = (0..items.len()).collect();
    let Some(region) = items_bounding_region(&all_indices, items) else {
        return mask;
    };
    let region_width = region.width().0;
    if region_width <= 0.0 {
        return mask;
    }
    let ref_width = reference_column_width(items, region_width);
    if ref_width <= 0.0 {
        return mask;
    }
    let threshold = (beta * ref_width).max(region_width * MIN_CROSS_LAYOUT_REGION_WIDTH_RATIO);
    let min_neighbor_width = region_width * NARROW_ELEMENT_WIDTH_RATIO;
    for (idx, item) in items.iter().enumerate() {
        if item.bbox.width().0 >= threshold
            && !has_side_by_side_neighbor(idx, items, min_neighbor_width)
            && items_span_disjoint_columns(idx, items, MIN_OVERLAP_COUNT)
        {
            mask[idx] = true;
        }
    }
    mask
}

fn has_side_by_side_neighbor(index: usize, items: &[SortItem], min_width: f32) -> bool {
    let target = items[index].bbox;
    items.iter().enumerate().any(|(idx, other)| {
        if idx == index || other.is_line_art || other.bbox.width().0 < min_width {
            return false;
        }
        let b = other.bbox;
        let horizontally_disjoint = target.right.0 <= b.left.0 + GUTTER_EDGE_TOLERANCE
            || b.right.0 <= target.left.0 + GUTTER_EDGE_TOLERANCE;
        let vertically_overlapping = target.bottom.0 < b.top.0 && b.bottom.0 < target.top.0;
        horizontally_disjoint && vertically_overlapping
    })
}

fn reference_column_width(items: &[SortItem], region_width: f32) -> f32 {
    let min_width = region_width * NARROW_ELEMENT_WIDTH_RATIO;
    let mut widths: Vec<f32> = items
        .iter()
        .filter(|item| !item.is_line_art && item.bbox.width().0 >= min_width)
        .map(|item| item.bbox.width().0)
        .collect();
    if widths.is_empty() {
        widths = items
            .iter()
            .map(|item| item.bbox.width().0)
            .filter(|&w| w > 0.0)
            .collect();
    }
    if widths.is_empty() {
        return 0.0;
    }
    widths.sort_by(f32::total_cmp);
    let mid = widths.len() / 2;
    if widths.len() % 2 == 1 {
        widths[mid]
    } else {
        (widths[mid - 1] + widths[mid]) * 0.5
    }
}

fn items_span_disjoint_columns(index: usize, items: &[SortItem], min_count: usize) -> bool {
    let target_box = items[index].bbox;
    let mut overlapped = Vec::new();
    for (idx, other) in items.iter().enumerate() {
        if idx != index
            && calculate_horizontal_overlap_ratio(target_box, other.bbox) >= OVERLAP_THRESHOLD
        {
            overlapped.push(idx);
        }
    }
    if overlapped.len() < min_count {
        return false;
    }
    let non_art: Vec<usize> = overlapped
        .iter()
        .copied()
        .filter(|&idx| !items[idx].is_line_art)
        .collect();
    let pool = if non_art.len() >= 2 {
        &non_art
    } else {
        &overlapped
    };
    for i in 0..pool.len() {
        let a = items[pool[i]].bbox;
        for &j_idx in &pool[i + 1..] {
            let b = items[j_idx].bbox;
            let horizontally_disjoint = a.right.0 <= b.left.0 + GUTTER_EDGE_TOLERANCE
                || b.right.0 <= a.left.0 + GUTTER_EDGE_TOLERANCE;
            let vertically_overlapping = a.bottom.0 < b.top.0 && b.bottom.0 < a.top.0;
            if horizontally_disjoint && vertically_overlapping {
                return true;
            }
        }
    }
    false
}

pub fn has_minimum_overlaps(index: usize, nodes: &[LayoutNode], min_count: usize) -> bool {
    let Some(target) = nodes.get(index) else {
        return false;
    };
    let target_box = target.bbox();
    let mut count = 0;
    for (idx, other) in nodes.iter().enumerate() {
        if idx == index {
            continue;
        }
        if calculate_horizontal_overlap_ratio(target_box, other.bbox()) >= OVERLAP_THRESHOLD {
            count += 1;
            if count >= min_count {
                return true;
            }
        }
    }
    false
}

pub fn calculate_horizontal_overlap_ratio(box1: BBox, box2: BBox) -> f32 {
    let overlap = box1.horizontal_overlap(box2);
    if overlap <= 0.0 {
        return 0.0;
    }
    let smaller = box1.width().0.min(box2.width().0);
    if smaller > 0.0 {
        overlap / smaller
    } else {
        0.0
    }
}

pub fn compute_density_ratio(nodes: &[LayoutNode]) -> f32 {
    if nodes.is_empty() {
        return 1.0;
    }
    let Some(region) = calculate_bounding_region(nodes) else {
        return 1.0;
    };
    let region_area = region.area();
    if region_area <= 0.0 {
        return 1.0;
    }
    (calculate_total_area(nodes) / region_area).min(1.0)
}

pub fn calculate_bounding_region(nodes: &[LayoutNode]) -> Option<BBox> {
    let mut iter = nodes.iter().map(Bounded::bbox);
    let first = iter.next()?;
    let merged = iter.fold(first, BBox::union);
    (!merged.is_empty()).then_some(merged)
}

pub fn calculate_total_area(nodes: &[LayoutNode]) -> f32 {
    nodes.iter().map(|n| n.bbox().area()).sum()
}

fn compute_items_density_ratio(indices: &[usize], items: &[SortItem]) -> f32 {
    if indices.is_empty() {
        return 1.0;
    }
    let Some(region) = items_bounding_region(indices, items) else {
        return 1.0;
    };
    let region_area = region.area();
    if region_area <= 0.0 {
        return 1.0;
    }
    let total: f32 = indices.iter().map(|&i| items[i].bbox.area()).sum();
    (total / region_area).min(1.0)
}

fn items_bounding_region(indices: &[usize], items: &[SortItem]) -> Option<BBox> {
    let mut iter = indices.iter().map(|&i| items[i].bbox);
    let first = iter.next()?;
    Some(iter.fold(first, BBox::union))
}

fn recursive_segment(
    indices: Vec<usize>,
    items: &[SortItem],
    prefer_horizontal: bool,
) -> Vec<usize> {
    if indices.len() <= 1 {
        return indices;
    }
    let mut h_cut = find_best_horizontal_cut(&indices, items);
    let v_cut = find_best_vertical_cut(&indices, items);
    let has_h = h_cut.gap >= MIN_GAP_THRESHOLD;
    let has_v = v_cut.gap >= MIN_GAP_THRESHOLD;

    let use_horizontal = if has_h && has_v {
        let prefer_h = h_cut.gap > v_cut.gap
            && !is_gap_between_paragraphs_of_columns(&indices, items, v_cut, h_cut)
            && !is_gap_inside_section_of_one_column(&indices, items, v_cut, h_cut);
        if prefer_h {
            let gutter = find_column_gutter(&indices, items);
            match find_horizontal_cut_outside_columns(&indices, items, h_cut, gutter) {
                Some(outside) => {
                    h_cut = outside;
                    true
                }
                None => return segment_columns_first(indices, items, gutter, prefer_horizontal),
            }
        } else {
            false
        }
    } else if has_h {
        if let Some(ordered) =
            try_split_backbone_columns(&indices, items, Some(h_cut), prefer_horizontal)
        {
            return ordered;
        }
        h_cut = find_cut_that_uncovers_columns(&indices, items, h_cut);
        true
    } else if has_v {
        if let Some(banner_cut) = find_top_banner_cut_above_sidebar(&indices, items, v_cut) {
            h_cut = banner_cut;
            true
        } else {
            false
        }
    } else {
        return segment_when_blocked(indices, items, prefer_horizontal);
    };

    let groups = if use_horizontal {
        split_indices_by_horizontal_cut(&indices, items, h_cut.position)
    } else {
        split_indices_by_vertical_cut(&indices, items, v_cut.position)
    };
    if groups.len() <= 1 {
        return sort_indices_by_y_then_x(indices, items);
    }
    if !use_horizontal && groups.len() == 2 {
        if is_margin_number_toc(&groups[0], &groups[1], items) {
            return sort_margin_toc_rows(&groups[0], &groups[1], items, true);
        }
        if is_margin_number_toc(&groups[1], &groups[0], items) {
            return sort_margin_toc_rows(&groups[1], &groups[0], items, false);
        }
    }
    let mut out = Vec::with_capacity(indices.len());
    for group in groups {
        out.extend(recursive_segment(group, items, prefer_horizontal));
    }
    out
}

fn is_margin_number_toc(numbers: &[usize], titles: &[usize], items: &[SortItem]) -> bool {
    let mut num_items: Vec<(f32, u32, BBox)> = numbers
        .iter()
        .copied()
        .filter(|&i| !items[i].is_line_art)
        .filter_map(|i| {
            items[i]
                .toc_page_number
                .map(|n| (items[i].center_y(), n, items[i].bbox))
        })
        .collect();
    let num_text_count = numbers.iter().filter(|&&i| !items[i].is_line_art).count();
    let title_boxes: Vec<BBox> = titles
        .iter()
        .copied()
        .filter(|&i| !items[i].is_line_art)
        .map(|i| items[i].bbox)
        .collect();
    if num_text_count < 3 || num_items.len() != num_text_count || title_boxes.len() < 3 {
        return false;
    }
    num_items.sort_by(|a, b| b.0.total_cmp(&a.0));
    if !num_items.windows(2).all(|w| w[1].1 >= w[0].1) {
        return false;
    }
    let num_max_w = num_items
        .iter()
        .map(|(_, _, b)| b.width().0)
        .fold(0.0_f32, f32::max);
    let title_max_w = title_boxes
        .iter()
        .map(|b| b.width().0)
        .fold(0.0_f32, f32::max);
    if title_max_w <= 0.0 || num_max_w > title_max_w * 0.25 {
        return false;
    }
    let aligned_count = num_items
        .iter()
        .filter(|(_, _, nb)| {
            title_boxes
                .iter()
                .any(|tb| nb.bottom.0 < tb.top.0 && tb.bottom.0 < nb.top.0)
        })
        .count();
    aligned_count >= num_items.len().min(3)
}

fn sort_margin_toc_rows(
    numbers: &[usize],
    titles: &[usize],
    items: &[SortItem],
    numbers_first: bool,
) -> Vec<usize> {
    let mut anchors: Vec<usize> = numbers
        .iter()
        .copied()
        .filter(|&i| !items[i].is_line_art)
        .collect();
    anchors.sort_by(|&a, &b| items[b].bbox.top.0.total_cmp(&items[a].bbox.top.0));

    let mut buckets: Vec<Vec<usize>> = vec![Vec::new(); anchors.len()];
    let mut above_first: Vec<usize> = Vec::new();
    let mut line_arts: Vec<usize> = Vec::new();

    for &idx in numbers.iter().chain(titles.iter()) {
        if items[idx].is_line_art {
            line_arts.push(idx);
            continue;
        }
        if anchors.contains(&idx) {
            continue;
        }
        let item_box = items[idx].bbox;
        let first_top = items[anchors[0]].bbox.top.0;
        if item_box.bottom.0 > first_top + 12.0 {
            above_first.push(idx);
            continue;
        }
        let chosen = if numbers_first {
            let mut c = 0usize;
            for (pos, &anchor) in anchors.iter().enumerate() {
                if items[anchor].bbox.top.0 + 6.0 >= item_box.top.0 {
                    c = pos;
                }
            }
            c
        } else {
            let item_cy = items[idx].center_y();
            anchors
                .iter()
                .enumerate()
                .min_by(|&(_, &a), &(_, &b)| {
                    (items[a].center_y() - item_cy)
                        .abs()
                        .total_cmp(&(items[b].center_y() - item_cy).abs())
                })
                .map_or(0, |(pos, _)| pos)
        };
        buckets[chosen].push(idx);
    }

    let mut out = Vec::with_capacity(numbers.len() + titles.len());
    out.extend(sort_indices_by_y_then_x(above_first, items));
    for (anchor, mut row_items) in anchors.into_iter().zip(buckets) {
        row_items = sort_indices_by_y_then_x(row_items, items);
        if numbers_first {
            out.push(anchor);
            out.extend(row_items);
        } else {
            out.extend(row_items);
            out.push(anchor);
        }
    }
    out.extend(line_arts);
    out
}

/// Detect a multi-column top banner (e.g. IRS Form W-4 header) sitting cleanly above a narrow left
/// sidebar + main body when the horizontal gap below the banner is slightly smaller than
/// `MIN_GAP_THRESHOLD` (e.g. 2–5pt) so XY-cut does not push the banner title below the sidebar.
fn find_top_banner_cut_above_sidebar(
    indices: &[usize],
    items: &[SortItem],
    v_cut: CutInfo,
) -> Option<CutInfo> {
    let region = indices.iter().map(|&i| items[i].bbox).reduce(BBox::union)?;
    let region_w = region.width().0;
    let region_h = region.height().0;
    if region_w <= 0.0 || region_h < 200.0 {
        return None;
    }
    // Only applies when the vertical cut separates a narrow left sidebar (< 28% of region width).
    let left_ratio = (v_cut.position - region.left.0) / region_w;
    if !(0.08..=0.28).contains(&left_ratio) {
        return None;
    }
    // Search for a clean horizontal cut in the top 22% of the region with gap >= 2.0pt.
    let min_cut_y = region.top.0 - region_h * 0.22;
    let mut sorted_by_top: Vec<usize> = indices
        .iter()
        .copied()
        .filter(|&i| !items[i].is_line_art)
        .collect();
    if sorted_by_top.len() < 4 {
        return None;
    }
    sorted_by_top.sort_by(|&a, &b| items[b].bbox.top.0.total_cmp(&items[a].bbox.top.0));

    let mut running_bottom = items[sorted_by_top[0]].bbox.bottom.0;
    let mut above_has_left = false;
    let mut above_has_right = false;
    let mut above_has_large_title = false;
    let mut best_cut: Option<CutInfo> = None;

    for (pos, &idx) in sorted_by_top.iter().enumerate() {
        let item = items[idx];
        if pos > 0 {
            let gap = running_bottom - item.bbox.top.0;
            let cut_y = 0.5 * (running_bottom + item.bbox.top.0);
            if gap >= 2.0
                && cut_y >= min_cut_y
                && above_has_left
                && above_has_right
                && above_has_large_title
            {
                // Verify below also spans across the vertical cut (sidebar + body).
                let below = &sorted_by_top[pos..];
                let below_left = below
                    .iter()
                    .any(|&j| items[j].bbox.right.0 <= v_cut.position + 1.0);
                let below_right = below
                    .iter()
                    .any(|&j| items[j].bbox.left.0 >= v_cut.position - 1.0);
                if below_left && below_right {
                    best_cut = Some(CutInfo {
                        position: cut_y,
                        gap,
                    });
                    break;
                }
            }
        }
        if item.bbox.right.0 <= v_cut.position + 1.0 {
            above_has_left = true;
        }
        if item.bbox.left.0 >= v_cut.position - 1.0 {
            above_has_right = true;
            if item.font_size.is_some_and(|fs| fs >= 13.0) {
                above_has_large_title = true;
            }
        }
        running_bottom = running_bottom.min(item.bbox.bottom.0);
    }
    best_cut
}

fn segment_when_blocked(
    indices: Vec<usize>,
    items: &[SortItem],
    prefer_horizontal: bool,
) -> Vec<usize> {
    if indices.len() < 4 {
        return sort_indices_by_y_then_x(indices, items);
    }
    if let Some((foreground, containers)) = extract_background_containers(&indices, items) {
        let sorted_fg = recursive_segment(foreground, items, prefer_horizontal);
        return merge_cross_layout_indices(sorted_fg, containers, items);
    }
    if let Some(h_cut) = find_small_h_cut_unlocking_columns(&indices, items) {
        let groups = split_indices_by_horizontal_cut(&indices, items, h_cut.position);
        if groups.len() > 1 {
            let mut out = Vec::with_capacity(indices.len());
            for group in groups {
                out.extend(recursive_segment(group, items, prefer_horizontal));
            }
            return out;
        }
    }
    if let Some((remaining, straddlers)) = extract_local_gutter_straddlers(&indices, items) {
        return sort_with_cross_layout_bands(
            remaining,
            straddlers,
            items,
            DEFAULT_DENSITY_THRESHOLD,
        );
    }
    if let Some(ordered) = try_split_backbone_columns(&indices, items, None, prefer_horizontal) {
        return ordered;
    }
    sort_indices_by_y_then_x(indices, items)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ColumnVisualPlacement {
    Left,
    Right,
    Straddler,
}

fn classify_visual_against_gutter(bbox: BBox, gutter: CutInfo) -> ColumnVisualPlacement {
    if bbox.right.0 <= gutter.end() + 1.0 {
        return ColumnVisualPlacement::Left;
    }
    if bbox.left.0 >= gutter.start() - 1.0 {
        return ColumnVisualPlacement::Right;
    }
    let width = bbox.width().0.max(1.0);
    let left_span = (gutter.start() - bbox.left.0).max(0.0);
    let right_span = (bbox.right.0 - gutter.end()).max(0.0);
    let left_intrusion = (bbox.right.0 - gutter.start()).max(0.0);
    let right_intrusion = (gutter.end() - bbox.left.0).max(0.0);
    if left_span >= width * 0.75 && left_intrusion <= 36.0 {
        ColumnVisualPlacement::Left
    } else if right_span >= width * 0.75 && right_intrusion <= 36.0 {
        ColumnVisualPlacement::Right
    } else {
        ColumnVisualPlacement::Straddler
    }
}

struct BackbonePartition {
    left: Vec<usize>,
    right: Vec<usize>,
    straddlers: Vec<usize>,
}

fn partition_items_by_backbone_gutter(
    indices: &[usize],
    items: &[SortItem],
    gutter: CutInfo,
) -> Option<BackbonePartition> {
    let mut left = Vec::new();
    let mut right = Vec::new();
    let mut straddlers = Vec::new();
    for &idx in indices {
        let item = items[idx];
        let b = item.bbox;
        if !item.is_image && !item.is_line_art {
            if b.right.0 <= gutter.start() + 1.0 {
                left.push(idx);
            } else if b.left.0 >= gutter.end() - 1.0 {
                right.push(idx);
            } else {
                return None;
            }
        } else {
            match classify_visual_against_gutter(b, gutter) {
                ColumnVisualPlacement::Left => left.push(idx),
                ColumnVisualPlacement::Right => right.push(idx),
                ColumnVisualPlacement::Straddler => straddlers.push(idx),
            }
        }
    }
    (!left.is_empty() && !right.is_empty()).then_some(BackbonePartition {
        left,
        right,
        straddlers,
    })
}

fn try_split_backbone_columns(
    indices: &[usize],
    items: &[SortItem],
    blocking_h_cut: Option<CutInfo>,
    prefer_horizontal: bool,
) -> Option<Vec<usize>> {
    if !indices.iter().any(|&i| items[i].is_image) {
        return None;
    }
    let backbone: Vec<usize> = indices
        .iter()
        .copied()
        .filter(|&i| !items[i].is_image && !items[i].is_line_art)
        .collect();
    if backbone.len() < 4 {
        return None;
    }
    let gutter = find_best_vertical_cut(&backbone, items);
    if gutter.gap < MIN_GAP_THRESHOLD
        || !gutter_separates_parallel_columns(&backbone, items, gutter)
    {
        return None;
    }
    let part = partition_items_by_backbone_gutter(indices, items, gutter)?;
    if part.straddlers.is_empty() {
        if let Some(h_cut) = blocking_h_cut
            && h_cut.gap > gutter.gap * 2.0
            && h_cut.gap >= 36.0
            && !is_gap_between_paragraphs_of_columns(&backbone, items, gutter, h_cut)
        {
            return None;
        }
        let mut out = Vec::with_capacity(indices.len());
        out.extend(recursive_segment(part.left, items, prefer_horizontal));
        out.extend(recursive_segment(part.right, items, prefer_horizontal));
        return Some(out);
    }
    if part.straddlers.len() > 2 {
        return None;
    }
    let mut remaining = Vec::with_capacity(part.left.len() + part.right.len());
    remaining.extend(part.left);
    remaining.extend(part.right);
    Some(sort_with_cross_layout_bands(
        remaining,
        part.straddlers,
        items,
        DEFAULT_DENSITY_THRESHOLD,
    ))
}

fn extract_background_containers(
    indices: &[usize],
    items: &[SortItem],
) -> Option<(Vec<usize>, Vec<usize>)> {
    let mut containers = Vec::new();
    let mut foreground = Vec::new();
    for &idx in indices {
        if is_background_container_in_region(idx, indices, items) {
            containers.push(idx);
        } else {
            foreground.push(idx);
        }
    }
    if containers.is_empty() || foreground.is_empty() {
        None
    } else {
        Some((foreground, containers))
    }
}

fn is_background_container_in_region(
    candidate: usize,
    indices: &[usize],
    items: &[SortItem],
) -> bool {
    let item = items[candidate];
    if !item.is_image && !item.is_line_art {
        return false;
    }
    let mut covered_boxes = Vec::new();
    for &other_idx in indices {
        if other_idx == candidate {
            continue;
        }
        let other = items[other_idx];
        if other.is_image || other.is_line_art {
            continue;
        }
        if other.bbox.overlap_ratio(item.bbox) >= 0.5 {
            covered_boxes.push(other.bbox);
        }
    }
    if covered_boxes.len() < 3 {
        return false;
    }
    for i in 0..covered_boxes.len() {
        let a = covered_boxes[i];
        for &b in &covered_boxes[i + 1..] {
            let h_disjoint = a.right.0 <= b.left.0 || b.right.0 <= a.left.0;
            let v_disjoint = a.top.0 <= b.bottom.0 || b.top.0 <= a.bottom.0;
            if h_disjoint || v_disjoint {
                return true;
            }
        }
    }
    false
}

fn find_small_h_cut_unlocking_columns(indices: &[usize], items: &[SortItem]) -> Option<CutInfo> {
    let mut best: Option<(f32, CutInfo)> = None;
    for gap in find_horizontal_gaps(indices, items) {
        if gap.gap <= 0.0 {
            continue;
        }
        let groups = split_indices_by_horizontal_cut(indices, items, gap.position);
        if groups.len() != 2 {
            continue;
        }
        let score = unlocked_column_gutter_score(&groups[0], &groups[1], items)
            .max(unlocked_column_gutter_score(&groups[1], &groups[0], items));
        if score >= MIN_GAP_THRESHOLD && best.is_none_or(|(s, _)| score > s) {
            best = Some((score, gap));
        }
    }
    best.map(|(_, cut)| cut)
}

fn unlocked_column_gutter_score(band: &[usize], others: &[usize], items: &[SortItem]) -> f32 {
    if band.is_empty() || others.len() < 2 {
        return 0.0;
    }
    let gutter = find_best_vertical_cut(others, items);
    if gutter.gap < MIN_GAP_THRESHOLD || !gutter_separates_parallel_columns(others, items, gutter) {
        return 0.0;
    }
    let straddles = band.iter().any(|&idx| {
        let b = items[idx].bbox;
        b.left.0 < gutter.start() && b.right.0 > gutter.end()
    });
    if straddles { gutter.gap } else { 0.0 }
}

fn extract_local_gutter_straddlers(
    indices: &[usize],
    items: &[SortItem],
) -> Option<(Vec<usize>, Vec<usize>)> {
    let mut right_edges: Vec<f32> = indices
        .iter()
        .filter(|&&i| !items[i].is_line_art)
        .map(|&i| items[i].bbox.right.0)
        .collect();
    right_edges.sort_by(f32::total_cmp);
    right_edges.dedup_by(|a, b| (*a - *b).abs() <= 1.0);
    let mut best: Option<(f32, Vec<usize>, Vec<usize>)> = None;
    for &x_l in &right_edges {
        let Some(x_r) = indices
            .iter()
            .filter(|&&i| !items[i].is_line_art && items[i].bbox.left.0 >= x_l + MIN_GAP_THRESHOLD)
            .map(|&i| items[i].bbox.left.0)
            .min_by(f32::total_cmp)
        else {
            continue;
        };
        let gutter = CutInfo {
            position: 0.5 * (x_l + x_r),
            gap: x_r - x_l,
        };
        let mut remaining = Vec::with_capacity(indices.len());
        let mut straddlers = Vec::new();
        for &idx in indices {
            let b = items[idx].bbox;
            if b.left.0 < gutter.start() && b.right.0 > gutter.end() {
                straddlers.push(idx);
            } else {
                remaining.push(idx);
            }
        }
        if !straddlers.is_empty()
            && straddlers.len() <= 2
            && remaining.len() >= 4
            && gutter_separates_parallel_columns(&remaining, items, gutter)
            && best.as_ref().is_none_or(|(g, _, _)| gutter.gap > *g)
        {
            best = Some((gutter.gap, remaining, straddlers));
        }
    }
    best.map(|(_, remaining, straddlers)| (remaining, straddlers))
}

fn is_gap_between_paragraphs_of_columns(
    indices: &[usize],
    items: &[SortItem],
    v_cut: CutInfo,
    h_cut: CutInfo,
) -> bool {
    let mut lowest_above: [Option<usize>; 2] = [None, None];
    let mut highest_below: [Option<usize>; 2] = [None, None];
    for &idx in indices {
        let item = items[idx];
        let side = usize::from(item.center_x() >= v_cut.position);
        if item.center_y() > h_cut.position {
            if lowest_above[side].is_none_or(|a| item.bbox.bottom.0 < items[a].bbox.bottom.0) {
                lowest_above[side] = Some(idx);
            }
        } else if highest_below[side].is_none_or(|b| item.bbox.top.0 > items[b].bbox.top.0) {
            highest_below[side] = Some(idx);
        }
    }
    for side in 0..2 {
        let (Some(above_idx), Some(below_idx)) = (lowest_above[side], highest_below[side]) else {
            return false;
        };
        let mut min_fs = f32::INFINITY;
        for idx in [above_idx, below_idx] {
            if let Some(fs) = items[idx].font_size {
                min_fs = min_fs.min(fs);
            }
        }
        let gap = items[above_idx].bbox.bottom.0 - items[below_idx].bbox.top.0;
        if !min_fs.is_finite() || gap > MAX_GAP_BETWEEN_PARAGRAPHS * min_fs {
            return false;
        }
    }
    true
}

fn is_gap_inside_section_of_one_column(
    indices: &[usize],
    items: &[SortItem],
    v_cut: CutInfo,
    h_cut: CutInfo,
) -> bool {
    let narrow_width = items_bounding_region(indices, items)
        .map_or(0.0, |region| region.width().0 * NARROW_ELEMENT_WIDTH_RATIO);
    let mut has_content_above = [false; 2];
    let mut has_heading_above = [false; 2];
    let mut has_wide = [false; 2];
    let mut highest_below: [Option<usize>; 2] = [None, None];
    for &idx in indices {
        let item = items[idx];
        let side = usize::from(item.center_x() >= v_cut.position);
        if !item.is_line_art && item.bbox.width().0 >= narrow_width {
            has_wide[side] = true;
        }
        if item.center_y() > h_cut.position {
            has_content_above[side] = true;
            has_heading_above[side] |= item.is_heading;
        } else if highest_below[side].is_none_or(|b| item.bbox.top.0 > items[b].bbox.top.0) {
            highest_below[side] = Some(idx);
        }
    }
    for side in 0..2 {
        if !has_content_above[side] || highest_below[side].is_none() || !has_wide[side] {
            return false;
        }
    }
    let left_heading = items[highest_below[0].unwrap()].is_heading;
    let right_heading = items[highest_below[1].unwrap()].is_heading;
    if left_heading == right_heading {
        return false;
    }
    has_heading_above[usize::from(left_heading)]
}

fn find_column_gutter(indices: &[usize], items: &[SortItem]) -> CutInfo {
    let wide = without_narrow_indices(indices, items);
    if wide.len() >= 2 {
        find_vertical_cut_by_edges(&wide, items)
    } else {
        CutInfo::ZERO
    }
}

fn find_horizontal_cut_outside_columns(
    indices: &[usize],
    items: &[SortItem],
    h_cut: CutInfo,
    gutter: CutInfo,
) -> Option<CutInfo> {
    let Some(shorter_end) = find_shorter_column_end_if_gap_inside(indices, items, h_cut, gutter)
    else {
        return Some(h_cut);
    };
    let section_cut = largest_gap(&find_horizontal_gaps(indices, items), shorter_end);
    if section_cut.gap >= MIN_GAP_THRESHOLD && section_cut.gap > gutter.gap {
        Some(section_cut)
    } else {
        None
    }
}

fn find_shorter_column_end_if_gap_inside(
    indices: &[usize],
    items: &[SortItem],
    h_cut: CutInfo,
    gutter: CutInfo,
) -> Option<f32> {
    if gutter.gap < MIN_GAP_THRESHOLD {
        return None;
    }
    let mut left = Vec::new();
    let mut right = Vec::new();
    for &idx in indices {
        if is_left_of_gutter(items[idx], gutter) {
            left.push(idx);
        } else if is_right_of_gutter(items[idx], gutter) {
            right.push(idx);
        }
    }
    if left.is_empty() || right.is_empty() {
        return None;
    }
    let left_region = items_bounding_region(&left, items)?;
    let right_region = items_bounding_region(&right, items)?;
    let left_is_longer = left_region.bottom.0 < right_region.bottom.0;
    let (longer_col, longer_region, shorter_end) = if left_is_longer {
        (&left, left_region, right_region.bottom.0)
    } else {
        (&right, right_region, left_region.bottom.0)
    };
    let cut_y = h_cut.position;
    let min_width = items_bounding_region(indices, items)?.width().0 * NARROW_ELEMENT_WIDTH_RATIO;
    if shorter_end < cut_y
        || longer_region.top.0 < cut_y
        || !has_wide_element_below(longer_col, items, cut_y, min_width)
    {
        return None;
    }
    for gap in find_horizontal_gaps(longer_col, items) {
        if gap.start() < shorter_end && gap.gap >= gutter.gap {
            let continuation = shorter_end - gap.end();
            return (continuation >= gap.gap).then_some(shorter_end);
        }
    }
    None
}

fn has_wide_element_below(
    indices: &[usize],
    items: &[SortItem],
    cut_y: f32,
    min_width: f32,
) -> bool {
    indices
        .iter()
        .any(|&i| items[i].center_y() <= cut_y && items[i].bbox.width().0 >= min_width)
}

fn find_cut_that_uncovers_columns(
    indices: &[usize],
    items: &[SortItem],
    largest_cut: CutInfo,
) -> CutInfo {
    let valid_gaps: Vec<CutInfo> = find_horizontal_gaps(indices, items)
        .into_iter()
        .filter(|g| g.gap >= MIN_GAP_THRESHOLD)
        .collect();
    if valid_gaps.len() < 2 {
        return largest_cut;
    }
    let first_gap = valid_gaps[0];
    let last_gap = *valid_gaps.last().unwrap();
    let mut top = Vec::new();
    let mut bottom = Vec::new();
    let mut middle = Vec::new();
    for &idx in indices {
        let cy = items[idx].center_y();
        if cy > first_gap.position {
            top.push(idx);
        } else if cy <= last_gap.position {
            bottom.push(idx);
        } else {
            middle.push(idx);
        }
    }
    let mid_and_bot = concat_slices(&middle, &bottom);
    if lies_across_gutter_of_others(&top, &mid_and_bot, items, largest_cut.gap) {
        return first_gap;
    }
    let top_and_mid = concat_slices(&top, &middle);
    if lies_across_gutter_of_others(&bottom, &top_and_mid, items, largest_cut.gap) {
        return last_gap;
    }
    let top_and_bot = concat_slices(&top, &bottom);
    if lies_across_gutter_of_others(&top_and_bot, &middle, items, largest_cut.gap) {
        first_gap
    } else {
        largest_cut
    }
}

fn lies_across_gutter_of_others(
    band: &[usize],
    others: &[usize],
    items: &[SortItem],
    largest_h_gap: f32,
) -> bool {
    if band.is_empty() || others.len() < 2 {
        return false;
    }
    let gutter = find_best_vertical_cut(others, items);
    if gutter.gap < MIN_GAP_THRESHOLD {
        return false;
    }
    if is_line_art_with_contents(band, items) {
        return band.iter().all(|&idx| {
            let item = items[idx];
            !item.is_line_art
                || (item.bbox.right.0 > gutter.start() && item.bbox.left.0 < gutter.end())
        });
    }
    gutter.gap > largest_h_gap
        && gutter_separates_parallel_columns(others, items, gutter)
        && band.iter().any(|&idx| {
            let bbox = items[idx].bbox;
            bbox.left.0 < gutter.start() && bbox.right.0 > gutter.end()
        })
}

fn gutter_separates_parallel_columns(
    indices: &[usize],
    items: &[SortItem],
    gutter: CutInfo,
) -> bool {
    let mut left_boxes = Vec::new();
    let mut right_boxes = Vec::new();
    for &idx in indices {
        let item = items[idx];
        if item.is_line_art {
            continue;
        }
        if is_left_of_gutter(item, gutter) {
            left_boxes.push(item.bbox);
        } else if is_right_of_gutter(item, gutter) {
            right_boxes.push(item.bbox);
        }
    }
    left_boxes.iter().any(|&a| {
        right_boxes
            .iter()
            .any(|&b| a.bottom.0 < b.top.0 && b.bottom.0 < a.top.0)
    })
}

fn is_line_art_with_contents(band: &[usize], items: &[SortItem]) -> bool {
    band.iter().all(|&idx| {
        items[idx].is_line_art
            || band.iter().any(|&other| {
                items[other].is_line_art
                    && items[other].bbox.left.0 <= items[idx].bbox.left.0
                    && items[other].bbox.right.0 >= items[idx].bbox.right.0
                    && items[other].bbox.bottom.0 <= items[idx].bbox.bottom.0
                    && items[other].bbox.top.0 >= items[idx].bbox.top.0
            })
    })
}

fn concat_slices(first: &[usize], second: &[usize]) -> Vec<usize> {
    let mut out = Vec::with_capacity(first.len() + second.len());
    out.extend_from_slice(first);
    out.extend_from_slice(second);
    out
}

fn segment_columns_first(
    indices: Vec<usize>,
    items: &[SortItem],
    gutter: CutInfo,
    prefer_horizontal: bool,
) -> Vec<usize> {
    let mut columns = Vec::new();
    let mut in_gutter = Vec::new();
    for idx in indices {
        if is_inside_gutter(items[idx], gutter) {
            in_gutter.push(idx);
        } else {
            columns.push(idx);
        }
    }
    let groups = split_indices_by_vertical_cut(&columns, items, gutter.position);
    let sorted_columns = if groups.len() == 2 && is_margin_number_toc(&groups[0], &groups[1], items)
    {
        sort_margin_toc_rows(&groups[0], &groups[1], items, true)
    } else if groups.len() == 2 && is_margin_number_toc(&groups[1], &groups[0], items) {
        sort_margin_toc_rows(&groups[1], &groups[0], items, false)
    } else {
        let mut out = Vec::with_capacity(columns.len());
        for group in groups {
            out.extend(recursive_segment(group, items, prefer_horizontal));
        }
        out
    };
    merge_cross_layout_indices(sorted_columns, in_gutter, items)
}

fn is_left_of_gutter(item: SortItem, gutter: CutInfo) -> bool {
    item.bbox.right.0 <= gutter.start() + GUTTER_EDGE_TOLERANCE
}

fn is_right_of_gutter(item: SortItem, gutter: CutInfo) -> bool {
    item.bbox.left.0 >= gutter.end() - GUTTER_EDGE_TOLERANCE
}

fn is_inside_gutter(item: SortItem, gutter: CutInfo) -> bool {
    item.bbox.left.0 >= gutter.start() - GUTTER_EDGE_TOLERANCE
        && item.bbox.right.0 <= gutter.end() + GUTTER_EDGE_TOLERANCE
}

fn find_best_vertical_cut(indices: &[usize], items: &[SortItem]) -> CutInfo {
    if indices.len() < 2 {
        return CutInfo::ZERO;
    }
    let edge_cut = find_vertical_cut_by_edges(indices, items);
    if edge_cut.gap >= MIN_GAP_THRESHOLD {
        return edge_cut;
    }
    if indices.len() >= 3 {
        let filtered = without_narrow_indices(indices, items);
        if filtered.len() >= 2 && filtered.len() < indices.len() {
            let filtered_cut = find_vertical_cut_by_edges(&filtered, items);
            if filtered_cut.gap > edge_cut.gap && filtered_cut.gap >= MIN_GAP_THRESHOLD {
                return filtered_cut;
            }
        }
    }
    edge_cut
}

fn without_narrow_indices(indices: &[usize], items: &[SortItem]) -> Vec<usize> {
    let Some(region) = items_bounding_region(indices, items) else {
        return indices.to_vec();
    };
    let threshold = region.width().0 * NARROW_ELEMENT_WIDTH_RATIO;
    indices
        .iter()
        .copied()
        .filter(|&i| items[i].bbox.width().0 >= threshold)
        .collect()
}

fn find_vertical_cut_by_edges(indices: &[usize], items: &[SortItem]) -> CutInfo {
    let mut sorted = indices.to_vec();
    sorted.sort_by(|&a, &b| {
        items[a]
            .bbox
            .left
            .0
            .total_cmp(&items[b].bbox.left.0)
            .then_with(|| items[a].bbox.right.0.total_cmp(&items[b].bbox.right.0))
    });
    let mut best = CutInfo::ZERO;
    let mut prev_right: Option<f32> = None;
    for idx in sorted {
        let left = items[idx].bbox.left.0;
        let right = items[idx].bbox.right.0;
        if let Some(pr) = prev_right
            && left > pr
        {
            let gap = left - pr;
            if gap > best.gap {
                best = CutInfo {
                    position: (pr + left) * 0.5,
                    gap,
                };
            }
        }
        prev_right = Some(prev_right.map_or(right, |pr| pr.max(right)));
    }
    best
}

fn find_best_horizontal_cut(indices: &[usize], items: &[SortItem]) -> CutInfo {
    if indices.len() < 2 {
        return CutInfo::ZERO;
    }
    largest_gap(&find_horizontal_gaps(indices, items), f32::NEG_INFINITY)
}

fn find_horizontal_gaps(indices: &[usize], items: &[SortItem]) -> Vec<CutInfo> {
    let mut sorted = indices.to_vec();
    sorted.sort_by(|&a, &b| {
        items[b]
            .bbox
            .top
            .0
            .total_cmp(&items[a].bbox.top.0)
            .then_with(|| items[b].bbox.bottom.0.total_cmp(&items[a].bbox.bottom.0))
    });
    let mut gaps = Vec::new();
    let mut prev_bottom: Option<f32> = None;
    for idx in sorted {
        let top = items[idx].bbox.top.0;
        let bottom = items[idx].bbox.bottom.0;
        if let Some(pb) = prev_bottom
            && pb > top
        {
            gaps.push(CutInfo {
                position: (pb + top) * 0.5,
                gap: pb - top,
            });
        }
        prev_bottom = Some(prev_bottom.map_or(bottom, |pb| pb.min(bottom)));
    }
    gaps
}

fn largest_gap(gaps: &[CutInfo], lowest_start: f32) -> CutInfo {
    let mut largest = CutInfo::ZERO;
    for &gap in gaps {
        if gap.gap > largest.gap && gap.start() >= lowest_start {
            largest = gap;
        }
    }
    largest
}

pub fn split_by_horizontal_cut(nodes: Vec<LayoutNode>, cut_y: f32) -> Vec<Vec<LayoutNode>> {
    let mut above = Vec::new();
    let mut below = Vec::new();
    for node in nodes {
        if node.bbox().center().1.0 > cut_y {
            above.push(node);
        } else {
            below.push(node);
        }
    }
    let mut groups = Vec::new();
    if !above.is_empty() {
        groups.push(above);
    }
    if !below.is_empty() {
        groups.push(below);
    }
    groups
}

pub fn split_by_vertical_cut(nodes: Vec<LayoutNode>, cut_x: f32) -> Vec<Vec<LayoutNode>> {
    let mut left = Vec::new();
    let mut right = Vec::new();
    for node in nodes {
        if node.bbox().center().0.0 < cut_x {
            left.push(node);
        } else {
            right.push(node);
        }
    }
    let mut groups = Vec::new();
    if !left.is_empty() {
        groups.push(left);
    }
    if !right.is_empty() {
        groups.push(right);
    }
    groups
}

fn split_indices_by_horizontal_cut(
    indices: &[usize],
    items: &[SortItem],
    cut_y: f32,
) -> Vec<Vec<usize>> {
    let mut above = Vec::new();
    let mut below = Vec::new();
    for &idx in indices {
        if items[idx].center_y() > cut_y {
            above.push(idx);
        } else {
            below.push(idx);
        }
    }
    let mut groups = Vec::new();
    if !above.is_empty() {
        groups.push(above);
    }
    if !below.is_empty() {
        groups.push(below);
    }
    groups
}

fn split_indices_by_vertical_cut(
    indices: &[usize],
    items: &[SortItem],
    cut_x: f32,
) -> Vec<Vec<usize>> {
    let mut left = Vec::new();
    let mut right = Vec::new();
    for &idx in indices {
        if items[idx].center_x() < cut_x {
            left.push(idx);
        } else {
            right.push(idx);
        }
    }
    let mut groups = Vec::new();
    if !left.is_empty() {
        groups.push(left);
    }
    if !right.is_empty() {
        groups.push(right);
    }
    groups
}

pub fn merge_cross_layout_elements(
    sorted_main: Vec<LayoutNode>,
    cross_layout: Vec<LayoutNode>,
) -> Vec<LayoutNode> {
    if cross_layout.is_empty() {
        return sorted_main;
    }
    if sorted_main.is_empty() {
        return sort_nodes_by_y_then_x(cross_layout);
    }
    let sorted_cross = sort_nodes_by_y_then_x(cross_layout);
    let mut result = Vec::with_capacity(sorted_main.len() + sorted_cross.len());
    let mut main_iter = sorted_main.into_iter().peekable();
    let mut cross_iter = sorted_cross.into_iter().peekable();
    while main_iter.peek().is_some() || cross_iter.peek().is_some() {
        match (main_iter.peek(), cross_iter.peek()) {
            (Some(_), None) => result.push(main_iter.next().unwrap()),
            (None, Some(_)) => result.push(cross_iter.next().unwrap()),
            (Some(main_node), Some(cross_node)) => {
                if cross_node.bbox().top.0 >= main_node.bbox().top.0 {
                    result.push(cross_iter.next().unwrap());
                } else {
                    result.push(main_iter.next().unwrap());
                }
            }
            (None, None) => break,
        }
    }
    result
}

fn merge_cross_layout_indices(
    sorted_main: Vec<usize>,
    cross_layout: Vec<usize>,
    items: &[SortItem],
) -> Vec<usize> {
    if cross_layout.is_empty() {
        return sorted_main;
    }
    if sorted_main.is_empty() {
        return sort_indices_by_y_then_x(cross_layout, items);
    }
    let sorted_cross = sort_indices_by_y_then_x(cross_layout, items);
    let mut result = Vec::with_capacity(sorted_main.len() + sorted_cross.len());
    let (mut mi, mut ci) = (0, 0);
    while mi < sorted_main.len() || ci < sorted_cross.len() {
        let take_cross = if ci >= sorted_cross.len() {
            false
        } else if mi >= sorted_main.len() {
            true
        } else {
            items[sorted_cross[ci]].bbox.top.0 >= items[sorted_main[mi]].bbox.top.0
        };
        if take_cross {
            result.push(sorted_cross[ci]);
            ci += 1;
        } else {
            result.push(sorted_main[mi]);
            mi += 1;
        }
    }
    result
}

fn sort_indices_by_y_then_x(mut indices: Vec<usize>, items: &[SortItem]) -> Vec<usize> {
    indices.sort_by(|&a, &b| {
        items[b]
            .bbox
            .top
            .0
            .total_cmp(&items[a].bbox.top.0)
            .then_with(|| items[a].bbox.left.0.total_cmp(&items[b].bbox.left.0))
    });
    refine_adjacent_baseline_order(&mut indices, |&idx| {
        (items[idx].bbox, items[idx].top_baseline)
    });
    indices
}

fn node_top_baseline(node: &LayoutNode) -> Option<f32> {
    match node {
        LayoutNode::TextLine(line) => Some(line.baseline.0),
        LayoutNode::Paragraph(para) => para.first_line().map(|line| line.baseline.0),
        LayoutNode::Heading(heading) => heading.paragraph.first_line().map(|line| line.baseline.0),
        LayoutNode::Caption(caption) => caption.paragraph.first_line().map(|line| line.baseline.0),
        _ => None,
    }
}

fn sort_nodes_by_y_then_x(mut nodes: Vec<LayoutNode>) -> Vec<LayoutNode> {
    nodes.sort_by(|a, b| {
        b.bbox()
            .top
            .0
            .total_cmp(&a.bbox().top.0)
            .then_with(|| a.bbox().left.0.total_cmp(&b.bbox().left.0))
    });
    refine_adjacent_baseline_order(&mut nodes, |node| (node.bbox(), node_top_baseline(node)));
    nodes
}

fn refine_adjacent_baseline_order<T>(items: &mut [T], key: impl Fn(&T) -> (BBox, Option<f32>)) {
    if items.len() < 2 {
        return;
    }
    for _ in 0..items.len().min(6) {
        let mut swapped = false;
        for i in 0..items.len() - 1 {
            let (bbox_a, base_a) = key(&items[i]);
            let (bbox_b, base_b) = key(&items[i + 1]);
            if let (Some(ba), Some(bb)) = (base_a, base_b)
                && bbox_a.horizontal_overlap(bbox_b) > 0.0
                && (bbox_a.top.0 - bbox_b.top.0).abs() <= 14.0
                && bb > ba + 1.5
            {
                items.swap(i, i + 1);
                swapped = true;
            }
        }
        if !swapped {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        FontSize, LooseBBox, PageIndex, PaintOrder, Paragraph, Pt, Rgba, RotationDeg, StyledSpan,
        TextFormat, TextLine, TextRenderMode,
    };

    fn make_para(text: &str, l: f32, b: f32, r: f32, t: f32) -> LayoutNode {
        let bbox = BBox::new(l, b, r, t);
        let span = StyledSpan {
            text: text.to_string(),
            bbox,
            loose_bbox: LooseBBox::new(bbox),
            origin_x: Pt(l),
            baseline: Pt(b + 2.0),
            font_name: "Helvetica".to_string(),
            font_size: FontSize(10.0),
            font_weight: 400.0,
            is_bold: false,
            is_italic: false,
            is_monospace: false,
            rotation: RotationDeg(0.0),
            fill_color: Rgba::BLACK,
            stroke_color: None,
            render_mode: TextRenderMode::Fill,
            paint_order: PaintOrder::new(0),
            format: TextFormat::Normal,
            is_strikethrough: false,
            is_underlined: false,
            is_hidden: false,
            uri: None,
            symbol_ends: Vec::new(),
            glyph_boxes: Vec::new(),
            preceded_by_space: false,
            followed_by_space: false,
            ends_with_pdf_hyphen: false,
        };
        let line = TextLine::from_spans(PageIndex::from_zero_based(0), vec![span]).unwrap();
        LayoutNode::Paragraph(Paragraph::from_lines(vec![line]).unwrap())
    }

    #[test]
    fn encroaching_figure_does_not_interleave_parallel_columns() {
        let nodes = vec![
            make_para("L1", 215.0, 550.0, 380.0, 710.0),
            make_para("R1", 395.0, 620.0, 560.0, 710.0),
            make_para("L2", 215.0, 420.0, 380.0, 530.0),
            make_para("R2", 395.0, 378.0, 560.0, 600.0),
            make_para("L3", 215.0, 160.0, 380.0, 400.0),
            LayoutNode::Figure(crate::model::FigureNode::new_cropped(
                PageIndex::from_zero_based(0),
                BBox::new(382.0, 164.0, 562.0, 310.0),
                crate::model::FigureOrigin::VectorPlot,
            )),
        ];
        let sorted = sort(nodes);
        let texts: Vec<String> = sorted
            .iter()
            .filter_map(|n| match n {
                LayoutNode::Paragraph(p) => Some(p.text()),
                _ => None,
            })
            .collect();
        assert_eq!(texts, vec!["L1", "L2", "L3", "R1", "R2"]);
    }

    #[test]
    fn encroaching_figure_with_aligned_horizontal_gap_still_preserves_columns() {
        let nodes = vec![
            make_para("L1", 60.0, 520.0, 280.0, 680.0),
            make_para("R1", 310.0, 520.0, 540.0, 680.0),
            make_para("L2", 60.0, 320.0, 280.0, 500.0),
            make_para("R2", 310.0, 320.0, 540.0, 500.0),
            make_para("L3", 60.0, 120.0, 280.0, 300.0),
            LayoutNode::Figure(crate::model::FigureNode::new_cropped(
                PageIndex::from_zero_based(0),
                BBox::new(288.0, 130.0, 540.0, 290.0),
                crate::model::FigureOrigin::VectorPlot,
            )),
        ];
        let sorted = sort(nodes);
        let texts: Vec<String> = sorted
            .iter()
            .filter_map(|n| match n {
                LayoutNode::Paragraph(p) => Some(p.text()),
                _ => None,
            })
            .collect();
        assert_eq!(texts, vec!["L1", "L2", "L3", "R1", "R2"]);
    }

    #[test]
    fn straddling_wide_figure_acts_as_cross_band_between_columns() {
        let nodes = vec![
            make_para("L_TOP", 60.0, 560.0, 270.0, 700.0),
            make_para("R_TOP", 320.0, 560.0, 530.0, 700.0),
            LayoutNode::Figure(crate::model::FigureNode::new_cropped(
                PageIndex::from_zero_based(0),
                BBox::new(140.0, 360.0, 450.0, 520.0),
                crate::model::FigureOrigin::VectorPlot,
            )),
            make_para("L_BOT", 60.0, 150.0, 270.0, 320.0),
            make_para("R_BOT", 320.0, 150.0, 530.0, 320.0),
        ];
        let sorted = sort(nodes);
        let texts: Vec<String> = sorted
            .iter()
            .filter_map(|n| match n {
                LayoutNode::Paragraph(p) => Some(p.text()),
                LayoutNode::Figure(_) => Some("FIG".to_string()),
                _ => None,
            })
            .collect();
        assert_eq!(texts, vec!["L_TOP", "R_TOP", "FIG", "L_BOT", "R_BOT"]);
    }

    #[test]
    fn mixed_top_and_baseline_nodes_never_violate_total_order() {
        let mut nodes = Vec::new();
        for idx in 0..24 {
            let base = 500.0 - (idx % 4) as f32 * 4.0;
            let top = 510.0 + ((idx * 7) % 13) as f32;
            let left = (idx % 3) as f32 * 40.0;
            let bbox = BBox::new(left, base - 2.0, left + 90.0, top);
            let span = StyledSpan {
                text: format!("N{idx}"),
                bbox,
                loose_bbox: LooseBBox::new(bbox),
                origin_x: Pt(left),
                baseline: Pt(base),
                font_name: "Helvetica".to_string(),
                font_size: FontSize(10.0),
                font_weight: 400.0,
                is_bold: false,
                is_italic: false,
                is_monospace: false,
                rotation: RotationDeg(0.0),
                fill_color: Rgba::BLACK,
                stroke_color: None,
                render_mode: TextRenderMode::Fill,
                paint_order: PaintOrder::new(idx as u32),
                format: TextFormat::Normal,
                is_strikethrough: false,
                is_underlined: false,
                is_hidden: false,
                uri: None,
                symbol_ends: Vec::new(),
                glyph_boxes: Vec::new(),
                preceded_by_space: false,
                followed_by_space: false,
                ends_with_pdf_hyphen: false,
            };
            let line = TextLine::from_spans(PageIndex::from_zero_based(0), vec![span]).unwrap();
            nodes.push(LayoutNode::Paragraph(Paragraph::from_line(line)));
        }
        let sorted = sort_nodes_by_y_then_x(nodes);
        assert_eq!(sorted.len(), 24);
    }
}
