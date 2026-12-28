use super::visual_page::{MIN_VISUAL_FIGURE_SIDE_PT, visual_page_box};
use crate::model::{
    BBox, Bounded, FigureNode, FigureOrigin, LayoutNode, NodeId, PageIndex, RawPage,
};

const COMPOSITE_IMAGE_GAP_PT: f32 = 2.0;
const COMPOSITE_MIN_EDGE_OVERLAP_RATIO: f32 = 0.30;
const COMPOSITE_MIN_IMAGE_SIDE_PT: f32 = 10.0;
const STACKED_STRIP_MIN_COUNT: usize = 3;
const STACKED_STRIP_MIN_WIDTH_PT: f32 = 100.0;
const STACKED_STRIP_MIN_HEIGHT_PT: f32 = 4.0;
const STACKED_STRIP_MAX_HEIGHT_PT: f32 = 24.0;
const STACKED_STRIP_MIN_ASPECT: f32 = 8.0;
const STACKED_STRIP_MAX_VERTICAL_GAP_PT: f32 = 28.0;

pub(crate) fn merge_composite_page_images(
    raw_pages: &[RawPage],
    page_boxes: &[Option<BBox>],
    page_nodes: &mut [Vec<LayoutNode>],
    next_id: &mut usize,
) {
    for (idx, nodes) in page_nodes.iter_mut().enumerate() {
        let Some(raw) = raw_pages.get(idx) else {
            continue;
        };
        if raw.stats.needs_ocr || raw.stats.is_visual_only {
            continue;
        }
        let page_box = page_boxes
            .get(idx)
            .copied()
            .flatten()
            .unwrap_or_else(|| visual_page_box(raw));
        merge_single_page_composite_images(raw.index, page_box, nodes, next_id);
    }
}

fn merge_single_page_composite_images(
    page: PageIndex,
    page_box: BBox,
    nodes: &mut Vec<LayoutNode>,
    next_id: &mut usize,
) {
    for node in nodes.iter_mut() {
        if let LayoutNode::List(list) = node {
            for item in &mut list.items {
                merge_single_page_composite_images(page, page_box, &mut item.contents, next_id);
            }
        }
    }
    let candidates = collect_composite_candidates(nodes, page_box);
    let mut remove_node_indices = vec![false; nodes.len()];
    let mut insertions = if candidates.len() >= 2 {
        let clusters = cluster_adjacent_images(&candidates);
        collect_composite_insertions(
            &candidates,
            &clusters,
            page_box,
            nodes,
            &mut remove_node_indices,
        )
    } else {
        Vec::new()
    };
    insertions.extend(collect_stacked_text_strip_insertions(
        nodes,
        page_box,
        &mut remove_node_indices,
    ));
    if insertions.is_empty() {
        return;
    }
    insertions.sort_by_key(|(pos, _)| *pos);
    apply_composite_insertions(page, nodes, &remove_node_indices, &insertions, next_id);
}

