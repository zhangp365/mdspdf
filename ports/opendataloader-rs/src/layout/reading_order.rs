use crate::model::{
    BBox, Bounded, HeaderFooterKind, LayoutNode, LineArtNode, LineOrientation, VectorLine,
};

pub const DEFAULT_BETA: f32 = 2.0;
pub const DEFAULT_DENSITY_THRESHOLD: f32 = 0.9;
pub const OVERLAP_THRESHOLD: f32 = 0.1;
pub const MIN_OVERLAP_COUNT: usize = 2;
pub const MIN_GAP_THRESHOLD: f32 = 5.0;
pub const NARROW_ELEMENT_WIDTH_RATIO: f32 = 0.1;
pub const MAX_GAP_BETWEEN_PARAGRAPHS: f32 = 2.0;
pub const MAX_RULE_WIDTH: f32 = 2.0;
pub const RULE_TOUCH_TOLERANCE: f32 = 1.0;
pub const MAX_RULES_OF_LINE_ART: usize = 16;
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
    font_size: Option<f32>,
    is_heading: bool,
    is_line_art: bool,
    origin: usize,
}

impl SortItem {
    fn from_node(node: &LayoutNode, origin: usize) -> Self {
        Self {
            bbox: node.bbox(),
            font_size: node.font_size().map(|f| f.0),
            is_heading: matches!(node, LayoutNode::Heading(_)),
            is_line_art: matches!(node, LayoutNode::LineArt(_)),
            origin,
        }
    }

    fn rule_proxy(bbox: BBox, origin: usize) -> Self {
        Self {
            bbox,
            font_size: None,
            is_heading: false,
            is_line_art: true,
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
    if headers.is_empty() && footers.is_empty() {
        return sort_body(body, beta, density_threshold);
    }
    let mut result = sort_nodes_by_y_then_x(headers);
    result.extend(sort_body(body, beta, density_threshold));
    result.extend(sort_nodes_by_y_then_x(footers));
    result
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
    } else {
        let density = compute_items_density_ratio(&remaining_indices, &items);
        let prefer_horizontal = density > density_threshold;
        let sorted_main = recursive_segment(remaining_indices, &items, prefer_horizontal);
        merge_cross_layout_indices(sorted_main, cross_indices, &items)
    };
    reconstruct_nodes(nodes, &items, &ordered_item_indices)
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
    if items.len() < 3 {
        return mask;
    }
    let max_width = items
        .iter()
        .map(|item| item.bbox.width().0)
        .fold(0.0_f32, f32::max);
    let threshold = beta * max_width;
    for (idx, item) in items.iter().enumerate() {
        if item.bbox.width().0 >= threshold
            && items_have_minimum_overlaps(idx, items, MIN_OVERLAP_COUNT)
        {
            mask[idx] = true;
        }
    }
    mask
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

fn items_have_minimum_overlaps(index: usize, items: &[SortItem], min_count: usize) -> bool {
    let target_box = items[index].bbox;
    let mut count = 0;
    for (idx, other) in items.iter().enumerate() {
        if idx == index {
            continue;
        }
        if calculate_horizontal_overlap_ratio(target_box, other.bbox) >= OVERLAP_THRESHOLD {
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
        h_cut = find_cut_that_uncovers_columns(&indices, items, h_cut);
        true
    } else if has_v {
        false
    } else {
        return sort_indices_by_y_then_x(indices, items);
    };

    let groups = if use_horizontal {
        split_indices_by_horizontal_cut(&indices, items, h_cut.position)
    } else {
        split_indices_by_vertical_cut(&indices, items, v_cut.position)
    };
    if groups.len() <= 1 {
        return sort_indices_by_y_then_x(indices, items);
    }
    let mut out = Vec::with_capacity(indices.len());
    for group in groups {
        out.extend(recursive_segment(group, items, prefer_horizontal));
    }
    out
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
    if lies_across_gutter_of_others(&top, &mid_and_bot, items) {
        return first_gap;
    }
    let top_and_mid = concat_slices(&top, &middle);
    if lies_across_gutter_of_others(&bottom, &top_and_mid, items) {
        return last_gap;
    }
    let top_and_bot = concat_slices(&top, &bottom);
    if lies_across_gutter_of_others(&top_and_bot, &middle, items) {
        first_gap
    } else {
        largest_cut
    }
}

fn lies_across_gutter_of_others(band: &[usize], others: &[usize], items: &[SortItem]) -> bool {
    if band.is_empty() || others.len() < 2 || !is_line_art_with_contents(band, items) {
        return false;
    }
    let gutter = find_best_vertical_cut(others, items);
    if gutter.gap < MIN_GAP_THRESHOLD {
        return false;
    }
    band.iter().all(|&idx| {
        let item = items[idx];
        !item.is_line_art || (item.bbox.right.0 > gutter.start() && item.bbox.left.0 < gutter.end())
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
    let mut sorted_columns = Vec::with_capacity(columns.len());
    for group in groups {
        sorted_columns.extend(recursive_segment(group, items, prefer_horizontal));
    }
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
    indices
}

fn sort_nodes_by_y_then_x(mut nodes: Vec<LayoutNode>) -> Vec<LayoutNode> {
    nodes.sort_by(|a, b| {
        b.bbox()
            .top
            .0
            .total_cmp(&a.bbox().top.0)
            .then_with(|| a.bbox().left.0.total_cmp(&b.bbox().left.0))
    });
    nodes
}
