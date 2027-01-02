use super::proposal::{
    ArbitrationRule, ProposalKind, ProposalState, RejectReason, TableProposalSource,
};
use crate::{
    layout::{
        color::is_near_white,
        features::PageFeatures,
        table::{
            TABLE_OVERLAP_THRESHOLD, chart_guard,
            scoring::{QualityPoints, TableDetectorKind},
        },
    },
    model::{BBox, FigureOrigin},
};

const MIN_TRIMMED_FIGURE_W: f32 = 40.0;
const MIN_TRIMMED_FIGURE_H: f32 = 30.0;
const MIN_RASTER_SUBCROP_W: f32 = 24.0;
const MIN_RASTER_SUBCROP_H: f32 = 14.0;
const HARD_HEADING_OVERLAP_LIMIT: f32 = 0.15;
const HARD_PROSE_OVERLAP_LIMIT: f32 = 0.20;
const TABLE_FIGURE_OVERLAP_LIMIT: f32 = 0.15;

pub(crate) struct ProtectTitleAndProseRule;

impl ArbitrationRule for ProtectTitleAndProseRule {
    fn resolve(&self, features: &PageFeatures<'_>, proposals: &mut [ProposalState]) {
        for state in proposals.iter_mut() {
            if let ProposalKind::Table(table) = &state.proposal.kind
                && matches!(
                    table.source,
                    TableProposalSource::RuledOrShaded | TableProposalSource::BorderlessCluster
                )
                && table.entry.as_ref().is_some_and(|entry| {
                    has_independent_prose_columns(features, &entry.table)
                        || table_swallows_adjacent_prose_column(features, &entry.table)
                })
            {
                state.reject(RejectReason::IndependentProseColumns);
            }
        }
        let protected = &features.protected_text;
        if protected.headings.is_empty() && protected.multi_line_prose.is_empty() {
            return;
        }
        let hard_boxes: Vec<BBox> = protected
            .headings
            .iter()
            .copied()
            .chain(protected.multi_line_prose.iter().copied())
            .collect();
        for state in proposals.iter_mut() {
            if !state.is_active() {
                continue;
            }
            let ProposalKind::Figure(fig) = &state.proposal.kind else {
                continue;
            };
            let bbox = state.proposal.bbox;
            let hits_heading = protected
                .headings
                .iter()
                .any(|h| h.intersection_percent(bbox) > HARD_HEADING_OVERLAP_LIMIT);
            let hits_prose = protected
                .multi_line_prose
                .iter()
                .any(|p| p.intersection_percent(bbox) > HARD_PROSE_OVERLAP_LIMIT);
            if !hits_heading && !hits_prose {
                continue;
            }
            let (min_w, min_h) = min_figure_dimensions(fig.origin);
            let trimmed = trim_box_avoiding_obstacles(bbox, &hard_boxes, min_w, min_h);
            let valid_trim = trimmed.filter(|&candidate| {
                !protected
                    .headings
                    .iter()
                    .any(|h| h.intersection_percent(candidate) > HARD_HEADING_OVERLAP_LIMIT)
                    && !protected
                        .multi_line_prose
                        .iter()
                        .any(|p| p.intersection_percent(candidate) > HARD_PROSE_OVERLAP_LIMIT)
                    && (matches!(fig.origin, FigureOrigin::RasterSubCrop { .. })
                        || has_visual_elements_in_box(features, candidate))
            });
            if let Some(safe_box) = valid_trim {
                state.proposal.bbox = safe_box;
            } else {
                state.reject(RejectReason::ProtectsTitleOrProse);
            }
        }
    }
}