fn collect_stacked_text_strip_insertions(
    nodes: &[LayoutNode],
    page_box: BBox,
    remove_node_indices: &mut [bool],
) -> Vec<(usize, BBox)> {
    let page_area = page_box.area().max(1.0);
    let mut strips: Vec<(usize, BBox)> = nodes
        .iter()
        .enumerate()
        .filter_map(|(idx, node)| {
            if remove_node_indices[idx] {
                return None;
            }
            let LayoutNode::Image(img) = node else {
                return None;
            };
            let b = img.image.bbox;
            let w = b.width().0;
            let h = b.height().0;
            let is_strip = w >= STACKED_STRIP_MIN_WIDTH_PT
                && (STACKED_STRIP_MIN_HEIGHT_PT..=STACKED_STRIP_MAX_HEIGHT_PT).contains(&h)
                && w / h.max(0.1) >= STACKED_STRIP_MIN_ASPECT
                && b.area() <= page_area * 0.15;
            is_strip.then_some((idx, b))
        })
        .collect();
    if strips.len() < STACKED_STRIP_MIN_COUNT {
        return Vec::new();
    }
    strips.sort_by(|a, b| {
        b.1.top
            .0
            .total_cmp(&a.1.top.0)
            .then_with(|| a.1.left.0.total_cmp(&b.1.left.0))
    });
    let mut used = vec![false; strips.len()];
    let mut insertions = Vec::new();
    for start in 0..strips.len() {
        if used[start] {
            continue;
        }
        let mut stack = vec![start];
        used[start] = true;
        let mut prev_box = strips[start].1;
        for next in (start + 1)..strips.len() {
            if used[next] {
                continue;
            }
            let cur_box = strips[next].1;
            let gap_y = prev_box.bottom.0 - cur_box.top.0;
            if gap_y > STACKED_STRIP_MAX_VERTICAL_GAP_PT {
                break;
            }
            if gap_y < -2.0 {
                continue;
            }
            let overlap_x = (prev_box.right.0.min(cur_box.right.0)
                - prev_box.left.0.max(cur_box.left.0))
            .max(0.0);
            let min_w = prev_box.width().0.min(cur_box.width().0).max(1.0);
            let max_h = prev_box.height().0.max(cur_box.height().0);
            let min_h = prev_box.height().0.min(cur_box.height().0).max(0.1);
            if overlap_x / min_w >= 0.70
                && (prev_box.left.0 - cur_box.left.0).abs() <= 25.0
                && max_h / min_h <= 2.2
            {
                stack.push(next);
                used[next] = true;
                prev_box = cur_box;
            }
        }
        if stack.len() < STACKED_STRIP_MIN_COUNT {
            continue;
        }
        let Some(union_box) = stack.iter().map(|&si| strips[si].1).reduce(BBox::union) else {
            continue;
        };
        let crop = union_box.intersect(page_box).unwrap_or(union_box);
        if crop.width().0 < MIN_VISUAL_FIGURE_SIDE_PT
            || crop.height().0 < MIN_VISUAL_FIGURE_SIDE_PT
            || composite_swallows_body_content(crop, nodes)
        {
            continue;
        }
        let first_idx = stack.iter().map(|&si| strips[si].0).min().unwrap_or(0);
        for &si in &stack {
            remove_node_indices[strips[si].0] = true;
        }
        insertions.push((first_idx, crop));
    }
    insertions
}

fn collect_composite_candidates(nodes: &[LayoutNode], page_box: BBox) -> Vec<(usize, BBox)> {
    let page_area = page_box.area().max(1.0);
    nodes
        .iter()
        .enumerate()
        .filter_map(|(idx, node)| match node {
            LayoutNode::Image(img)
                if img.image.bbox.width().0 >= COMPOSITE_MIN_IMAGE_SIDE_PT
                    && img.image.bbox.height().0 >= COMPOSITE_MIN_IMAGE_SIDE_PT
                    && img.image.bbox.area() <= page_area * 0.85 =>
            {
                Some((idx, img.image.bbox))
            }
            _ => None,
        })
        .collect()
}

fn collect_composite_insertions(
    candidates: &[(usize, BBox)],
    clusters: &[Vec<usize>],
    page_box: BBox,
    nodes: &[LayoutNode],
    remove_node_indices: &mut [bool],
) -> Vec<(usize, BBox)> {
    let mut insertions = Vec::new();
    for cluster in clusters {
        if cluster.len() < 2 {
            continue;
        }
        let Some(union_box) = cluster
            .iter()
            .map(|&ci| candidates[ci].1)
            .reduce(BBox::union)
        else {
            continue;
        };
        let crop = union_box.intersect(page_box).unwrap_or(union_box);
        if crop.width().0 < MIN_VISUAL_FIGURE_SIDE_PT
            || crop.height().0 < MIN_VISUAL_FIGURE_SIDE_PT
            || composite_swallows_body_content(crop, nodes)
        {
            continue;
        }
        let first_idx = cluster
            .iter()
            .map(|&ci| candidates[ci].0)
            .min()
            .unwrap_or(0);
        mark_cluster_nodes_removed(cluster, candidates, crop, nodes, remove_node_indices);
        insertions.push((first_idx, crop));
    }
    insertions
}

fn mark_cluster_nodes_removed(
    cluster: &[usize],
    candidates: &[(usize, BBox)],
    crop: BBox,
    nodes: &[LayoutNode],
    remove_node_indices: &mut [bool],
) {
    for &ci in cluster {
        remove_node_indices[candidates[ci].0] = true;
    }
    let expanded = BBox::new(
        crop.left.0 - COMPOSITE_IMAGE_GAP_PT,
        crop.bottom.0 - COMPOSITE_IMAGE_GAP_PT,
        crop.right.0 + COMPOSITE_IMAGE_GAP_PT,
        crop.top.0 + COMPOSITE_IMAGE_GAP_PT,
    );
    for (node_idx, node) in nodes.iter().enumerate() {
        if let LayoutNode::Image(img) = node
            && expanded.contains_center_of(img.image.bbox)
            && img.image.bbox.area() <= crop.area() * 0.95
        {
            remove_node_indices[node_idx] = true;
        }
    }
}

