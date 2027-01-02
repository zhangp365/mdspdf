// SPDX-License-Identifier: MPL-2.0
// Derived in part from veraPDF-wcag-algs (https://github.com/veraPDF/veraPDF-wcag-algs),
// licensed under MPL-2.0 (see LICENSE-MPL-2.0).

use crate::model::{
    BBox, CellId, LineOrientation, PageIndex, StyledSpan, Table, TableCell, TableRow, VectorLine,
};
mod open_header;
mod shaded_columns;
use open_header::complete_open_group_header;
pub(crate) use shaded_columns::{complete_shaded_grids, refine_cell_geometry};

const MAX_LINE_WIDTH: f32 = 5.0;
const MIN_GRID_LINE_LENGTH: f32 = 1.0;
const MAX_LINES_PER_PAGE: usize = 5000;
const VERTEX_FACTOR: f32 = 1.5;
const VERTEX_TABLE_FACTOR: f32 = 4.0;
const INTERSECTION_EPS: f32 = 0.5;
const COLLINEAR_TOUCH_GAP: f32 = 1.5;
const DASHED_MAX_GAP: f32 = 6.0;
const SHORT_DASH_MAX_LEN: f32 = 12.0;
const SHORT_DASH_MAX_GAP: f32 = 5.0;
const DOUBLE_RULE_MAX_GAP: f32 = 3.0;
const DOUBLE_RULE_MIN_LEN: f32 = 20.0;
const DOUBLE_RULE_MIN_OVERLAP_RATIO: f32 = 0.85;
const COORD_SNAP_TOL: f32 = 1.5;
const COORD_EPS: f32 = 1e-4;

#[derive(Clone, Debug)]
pub struct DoubleRuleHint {
    pub y: f32,
    pub left: f32,
    pub right: f32,
}

#[derive(Clone, Debug)]
pub struct DetectedGrid {
    pub table: Table,
    pub double_rule_ys: Vec<f32>,
    pub used_line_indices: Vec<usize>,
    pub refinement: super::TableRefinement,
}

#[derive(Clone, Debug)]
pub struct PageGridResult {
    pub grids: Vec<DetectedGrid>,
    pub used_lines: Vec<bool>,
}

#[derive(Clone, Debug)]
struct AxisSegment {
    orientation: LineOrientation,
    axis: f32,
    lo: f32,
    hi: f32,
    thickness: f32,
    is_dashed: bool,
    source_indices: Vec<usize>,
}

impl AxisSegment {
    fn len(&self) -> f32 {
        (self.hi - self.lo).max(0.0)
    }

    fn half_thickness(&self) -> f32 {
        (0.5 * self.thickness).max(0.25)
    }

    fn bbox(&self) -> BBox {
        let half = self.half_thickness();
        match self.orientation {
            LineOrientation::Horizontal => {
                BBox::new(self.lo, self.axis - half, self.hi, self.axis + half)
            }
            LineOrientation::Vertical => {
                BBox::new(self.axis - half, self.lo, self.axis + half, self.hi)
            }
        }
    }