fn table_swallows_adjacent_prose_column(
    features: &PageFeatures<'_>,
    table: &crate::model::Table,
) -> bool {
    if table.col_count() < 2 || table.x_coords.len() != table.col_count() + 1 {
        return false;
    }
    let col0_left = table.x_coords[0];
    let col0_right = table.x_coords[1];
    let col0_w = col0_right - col0_left;
    let page_w = features.page_box.width().0;
    if page_w <= 0.0 || col0_w < page_w * 0.28 {
        return false;
    }
    // If the header row has a dark/shaded fill covering column 0, it's a genuine full-width table.
    let hdr_top = table.y_coords.first().copied().unwrap_or(table.bbox.top.0);
    let hdr_bot = table
        .y_coords
        .get(1)
        .copied()
        .unwrap_or(table.bbox.bottom.0);
    let col0_hdr = BBox::new(col0_left, hdr_bot, col0_right, hdr_top);
    let col0_has_shaded_hdr = features.coalesced_rects.iter().any(|r| {
        !is_near_white(r.fill_color)
            && r.bbox.intersection_percent(col0_hdr) > 0.35
            && r.bbox.width().0 >= col0_w * 0.7
    });
    if col0_has_shaded_hdr {
        return false;
    }
    let col0_box = BBox::new(col0_left, table.bbox.bottom.0, col0_right, table.bbox.top.0);
    let lines =
        crate::layout::features::group_spans_into_column_lines(col0_box, &features.filtered.spans);
    if other_columns_are_numeric_data(features, table) {
        return false;
    }
    let mut letters = 0usize;
    let mut sentences = 0usize;
    let mut long_lines = 0usize;
    for line in &lines {
        let alpha = line.text.chars().filter(|c| c.is_alphabetic()).count();
        letters += alpha;
        sentences += count_sentence_terminators(&line.text);
        if alpha >= 14 {
            long_lines += 1;
        }
    }
    letters >= 140 && long_lines >= 6 && sentences >= 3
}

fn count_sentence_terminators(text: &str) -> usize {
    let chars: Vec<char> = text.chars().collect();
    let mut count = 0usize;
    for (i, &ch) in chars.iter().enumerate() {
        if ch == '。' {
            count += 1;
            continue;
        }
        if ch != '.' {
            continue;
        }
        let prev = i.checked_sub(1).and_then(|j| chars.get(j).copied());
        let prev2 = i.checked_sub(2).and_then(|j| chars.get(j).copied());
        let next = chars.get(i + 1).copied();
        // Skip decimals like "3.5"
        if prev.is_some_and(|c| c.is_ascii_digit()) && next.is_some_and(|c| c.is_ascii_digit()) {
            continue;
        }
        // Skip initialisms/abbreviations like "U.S." or "A.B."
        let is_single_cap_initial = prev.is_some_and(|c| c.is_ascii_uppercase())
            && prev2.is_none_or(|c| !c.is_alphabetic());
        if is_single_cap_initial {
            continue;
        }
        if next.is_none_or(|c| c.is_whitespace()) {
            count += 1;
        }
    }
    count
}

fn other_columns_are_numeric_data(
    features: &PageFeatures<'_>,
    table: &crate::model::Table,
) -> bool {
    if table.col_count() < 2 || table.x_coords.len() < 3 {
        return false;
    }
    let data_box = BBox::new(
        table.x_coords[1],
        table.bbox.bottom.0,
        *table.x_coords.last().unwrap(),
        table.bbox.top.0,
    );
    let mut total_cells = 0usize;
    let mut numeric_cells = 0usize;
    for span in &features.filtered.spans {
        if span.is_whitespace_only() || !data_box.contains_center_of(span.bbox) {
            continue;
        }
        let t = span.text.trim();
        if t.is_empty() {
            continue;
        }
        total_cells += 1;
        if t.chars().count() <= 18 && t.chars().any(|c| c.is_ascii_digit()) {
            numeric_cells += 1;
        }
    }
    numeric_cells >= 6 && numeric_cells * 10 >= total_cells * 6
}

