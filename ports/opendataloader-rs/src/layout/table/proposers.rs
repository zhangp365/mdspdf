use super::{
    ClusterTableCandidate, TableBorderEntry, TableBordersCollection, TableRefinement, chart_guard,
    cluster, collect_borderless_candidates, collect_ruled_and_shaded_candidates, rotated,
    scoring::{TableDetectorKind, score_table_candidate},
};
use crate::{
    layout::{
        arbiter::{
            Confidence, ProposalId, ProposalKind, RegionProposal, RegionProposer, TableCandidate,
            TableProposalSource,
        },
        features::PageFeatures,
    },
    model::{BBox, LayoutConfig, Table},
};

pub(crate) struct RotatedTableProposer;

impl RegionProposer for RotatedTableProposer {
    fn name(&self) -> &'static str {
        "rotated_table"
    }

    fn propose(&self, features: &PageFeatures<'_>, config: &LayoutConfig) -> Vec<RegionProposal> {
        if features.is_cad_blueprint {
            return Vec::new();
        }
        rotated::propose_local_rotated_tables(features, config)
    }
}

pub(crate) struct BorderedGridTableProposer;

impl RegionProposer for BorderedGridTableProposer {
    fn name(&self) -> &'static str {
        "bordered_grid_table"
    }

    fn propose(&self, features: &PageFeatures<'_>, _config: &LayoutConfig) -> Vec<RegionProposal> {
        if features.is_cad_blueprint {
            return Vec::new();
        }
        let filtered = features.filtered;
        let empty = TableBordersCollection::new();
        let mut vertical = cluster::detect_vertical_rule_tables(
            filtered.page,
            &filtered.spans,
            &filtered.lines,
            &filtered.rects,
            &features.used_lines,
            &empty,
        );
        vertical.retain(|candidate| {
            !is_drawing_fragment(features, &candidate.table)
                && !features.detected_grids.iter().any(|grid| {
                    candidate.table.bbox.intersection_percent(grid.table.bbox) > 0.95
                        && candidate.table.bbox.area() < grid.table.bbox.area() * 0.9
                })
        });
        let mut proposals = Vec::new();
        let mut next_id = 1u32;
        for grid in &features.detected_grids {
            let is_one_cell = grid.table.is_one_cell_table();
            let entry = TableBorderEntry {
                table: grid.table.clone(),
                double_rule_ys: grid.double_rule_ys.clone(),
                used_line_indices: grid.used_line_indices.clone(),
                refinement: grid.refinement,
            };
            let confidence = if is_one_cell {
                Confidence::new(600)
            } else {
                Confidence::new(900)
            };
            proposals.push(build_entry_proposal(
                features,
                &mut next_id,
                TableProposalSource::BorderedGrid,
                TableDetectorKind::BorderedGrid,
                entry,
                is_one_cell,
                confidence,
            ));
        }
        for item in vertical {
            let entry = TableBorderEntry {
                table: item.table,
                double_rule_ys: item.double_rule_ys,
                used_line_indices: item.used_line_indices,
                refinement: TableRefinement::RowsAndColumns,
            };
            proposals.push(build_entry_proposal(
                features,
                &mut next_id,
                TableProposalSource::VerticalRule,
                TableDetectorKind::VerticalRule,
                entry,
                false,
                Confidence::new(910),
            ));
        }
        proposals
    }
}

pub(crate) struct RuledAndShadedTableProposer<'a> {
    occupied_tables: &'a [Table],
}

impl<'a> RuledAndShadedTableProposer<'a> {
    pub(crate) fn new(occupied_tables: &'a [Table]) -> Self {
        Self { occupied_tables }
    }
}

impl RegionProposer for RuledAndShadedTableProposer<'_> {
    fn name(&self) -> &'static str {
        "ruled_and_shaded_table"
    }

    fn propose(&self, features: &PageFeatures<'_>, _config: &LayoutConfig) -> Vec<RegionProposal> {
        if features.is_cad_blueprint {
            let candidates: Vec<_> = cluster::detect_captioned_dense_page_tables(features)
                .into_iter()
                .map(|item| ClusterTableCandidate {
                    item,
                    detector: TableDetectorKind::CaptionedDense,
                    refinement: TableRefinement::Rows,
                })
                .collect();
            return build_candidate_proposals(
                features,
                candidates,
                TableProposalSource::RuledOrShaded,
                Confidence::new(820),
            );
        }
        let occupied = build_occupied_collection(self.occupied_tables);
        let mut candidates: Vec<_> = cluster::detect_captioned_text_tables(features, &occupied)
            .into_iter()
            .map(|item| ClusterTableCandidate {
                item,
                detector: TableDetectorKind::CaptionedText,
                refinement: TableRefinement::Preserve,
            })
            .collect();
        candidates.extend(collect_ruled_and_shaded_candidates(
            features.filtered,
            &features.used_lines,
            &occupied,
        ));
        build_candidate_proposals(
            features,
            candidates,
            TableProposalSource::RuledOrShaded,
            Confidence::new(820),
        )
    }
}

