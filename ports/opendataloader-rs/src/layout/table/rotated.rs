use super::{
    TableExtractionHints, extract_upright_page_tables_with_hints, mark_table_interior_lines,
    scoring::{TableDetectorKind, score_rotated_bundle},
};
use crate::layout::{
    arbiter::{
        Confidence, ProposalId, ProposalKind, RegionProposal, RotatedTableBundle, TableCandidate,
        TableProposalSource,
    },
    features::PageFeatures,
    filter::{self, FilteredPage},
    line, paragraph,
    rotation::QuarterTurnFrame,
};
use crate::model::{
    BBox, FilledRect, ImageBox, LayoutConfig, LayoutNode, LineOrientation, LinkAnnot, RotationDeg,
    StyledSpan, VectorLine,
};
use std::collections::VecDeque;

const ROTATION_TOLERANCE_DEG: f32 = 5.0;
const MIN_CLUSTER_SPANS: usize = 15;
const MIN_CLUSTER_ALNUM_CHARS: usize = 40;
const MIN_ROTATED_CHAR_PURITY: f32 = 0.75;
const MIN_UPRIGHT_ROWS: usize = 3;
const MIN_MULTICOL_ROWS: usize = 3;
const MIN_HORIZONTAL_RULES: usize = 2;
const MIN_RULE_WIDTH_COVERAGE: f32 = 0.55;
const MIN_CONSUMED_SPANS: usize = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RotatedQuarterTurn(u8);

impl RotatedQuarterTurn {
    const CCW_90: Self = Self(1);
    const CCW_270: Self = Self(3);

    fn matches(self, rotation: RotationDeg) -> bool {
        let target = f32::from(self.0) * 90.0;
        let diff = (rotation.value() - target).abs();
        diff.min(360.0 - diff) <= ROTATION_TOLERANCE_DEG
    }

    const fn turns(self) -> u8 {
        self.0
    }
}

#[derive(Clone, Copy, Debug)]
struct LocalRotatedFrame(QuarterTurnFrame);

impl LocalRotatedFrame {
    const fn new(turn: RotatedQuarterTurn, page_box: BBox) -> Self {
        Self(QuarterTurnFrame::new(turn.turns(), page_box))
    }

    fn forward_bbox(self, bbox: BBox) -> BBox {
        self.0.forward_bbox(bbox)
    }

    fn inverse_bbox(self, bbox: BBox) -> BBox {
        self.0.inverse_bbox(bbox)
    }

    fn forward_line(self, line: &VectorLine) -> VectorLine {
        self.0.forward_line(line)
    }

    fn forward_rect(self, rect: &FilledRect) -> FilledRect {
        self.0.forward_rect(rect)
    }

    fn forward_span(self, span: &StyledSpan) -> StyledSpan {
        self.0.forward_styled_span(span)
    }

    fn inverse_node(self, node: &mut LayoutNode) {
        self.0.inverse_layout_node(node);
    }
}

struct LocalRotatedBundle {
    page: FilteredPage,
    orig_line_indices: Vec<usize>,
    orig_image_indices: Vec<usize>,
    orig_line_art_indices: Vec<usize>,
}

pub(crate) fn propose_local_rotated_tables(
    features: &PageFeatures<'_>,
    config: &LayoutConfig,
) -> Vec<RegionProposal> {
    let filtered = features.filtered;
    let (count_90, count_270) = count_rotated_candidates(&filtered.spans);
    if count_90 < MIN_CLUSTER_SPANS && count_270 < MIN_CLUSTER_SPANS {
        return Vec::new();
    }
    let mut local_used_lines = features.used_lines.clone();
    let mut consumed_spans = vec![false; filtered.spans.len()];
    let mut consumed_images = vec![false; filtered.images.len()];
    let mut consumed_line_arts = vec![false; filtered.line_arts.len()];
    let mut proposals = Vec::new();
    let mut next_id = 1u32;

    for (turn, count) in [
        (RotatedQuarterTurn::CCW_90, count_90),
        (RotatedQuarterTurn::CCW_270, count_270),
    ] {
        if count < MIN_CLUSTER_SPANS {
            continue;
        }
        collect_turn_proposals(
            features,
            &mut local_used_lines,
            config,
            turn,
            &mut consumed_spans,
            &mut consumed_images,
            &mut consumed_line_arts,
            &mut proposals,
            &mut next_id,
        );
    }
    proposals
}