fn has_independent_prose_columns(features: &PageFeatures<'_>, table: &crate::model::Table) -> bool {
    if table.col_count() < 2
        || table.x_coords.len() != table.col_count() + 1
        || chart_guard::has_nearby_table_caption(table.bbox, &features.filtered.spans)
        || table_has_distinct_header_row(table, &features.filtered.spans)
        || features
            .filtered
            .images
            .iter()
            .filter(|image| image.bbox.area() < features.page_box.area() * 0.7)
            .count()
            < 2
    {
        return false;
    }
    let widths: Vec<f32> = table.x_coords.windows(2).map(|w| w[1] - w[0]).collect();
    let min_w = widths.iter().copied().fold(f32::INFINITY, f32::min);
    let max_w = widths.iter().copied().fold(0.0_f32, f32::max);
    if max_w > 0.0 && min_w / max_w < 0.65 {
        return false;
    }
    let prose_cols = table
        .x_coords
        .windows(2)
        .filter(|bounds| {
            let col = BBox::new(bounds[0], table.bbox.bottom.0, bounds[1], table.bbox.top.0);
            let lines = crate::layout::features::group_spans_into_column_lines(
                col,
                &features.filtered.spans,
            );
            let mut letters = 0;
            let mut digits = 0;
            let mut long_lines = 0;
            for line in lines {
                let alpha = line.text.chars().filter(|c| c.is_alphabetic()).count();
                letters += alpha;
                digits += line.text.chars().filter(|c| c.is_ascii_digit()).count();
                long_lines += usize::from(alpha >= 16);
            }
            letters >= 80 && long_lines >= 4 && digits * 8 < letters
        })
        .count();
    prose_cols >= 2 && prose_cols == table.col_count()
}

struct HeaderRowProfile {
    max_size: f32,
    bold_count: usize,
    first_color: Option<crate::model::Rgba>,
}

fn collect_header_row_profile(
    table: &crate::model::Table,
    spans: &[crate::model::StyledSpan],
) -> Option<HeaderRowProfile> {
    let hdr_bottom = table.y_coords[1];
    let hdr_top = table.y_coords[0];
    let mut header_cols = 0usize;
    let mut max_size = 0.0_f32;
    let mut bold_count = 0usize;
    let mut first_color = None;
    for bounds in table.x_coords.windows(2) {
        let col_box = BBox::new(bounds[0], hdr_bottom, bounds[1], hdr_top);
        let col_spans: Vec<_> = spans
            .iter()
            .filter(|s| !s.is_whitespace_only() && col_box.contains_center_of(s.bbox))
            .collect();
        if col_spans.is_empty() {
            continue;
        }
        let chars: usize = col_spans
            .iter()
            .map(|s| s.text.trim().chars().count())
            .sum();
        let ends_period = col_spans
            .last()
            .is_some_and(|s| s.text.trim().ends_with(['.', '。']));
        if chars > 36 || ends_period {
            return None;
        }
        header_cols += 1;
        for s in col_spans {
            max_size = max_size.max(s.font_size.0);
            bold_count += usize::from(s.is_bold);
            first_color.get_or_insert(s.fill_color);
        }
    }
    (header_cols == table.col_count()).then_some(HeaderRowProfile {
        max_size,
        bold_count,
        first_color,
    })
}

fn table_has_distinct_header_row(
    table: &crate::model::Table,
    spans: &[crate::model::StyledSpan],
) -> bool {
    if table.row_count() < 2 || table.y_coords.len() < 3 {
        return false;
    }
    let Some(header) = collect_header_row_profile(table, spans) else {
        return false;
    };
    let body_box = BBox::new(
        table.bbox.left.0,
        table.bbox.bottom.0,
        table.bbox.right.0,
        table.y_coords[1],
    );
    let body_spans: Vec<_> = spans
        .iter()
        .filter(|s| !s.is_whitespace_only() && body_box.contains_center_of(s.bbox))
        .collect();
    if body_spans.is_empty() {
        return false;
    }
    let mut body_sizes: Vec<f32> = body_spans.iter().map(|s| s.font_size.0).collect();
    body_sizes.sort_by(f32::total_cmp);
    let body_med = body_sizes[body_sizes.len() / 2];
    let body_non_bold = body_spans.iter().filter(|s| !s.is_bold).count();
    let header_distinct_color = header.first_color.is_some_and(|hc| {
        body_spans.iter().filter(|s| s.fill_color != hc).count() * 2 >= body_spans.len()
    });
    header.max_size >= body_med * 1.15
        || (header.bold_count >= table.col_count() && body_non_bold * 2 >= body_spans.len())
        || header_distinct_color
}

