use super::proposal::{
    ArbitrationRule, ProposalKind, ProposalState, RejectReason, TableProposalSource,
};
use crate::{
    layout::{
        color::is_near_white,
        features::PageFeatures,
        table::{TABLE_OVERLAP_THRESHOLD, chart_guard},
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
                && table
                    .entry
                    .as_ref()
                    .is_some_and(|entry| has_independent_prose_columns(features, &entry.table))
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

fn has_independent_prose_columns(features: &PageFeatures<'_>, table: &crate::model::Table) -> bool {
    if table.col_count() < 2
        || table.x_coords.len() != table.col_count() + 1
        || chart_guard::has_nearby_table_caption(table.bbox, &features.filtered.spans)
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
                long_lines += usize::from(alpha >= 8);
            }
            letters >= 80 && long_lines >= 4 && digits * 8 < letters
        })
        .count();
    prose_cols >= 2 && prose_cols == table.col_count()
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
                active_figures
                    .iter()
                    .find(|&&(_, fb, caption_anchored, atomic)| {
                        (caption_anchored || table.source == TableProposalSource::Rotated)
                            && tb.intersection_percent(fb) >= 0.78
                            && (atomic || tb.area() <= fb.area() * 0.65)
                            && !chart_guard::has_nearby_table_caption(tb, &features.filtered.spans)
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
                !structured_tables.iter().any(|&tb| {
                    candidate.intersection_percent(tb) > TABLE_FIGURE_OVERLAP_LIMIT
                        || tb.intersection_percent(candidate) > TABLE_FIGURE_OVERLAP_LIMIT
                }) && (matches!(fig.origin, FigureOrigin::RasterSubCrop { .. })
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
    for idx in table_indices {
        let bbox = proposals[idx].proposal.bbox;
        let is_one_cell = matches!(
            &proposals[idx].proposal.kind,
            ProposalKind::Table(t) if t.is_one_cell
        );
        let conflicts = accepted.iter().any(|&(other, other_one_cell)| {
            let over = bbox.intersection_percent(other) > TABLE_OVERLAP_THRESHOLD
                || other.intersection_percent(bbox) > TABLE_OVERLAP_THRESHOLD;
            over && (!other_one_cell || is_one_cell)
        });
        if conflicts {
            proposals[idx].reject(RejectReason::OverlapsHigherPriorityTable);
        } else {
            accepted.push((bbox, is_one_cell));
        }
    }
}

fn table_rank(state: &ProposalState) -> (u8, TableProposalSource, u16, u64) {
    let ProposalKind::Table(t) = &state.proposal.kind else {
        return (0, TableProposalSource::BorderlessCluster, 0, 0);
    };
    let multi_cell = u8::from(!t.is_one_cell);
    let area = (state.proposal.bbox.area().max(0.0) * 10.0) as u64;
    (multi_cell, t.source, state.proposal.confidence.0, area)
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