pub(crate) struct BorderlessClusterTableProposer<'a> {
    occupied_tables: &'a [Table],
}

impl<'a> BorderlessClusterTableProposer<'a> {
    pub(crate) fn new(occupied_tables: &'a [Table]) -> Self {
        Self { occupied_tables }
    }
}

impl RegionProposer for BorderlessClusterTableProposer<'_> {
    fn name(&self) -> &'static str {
        "borderless_cluster_table"
    }

    fn propose(&self, features: &PageFeatures<'_>, config: &LayoutConfig) -> Vec<RegionProposal> {
        if features.is_cad_blueprint {
            return Vec::new();
        }
        let occupied = build_occupied_collection(self.occupied_tables);
        let candidates = collect_borderless_candidates(features.filtered, config, &occupied);
        let mut proposals = build_candidate_proposals(
            features,
            candidates,
            TableProposalSource::BorderlessCluster,
            Confidence::new(760),
        );
        proposals.retain(|p| {
            !features
                .toc_regions
                .iter()
                .any(|&toc| p.bbox.intersection_percent(toc) >= 0.55)
                && (!features
                    .rejected_chart_grids
                    .iter()
                    .any(|&plot| p.bbox.intersection_percent(plot) >= 0.85)
                    || chart_guard::has_nearby_table_caption(p.bbox, &features.filtered.spans))
        });
        proposals
    }
}

fn build_occupied_collection(tables: &[Table]) -> TableBordersCollection {
    let mut collection = TableBordersCollection::new();
    for table in tables {
        collection.push_table(table.clone());
    }
    collection
}

fn is_drawing_fragment(features: &PageFeatures<'_>, table: &Table) -> bool {
    chart_guard::looks_like_chart_plot_grid_with_coalesced(
        table,
        &features.filtered.spans,
        &features.filtered.rects,
        &features.coalesced_rects,
        &features.filtered.chart_line_arts,
        &features.caption_anchors,
    )
}

fn build_candidate_proposals(
    features: &PageFeatures<'_>,
    candidates: Vec<ClusterTableCandidate>,
    source: TableProposalSource,
    confidence: Confidence,
) -> Vec<RegionProposal> {
    let filtered = features.filtered;
    let mut proposals = Vec::with_capacity(candidates.len());
    let mut next_id = 1u32;
    for candidate in candidates {
        let tb = candidate.item.table.bbox;
        let inside_framed_chart = features
            .framed_chart_boxes
            .iter()
            .any(|&frame| tb.intersection_percent(frame) > 0.55);
        if inside_framed_chart {
            continue;
        }
        let is_chart =
            chart_guard::looks_like_chart_plot_grid_with_coalesced(
                &candidate.item.table,
                &filtered.spans,
                &filtered.rects,
                &features.coalesced_rects,
                &filtered.chart_line_arts,
                &features.caption_anchors,
            ) || table_has_math_matrix_delimiters(&candidate.item.table, &filtered.spans);
        if is_chart {
            continue;
        }
        let is_one_cell = candidate.item.table.is_one_cell_table();
        let entry = TableBorderEntry {
            table: candidate.item.table,
            double_rule_ys: candidate.item.double_rule_ys,
            used_line_indices: candidate.item.used_line_indices,
            refinement: candidate.refinement,
        };
        proposals.push(build_entry_proposal(
            features,
            &mut next_id,
            source,
            candidate.detector,
            entry,
            is_one_cell,
            confidence,
        ));
    }
    proposals
}

fn table_has_math_matrix_delimiters(table: &Table, spans: &[crate::model::StyledSpan]) -> bool {
    let mut hits = 0usize;
    for span in spans {
        if span.is_whitespace_only() || !table.bbox.contains_center_of(span.bbox) {
            continue;
        }
        hits += span
            .text
            .chars()
            .filter(|&c| crate::layout::text_utils::is_tall_math_delimiter(c))
            .count();
        if hits >= 2 {
            return true;
        }
    }
    false
}

fn build_entry_proposal(
    features: &PageFeatures<'_>,
    next_id: &mut u32,
    source: TableProposalSource,
    detector: TableDetectorKind,
    entry: TableBorderEntry,
    is_one_cell: bool,
    confidence: Confidence,
) -> RegionProposal {
    let bbox: BBox = entry.table.bbox;
    let quality = score_table_candidate(features, &entry.table);
    let id = ProposalId(*next_id);
    *next_id = next_id.saturating_add(1);
    RegionProposal {
        id,
        bbox,
        kind: ProposalKind::Table(Box::new(TableCandidate {
            source,
            detector,
            quality,
            entry: Some(entry),
            rotated: None,
            is_one_cell,
            is_chart_suspect: false,
        })),
        confidence,
    }
}