fn is_verified_nested_data_table(features: &PageFeatures<'_>, table: &crate::model::Table) -> bool {
    if table.row_count() < 4
        || table.col_count() < 3
        || chart_guard::looks_like_ic_pinout_diagram(table, &features.filtered.spans)
    {
        return false;
    }
    if table_has_distinct_header_row(table, &features.filtered.spans) {
        return true;
    }
    let total_cells = table.cells.len();
    if total_cells == 0 {
        return false;
    }
    let mut occupied = 0usize;
    let mut multi_token_cells = 0usize;
    for cell in &table.cells {
        let mut has_content = false;
        let mut cjk_chars = 0usize;
        let mut words = 0usize;
        for span in &features.filtered.spans {
            if !span.is_whitespace_only() && cell.bbox.contains_center_of(span.bbox) {
                has_content = true;
                cjk_chars += span
                    .text
                    .chars()
                    .filter(|c| matches!(c, '\u{3400}'..='\u{9fff}'))
                    .count();
                words += span
                    .text
                    .split_whitespace()
                    .filter(|word| word.chars().any(char::is_alphabetic))
                    .count();
            }
        }
        if has_content {
            occupied += 1;
            if words >= 2 || cjk_chars >= 4 {
                multi_token_cells += 1;
            }
        }
    }
    occupied * 4 >= total_cells * 3 && multi_token_cells * 3 >= occupied
}

pub(crate) struct ChartGridHandoffRule;

impl ArbitrationRule for ChartGridHandoffRule {
    fn resolve(&self, features: &PageFeatures<'_>, proposals: &mut [ProposalState]) {
        let active_figures: Vec<(usize, BBox, bool, bool)> = proposals
            .iter()
            .enumerate()
            .filter_map(|(i, s)| match &s.proposal.kind {
                ProposalKind::Figure(fig) if s.is_active() => Some((
                    i,
                    s.proposal.bbox,
                    fig.caption_anchored,
                    matches!(
                        fig.origin,
                        FigureOrigin::TechnicalDiagram | FigureOrigin::MathFormula
                    ),
                )),
                _ => None,
            })
            .collect();
        if active_figures.is_empty() {
            return;
        }
        let mut boosted_figures = Vec::new();
        for state in proposals.iter_mut() {
            if !state.is_active() {
                continue;
            }
            let ProposalKind::Table(table) = &state.proposal.kind else {
                continue;
            };
            let tb = state.proposal.bbox;
            let matched = if table.is_one_cell || table.is_chart_suspect {
                active_figures.iter().find(|&&(_, fb, _, _)| {
                    tb.intersection_percent(fb) > 0.35 || fb.intersection_percent(tb) > 0.35
                })
            } else {
                let is_verified_data_grid = table
                    .entry
                    .as_ref()
                    .is_some_and(|e| is_verified_nested_data_table(features, &e.table));
                active_figures
                    .iter()
                    .find(|&&(_, fb, caption_anchored, atomic)| {
                        !is_verified_data_grid
                            && (caption_anchored || table.source == TableProposalSource::Rotated)
                            && tb.intersection_percent(fb) >= 0.78
                            && (atomic || tb.area() <= fb.area() * 0.65)
                            && !has_nested_table_caption(features, tb, fb, atomic)
                    })
            };
            if let Some(&(fig_idx, _, _, _)) = matched {
                state.reject(RejectReason::ChartGridHandoff);
                boosted_figures.push(fig_idx);
            }
        }
        for fig_idx in boosted_figures {
            if let Some(state) = proposals.get_mut(fig_idx) {
                state.proposal.confidence = state.proposal.confidence.saturating_add(40);
            }
        }
    }
}