    fn endpoints(&self) -> [GridVertex; 2] {
        let r = self.half_thickness();
        match self.orientation {
            LineOrientation::Horizontal => [
                GridVertex::new(self.lo, self.axis, r),
                GridVertex::new(self.hi, self.axis, r),
            ],
            LineOrientation::Vertical => [
                GridVertex::new(self.axis, self.lo, r),
                GridVertex::new(self.axis, self.hi, r),
            ],
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct GridVertex {
    x: f32,
    y: f32,
    radius: f32,
}

impl GridVertex {
    const fn new(x: f32, y: f32, radius: f32) -> Self {
        Self { x, y, radius }
    }

    fn left(self) -> f32 {
        self.x - self.radius
    }

    fn right(self) -> f32 {
        self.x + self.radius
    }

    fn bottom(self) -> f32 {
        self.y - self.radius
    }

    fn top(self) -> f32 {
        self.y + self.radius
    }

    fn is_close_to(self, other: Self) -> bool {
        let eps = (VERTEX_FACTOR * (self.radius + other.radius)).max(INTERSECTION_EPS);
        (self.x - other.x).abs() <= eps && (self.y - other.y).abs() <= eps
    }
}

struct UnionFind {
    parent: Vec<usize>,
}

impl UnionFind {
    fn new(len: usize) -> Self {
        Self {
            parent: (0..len).collect(),
        }
    }

    fn find(&mut self, mut x: usize) -> usize {
        while self.parent[x] != x {
            self.parent[x] = self.parent[self.parent[x]];
            x = self.parent[x];
        }
        x
    }

    fn union(&mut self, a: usize, b: usize) {
        let ra = self.find(a);
        let rb = self.find(b);
        if ra != rb {
            self.parent[rb] = ra;
        }
    }
}

struct GridComponent {
    h_lines: Vec<AxisSegment>,
    v_lines: Vec<AxisSegment>,
    vertices: Vec<GridVertex>,
    bbox: BBox,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct CellMeta {
    origin_r: usize,
    origin_c: usize,
    row_span: usize,
    col_span: usize,
}

struct GridWalls {
    has_bottom: Vec<Vec<bool>>,
    has_right: Vec<Vec<bool>>,
    has_top_outer: Vec<bool>,
    has_bottom_outer: Vec<bool>,
    has_left_outer: Vec<bool>,
    has_right_outer: Vec<bool>,
}

pub fn detect_page_grids(
    page: PageIndex,
    page_box: BBox,
    lines: &[VectorLine],
    already_used: &[bool],
) -> PageGridResult {
    detect_page_grids_with_spans(page, page_box, lines, already_used, &[])
}

pub fn detect_page_grids_with_spans(
    page: PageIndex,
    page_box: BBox,
    lines: &[VectorLine],
    already_used: &[bool],
    spans: &[StyledSpan],
) -> PageGridResult {
    let mut used_lines = vec![false; lines.len()];
    let (raw_h, raw_v) = collect_axis_segments(lines, already_used);
    if raw_h.len() + raw_v.len() > MAX_LINES_PER_PAGE || raw_h.is_empty() || raw_v.is_empty() {
        return PageGridResult {
            grids: Vec::new(),
            used_lines,
        };
    }
    let merged_h = merge_collinear_segments(raw_h);
    let merged_v = merge_collinear_segments(raw_v);
    let (h_lines, double_rules) = collapse_double_rules(merged_h, true);
    let (mut v_lines, _) = collapse_double_rules(merged_v, false);
    discard_padding_stubs(&mut v_lines, spans);
    let components = build_connected_components(h_lines, v_lines, spans);

    let mut grids = Vec::new();
    for component in components {
        if let Some(grid) = build_detected_grid(page, page_box, &component, &double_rules, spans)
            .or_else(|| recover_open_grid(page, page_box, &component, &double_rules, spans))
        {
            for &idx in &grid.used_line_indices {
                if let Some(flag) = used_lines.get_mut(idx) {
                    *flag = true;
                }
            }
            grids.push(grid);
        }
    }
    sort_detected_grids(&mut grids);
    PageGridResult { grids, used_lines }
}

/// Filled paragraph padding can be emitted as short, thick vertical rules next
/// to a real cell wall. They must not introduce a column through wrapped cells.
fn discard_padding_stubs(vertical: &mut Vec<AxisSegment>, spans: &[StyledSpan]) {
    if spans.is_empty() {
        return;
    }
    let keep: Vec<bool> = vertical
        .iter()
        .map(|stub| {
            !vertical.iter().any(|wall| {
                let gap = (stub.axis - wall.axis).abs();
                gap > COORD_SNAP_TOL
                    && gap <= 8.0
                    && wall.len() >= stub.len() * 5.0
                    && wall.lo <= stub.lo + 1.0
                    && wall.hi >= stub.hi - 1.0
                    && !spans.iter().any(|s| {
                        let (x, y) = s.bbox.center();
                        !s.is_whitespace_only()
                            && x.0 > stub.axis.min(wall.axis)
                            && x.0 < stub.axis.max(wall.axis)
                            && y.0 >= stub.lo
                            && y.0 <= stub.hi
                    })
            })
        })
        .collect();
    let mut index = 0;
    vertical.retain(|_| {
        let retained = keep[index];
        index += 1;
        retained
    });
}

fn recover_open_grid(
    page: PageIndex,
    page_box: BBox,
    comp: &GridComponent,
    double_rules: &[DoubleRuleHint],
    spans: &[StyledSpan],
) -> Option<DetectedGrid> {
    let (top, bottom, dividers) = extract_open_grid_axes(comp, spans)?;
    let text: Vec<&StyledSpan> = spans
        .iter()
        .filter(|s| {
            !s.is_empty()
                && !s.is_whitespace_only()
                && s.bbox.left.0 >= comp.bbox.left.0 - 1.0
                && s.bbox.right.0 <= comp.bbox.right.0 + 1.0
                && s.bbox.center().1.0 >= comp.bbox.bottom.0
                && s.bbox.top.0 <= top + s.font_size.0 * 2.5
        })
        .collect();
    let above: Vec<&&StyledSpan> = text.iter().filter(|s| s.bbox.bottom.0 > top).collect();
    let below: Vec<&&StyledSpan> = text.iter().filter(|s| s.bbox.top.0 < bottom).collect();
    if dividers.len() == 1
        && above
            .iter()
            .any(|s| s.text.trim().ends_with(['.', '?', '!', '。']))
    {
        return None;
    }
    let above_cols = count_open_grid_occupied_cols(&above, &dividers);
    let below_cols = count_open_grid_occupied_cols(&below, &dividers);
    let min_above = if dividers.len() == 1 { 1 } else { 2 };
    if above_cols < min_above || below_cols < 2 {
        return None;
    }
    let top_y = above.iter().map(|s| s.bbox.top.0).fold(top, f32::max) + 2.0;
    let bottom_y = below.iter().map(|s| s.bbox.bottom.0).fold(bottom, f32::min) - 2.0;
    let recovered = build_recovered_open_component(
        comp,
        &dividers,
        &above,
        top,
        top_y,
        bottom_y,
        dividers.len() == 1 && above_cols == 1,
    );
    let mut grid = build_detected_grid(page, page_box, &recovered, double_rules, spans)?;
    if !grid
        .double_rule_ys
        .iter()
        .any(|&y| (y - top).abs() <= INTERSECTION_EPS)
    {
        grid.double_rule_ys.push(top);
    }
    Some(grid)
}

fn extract_open_grid_axes<'a>(
    comp: &'a GridComponent,
    spans: &[StyledSpan],
) -> Option<(f32, f32, Vec<&'a AxisSegment>)> {
    if spans.is_empty() || comp.v_lines.is_empty() {
        return None;
    }
    let full_rules: Vec<_> = comp
        .h_lines
        .iter()
        .filter(|h| h.len() >= comp.bbox.width().0 * 0.9)
        .collect();
    if full_rules.len() < 2 {
        return None;
    }
    let top = full_rules
        .iter()
        .map(|h| h.axis)
        .fold(f32::NEG_INFINITY, f32::max);
    let bottom = full_rules
        .iter()
        .map(|h| h.axis)
        .fold(f32::INFINITY, f32::min);
    let dividers: Vec<_> = comp
        .v_lines
        .iter()
        .filter(|v| {
            v.axis > comp.bbox.left.0 + 2.0
                && v.axis < comp.bbox.right.0 - 2.0
                && v.hi >= top - 3.0
                && v.lo < bottom - 8.0
        })
        .collect();
    if dividers.is_empty() || (dividers.len() < 2 && full_rules.len() < 3) {
        return None;
    }
    if dividers.len() == 1 {
        let w = comp.bbox.width().0.max(1.0);
        let rel_x = (dividers[0].axis - comp.bbox.left.0) / w;
        if !(0.20..=0.80).contains(&rel_x) {
            return None;
        }
    }
    Some((top, bottom, dividers))
}

fn count_open_grid_occupied_cols(items: &[&&StyledSpan], dividers: &[&AxisSegment]) -> usize {
    let mut cols = vec![false; dividers.len() + 1];
    for s in items {
        let col = dividers
            .iter()
            .filter(|v| s.bbox.center().0.0 > v.axis)
            .count();
        cols[col] = true;
    }
    cols.into_iter().filter(|&b| b).count()
}

fn build_recovered_open_component(
    comp: &GridComponent,
    dividers: &[&AxisSegment],
    above: &[&&StyledSpan],
    top: f32,
    top_y: f32,
    bottom_y: f32,
    single_div_header_merged: bool,
) -> GridComponent {
    let left = comp.bbox.left.0;
    let right = comp.bbox.right.0;
    let mut recovered = GridComponent {
        h_lines: comp.h_lines.clone(),
        v_lines: dividers
            .iter()
            .map(|v| {
                let above_crosses = above
                    .iter()
                    .any(|s| s.bbox.left.0 < v.axis - 0.5 && s.bbox.right.0 > v.axis + 0.5);
                let hi = if v.hi <= top + 1.5 && (above_crosses || single_div_header_merged) {
                    top
                } else {
                    top_y
                };
                AxisSegment {
                    lo: bottom_y,
                    hi,
                    ..(*v).clone()
                }
            })
            .collect(),
        vertices: Vec::new(),
        bbox: BBox::new(left, bottom_y, right, top_y),
    };
    for y in [top_y, bottom_y] {
        recovered.h_lines.push(AxisSegment {
            orientation: LineOrientation::Horizontal,
            axis: y,
            lo: left,
            hi: right,
            thickness: 0.1,
            is_dashed: false,
            source_indices: Vec::new(),
        });
    }
    for x in [left, right] {
        recovered.v_lines.push(AxisSegment {
            orientation: LineOrientation::Vertical,
            axis: x,
            lo: bottom_y,
            hi: top_y,
            thickness: 0.1,
            is_dashed: false,
            source_indices: Vec::new(),
        });
    }
    for s in recovered.h_lines.iter().chain(&recovered.v_lines) {
        recovered.vertices.extend_from_slice(&s.endpoints());
    }
    recovered
}

fn collect_axis_segments(
    lines: &[VectorLine],
    already_used: &[bool],
) -> (Vec<AxisSegment>, Vec<AxisSegment>) {
    let mut h_lines = Vec::new();
    let mut v_lines = Vec::new();
    for (idx, line) in lines.iter().enumerate() {
        if already_used.get(idx).copied().unwrap_or(false)
            || line.thickness.0 > MAX_LINE_WIDTH
            || line.length().0 < MIN_GRID_LINE_LENGTH
        {
            continue;
        }
        match line.orientation {
            LineOrientation::Horizontal => {
                let lo = line.start.0.0.min(line.end.0.0);
                let hi = line.start.0.0.max(line.end.0.0);
                let axis = 0.5 * (line.start.1.0 + line.end.1.0);
                h_lines.push(AxisSegment {
                    orientation: LineOrientation::Horizontal,
                    axis,
                    lo,
                    hi,
                    thickness: line.thickness.0.max(0.1),
                    is_dashed: line.is_dashed,
                    source_indices: vec![idx],
                });
            }
            LineOrientation::Vertical => {
                let lo = line.start.1.0.min(line.end.1.0);
                let hi = line.start.1.0.max(line.end.1.0);
                let axis = 0.5 * (line.start.0.0 + line.end.0.0);
                v_lines.push(AxisSegment {
                    orientation: LineOrientation::Vertical,
                    axis,
                    lo,
                    hi,
                    thickness: line.thickness.0.max(0.1),
                    is_dashed: line.is_dashed,
                    source_indices: vec![idx],
                });
            }
        }
    }
    (h_lines, v_lines)
}

fn merge_collinear_segments(mut segments: Vec<AxisSegment>) -> Vec<AxisSegment> {
    if segments.len() <= 1 {
        return segments;
    }
    segments.sort_by(|a, b| {
        a.axis
            .total_cmp(&b.axis)
            .then_with(|| a.lo.total_cmp(&b.lo))
    });
    let mut groups: Vec<Vec<AxisSegment>> = Vec::new();
    for seg in segments {
        let same_group = groups.last().is_some_and(|group| {
            let ref_seg = &group[0];
            let tol = (0.5 * (ref_seg.thickness + seg.thickness) + 0.4).min(1.2);
            (seg.axis - ref_seg.axis).abs() <= tol
        });
        if same_group {
            groups.last_mut().unwrap().push(seg);
        } else {
            groups.push(vec![seg]);
        }
    }
    let mut merged = Vec::new();
    for mut group in groups {
        group.sort_by(|a, b| a.lo.total_cmp(&b.lo).then_with(|| a.hi.total_cmp(&b.hi)));
        for seg in group {
            let can_merge = merged
                .last()
                .is_some_and(|prev: &AxisSegment| should_merge_collinear(prev, &seg));
            if can_merge {
                merge_into_segment(merged.last_mut().unwrap(), seg);
            } else {
                merged.push(seg);
            }
        }
    }
    merged
}

fn should_merge_collinear(a: &AxisSegment, b: &AxisSegment) -> bool {
    let axis_tol = (0.5 * (a.thickness + b.thickness) + 0.4).min(1.2);
    if (a.axis - b.axis).abs() > axis_tol {
        return false;
    }
    // Segment groups are ordered by axis, not by their longitudinal extent.
    // The next group can start below the previous one; a signed gap would
    // then join distant diagram and table rules across intervening prose.
    let gap = (a.lo.max(b.lo) - a.hi.min(b.hi)).max(0.0);
    let touch_tol = COLLINEAR_TOUCH_GAP + 0.5 * (a.thickness + b.thickness);
    if gap <= touch_tol {
        return true;
    }
    if (a.is_dashed || b.is_dashed) && gap <= DASHED_MAX_GAP {
        return true;
    }
    a.len() <= SHORT_DASH_MAX_LEN && b.len() <= SHORT_DASH_MAX_LEN && gap <= SHORT_DASH_MAX_GAP
}

fn merge_into_segment(target: &mut AxisSegment, next: AxisSegment) {
    let len_a = target.len().max(0.1);
    let len_b = next.len().max(0.1);
    target.axis = (target.axis * len_a + next.axis * len_b) / (len_a + len_b);
    target.lo = target.lo.min(next.lo);
    target.hi = target.hi.max(next.hi);
    target.thickness = target.thickness.max(next.thickness);
    target.is_dashed |= next.is_dashed;
    target.source_indices.extend(next.source_indices);
}

fn collapse_double_rules(
    mut segments: Vec<AxisSegment>,
    record_hints: bool,
) -> (Vec<AxisSegment>, Vec<DoubleRuleHint>) {
    if segments.len() <= 1 {
        return (segments, Vec::new());
    }
    segments.sort_by(|a, b| {
        a.axis
            .total_cmp(&b.axis)
            .then_with(|| a.lo.total_cmp(&b.lo))
    });
    let mut consumed = vec![false; segments.len()];
    let mut out = Vec::with_capacity(segments.len());
    let mut hints = Vec::new();
    for i in 0..segments.len() {
        if consumed[i] {
            continue;
        }
        let mut combined = segments[i].clone();
        let mut collapsed = false;
        for j in (i + 1)..segments.len() {
            if consumed[j] {
                continue;
            }
            let delta = (segments[j].axis - combined.axis).abs();
            if delta > DOUBLE_RULE_MAX_GAP {
                break;
            }
            if is_parallel_double_rule(&combined, &segments[j]) {
                consumed[j] = true;
                collapsed = true;
                let mid = 0.5 * (combined.axis + segments[j].axis);
                let span_thick = (delta + 0.5 * (combined.thickness + segments[j].thickness))
                    .min(MAX_LINE_WIDTH);
                combined.axis = mid;
                combined.lo = combined.lo.min(segments[j].lo);
                combined.hi = combined.hi.max(segments[j].hi);
                combined.thickness = combined.thickness.max(span_thick);
                combined
                    .source_indices
                    .extend_from_slice(&segments[j].source_indices);
            }
        }
        if collapsed && record_hints {
            hints.push(DoubleRuleHint {
                y: combined.axis,
                left: combined.lo,
                right: combined.hi,
            });
        }
        out.push(combined);
    }
    (out, hints)
}

fn is_parallel_double_rule(a: &AxisSegment, b: &AxisSegment) -> bool {
    let min_len = a.len().min(b.len());
    if min_len < DOUBLE_RULE_MIN_LEN {
        return false;
    }
    let overlap = (a.hi.min(b.hi) - a.lo.max(b.lo)).max(0.0);
    overlap / min_len >= DOUBLE_RULE_MIN_OVERLAP_RATIO
}

fn build_connected_components(
    h_lines: Vec<AxisSegment>,
    mut v_lines: Vec<AxisSegment>,
    spans: &[StyledSpan],
) -> Vec<GridComponent> {
    let h_count = h_lines.len();
    let total = h_count + v_lines.len();
    let mut uf = UnionFind::new(total);
    let mut intersections: Vec<(usize, GridVertex)> = Vec::new();

    for (hi, h) in h_lines.iter().enumerate() {
        for (vi, v) in v_lines.iter().enumerate() {
            if let Some(vertex) = intersect_hv(h, v) {
                uf.union(hi, h_count + vi);
                intersections.push((hi, vertex));
            }
        }
    }
    connect_close_segment_endpoints(&h_lines, &v_lines, &mut uf);
    attach_near_bottom_rules(&h_lines, &mut v_lines, &mut uf, &mut intersections, spans);

    let mut groups: Vec<Option<GridComponent>> = (0..total).map(|_| None).collect();
    for (hi, h) in h_lines.into_iter().enumerate() {
        let root = uf.find(hi);
        add_segment_to_component(&mut groups[root], h);
    }
    for (vi, v) in v_lines.into_iter().enumerate() {
        let root = uf.find(h_count + vi);
        add_segment_to_component(&mut groups[root], v);
    }
    for (hi, vertex) in intersections {
        let root = uf.find(hi);
        if let Some(comp) = groups[root].as_mut() {
            comp.vertices.push(vertex);
        }
    }
    let mut components: Vec<GridComponent> = groups
        .into_iter()
        .flatten()
        .filter(is_valid_component)
        .collect();
    merge_vertically_aligned_open_components(&mut components, spans);
    components
}

fn attach_near_bottom_rules(
    h_lines: &[AxisSegment],
    v_lines: &mut [AxisSegment],
    uf: &mut UnionFind,
    intersections: &mut Vec<(usize, GridVertex)>,
    spans: &[StyledSpan],
) {
    const MAX_BOTTOM_RULE_GAP: f32 = 16.0;
    const MIN_LONG_V_LEN: f32 = 40.0;
    const MIN_BOTTOM_RULE_LEN: f32 = 100.0;
    let h_count = h_lines.len();
    if h_count < 2 || v_lines.is_empty() {
        return;
    }
    let mut comp_v_roots = vec![false; h_count + v_lines.len()];
    for vi in 0..v_lines.len() {
        let root = uf.find(h_count + vi);
        comp_v_roots[root] = true;
    }
    for (hi, h) in h_lines.iter().enumerate() {
        if h.len() < MIN_BOTTOM_RULE_LEN || comp_v_roots[uf.find(hi)] {
            continue;
        }
        let mut candidate_root: Option<usize> = None;
        let mut matching_vs: Vec<usize> = Vec::new();
        for (vi, v) in v_lines.iter().enumerate() {
            let gap = v.lo - h.axis;
            if v.len() < MIN_LONG_V_LEN
                || gap <= 0.0
                || gap > MAX_BOTTOM_RULE_GAP
                || v.axis <= h.lo + 2.0
                || v.axis >= h.hi - 2.0
            {
                continue;
            }
            let root = uf.find(h_count + vi);
            if root_aligns_with_bottom_rule(root, h, h_lines, v_lines, uf)
                && (candidate_root.is_none() || candidate_root == Some(root))
            {
                candidate_root = Some(root);
                matching_vs.push(vi);
            }
        }
        if let Some(root) = candidate_root
            && !matching_vs.is_empty()
            && !bottom_gap_has_caption(h, &matching_vs, v_lines, spans)
        {
            for vi in matching_vs {
                v_lines[vi].lo = h.axis;
                let r = h.half_thickness().max(v_lines[vi].half_thickness());
                intersections.push((hi, GridVertex::new(v_lines[vi].axis, h.axis, r)));
                uf.union(hi, h_count + vi);
            }
            let new_root = uf.find(hi);
            comp_v_roots[new_root] = true;
            comp_v_roots[root] = true;
        }
    }
}

fn root_aligns_with_bottom_rule(
    root: usize,
    bottom_h: &AxisSegment,
    h_lines: &[AxisSegment],
    v_lines: &[AxisSegment],
    uf: &mut UnionFind,
) -> bool {
    let h_count = h_lines.len();
    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut min_h_y = f32::INFINITY;
    for (i, h) in h_lines.iter().enumerate() {
        if uf.find(i) == root {
            min_x = min_x.min(h.lo);
            max_x = max_x.max(h.hi);
            min_h_y = min_h_y.min(h.axis);
        }
    }
    if !min_x.is_finite()
        || (min_x - bottom_h.lo).abs() > 3.0
        || (max_x - bottom_h.hi).abs() > 3.0
        || min_h_y <= bottom_h.axis + 20.0
    {
        return false;
    }
    for (vi, v) in v_lines.iter().enumerate() {
        if uf.find(h_count + vi) == root && v.lo < bottom_h.axis - 1.5 {
            return false;
        }
    }
    true
}

fn bottom_gap_has_caption(
    bottom_h: &AxisSegment,
    matching_vs: &[usize],
    v_lines: &[AxisSegment],
    spans: &[StyledSpan],
) -> bool {
    let top_y = matching_vs
        .iter()
        .map(|&vi| v_lines[vi].lo)
        .fold(f32::INFINITY, f32::min);
    let mut text = String::new();
    for s in spans {
        let (cx, cy) = s.bbox.center();
        if cx.0 >= bottom_h.lo - 2.0
            && cx.0 <= bottom_h.hi + 2.0
            && cy.0 >= bottom_h.axis
            && cy.0 <= top_y + 1.0
        {
            if !text.is_empty() {
                text.push(' ');
            }
            text.push_str(s.text.trim());
        }
    }
    !text.is_empty() && crate::layout::caption::is_caption_or_note_text(text.trim())
}

fn merge_vertically_aligned_open_components(
    components: &mut Vec<GridComponent>,
    spans: &[StyledSpan],
) {
    if components.len() < 2 {
        return;
    }
    components.sort_by(|a, b| {
        b.bbox
            .top
            .0
            .total_cmp(&a.bbox.top.0)
            .then_with(|| a.bbox.left.0.total_cmp(&b.bbox.left.0))
    });
    let mut merged: Vec<GridComponent> = Vec::with_capacity(components.len());
    for comp in std::mem::take(components) {
        if let Some(prev) = merged
            .iter_mut()
            .rev()
            .find(|upper| can_merge_banner_separated_components(upper, &comp, spans))
        {
            prev.h_lines.extend(comp.h_lines);
            prev.v_lines.extend(comp.v_lines);
            prev.vertices.extend(comp.vertices);
            prev.bbox = prev.bbox.union(comp.bbox);
        } else {
            merged.push(comp);
        }
    }
    *components = merged;
}

fn can_merge_banner_separated_components(
    upper: &GridComponent,
    lower: &GridComponent,
    spans: &[StyledSpan],
) -> bool {
    if (upper.bbox.left.0 - lower.bbox.left.0).abs() > 3.0
        || (upper.bbox.right.0 - lower.bbox.right.0).abs() > 3.0
    {
        return false;
    }
    let gap = upper.bbox.bottom.0 - lower.bbox.top.0;
    if !(-2.0..=28.0).contains(&gap)
        || has_outer_vertical_walls(upper)
        || has_outer_vertical_walls(lower)
    {
        return false;
    }
    let width = upper.bbox.width().0.max(lower.bbox.width().0);
    let upper_has_bot = upper
        .h_lines
        .iter()
        .any(|h| (h.axis - upper.bbox.bottom.0).abs() <= 2.0 && h.len() >= width * 0.9);
    let lower_has_top = lower
        .h_lines
        .iter()
        .any(|h| (h.axis - lower.bbox.top.0).abs() <= 2.0 && h.len() >= width * 0.9);
    if !upper_has_bot || !lower_has_top {
        return false;
    }
    let upper_xs = interior_vertical_xs(upper);
    let lower_xs = interior_vertical_xs(lower);
    if upper_xs.is_empty() || lower_xs.is_empty() {
        return false;
    }
    let (shorter, longer) = if upper_xs.len() <= lower_xs.len() {
        (&upper_xs, &lower_xs)
    } else {
        (&lower_xs, &upper_xs)
    };
    let xs_aligned = shorter
        .iter()
        .all(|&x| longer.iter().any(|&ox| (x - ox).abs() <= 1.5));
    xs_aligned && !gap_has_standalone_table_heading(upper, lower, spans)
}

fn has_outer_vertical_walls(comp: &GridComponent) -> bool {
    let h = comp.bbox.height().0.max(1.0);
    let left_h: f32 = comp
        .v_lines
        .iter()
        .filter(|v| (v.axis - comp.bbox.left.0).abs() <= 2.0)
        .map(AxisSegment::len)
        .sum();
    let right_h: f32 = comp
        .v_lines
        .iter()
        .filter(|v| (v.axis - comp.bbox.right.0).abs() <= 2.0)
        .map(AxisSegment::len)
        .sum();
    left_h >= h * 0.5 || right_h >= h * 0.5
}

fn gap_has_standalone_table_heading(
    upper: &GridComponent,
    lower: &GridComponent,
    spans: &[StyledSpan],
) -> bool {
    if spans.is_empty() {
        return false;
    }
    let left = upper.bbox.left.0.min(lower.bbox.left.0) - 4.0;
    let right = upper.bbox.right.0.max(lower.bbox.right.0) + 4.0;
    let mut mid_spans: Vec<&StyledSpan> = spans
        .iter()
        .filter(|s| {
            let (cx, cy) = s.bbox.center();
            cx.0 >= left
                && cx.0 <= right
                && cy.0 <= upper.bbox.bottom.0 + 1.0
                && cy.0 >= lower.bbox.top.0 - 1.0
        })
        .collect();
    mid_spans.sort_by(|a, b| a.bbox.left.0.total_cmp(&b.bbox.left.0));
    let mid_text: String = mid_spans
        .iter()
        .map(|s| s.text.trim())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let trimmed = mid_text.trim();
    if trimmed.is_empty() {
        return false;
    }
    let cn_section = trimmed
        .starts_with(['一', '二', '三', '四', '五', '六', '七', '八', '九', '十'])
        && trimmed
            .chars()
            .nth(1)
            .is_some_and(|c| matches!(c, '、' | '.' | '．'));
    cn_section || crate::layout::caption::is_caption_or_note_text(trimmed)
}

fn interior_vertical_xs(comp: &GridComponent) -> Vec<f32> {
    let mut xs: Vec<f32> = comp
        .v_lines
        .iter()
        .filter(|v| v.axis > comp.bbox.left.0 + 2.0 && v.axis < comp.bbox.right.0 - 2.0)
        .map(|v| v.axis)
        .collect();
    xs.sort_by(f32::total_cmp);
    xs.dedup_by(|a, b| (*a - *b).abs() <= 1.5);
    xs
}

fn intersect_hv(h: &AxisSegment, v: &AxisSegment) -> Option<GridVertex> {
    let hr = h.half_thickness();
    let vr = v.half_thickness();
    if v.axis + vr + INTERSECTION_EPS < h.lo - hr || v.axis - vr - INTERSECTION_EPS > h.hi + hr {
        return None;
    }
    if h.axis + hr + INTERSECTION_EPS < v.lo - vr || h.axis - hr - INTERSECTION_EPS > v.hi + vr {
        return None;
    }
    Some(GridVertex::new(v.axis, h.axis, hr.max(vr)))
}

fn connect_close_segment_endpoints(
    h_lines: &[AxisSegment],
    v_lines: &[AxisSegment],
    uf: &mut UnionFind,
) {
    let h_count = h_lines.len();
    for (hi, h) in h_lines.iter().enumerate() {
        let h_pts = h.endpoints();
        for (vi, v) in v_lines.iter().enumerate() {
            if uf.find(hi) == uf.find(h_count + vi) {
                continue;
            }
            let v_pts = v.endpoints();
            if h_pts
                .iter()
                .any(|hp| v_pts.iter().any(|vp| hp.is_close_to(*vp)))
            {
                uf.union(hi, h_count + vi);
            }
        }
    }
}

fn add_segment_to_component(slot: &mut Option<GridComponent>, seg: AxisSegment) {
    let bbox = seg.bbox();
    let endpoints = seg.endpoints();
    let comp = slot.get_or_insert_with(|| GridComponent {
        h_lines: Vec::new(),
        v_lines: Vec::new(),
        vertices: Vec::new(),
        bbox,
    });
    comp.bbox = comp.bbox.union(bbox);
    comp.vertices.extend_from_slice(&endpoints);
    match seg.orientation {
        LineOrientation::Horizontal => comp.h_lines.push(seg),
        LineOrientation::Vertical => comp.v_lines.push(seg),
    }
}

fn is_valid_component(comp: &GridComponent) -> bool {
    let h = comp.h_lines.len();
    let v = comp.v_lines.len();
    if comp.vertices.len() <= 2 || h == 0 || v == 0 {
        return false;
    }
    !((h <= 2 && v <= 1) || (h <= 1 && v <= 2))
}

fn build_detected_grid(
    page: PageIndex,
    page_box: BBox,
    comp: &GridComponent,
    double_rules: &[DoubleRuleHint],
    spans: &[StyledSpan],
) -> Option<DetectedGrid> {
    build_detected_grid_with_axes(page, page_box, comp, double_rules, false, spans)
        .or_else(|| build_detected_grid_with_axes(page, page_box, comp, double_rules, true, spans))
}

fn build_detected_grid_with_axes(
    page: PageIndex,
    page_box: BBox,
    comp: &GridComponent,
    double_rules: &[DoubleRuleHint],
    rule_axes_only: bool,
    spans: &[StyledSpan],
) -> Option<DetectedGrid> {
    let ((mut x_coords, mut x_widths), (mut y_coords, mut y_widths)) = if rule_axes_only {
        // A border fragment may stop in the padding of a merged cell. Its free
        // endpoint is not a row/column boundary: only a perpendicular rule provides
        // that evidence. Including both coordinates of every endpoint creates
        // phantom rows and non-rectangular merged cells in Word-generated tables.
        let mut x_vertices: Vec<_> = comp
            .v_lines
            .iter()
            .map(|s| GridVertex::new(s.axis, 0.0, s.half_thickness()))
            .collect();
        let mut y_vertices: Vec<_> = comp
            .h_lines
            .iter()
            .map(|s| GridVertex::new(0.0, s.axis, s.half_thickness()))
            .collect();
        // Open sides are still defined by the outer endpoints of the other axis.
        if let Some(first) = comp.vertices.iter().min_by(|a, b| a.x.total_cmp(&b.x))
            && !has_nearby_outer_rule(
                first.x,
                &comp.v_lines,
                comp.bbox.height().0,
                comp.bbox.width().0,
            )
        {
            x_vertices.push(*first);
        }
        if let Some(last) = comp.vertices.iter().max_by(|a, b| a.x.total_cmp(&b.x))
            && !has_nearby_outer_rule(
                last.x,
                &comp.v_lines,
                comp.bbox.height().0,
                comp.bbox.width().0,
            )
        {
            x_vertices.push(*last);
        }
        if let Some(first) = comp.vertices.iter().min_by(|a, b| a.y.total_cmp(&b.y))
            && !has_nearby_outer_rule(
                first.y,
                &comp.h_lines,
                comp.bbox.width().0,
                comp.bbox.height().0,
            )
        {
            y_vertices.push(*first);
        }
        if let Some(last) = comp.vertices.iter().max_by(|a, b| a.y.total_cmp(&b.y))
            && !has_nearby_outer_rule(
                last.y,
                &comp.h_lines,
                comp.bbox.width().0,
                comp.bbox.height().0,
            )
        {
            y_vertices.push(*last);
        }
        (cluster_x_coords(&x_vertices), cluster_y_coords(&y_vertices))
    } else {
        (
            cluster_x_coords(&comp.vertices),
            cluster_y_coords(&comp.vertices),
        )
    };
    let row_count = y_coords.len().checked_sub(1)?;
    let col_count = x_coords.len().checked_sub(1)?;
    if row_count == 0 || col_count == 0 {
        return None;
    }
    if row_count == 1 && col_count == 1 && is_page_border_frame(page_box, comp.bbox) {
        return None;
    }
    let mut walls = populate_grid_walls(
        comp, row_count, col_count, &x_coords, &x_widths, &y_coords, &y_widths,
    );
    let matrix = resolve_merged_cells(&walls, row_count, col_count).or_else(|| {
        if !complete_open_group_header(&mut walls, &x_coords, &y_coords, spans) {
            return None;
        }
        resolve_merged_cells(&walls, row_count, col_count)
    })?;
    let (final_rows, final_cols, final_matrix) = prune_redundant_rows_and_cols(
        matrix,
        row_count,
        col_count,
        &mut x_coords,
        &mut x_widths,
        &mut y_coords,
        &mut y_widths,
    );
    if final_rows == 0 || final_cols == 0 {
        return None;
    }
    if !check_outer_borders(&walls, final_rows, final_cols) {
        return None;
    }
    let table = materialize_table(
        page,
        comp.bbox,
        final_rows,
        final_cols,
        &final_matrix,
        x_coords,
        x_widths,
        y_coords,
        y_widths,
    )?;
    if !table.verify_topology() {
        return None;
    }
    let double_rule_ys = collect_table_double_rules(double_rules, table.bbox);
    let used_line_indices = collect_component_line_indices(comp);
    Some(DetectedGrid {
        table,
        double_rule_ys,
        used_line_indices,
        refinement: super::TableRefinement::RowsAndColumns,
    })
}

fn has_nearby_outer_rule(
    value: f32,
    rules: &[AxisSegment],
    cross_extent: f32,
    extent: f32,
) -> bool {
    let tolerance = (extent * 0.025).clamp(COORD_SNAP_TOL, 8.0);
    rules
        .iter()
        .any(|rule| (rule.axis - value).abs() <= tolerance && rule.len() >= cross_extent * 0.75)
}

fn cluster_x_coords(vertices: &[GridVertex]) -> (Vec<f32>, Vec<f32>) {
    let mut sorted = vertices.to_vec();
    sorted.sort_by(|a, b| a.left().total_cmp(&b.left()));
    let mut coords = Vec::new();
    let mut widths = Vec::new();
    let mut x1 = sorted[0].left();
    let mut x2 = sorted[0].right();
    for v in &sorted {
        let gap_tol = (VERTEX_TABLE_FACTOR * v.radius).max(1.0);
        if x2 < v.left() - gap_tol {
            coords.push(0.5 * (x1 + x2));
            widths.push((x2 - x1).max(0.0));
            x1 = v.left();
            x2 = v.right();
        } else if x2 < v.right() {
            x2 = v.right();
        }
    }
    coords.push(0.5 * (x1 + x2));
    widths.push((x2 - x1).max(0.0));
    (coords, widths)
}

fn cluster_y_coords(vertices: &[GridVertex]) -> (Vec<f32>, Vec<f32>) {
    let mut sorted = vertices.to_vec();
    sorted.sort_by(|a, b| b.top().total_cmp(&a.top()));
    let mut coords = Vec::new();
    let mut widths = Vec::new();
    let mut y1 = sorted[0].top();
    let mut y2 = sorted[0].bottom();
    for v in &sorted {
        let gap_tol = (VERTEX_TABLE_FACTOR * v.radius).max(1.0);
        if y2 > v.top() + gap_tol {
            coords.push(0.5 * (y1 + y2));
            widths.push((y1 - y2).max(0.0));
            y1 = v.top();
            y2 = v.bottom();
        } else if y2 > v.bottom() {
            y2 = v.bottom();
        }
    }
    coords.push(0.5 * (y1 + y2));
    widths.push((y1 - y2).max(0.0));
    (coords, widths)
}

fn populate_grid_walls(
    comp: &GridComponent,
    row_count: usize,
    col_count: usize,
    x_coords: &[f32],
    x_widths: &[f32],
    y_coords: &[f32],
    y_widths: &[f32],
) -> GridWalls {
    let mut walls = GridWalls {
        has_bottom: vec![vec![false; col_count]; row_count],
        has_right: vec![vec![false; col_count]; row_count],
        has_top_outer: vec![false; col_count],
        has_bottom_outer: vec![false; col_count],
        has_left_outer: vec![false; row_count],
        has_right_outer: vec![false; row_count],
    };
    apply_horizontal_walls(
        &comp.h_lines,
        row_count,
        x_coords,
        x_widths,
        y_coords,
        y_widths,
        &mut walls,
    );
    apply_vertical_walls(
        &comp.v_lines,
        col_count,
        x_coords,
        x_widths,
        y_coords,
        y_widths,
        &mut walls,
    );
    walls
}

fn apply_horizontal_walls(
    h_lines: &[AxisSegment],
    row_count: usize,
    x_coords: &[f32],
    x_widths: &[f32],
    y_coords: &[f32],
    y_widths: &[f32],
    walls: &mut GridWalls,
) {
    for h in h_lines {
        let Some(r_idx) = find_coord_index(y_coords, y_widths, h.axis) else {
            continue;
        };
        let (Some(c0), Some(c1)) = (
            find_rule_endpoint(x_coords, x_widths, h.lo),
            find_rule_endpoint(x_coords, x_widths, h.hi),
        ) else {
            continue;
        };
        if c0 >= c1 {
            continue;
        }
        if r_idx == 0 {
            walls.has_top_outer[c0..c1].fill(true);
        } else if r_idx == row_count {
            walls.has_bottom_outer[c0..c1].fill(true);
        } else if r_idx < row_count {
            walls.has_bottom[r_idx - 1][c0..c1].fill(true);
        }
    }
}

fn apply_vertical_walls(
    v_lines: &[AxisSegment],
    col_count: usize,
    x_coords: &[f32],
    x_widths: &[f32],
    y_coords: &[f32],
    y_widths: &[f32],
    walls: &mut GridWalls,
) {
    for v in v_lines {
        let Some(c_idx) = find_coord_index(x_coords, x_widths, v.axis) else {
            continue;
        };
        let (Some(r0), Some(r1)) = (
            find_rule_endpoint(y_coords, y_widths, v.hi).or_else(|| {
                y_coords
                    .windows(2)
                    .position(|ys| v.hi < ys[0] && v.hi > ys[1])
            }),
            find_rule_endpoint(y_coords, y_widths, v.lo).or_else(|| {
                y_coords
                    .windows(2)
                    .position(|ys| v.lo < ys[0] && v.lo > ys[1])
                    .map(|r| r + 1)
            }),
        ) else {
            continue;
        };
        if r0 >= r1 {
            continue;
        }
        if c_idx == 0 {
            walls.has_left_outer[r0..r1].fill(true);
        } else if c_idx == col_count {
            walls.has_right_outer[r0..r1].fill(true);
        } else if c_idx < col_count {
            for row in &mut walls.has_right[r0..r1] {
                row[c_idx - 1] = true;
            }
        }
    }
}

fn find_coord_index(coords: &[f32], widths: &[f32], value: f32) -> Option<usize> {
    for (idx, (&coord, &width)) in coords.iter().zip(widths.iter()).enumerate() {
        let half = 0.5 * width + COORD_EPS;
        if value >= coord - half && value <= coord + half {
            return Some(idx);
        }
    }
    let mut best: Option<(usize, f32)> = None;
    for (idx, (&coord, &width)) in coords.iter().zip(widths.iter()).enumerate() {
        let dist = (value - coord).abs();
        let limit = (0.5 * width + COORD_SNAP_TOL).max(COORD_SNAP_TOL);
        if dist <= limit && best.is_none_or(|(_, d)| dist < d) {
            best = Some((idx, dist));
        }
    }
    best.map(|(idx, _)| idx)
}

fn find_rule_endpoint(coords: &[f32], widths: &[f32], value: f32) -> Option<usize> {
    find_coord_index(coords, widths, value).or_else(|| {
        let (&first, &last) = (coords.first()?, coords.last()?);
        let tolerance = ((last - first) * 0.025).clamp(COORD_SNAP_TOL, 8.0);
        if value < first && first - value <= tolerance {
            Some(0)
        } else if value > last && value - last <= tolerance {
            Some(coords.len() - 1)
        } else {
            None
        }
    })
}

fn resolve_merged_cells(
    walls: &GridWalls,
    row_count: usize,
    col_count: usize,
) -> Option<Vec<Vec<CellMeta>>> {
    let mut matrix = init_cell_meta_matrix(walls, row_count, col_count);
    for r in (0..row_count).rev() {
        for c in (0..col_count).rev() {
            if matrix[r][c].col_span == 0 {
                matrix[r][c].col_span = matrix[r][c + 1].col_span + 1;
            }
            if matrix[r][c].row_span == 0 {
                matrix[r][c].row_span = matrix[r + 1][c].row_span + 1;
            }
        }
    }
    propagate_and_validate_spans(&mut matrix, row_count, col_count).then_some(matrix)
}

fn init_cell_meta_matrix(
    walls: &GridWalls,
    row_count: usize,
    col_count: usize,
) -> Vec<Vec<CellMeta>> {
    (0..row_count)
        .map(|r| {
            (0..col_count)
                .map(|c| CellMeta {
                    origin_r: r,
                    origin_c: c,
                    row_span: usize::from(r + 1 == row_count || walls.has_bottom[r][c]),
                    col_span: usize::from(c + 1 == col_count || walls.has_right[r][c]),
                })
                .collect()
        })
        .collect()
}

fn propagate_and_validate_spans(
    matrix: &mut [Vec<CellMeta>],
    row_count: usize,
    col_count: usize,
) -> bool {
    for r in 0..row_count {
        for c in 0..col_count {
            let cell = matrix[r][c];
            let (or, oc, sr, sc) = (cell.origin_r, cell.origin_c, cell.row_span, cell.col_span);
            if sr == 0 || sc == 0 || or + sr > row_count || oc + sc > col_count {
                return false;
            }
            if oc + sc > c + 1 {
                let right = matrix[r][c + 1];
                let valid = if r == or {
                    right.origin_r == r
                        && right.origin_c == c + 1
                        && right.row_span == sr
                        && right.origin_c + right.col_span == oc + sc
                } else {
                    right == cell
                };
                if !valid {
                    return false;
                }
                matrix[r][c + 1] = cell;
            }
            if or + sr > r + 1 {
                let down = matrix[r + 1][c];
                let valid = down.origin_r == r + 1
                    && down.origin_c == c
                    && down.origin_r + down.row_span == or + sr
                    && down.origin_c + down.col_span == oc + sc;
                if !valid {
                    return false;
                }
                matrix[r + 1][c] = cell;
            }
        }
    }
    true
}

fn prune_redundant_rows_and_cols(
    mut matrix: Vec<Vec<CellMeta>>,
    row_count: usize,
    col_count: usize,
    x_coords: &mut Vec<f32>,
    x_widths: &mut Vec<f32>,
    y_coords: &mut Vec<f32>,
    y_widths: &mut Vec<f32>,
) -> (usize, usize, Vec<Vec<CellMeta>>) {
    let (redundant_rows, useful_rows) = partition_rows(&matrix, row_count, col_count);
    let (redundant_cols, useful_cols) = partition_cols(&matrix, row_count, col_count);
    if redundant_rows.is_empty() && redundant_cols.is_empty() {
        return (row_count, col_count, matrix);
    }
    shrink_spans_for_pruned(
        &mut matrix,
        row_count,
        col_count,
        &redundant_rows,
        &redundant_cols,
    );
    for &c in redundant_cols.iter().rev() {
        x_coords.remove(c);
        x_widths.remove(c);
    }
    for &r in redundant_rows.iter().rev() {
        y_coords.remove(r);
        y_widths.remove(r);
    }
    let row_remap = build_index_remap(row_count, &useful_rows);
    let col_remap = build_index_remap(col_count, &useful_cols);
    let pruned: Vec<Vec<CellMeta>> = useful_rows
        .iter()
        .map(|&old_r| {
            useful_cols
                .iter()
                .map(|&old_c| {
                    let meta = &matrix[old_r][old_c];
                    CellMeta {
                        origin_r: row_remap[meta.origin_r],
                        origin_c: col_remap[meta.origin_c],
                        row_span: meta.row_span,
                        col_span: meta.col_span,
                    }
                })
                .collect()
        })
        .collect();
    (useful_rows.len(), useful_cols.len(), pruned)
}

fn partition_rows(
    matrix: &[Vec<CellMeta>],
    row_count: usize,
    col_count: usize,
) -> (Vec<usize>, Vec<usize>) {
    let mut redundant = Vec::new();
    let mut useful = Vec::new();
    for (r, row) in matrix.iter().enumerate().take(row_count) {
        if row.iter().take(col_count).all(|cell| cell.origin_r != r) {
            redundant.push(r);
        } else {
            useful.push(r);
        }
    }
    (redundant, useful)
}

fn partition_cols(
    matrix: &[Vec<CellMeta>],
    row_count: usize,
    col_count: usize,
) -> (Vec<usize>, Vec<usize>) {
    let mut redundant = Vec::new();
    let mut useful = Vec::new();
    for c in 0..col_count {
        if matrix
            .iter()
            .take(row_count)
            .all(|row| row[c].origin_c != c)
        {
            redundant.push(c);
        } else {
            useful.push(c);
        }
    }
    (redundant, useful)
}

fn shrink_spans_for_pruned(
    matrix: &mut [Vec<CellMeta>],
    row_count: usize,
    col_count: usize,
    redundant_rows: &[usize],
    redundant_cols: &[usize],
) {
    for &c in redundant_cols {
        for r in 0..row_count {
            if matrix[r][c].origin_r == r {
                let (or, oc) = (matrix[r][c].origin_r, matrix[r][c].origin_c);
                let rs = matrix[or][oc].row_span;
                let new_cs = matrix[or][oc].col_span.saturating_sub(1);
                update_cell_span(matrix, or, oc, rs, new_cs);
            }
        }
    }
    for &r in redundant_rows {
        for c in 0..col_count {
            if matrix[r][c].origin_c == c {
                let (or, oc) = (matrix[r][c].origin_r, matrix[r][c].origin_c);
                let new_rs = matrix[or][oc].row_span.saturating_sub(1);
                let cs = matrix[or][oc].col_span;
                update_cell_span(matrix, or, oc, new_rs, cs);
            }
        }
    }
}

fn update_cell_span(
    matrix: &mut [Vec<CellMeta>],
    or: usize,
    oc: usize,
    new_rs: usize,
    new_cs: usize,
) {
    for row in matrix.iter_mut() {
        for cell in row.iter_mut() {
            if cell.origin_r == or && cell.origin_c == oc {
                cell.row_span = new_rs;
                cell.col_span = new_cs;
            }
        }
    }
}

fn build_index_remap(old_len: usize, useful: &[usize]) -> Vec<usize> {
    let mut remap = vec![0; old_len];
    for (new_idx, &old_idx) in useful.iter().enumerate() {
        remap[old_idx] = new_idx;
    }
    remap
}

fn check_outer_borders(walls: &GridWalls, final_rows: usize, final_cols: usize) -> bool {
    let Some((last_r, last_c)) = walls
        .has_left_outer
        .len()
        .checked_sub(1)
        .zip(walls.has_top_outer.len().checked_sub(1))
    else {
        return false;
    };
    let tl = walls.has_top_outer[0] || walls.has_left_outer[0];
    let tr = walls.has_top_outer[last_c] || walls.has_right_outer[0];
    let bl = walls.has_bottom_outer[0] || walls.has_left_outer[last_r];
    let br = walls.has_bottom_outer[last_c] || walls.has_right_outer[last_r];
    let suffix_closed = |flags: &[bool]| -> bool {
        let Some(first_true) = flags.iter().position(|&b| b) else {
            return false;
        };
        first_true > 0 && flags[first_true..].iter().all(|&b| b)
    };
    let open_top_left_corner = !tl
        && tr
        && bl
        && br
        && final_rows >= 2
        && final_cols >= 2
        && walls.has_bottom_outer.iter().all(|&b| b)
        && walls.has_right_outer.iter().all(|&b| b)
        && suffix_closed(&walls.has_top_outer)
        && suffix_closed(&walls.has_left_outer);
    if !(open_top_left_corner || tl && tr && bl && br) {
        return false;
    }
    if final_rows > 1 && final_cols > 1 {
        return true;
    }
    walls.has_top_outer.iter().all(|&b| b)
        && walls.has_bottom_outer.iter().all(|&b| b)
        && walls.has_left_outer.iter().all(|&b| b)
        && walls.has_right_outer.iter().all(|&b| b)
}

#[allow(clippy::too_many_arguments)]
fn materialize_table(
    page: PageIndex,
    table_bbox: BBox,
    row_count: usize,
    col_count: usize,
    matrix: &[Vec<CellMeta>],
    x_coords: Vec<f32>,
    x_widths: Vec<f32>,
    y_coords: Vec<f32>,
    y_widths: Vec<f32>,
) -> Option<Table> {
    if x_coords.len() != col_count + 1 || y_coords.len() != row_count + 1 {
        return None;
    }
    for (r, row) in matrix.iter().enumerate().take(row_count) {
        for (c, meta) in row.iter().enumerate().take(col_count) {
            if meta.origin_r == r
                && meta.origin_c == c
                && (meta.row_span == 0
                    || meta.col_span == 0
                    || r + meta.row_span > row_count
                    || c + meta.col_span > col_count)
            {
                return None;
            }
        }
    }
    let (cells, cell_id_grid) =
        build_materialized_cells(page, row_count, col_count, matrix, &x_coords, &y_coords);
    let rows = cell_id_grid
        .into_iter()
        .enumerate()
        .map(|(r, cell_ids)| TableRow {
            id: None,
            row_index: r,
            bbox: BBox::new(
                x_coords[0],
                y_coords[r + 1],
                x_coords[col_count],
                y_coords[r],
            ),
            cell_ids,
            is_header_row: false,
        })
        .collect();
    Some(Table {
        id: None,
        page,
        end_page: page,
        bbox: table_bbox,
        col_count,
        x_coords,
        x_widths,
        y_coords,
        y_widths,
        page_segments: Vec::new(),
        rows,
        cells,
        is_borderless: false,
        is_text_block: false,
        level: None,
        previous_table_id: None,
        next_table_id: None,
    })
}

fn build_materialized_cells(
    page: PageIndex,
    row_count: usize,
    col_count: usize,
    matrix: &[Vec<CellMeta>],
    x_coords: &[f32],
    y_coords: &[f32],
) -> (Vec<TableCell>, Vec<Vec<CellId>>) {
    let mut cells = Vec::new();
    let mut cell_id_grid = vec![vec![CellId::new(0); col_count]; row_count];
    for r in 0..row_count {
        for c in 0..col_count {
            let meta = &matrix[r][c];
            if meta.origin_r == r && meta.origin_c == c {
                let id = CellId::new(cells.len());
                let bbox = BBox::new(
                    x_coords[c],
                    y_coords[r + meta.row_span],
                    x_coords[c + meta.col_span],
                    y_coords[r],
                );
                cells.push(TableCell::new(
                    page,
                    r,
                    c,
                    meta.row_span,
                    meta.col_span,
                    bbox,
                ));
                for grid_row in cell_id_grid.iter_mut().skip(r).take(meta.row_span) {
                    for slot in grid_row.iter_mut().skip(c).take(meta.col_span) {
                        *slot = id;
                    }
                }
            }
        }
    }
    (cells, cell_id_grid)
}

fn collect_table_double_rules(double_rules: &[DoubleRuleHint], table_bbox: BBox) -> Vec<f32> {
    let mut ys = Vec::new();
    let table_w = table_bbox.width().0.max(1.0);
    for rule in double_rules {
        if rule.y <= table_bbox.top.0 + 2.0 && rule.y >= table_bbox.bottom.0 - 2.0 {
            let overlap =
                (rule.right.min(table_bbox.right.0) - rule.left.max(table_bbox.left.0)).max(0.0);
            if overlap >= table_w * 0.6 {
                ys.push(rule.y);
            }
        }
    }
    ys.sort_by(|a, b| b.total_cmp(a));
    ys
}

fn collect_component_line_indices(comp: &GridComponent) -> Vec<usize> {
    let mut indices = Vec::new();
    for seg in comp.h_lines.iter().chain(comp.v_lines.iter()) {
        indices.extend_from_slice(&seg.source_indices);
    }
    indices.sort_unstable();
    indices.dedup();
    indices
}

fn is_page_border_frame(page_box: BBox, bbox: BBox) -> bool {
    let pw = page_box.width().0;
    let ph = page_box.height().0;
    pw > 0.0 && ph > 0.0 && bbox.width().0 > pw * 0.92 && bbox.height().0 > ph * 0.92
}

fn sort_detected_grids(grids: &mut [DetectedGrid]) {
    grids.sort_by(|a, b| {
        b.table
            .bbox
            .top
            .0
            .total_cmp(&a.table.bbox.top.0)
            .then_with(|| a.table.bbox.left.0.total_cmp(&b.table.bbox.left.0))
            .then_with(|| b.table.bbox.area().total_cmp(&a.table.bbox.area()))
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Pt, Rgba};

    fn h_line(x0: f32, x1: f32, y: f32, thickness: f32, dashed: bool) -> VectorLine {
        VectorLine {
            start: (Pt(x0), Pt(y)),
            end: (Pt(x1), Pt(y)),
            thickness: Pt(thickness),
            orientation: LineOrientation::Horizontal,
            color: Rgba::BLACK,
            is_dashed: dashed,
            is_stroked: true,
        }
    }

    fn v_line(x: f32, y0: f32, y1: f32, thickness: f32, dashed: bool) -> VectorLine {
        VectorLine {
            start: (Pt(x), Pt(y0)),
            end: (Pt(x), Pt(y1)),
            thickness: Pt(thickness),
            orientation: LineOrientation::Vertical,
            color: Rgba::BLACK,
            is_dashed: dashed,
            is_stroked: true,
        }
    }

    #[test]
    fn rule_overhangs_do_not_create_phantom_outer_columns_or_rows() {
        let mut lines = vec![];
        for y in [620.0, 650.0, 675.0, 700.0] {
            lines.push(h_line(50.0, 357.0, y, 0.5, false));
        }
        for x in [50.0, 150.0, 250.0] {
            lines.push(v_line(x, 620.0, 700.0, 0.5, false));
        }
        lines.push(v_line(350.0, 618.0, 700.0, 0.5, false));
        let result = detect_page_grids(
            PageIndex::from_zero_based(0),
            BBox::new(0.0, 0.0, 600.0, 800.0),
            &lines,
            &vec![false; lines.len()],
        );
        assert_eq!(result.grids.len(), 1);
        let table = &result.grids[0].table;
        assert_eq!((table.row_count(), table.col_count()), (3, 3));
        assert!(table.verify_topology());
    }

    #[test]
    fn grid_resolves_rowspan_colspan_and_double_rule() {
        let lines = vec![
            h_line(50.0, 350.0, 700.0, 1.0, false),
            h_line(150.0, 350.0, 680.0, 1.0, false),
            h_line(50.0, 350.0, 661.0, 0.8, false),
            h_line(50.0, 350.0, 659.0, 0.8, false),
            h_line(50.0, 350.0, 620.0, 1.0, false),
            v_line(50.0, 620.0, 700.0, 1.0, false),
            v_line(150.0, 620.0, 700.0, 1.0, false),
            v_line(250.0, 620.0, 680.0, 1.0, false),
            v_line(350.0, 620.0, 700.0, 1.0, false),
        ];
        let res = detect_page_grids(
            PageIndex::from_zero_based(0),
            BBox::new(0.0, 0.0, 600.0, 800.0),
            &lines,
            &vec![false; lines.len()],
        );
        assert_eq!(res.grids.len(), 1);
        let grid = &res.grids[0];
        assert!(grid.table.verify_topology());
        assert_eq!(grid.table.row_count(), 3);
        assert_eq!(grid.table.col_count(), 3);
        assert_eq!(grid.table.cell_at(0, 0).unwrap().row_span, 2);
        assert_eq!(grid.table.cell_at(0, 1).unwrap().col_span, 2);
        assert_eq!(grid.table.cell_id_at(1, 0), grid.table.cell_id_at(0, 0));
        assert_eq!(grid.table.cell_id_at(0, 2), grid.table.cell_id_at(0, 1));
        assert_eq!(grid.double_rule_ys.len(), 1);
        assert!((grid.double_rule_ys[0] - 660.0).abs() <= 0.5);
    }

    #[test]
    fn grid_merges_dashed_broken_segments() {
        let lines = vec![
            h_line(50.0, 58.0, 700.0, 1.0, true),
            h_line(62.0, 70.0, 700.0, 1.0, true),
            h_line(74.0, 82.0, 700.0, 1.0, true),
            h_line(86.0, 150.0, 700.0, 1.0, true),
            h_line(50.0, 150.0, 660.0, 1.0, false),
            h_line(50.0, 150.0, 620.0, 1.0, false),
            v_line(50.0, 620.0, 700.0, 1.0, false),
            v_line(100.0, 620.0, 700.0, 1.0, false),
            v_line(150.0, 620.0, 700.0, 1.0, false),
        ];
        let res = detect_page_grids(
            PageIndex::from_zero_based(0),
            BBox::new(0.0, 0.0, 600.0, 800.0),
            &lines,
            &vec![false; lines.len()],
        );
        assert_eq!(res.grids.len(), 1);
        assert_eq!(res.grids[0].table.row_count(), 2);
        assert_eq!(res.grids[0].table.col_count(), 2);
    }
}