#[allow(clippy::too_many_arguments)]
fn collect_turn_proposals(
    features: &PageFeatures<'_>,
    used_lines: &mut [bool],
    config: &LayoutConfig,
    turn: RotatedQuarterTurn,
    consumed_spans: &mut [bool],
    consumed_images: &mut [bool],
    consumed_line_arts: &mut [bool],
    proposals: &mut Vec<RegionProposal>,
    next_id: &mut u32,
) {
    let filtered = features.filtered;
    let frame = LocalRotatedFrame::new(turn, filtered.page_box);
    let clusters = find_rotated_span_clusters(filtered, used_lines, turn, consumed_spans);
    for cluster in clusters {
        if let Some(proposal) = try_build_rotated_proposal(
            features,
            used_lines,
            config,
            turn,
            frame,
            cluster,
            consumed_spans,
            consumed_images,
            consumed_line_arts,
            next_id,
        ) {
            proposals.push(proposal);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn try_build_rotated_proposal(
    features: &PageFeatures<'_>,
    used_lines: &mut [bool],
    config: &LayoutConfig,
    turn: RotatedQuarterTurn,
    frame: LocalRotatedFrame,
    cluster: Vec<usize>,
    consumed_spans: &mut [bool],
    consumed_images: &mut [bool],
    consumed_line_arts: &mut [bool],
    next_id: &mut u32,
) -> Option<RegionProposal> {
    let filtered = features.filtered;
    let cluster_bbox = union_span_boxes(&filtered.spans, &cluster)?;
    let fs = median_font_size(&filtered.spans, &cluster);
    if !cluster_passes_guardrails(
        filtered,
        used_lines,
        &cluster,
        cluster_bbox,
        turn,
        frame,
        fs,
    ) {
        return None;
    }
    let capture_box = build_capture_box(filtered, cluster_bbox, turn, fs);
    let mut bundle = build_local_bundle(
        filtered,
        used_lines,
        &cluster,
        capture_box,
        frame,
        consumed_images,
        consumed_line_arts,
    );
    let initial_span_count = bundle.page.spans.len();
    let mut local_used = vec![false; bundle.page.lines.len()];
    let (mut local_nodes, _) =
        extract_upright_page_tables_with_hints(&mut bundle.page, &mut local_used, config);
    let consumed_local = initial_span_count.saturating_sub(bundle.page.spans.len());
    if !has_valid_rotated_table(&local_nodes, consumed_local) {
        return None;
    }
    let local_table_boxes = collect_real_table_boxes(&local_nodes);
    let companion_nodes =
        build_companion_paragraphs(bundle.page, &local_used, &local_table_boxes, config);
    let proposal_lines = collect_rotated_used_lines(
        filtered,
        &mut local_nodes,
        &local_used,
        &bundle.orig_line_indices,
        frame,
        used_lines,
    );
    let (proposal_images, proposal_arts) = collect_rotated_media(
        filtered,
        &local_nodes,
        &bundle.orig_image_indices,
        &bundle.orig_line_art_indices,
        consumed_images,
        consumed_line_arts,
    );
    for &span_idx in &cluster {
        consumed_spans[span_idx] = true;
    }
    let mut nodes = local_nodes;
    for mut comp in companion_nodes {
        frame.inverse_node(&mut comp);
        nodes.push(comp);
    }
    let bbox = nodes
        .iter()
        .filter_map(|n| match n {
            LayoutNode::Table(t) if !t.is_text_block() => Some(t.bbox),
            _ => None,
        })
        .reduce(BBox::union)
        .unwrap_or(cluster_bbox);
    let rotated = RotatedTableBundle {
        nodes,
        consumed_spans: cluster,
        consumed_lines: proposal_lines,
        consumed_images: proposal_images,
        consumed_line_arts: proposal_arts,
    };
    let quality = score_rotated_bundle(features, &rotated);
    let id = ProposalId(*next_id);
    *next_id = next_id.saturating_add(1);
    Some(RegionProposal {
        id,
        bbox,
        kind: ProposalKind::Table(Box::new(TableCandidate {
            source: TableProposalSource::Rotated,
            detector: TableDetectorKind::Rotated,
            quality,
            entry: None,
            rotated: Some(rotated),
            is_one_cell: false,
            is_chart_suspect: false,
        })),
        confidence: Confidence::new(920),
    })
}

fn collect_rotated_used_lines(
    filtered: &FilteredPage,
    local_nodes: &mut [LayoutNode],
    local_used: &[bool],
    orig_line_indices: &[usize],
    frame: LocalRotatedFrame,
    used_lines: &mut [bool],
) -> Vec<usize> {
    let mut proposal_lines = Vec::new();
    for (local_idx, &used) in local_used.iter().enumerate() {
        if used && let Some(&orig_idx) = orig_line_indices.get(local_idx) {
            used_lines[orig_idx] = true;
            proposal_lines.push(orig_idx);
        }
    }
    for node in local_nodes.iter_mut() {
        frame.inverse_node(node);
    }
    let before_lines = used_lines.to_vec();
    mark_table_interior_lines(local_nodes, &filtered.lines, used_lines);
    for (idx, (&was, &now)) in before_lines.iter().zip(used_lines.iter()).enumerate() {
        if !was && now {
            proposal_lines.push(idx);
        }
    }
    proposal_lines
}

fn collect_rotated_media(
    filtered: &FilteredPage,
    local_nodes: &[LayoutNode],
    orig_image_indices: &[usize],
    orig_line_art_indices: &[usize],
    consumed_images: &mut [bool],
    consumed_line_arts: &mut [bool],
) -> (Vec<usize>, Vec<usize>) {
    let before_images = consumed_images.to_vec();
    let before_arts = consumed_line_arts.to_vec();
    mark_consumed_media(
        filtered,
        local_nodes,
        orig_image_indices,
        orig_line_art_indices,
        consumed_images,
        consumed_line_arts,
    );
    let proposal_images = before_images
        .iter()
        .zip(consumed_images.iter())
        .enumerate()
        .filter_map(|(i, (&was, &now))| (!was && now).then_some(i))
        .collect();
    let proposal_arts = before_arts
        .iter()
        .zip(consumed_line_arts.iter())
        .enumerate()
        .filter_map(|(i, (&was, &now))| (!was && now).then_some(i))
        .collect();
    (proposal_images, proposal_arts)
}

pub(super) fn extract_local_rotated_tables(
    filtered: &mut FilteredPage,
    used_lines: &mut [bool],
    config: &LayoutConfig,
) -> (Vec<LayoutNode>, TableExtractionHints) {
    let (count_90, count_270) = count_rotated_candidates(&filtered.spans);
    if count_90 < MIN_CLUSTER_SPANS && count_270 < MIN_CLUSTER_SPANS {
        return (Vec::new(), TableExtractionHints::default());
    }
    let mut emitted = Vec::new();
    let mut hints = TableExtractionHints::default();
    let mut consumed_spans = vec![false; filtered.spans.len()];
    let mut consumed_images = vec![false; filtered.images.len()];
    let mut consumed_line_arts = vec![false; filtered.line_arts.len()];

    for (turn, count) in [
        (RotatedQuarterTurn::CCW_90, count_90),
        (RotatedQuarterTurn::CCW_270, count_270),
    ] {
        if count < MIN_CLUSTER_SPANS {
            continue;
        }
        process_turn_direction(
            filtered,
            used_lines,
            config,
            turn,
            &mut consumed_spans,
            &mut consumed_images,
            &mut consumed_line_arts,
            &mut emitted,
            &mut hints,
        );
    }
    retain_unconsumed(&mut filtered.spans, &consumed_spans);
    retain_unconsumed(&mut filtered.images, &consumed_images);
    retain_unconsumed(&mut filtered.line_arts, &consumed_line_arts);
    (emitted, hints)
}

fn count_rotated_candidates(spans: &[StyledSpan]) -> (usize, usize) {
    let mut c90 = 0usize;
    let mut c270 = 0usize;
    for span in spans {
        if !is_active_span(span) {
            continue;
        }
        if RotatedQuarterTurn::CCW_90.matches(span.rotation) {
            c90 += 1;
        } else if RotatedQuarterTurn::CCW_270.matches(span.rotation) {
            c270 += 1;
        }
    }
    (c90, c270)
}

fn is_active_span(span: &StyledSpan) -> bool {
    !span.is_hidden && !span.is_empty() && !span.is_whitespace_only()
}

fn alnum_count(text: &str) -> usize {
    text.chars().filter(|c| c.is_alphanumeric()).count()
}

#[allow(clippy::too_many_arguments)]
fn process_turn_direction(
    filtered: &FilteredPage,
    used_lines: &mut [bool],
    config: &LayoutConfig,
    turn: RotatedQuarterTurn,
    consumed_spans: &mut [bool],
    consumed_images: &mut [bool],
    consumed_line_arts: &mut [bool],
    emitted: &mut Vec<LayoutNode>,
    hints: &mut TableExtractionHints,
) {
    let frame = LocalRotatedFrame::new(turn, filtered.page_box);
    let clusters = find_rotated_span_clusters(filtered, used_lines, turn, consumed_spans);
    for cluster in clusters {
        let Some(cluster_bbox) = union_span_boxes(&filtered.spans, &cluster) else {
            continue;
        };
        let fs = median_font_size(&filtered.spans, &cluster);
        if !cluster_passes_guardrails(
            filtered,
            used_lines,
            &cluster,
            cluster_bbox,
            turn,
            frame,
            fs,
        ) {
            continue;
        }
        let capture_box = build_capture_box(filtered, cluster_bbox, turn, fs);
        let mut bundle = build_local_bundle(
            filtered,
            used_lines,
            &cluster,
            capture_box,
            frame,
            consumed_images,
            consumed_line_arts,
        );
        let initial_span_count = bundle.page.spans.len();
        let mut local_used_lines = vec![false; bundle.page.lines.len()];
        let (mut local_nodes, local_hints) =
            extract_upright_page_tables_with_hints(&mut bundle.page, &mut local_used_lines, config);
        let consumed_local = initial_span_count.saturating_sub(bundle.page.spans.len());
        if !has_valid_rotated_table(&local_nodes, consumed_local) {
            continue;
        }
        let local_table_boxes = collect_real_table_boxes(&local_nodes);
        let companion_nodes =
            build_companion_paragraphs(bundle.page, &local_used_lines, &local_table_boxes, config);
        for (local_idx, &used) in local_used_lines.iter().enumerate() {
            if used && let Some(&orig_idx) = bundle.orig_line_indices.get(local_idx) {
                used_lines[orig_idx] = true;
            }
        }
        for node in &mut local_nodes {
            frame.inverse_node(node);
        }
        mark_table_interior_lines(&local_nodes, &filtered.lines, used_lines);
        mark_consumed_media(
            filtered,
            &local_nodes,
            &bundle.orig_image_indices,
            &bundle.orig_line_art_indices,
            consumed_images,
            consumed_line_arts,
        );
        for &span_idx in &cluster {
            consumed_spans[span_idx] = true;
        }
        emitted.extend(local_nodes);
        for mut comp in companion_nodes {
            frame.inverse_node(&mut comp);
            emitted.push(comp);
        }
        for b in local_hints.rejected_chart_boxes {
            hints.rejected_chart_boxes.push(frame.inverse_bbox(b));
        }
        for b in local_hints.one_cell_frames {
            hints.one_cell_frames.push(frame.inverse_bbox(b));
        }
    }
}

fn find_rotated_span_clusters(
    filtered: &FilteredPage,
    used_lines: &[bool],
    turn: RotatedQuarterTurn,
    consumed_spans: &[bool],
) -> Vec<Vec<usize>> {
    let indices: Vec<usize> = filtered
        .spans
        .iter()
        .enumerate()
        .filter_map(|(i, s)| {
            (!consumed_spans[i] && is_active_span(s) && turn.matches(s.rotation)).then_some(i)
        })
        .collect();
    if indices.len() < MIN_CLUSTER_SPANS {
        return Vec::new();
    }
    let fs = median_font_size(&filtered.spans, &indices);
    let x_pad = (fs * 3.5).max(32.0);
    let y_pad = (fs * 5.0).max(56.0);
    let vlines: Vec<BBox> = filtered
        .lines
        .iter()
        .enumerate()
        .filter_map(|(i, vl)| {
            (!used_lines.get(i).copied().unwrap_or(false)
                && vl.orientation == LineOrientation::Vertical
                && vl.bbox().height().0 >= fs * 4.0)
                .then_some(vl.bbox())
        })
        .collect();
    let mut visited = vec![false; indices.len()];
    let mut clusters = Vec::new();
    for start in 0..indices.len() {
        if visited[start] {
            continue;
        }
        let mut queue = VecDeque::new();
        let mut component = Vec::new();
        visited[start] = true;
        queue.push_back(start);
        while let Some(cur) = queue.pop_front() {
            let cur_box = filtered.spans[indices[cur]].bbox;
            component.push(indices[cur]);
            for next in 0..indices.len() {
                if visited[next] {
                    continue;
                }
                let next_box = filtered.spans[indices[next]].bbox;
                if boxes_connected(cur_box, next_box, x_pad, y_pad, &vlines) {
                    visited[next] = true;
                    queue.push_back(next);
                }
            }
        }
        component.sort_unstable();
        clusters.push(component);
    }
    clusters
}

fn boxes_connected(a: BBox, b: BBox, x_pad: f32, y_pad: f32, vlines: &[BBox]) -> bool {
    let dx = (a.left.0.max(b.left.0) - a.right.0.min(b.right.0)).max(0.0);
    let dy = (a.bottom.0.max(b.bottom.0) - a.top.0.min(b.top.0)).max(0.0);
    if dx <= x_pad && dy <= y_pad {
        return true;
    }
    if dx > x_pad * 1.6 {
        return false;
    }
    let y_min = a.bottom.0.min(b.bottom.0);
    let y_max = a.top.0.max(b.top.0);
    let x_min = a.left.0.min(b.left.0) - x_pad * 0.5;
    let x_max = a.right.0.max(b.right.0) + x_pad * 0.5;
    vlines.iter().any(|vl| {
        let vx = vl.center().0.0;
        vx >= x_min
            && vx <= x_max
            && vl.top.0 >= a.bottom.0
            && vl.bottom.0 <= a.top.0
            && vl.top.0 >= b.bottom.0
            && vl.bottom.0 <= b.top.0
            && vl.height().0 >= (y_max - y_min) * 0.35
    })
}

fn cluster_passes_guardrails(
    filtered: &FilteredPage,
    used_lines: &[bool],
    cluster: &[usize],
    cluster_bbox: BBox,
    turn: RotatedQuarterTurn,
    frame: LocalRotatedFrame,
    fs: f32,
) -> bool {
    if cluster.len() < MIN_CLUSTER_SPANS {
        return false;
    }
    let rot_alnum: usize = cluster
        .iter()
        .map(|&i| alnum_count(&filtered.spans[i].text))
        .sum();
    if rot_alnum < MIN_CLUSTER_ALNUM_CHARS {
        return false;
    }
    let probe_box = expand_box(cluster_bbox, 2.0, 2.0);
    let mut total_alnum = 0usize;
    let mut matched_alnum = 0usize;
    for span in &filtered.spans {
        if !is_active_span(span) || span.bbox.intersection_percent(probe_box) <= 0.5 {
            continue;
        }
        let n = alnum_count(&span.text);
        total_alnum += n;
        if turn.matches(span.rotation) {
            matched_alnum += n;
        }
    }
    if total_alnum == 0 || (matched_alnum as f32) < (total_alnum as f32) * MIN_ROTATED_CHAR_PURITY {
        return false;
    }
    has_two_dimensional_table_structure(filtered, used_lines, cluster, cluster_bbox, frame, fs)
}

fn has_two_dimensional_table_structure(
    filtered: &FilteredPage,
    used_lines: &[bool],
    cluster: &[usize],
    cluster_bbox: BBox,
    frame: LocalRotatedFrame,
    fs: f32,
) -> bool {
    let mut projected: Vec<(f32, f32, f32)> = cluster
        .iter()
        .map(|&i| {
            let s = frame.forward_span(&filtered.spans[i]);
            (s.baseline.0, s.bbox.left.0, s.bbox.right.0)
        })
        .collect();
    projected.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.total_cmp(&b.1)));
    let row_tol = (fs * 0.45).max(3.5);
    let col_gap = (fs * 1.1).max(7.0);
    let mut row_count = 0usize;
    let mut multicol_rows = 0usize;
    let mut idx = 0usize;
    while idx < projected.len() {
        let base_y = projected[idx].0;
        let mut end = idx + 1;
        while end < projected.len() && (projected[end].0 - base_y).abs() <= row_tol {
            end += 1;
        }
        row_count += 1;
        let row = &mut projected[idx..end];
        row.sort_by(|a, b| a.1.total_cmp(&b.1));
        let mut blocks = 1usize;
        let mut cur_right = row[0].2;
        for &(_, left, right) in row.iter().skip(1) {
            if left - cur_right > col_gap {
                blocks += 1;
            }
            cur_right = cur_right.max(right);
        }
        if blocks >= 2 {
            multicol_rows += 1;
        }
        idx = end;
    }
    if row_count < MIN_UPRIGHT_ROWS {
        return false;
    }
    if multicol_rows >= MIN_MULTICOL_ROWS {
        return true;
    }
    let upright_box = frame.forward_bbox(cluster_bbox);
    let min_rule_len = upright_box.width().0 * MIN_RULE_WIDTH_COVERAGE;
    let capture = expand_box(cluster_bbox, (fs * 2.5).max(20.0), (fs * 2.5).max(20.0));
    let hrule_count = filtered
        .lines
        .iter()
        .enumerate()
        .filter(|&(i, vl)| {
            !used_lines.get(i).copied().unwrap_or(false)
                && vl.orientation == LineOrientation::Vertical
                && vl.bbox().overlaps(capture)
                && frame.forward_line(vl).bbox().width().0 >= min_rule_len
        })
        .count();
    hrule_count >= MIN_HORIZONTAL_RULES
}

fn build_capture_box(
    filtered: &FilteredPage,
    cluster_bbox: BBox,
    turn: RotatedQuarterTurn,
    fs: f32,
) -> BBox {
    let pad = (fs * 2.5).max(20.0);
    let mut left = (cluster_bbox.left.0 - pad).max(filtered.page_box.left.0);
    let mut right = (cluster_bbox.right.0 + pad).min(filtered.page_box.right.0);
    let mut bottom = (cluster_bbox.bottom.0 - pad).max(filtered.page_box.bottom.0);
    let mut top = (cluster_bbox.top.0 + pad).min(filtered.page_box.top.0);
    for span in &filtered.spans {
        if !is_active_span(span) || turn.matches(span.rotation) {
            continue;
        }
        let b = span.bbox;
        let y_overlap = b.top.0 > cluster_bbox.bottom.0 && b.bottom.0 < cluster_bbox.top.0;
        if y_overlap {
            if b.right.0 <= cluster_bbox.left.0 && b.right.0 + 2.0 > left {
                left = (b.right.0 + 2.0).min(cluster_bbox.left.0);
            }
            if b.left.0 >= cluster_bbox.right.0 && b.left.0 - 2.0 < right {
                right = (b.left.0 - 2.0).max(cluster_bbox.right.0);
            }
        }
        let x_overlap = b.right.0 > cluster_bbox.left.0 && b.left.0 < cluster_bbox.right.0;
        if x_overlap {
            if b.top.0 <= cluster_bbox.bottom.0 && b.top.0 + 2.0 > bottom {
                bottom = (b.top.0 + 2.0).min(cluster_bbox.bottom.0);
            }
            if b.bottom.0 >= cluster_bbox.top.0 && b.bottom.0 - 2.0 < top {
                top = (b.bottom.0 - 2.0).max(cluster_bbox.top.0);
            }
        }
    }
    BBox::new(left, bottom, right, top)
}

fn build_local_bundle(
    filtered: &FilteredPage,
    used_lines: &[bool],
    cluster: &[usize],
    capture_box: BBox,
    frame: LocalRotatedFrame,
    consumed_images: &[bool],
    consumed_line_arts: &[bool],
) -> LocalRotatedBundle {
    let mut local_spans: Vec<StyledSpan> = cluster
        .iter()
        .map(|&i| frame.forward_span(&filtered.spans[i]))
        .collect();
    filter::merge_close_spans(&mut local_spans);
    filter::trim_and_compress_spans(&mut local_spans);
    local_spans = filter::split_spans_by_wide_whitespace(local_spans);

    let (local_lines, orig_line_indices) =
        collect_local_lines(&filtered.lines, used_lines, capture_box, frame);
    let local_rects: Vec<FilledRect> = filtered
        .rects
        .iter()
        .filter(|r| box_belongs_to(r.bbox, capture_box))
        .map(|r| frame.forward_rect(r))
        .collect();
    let (local_line_arts, orig_line_art_indices) =
        collect_local_line_arts(&filtered.line_arts, consumed_line_arts, capture_box, frame);
    let local_chart_line_arts: Vec<BBox> = filtered
        .chart_line_arts
        .iter()
        .filter(|&&art| box_belongs_to(art, capture_box))
        .map(|&art| frame.forward_bbox(art))
        .collect();
    let (local_images, orig_image_indices) =
        collect_local_images(&filtered.images, consumed_images, capture_box, frame);
    let local_links: Vec<LinkAnnot> = filtered
        .links
        .iter()
        .filter(|link| box_belongs_to(link.bbox, capture_box))
        .map(|link| {
            let mut rotated = link.clone();
            rotated.bbox = frame.forward_bbox(link.bbox);
            rotated
        })
        .collect();
    LocalRotatedBundle {
        page: FilteredPage {
            page: filtered.page,
            page_box: frame.forward_bbox(filtered.page_box),
            spans: local_spans,
            lines: local_lines,
            rects: local_rects,
            line_arts: local_line_arts,
            chart_line_arts: local_chart_line_arts,
            images: local_images,
            raster_candidates: Vec::new(),
            links: local_links,
            replacement_char_ratio: filtered.replacement_char_ratio,
            hidden_text: filtered.hidden_text,
            has_dense_math: filtered.has_dense_math,
        },
        orig_line_indices,
        orig_image_indices,
        orig_line_art_indices,
    }
}

fn collect_local_lines(
    lines: &[VectorLine],
    used_lines: &[bool],
    capture_box: BBox,
    frame: LocalRotatedFrame,
) -> (Vec<VectorLine>, Vec<usize>) {
    let mut out = Vec::new();
    let mut indices = Vec::new();
    for (i, vl) in lines.iter().enumerate() {
        if !used_lines.get(i).copied().unwrap_or(false) && box_belongs_to(vl.bbox(), capture_box) {
            out.push(frame.forward_line(vl));
            indices.push(i);
        }
    }
    (out, indices)
}

fn collect_local_line_arts(
    arts: &[BBox],
    consumed: &[bool],
    capture_box: BBox,
    frame: LocalRotatedFrame,
) -> (Vec<BBox>, Vec<usize>) {
    let mut out = Vec::new();
    let mut indices = Vec::new();
    for (i, &art) in arts.iter().enumerate() {
        if !consumed[i] && box_belongs_to(art, capture_box) {
            out.push(frame.forward_bbox(art));
            indices.push(i);
        }
    }
    (out, indices)
}

fn collect_local_images(
    images: &[ImageBox],
    consumed: &[bool],
    capture_box: BBox,
    frame: LocalRotatedFrame,
) -> (Vec<ImageBox>, Vec<usize>) {
    let mut out = Vec::new();
    let mut indices = Vec::new();
    for (i, img) in images.iter().enumerate() {
        if !consumed[i] && box_belongs_to(img.bbox, capture_box) {
            let mut rotated = *img;
            rotated.bbox = frame.forward_bbox(img.bbox);
            out.push(rotated);
            indices.push(i);
        }
    }
    (out, indices)
}

fn box_belongs_to(item: BBox, region: BBox) -> bool {
    if region.contains_center_of(item) {
        return true;
    }
    let zero_w = item.width().0 <= 1e-4;
    let zero_h = item.height().0 <= 1e-4;
    if zero_w || zero_h {
        let (cx, cy) = item.center();
        return cx.0 >= region.left.0
            && cx.0 <= region.right.0
            && cy.0 >= region.bottom.0
            && cy.0 <= region.top.0;
    }
    item.intersection_percent(region) >= 0.5
}

fn has_valid_rotated_table(nodes: &[LayoutNode], consumed_spans: usize) -> bool {
    let mut total_cells = 0usize;
    let mut has_real_table = false;
    for node in nodes {
        if let LayoutNode::Table(table) = node
            && !table.is_text_block()
            && table.row_count() >= 2
            && table.col_count() >= 2
        {
            has_real_table = true;
            total_cells += table.cells.len();
        }
    }
    has_real_table && (consumed_spans >= MIN_CONSUMED_SPANS || total_cells >= 6)
}

fn collect_real_table_boxes(nodes: &[LayoutNode]) -> Vec<BBox> {
    nodes
        .iter()
        .filter_map(|node| match node {
            LayoutNode::Table(table) if !table.is_text_block() => Some(table.bbox),
            _ => None,
        })
        .collect()
}

fn build_companion_paragraphs(
    local_page: FilteredPage,
    local_used_lines: &[bool],
    local_table_boxes: &[BBox],
    config: &LayoutConfig,
) -> Vec<LayoutNode> {
    if local_page.spans.is_empty() {
        return Vec::new();
    }
    let line_nodes = line::build_page_lines_with_context(
        local_page,
        local_used_lines,
        local_table_boxes,
        config,
        false,
    );
    paragraph::process_page_paragraphs(line_nodes)
        .into_iter()
        .filter(|node| matches!(node, LayoutNode::Paragraph(_) | LayoutNode::TextLine(_)))
        .collect()
}

fn mark_consumed_media(
    filtered: &FilteredPage,
    emitted_tables: &[LayoutNode],
    orig_image_indices: &[usize],
    orig_line_art_indices: &[usize],
    consumed_images: &mut [bool],
    consumed_line_arts: &mut [bool],
) {
    let boxes = collect_real_table_boxes(emitted_tables);
    if boxes.is_empty() {
        return;
    }
    for &idx in orig_image_indices {
        let bbox = filtered.images[idx].bbox;
        if boxes.iter().any(|&tb| bbox.intersection_percent(tb) > 0.6) {
            consumed_images[idx] = true;
        }
    }
    for &idx in orig_line_art_indices {
        let bbox = filtered.line_arts[idx];
        if boxes.iter().any(|&tb| bbox.intersection_percent(tb) > 0.6) {
            consumed_line_arts[idx] = true;
        }
    }
}

fn union_span_boxes(spans: &[StyledSpan], indices: &[usize]) -> Option<BBox> {
    let (&first, rest) = indices.split_first()?;
    Some(
        rest.iter()
            .fold(spans[first].bbox, |acc, &i| acc.union(spans[i].bbox)),
    )
}

fn median_font_size(spans: &[StyledSpan], indices: &[usize]) -> f32 {
    let mut sizes: Vec<f32> = indices
        .iter()
        .map(|&i| spans[i].font_size.0)
        .filter(|&s| s > 0.0)
        .collect();
    if sizes.is_empty() {
        return 10.0;
    }
    sizes.sort_by(f32::total_cmp);
    sizes[sizes.len() / 2].clamp(6.0, 18.0)
}

fn expand_box(b: BBox, dx: f32, dy: f32) -> BBox {
    BBox::new(b.left.0 - dx, b.bottom.0 - dy, b.right.0 + dx, b.top.0 + dy)
}

fn retain_unconsumed<T>(items: &mut Vec<T>, consumed: &[bool]) {
    let mut idx = 0usize;
    items.retain(|_| {
        let keep = !consumed[idx];
        idx += 1;
        keep
    });
}