fn has_nested_table_caption(
    features: &PageFeatures<'_>,
    table: BBox,
    figure: BBox,
    atomic: bool,
) -> bool {
    if !atomic {
        return chart_guard::has_nearby_table_caption(table, &features.filtered.spans);
    }
    // A caption immediately below a diagram can introduce the next real table.
    // Only a caption inside this atomic diagram identifies a nested data table.
    features.caption_anchors.iter().any(|caption| {
        caption.kind == crate::layout::caption::CaptionKind::Table
            && figure.contains_center_of(caption.bbox)
            && table.horizontal_overlap(caption.bbox) > 0.0
            && ((caption.bbox.bottom.0 - table.top.0).abs() <= 55.0
                || (table.bottom.0 - caption.bbox.top.0).abs() <= 55.0)
    })
}

pub(crate) struct StructuredTablePriorityRule;

impl ArbitrationRule for StructuredTablePriorityRule {
    fn resolve(&self, features: &PageFeatures<'_>, proposals: &mut [ProposalState]) {
        resolve_table_to_table_overlaps(proposals);
        let structured_tables: Vec<BBox> = proposals
            .iter()
            .filter_map(|s| match &s.proposal.kind {
                ProposalKind::Table(t) if s.is_active() && !t.is_one_cell => Some(s.proposal.bbox),
                _ => None,
            })
            .collect();
        if structured_tables.is_empty() {
            return;
        }
        for state in proposals.iter_mut() {
            if !state.is_active() {
                continue;
            }
            let ProposalKind::Figure(fig) = &state.proposal.kind else {
                continue;
            };
            let bbox = state.proposal.bbox;
            let overlaps_table = structured_tables.iter().any(|&tb| {
                bbox.intersection_percent(tb) > TABLE_FIGURE_OVERLAP_LIMIT
                    || tb.intersection_percent(bbox) > TABLE_FIGURE_OVERLAP_LIMIT
            });
            if !overlaps_table {
                continue;
            }
            let (min_w, min_h) = min_figure_dimensions(fig.origin);
            let trimmed = trim_box_avoiding_obstacles(bbox, &structured_tables, min_w, min_h);
            let valid = trimmed.filter(|&candidate| {
                let area_ok = if fig.caption_anchored {
                    candidate.area() >= bbox.area() * 0.45
                } else if fig.origin == FigureOrigin::VectorPlot {
                    candidate.area() >= bbox.area() * 0.45
                        || has_strong_non_rule_visual_in_box(features, candidate)
                } else {
                    true
                };
                area_ok
                    && !structured_tables.iter().any(|&tb| {
                        candidate.intersection_percent(tb) > TABLE_FIGURE_OVERLAP_LIMIT
                            || tb.intersection_percent(candidate) > TABLE_FIGURE_OVERLAP_LIMIT
                    })
                    && (matches!(fig.origin, FigureOrigin::RasterSubCrop { .. })
                        || has_visual_elements_in_box(features, candidate))
            });
            if let Some(safe_box) = valid {
                state.proposal.bbox = safe_box;
            } else {
                state.reject(RejectReason::YieldsToStructuredTable);
            }
        }
    }
}