fn apply_composite_insertions(
    page: PageIndex,
    nodes: &mut Vec<LayoutNode>,
    remove_node_indices: &[bool],
    insertions: &[(usize, BBox)],
    next_id: &mut usize,
) {
    let mut next_ins = 0usize;
    let mut rebuilt = Vec::with_capacity(nodes.len());
    for (idx, node) in std::mem::take(nodes).into_iter().enumerate() {
        while next_ins < insertions.len() && insertions[next_ins].0 == idx {
            let bbox = insertions[next_ins].1;
            let mut fig = FigureNode::new_cropped(page, bbox, FigureOrigin::TiledImages);
            fig.id = Some(NodeId(*next_id));
            rebuilt.push(LayoutNode::Figure(fig));
            *next_id += 1;
            next_ins += 1;
        }
        if !remove_node_indices[idx] {
            rebuilt.push(node);
        }
    }
    *nodes = rebuilt;
}

fn cluster_adjacent_images(candidates: &[(usize, BBox)]) -> Vec<Vec<usize>> {
    let n = candidates.len();
    let mut parent: Vec<usize> = (0..n).collect();
    for i in 0..n {
        for j in (i + 1)..n {
            if images_are_tiled_or_overlapping(candidates[i].1, candidates[j].1) {
                let mut ra = i;
                while parent[ra] != ra {
                    parent[ra] = parent[parent[ra]];
                    ra = parent[ra];
                }
                let mut rb = j;
                while parent[rb] != rb {
                    parent[rb] = parent[parent[rb]];
                    rb = parent[rb];
                }
                if ra != rb {
                    parent[rb] = ra;
                }
            }
        }
    }
    let mut groups: Vec<Vec<usize>> = vec![Vec::new(); n];
    for i in 0..n {
        let mut r = i;
        while parent[r] != r {
            r = parent[r];
        }
        groups[r].push(i);
    }
    groups.into_iter().filter(|g| !g.is_empty()).collect()
}

fn images_are_tiled_or_overlapping(a: BBox, b: BBox) -> bool {
    if a.overlap_area(b) > 0.0 {
        return true;
    }
    let dx = (a.left.0.max(b.left.0) - a.right.0.min(b.right.0)).max(0.0);
    let dy = (a.bottom.0.max(b.bottom.0) - a.top.0.min(b.top.0)).max(0.0);
    if dx > COMPOSITE_IMAGE_GAP_PT || dy > COMPOSITE_IMAGE_GAP_PT {
        return false;
    }
    let overlap_x = (a.right.0.min(b.right.0) - a.left.0.max(b.left.0)).max(0.0);
    let overlap_y = (a.top.0.min(b.top.0) - a.bottom.0.max(b.bottom.0)).max(0.0);
    let min_w = a.width().0.min(b.width().0).max(1.0);
    let min_h = a.height().0.min(b.height().0).max(1.0);
    let vertical_edge_match =
        dx <= COMPOSITE_IMAGE_GAP_PT && overlap_y >= min_h * COMPOSITE_MIN_EDGE_OVERLAP_RATIO;
    let horizontal_edge_match =
        dy <= COMPOSITE_IMAGE_GAP_PT && overlap_x >= min_w * COMPOSITE_MIN_EDGE_OVERLAP_RATIO;
    vertical_edge_match || horizontal_edge_match
}

fn composite_swallows_body_content(crop: BBox, nodes: &[LayoutNode]) -> bool {
    for node in nodes {
        match node {
            LayoutNode::Table(table) if !table.is_text_block() => {
                if crop.overlap_area(table.bbox) > table.bbox.area() * 0.10 {
                    return true;
                }
            }
            LayoutNode::Paragraph(para) => {
                if crop.contains_center_of(para.bbox)
                    && (para.lines.len() >= 2 || para.text().trim().chars().count() >= 40)
                {
                    return true;
                }
            }
            LayoutNode::Heading(heading) if crop.contains_center_of(heading.bbox()) => {
                return true;
            }
            LayoutNode::List(list)
                if list.items.iter().any(|item| {
                    item.lines
                        .iter()
                        .any(|line| crop.contains_center_of(line.bbox))
                        || composite_swallows_body_content(crop, &item.contents)
                }) =>
            {
                return true;
            }
            _ => {}
        }
    }
    false
}