fn resolve_table_to_table_overlaps(proposals: &mut [ProposalState]) {
    let mut table_indices: Vec<usize> = proposals
        .iter()
        .enumerate()
        .filter_map(|(i, s)| {
            (s.is_active() && matches!(s.proposal.kind, ProposalKind::Table(_))).then_some(i)
        })
        .collect();
    if table_indices.len() < 2 {
        return;
    }
    table_indices.sort_by(|&a, &b| table_rank(&proposals[b]).cmp(&table_rank(&proposals[a])));
    let mut accepted: Vec<(BBox, bool)> = Vec::with_capacity(table_indices.len());
    let mut remaining = table_indices;
    while !remaining.is_empty() {
        let mut progressed = false;
        let mut next_remaining = Vec::new();
        for (pos, &idx) in remaining.iter().enumerate() {
            let bbox = proposals[idx].proposal.bbox;
            let is_one_cell = matches!(
                &proposals[idx].proposal.kind,
                ProposalKind::Table(t) if t.is_one_cell
            );
            if conflicts_with_accepted(bbox, is_one_cell, &accepted) {
                proposals[idx].reject(RejectReason::OverlapsHigherPriorityTable);
                progressed = true;
                continue;
            }
            let dominated_by_viable_superset = remaining.iter().enumerate().any(|(j, &sup_idx)| {
                j != pos
                    && is_healthy_superset_table_over(&proposals[sup_idx], &proposals[idx])
                    && !conflicts_with_accepted(proposals[sup_idx].proposal.bbox, false, &accepted)
            });
            if dominated_by_viable_superset {
                next_remaining.push(idx);
            } else {
                accepted.push((bbox, is_one_cell));
                progressed = true;
            }
        }
        if !progressed {
            // Fallback in case of unexpected non-progress: resolve remaining strictly by rank.
            for idx in next_remaining {
                let bbox = proposals[idx].proposal.bbox;
                let is_one_cell = matches!(
                    &proposals[idx].proposal.kind,
                    ProposalKind::Table(t) if t.is_one_cell
                );
                if conflicts_with_accepted(bbox, is_one_cell, &accepted) {
                    proposals[idx].reject(RejectReason::OverlapsHigherPriorityTable);
                } else {
                    accepted.push((bbox, is_one_cell));
                }
            }
            break;
        }
        remaining = next_remaining;
    }
}

fn conflicts_with_accepted(bbox: BBox, is_one_cell: bool, accepted: &[(BBox, bool)]) -> bool {
    accepted.iter().any(|&(other, other_one_cell)| {
        let over = bbox.intersection_percent(other) > TABLE_OVERLAP_THRESHOLD
            || other.intersection_percent(bbox) > TABLE_OVERLAP_THRESHOLD;
        over && (!other_one_cell || is_one_cell)
    })
}

fn is_healthy_superset_table_over(sup: &ProposalState, sub: &ProposalState) -> bool {
    let (ProposalKind::Table(sup_t), ProposalKind::Table(sub_t)) =
        (&sup.proposal.kind, &sub.proposal.kind)
    else {
        return false;
    };
    if sup_t.is_one_cell || sup_t.source < sub_t.source {
        return false;
    }
    if sup_t
        .entry
        .as_ref()
        .is_some_and(|e| e.table.row_count() < 2)
    {
        return false;
    }
    if sup_t.quality.prose_penalty > 0
        || sup_t.quality.visual_support < 110
        || sup_t.quality.cleanliness < 180
        || sup_t.quality.total().0 < 475
    {
        return false;
    }
    let sup_box = sup.proposal.bbox;
    let sub_box = sub.proposal.bbox;
    let contained = sub_box.intersection_percent(sup_box) >= 0.85
        && sup_box.intersection_percent(sub_box) <= 0.82;
    let narrow_partial_slice = sub_box.intersection_percent(sup_box) >= 0.45
        && sup_box.intersection_percent(sub_box) <= 0.20
        && sub_box.area() <= sup_box.area() * 0.30
        && sub_box.width().0 <= sup_box.width().0 * 0.60
        && sup_t
            .entry
            .as_ref()
            .zip(sub_t.entry.as_ref())
            .is_none_or(|(se, be)| se.table.row_count() >= be.table.row_count());
    let sub_h = sub_box.height().0.max(0.0);
    let vert_overlap =
        (sup_box.top.0.min(sub_box.top.0) - sup_box.bottom.0.max(sub_box.bottom.0)).max(0.0);
    let short_vertical_slice = sub_h > 0.0
        && sub_box.intersection_percent(sup_box) > TABLE_OVERLAP_THRESHOLD
        && sup_box.intersection_percent(sub_box) <= 0.20
        && sub_box.area() <= sup_box.area() * 0.30
        && sub_h <= sup_box.height().0 * 0.30
        && vert_overlap >= sub_h * 0.85
        && sup_t
            .entry
            .as_ref()
            .zip(sub_t.entry.as_ref())
            .is_some_and(|(se, be)| se.table.row_count() >= be.table.row_count() * 3);
    contained || narrow_partial_slice || short_vertical_slice
}

fn table_rank(
    state: &ProposalState,
) -> (
    u8,
    u8,
    QualityPoints,
    u16,
    TableDetectorKind,
    TableProposalSource,
    u16,
    u64,
) {
    let ProposalKind::Table(t) = &state.proposal.kind else {
        return (
            0,
            0,
            QualityPoints::default(),
            0,
            TableDetectorKind::SummaryRow,
            TableProposalSource::BorderlessCluster,
            0,
            0,
        );
    };
    let multi_cell = u8::from(!t.is_one_cell);
    let multi_row = u8::from(
        t.entry
            .as_ref()
            .is_none_or(|entry| entry.table.row_count() >= 2),
    );
    let competitive = t.quality.competitive_score(t.source, t.detector);
    let area = (state.proposal.bbox.area().max(0.0) * 10.0) as u64;
    (
        multi_cell,
        multi_row,
        competitive,
        t.quality.cleanliness,
        t.detector,
        t.source,
        state.proposal.confidence.0,
        area,
    )
}

pub(crate) struct DeduplicateAndNestRule;

impl ArbitrationRule for DeduplicateAndNestRule {
    fn resolve(&self, _features: &PageFeatures<'_>, proposals: &mut [ProposalState]) {
        let mut figure_indices: Vec<usize> = proposals
            .iter()
            .enumerate()
            .filter_map(|(i, s)| {
                (s.is_active() && matches!(s.proposal.kind, ProposalKind::Figure(_))).then_some(i)
            })
            .collect();
        if figure_indices.len() < 2 {
            return;
        }
        figure_indices
            .sort_by(|&a, &b| figure_rank(&proposals[b]).cmp(&figure_rank(&proposals[a])));
        let superset_boxes: Vec<(usize, BBox)> = figure_indices
            .iter()
            .filter_map(|&idx| match &proposals[idx].proposal.kind {
                ProposalKind::Figure(fig)
                    if fig.caption_anchored && fig.origin != FigureOrigin::MathFormula =>
                {
                    Some((idx, proposals[idx].proposal.bbox))
                }
                _ => None,
            })
            .collect();
        let mut accepted: Vec<BBox> = Vec::with_capacity(figure_indices.len());
        for idx in figure_indices {
            let bbox = proposals[idx].proposal.bbox;
            let is_math = matches!(
                &proposals[idx].proposal.kind,
                ProposalKind::Figure(fig) if fig.origin == FigureOrigin::MathFormula
            );
            let strictly_contained_subpanel = !is_math
                && superset_boxes.iter().any(|&(sup_idx, sup_box)| {
                    sup_idx != idx
                        && bbox.intersection_percent(sup_box) >= 0.85
                        && sup_box.area() > bbox.area() * 1.25
                });
            if strictly_contained_subpanel {
                proposals[idx].reject(RejectReason::DuplicateOrNestedFigure);
                continue;
            }
            let duplicate = accepted.iter().any(|&other| {
                bbox.intersection_percent(other) >= 0.85
                    || bbox.intersection_percent(other) > 0.50
                    || other.intersection_percent(bbox) > 0.50
            });
            if duplicate {
                proposals[idx].reject(RejectReason::DuplicateOrNestedFigure);
            } else {
                accepted.push(bbox);
            }
        }
    }
}

fn figure_rank(state: &ProposalState) -> (u8, u16, u64) {
    let ProposalKind::Figure(fig) = &state.proposal.kind else {
        return (0, 0, 0);
    };
    let origin_rank = match fig.origin {
        FigureOrigin::TechnicalDiagram | FigureOrigin::MathFormula => 4,
        FigureOrigin::CaptionedComposite => 3,
        FigureOrigin::VectorPlot => 2,
        FigureOrigin::RasterSubCrop { .. } => 1,
        _ => 0,
    };
    let area = (state.proposal.bbox.area().max(0.0) * 10.0) as u64;
    (origin_rank, state.proposal.confidence.0, area)
}

fn min_figure_dimensions(origin: FigureOrigin) -> (f32, f32) {
    match origin {
        FigureOrigin::RasterSubCrop { .. } => (MIN_RASTER_SUBCROP_W, MIN_RASTER_SUBCROP_H),
        _ => (MIN_TRIMMED_FIGURE_W, MIN_TRIMMED_FIGURE_H),
    }
}

fn trim_box_avoiding_obstacles(
    bbox: BBox,
    obstacles: &[BBox],
    min_w: f32,
    min_h: f32,
) -> Option<BBox> {
    let mut current = bbox;
    for &obs in obstacles {
        let Some(overlap) = current.intersect(obs) else {
            continue;
        };
        if overlap.area() <= 0.0 {
            continue;
        }
        let mut candidates = [None; 4];
        if obs.bottom.0 - 1.0 > current.bottom.0 + min_h {
            candidates[0] = Some(BBox::new(
                current.left.0,
                current.bottom.0,
                current.right.0,
                obs.bottom.0 - 1.0,
            ));
        }
        if current.top.0 > obs.top.0 + 1.0 + min_h {
            candidates[1] = Some(BBox::new(
                current.left.0,
                obs.top.0 + 1.0,
                current.right.0,
                current.top.0,
            ));
        }
        if obs.left.0 - 1.0 > current.left.0 + min_w {
            candidates[2] = Some(BBox::new(
                current.left.0,
                current.bottom.0,
                obs.left.0 - 1.0,
                current.top.0,
            ));
        }
        if current.right.0 > obs.right.0 + 1.0 + min_w {
            candidates[3] = Some(BBox::new(
                obs.right.0 + 1.0,
                current.bottom.0,
                current.right.0,
                current.top.0,
            ));
        }
        let best = candidates
            .into_iter()
            .flatten()
            .filter(|c| c.width().0 >= min_w && c.height().0 >= min_h)
            .max_by(|a, b| a.area().total_cmp(&b.area()));
        current = best?;
    }
    (current.width().0 >= min_w && current.height().0 >= min_h).then_some(current)
}

fn has_visual_elements_in_box(features: &PageFeatures<'_>, region: BBox) -> bool {
    let filtered = features.filtered;
    if filtered.images.iter().any(|img| {
        img.bbox.intersection_percent(region) > 0.5
            && img.bbox.area() < features.page_box.area() * 0.7
    }) {
        return true;
    }
    if filtered.chart_line_arts.iter().any(|&art| {
        (art.width().0 >= 6.0 || art.height().0 >= 6.0) && art.intersection_percent(region) > 0.5
    }) {
        return true;
    }
    if features.coalesced_rects.iter().any(|r| {
        !r.fill_color.is_transparent()
            && !is_near_white(r.fill_color)
            && r.bbox.width().0 >= 6.0
            && r.bbox.height().0 >= 4.0
            && r.bbox.intersection_percent(region) > 0.5
    }) {
        return true;
    }
    filtered
        .lines
        .iter()
        .filter(|l| l.length().0 >= 12.0 && l.bbox().intersection_percent(region) > 0.7)
        .take(3)
        .count()
        >= 3
}

fn has_strong_non_rule_visual_in_box(features: &PageFeatures<'_>, region: BBox) -> bool {
    let filtered = features.filtered;
    if filtered.images.iter().any(|img| {
        img.bbox.intersection_percent(region) > 0.5
            && img.bbox.area() < features.page_box.area() * 0.7
    }) {
        return true;
    }
    filtered.chart_line_arts.iter().any(|&art| {
        (art.width().0 >= 12.0 || art.height().0 >= 12.0) && art.intersection_percent(region) > 0.5
    })
}
