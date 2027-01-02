use super::{
    TableBorderEntry, TableBordersCollection, chart_guard, cluster, collect_borderless_tables,
    collect_ruled_and_shaded_tables, rotated,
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
                &mut next_id,
                TableProposalSource::BorderedGrid,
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
                refinement: super::TableRefinement::RowsAndColumns,
            };
            proposals.push(build_entry_proposal(
                &mut next_id,
                TableProposalSource::VerticalRule,
                entry,
                false,
                Confidence::new(910),
            ));
        }
        proposals
    }
}

pub(crate) struct RuledAndShadedTableProposer;

impl RegionProposer for RuledAndShadedTableProposer {
    fn name(&self) -> &'static str {
        "ruled_and_shaded_table"
    }

    fn propose(&self, features: &PageFeatures<'_>, _config: &LayoutConfig) -> Vec<RegionProposal> {
        if features.is_cad_blueprint {
            let mut isolated = TableBordersCollection::new();
            for item in cluster::detect_captioned_dense_page_tables(features) {
                isolated.push_non_overlapping_entry(TableBorderEntry {
                    table: item.table,
                    double_rule_ys: item.double_rule_ys,
                    used_line_indices: item.used_line_indices,
                    refinement: super::TableRefinement::Rows,
                });
            }
            return extract_new_proposals(
                features,
                &isolated,
                &[],
                TableProposalSource::RuledOrShaded,
                Confidence::new(820),
            );
        }
        let mut base = build_multi_cell_grid_collection(features);
        let existing_boxes: Vec<BBox> = base.entries().iter().map(|e| e.table.bbox).collect();
        let captioned = cluster::detect_captioned_text_tables(features, &base);
        for item in captioned {
            base.push_non_overlapping_entry(TableBorderEntry {
                table: item.table,
                double_rule_ys: item.double_rule_ys,
                used_line_indices: item.used_line_indices,
                refinement: super::TableRefinement::Preserve,
            });
        }
        collect_ruled_and_shaded_tables(features.filtered, &features.used_lines, &mut base);
        extract_new_proposals(
            features,
            &base,
            &existing_boxes,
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
        let mut base = TableBordersCollection::new();
        for table in self.occupied_tables {
            base.push_table(table.clone());
        }
        let existing_boxes: Vec<BBox> = base.entries().iter().map(|e| e.table.bbox).collect();
        collect_borderless_tables(features.filtered, config, &mut base);
        let mut proposals = extract_new_proposals(
            features,
            &base,
            &existing_boxes,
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

fn build_multi_cell_grid_collection(features: &PageFeatures<'_>) -> TableBordersCollection {
    let mut col = TableBordersCollection::new();
    let empty = TableBordersCollection::new();
    let mut vertical = cluster::detect_vertical_rule_tables(
        features.filtered.page,
        &features.filtered.spans,
        &features.filtered.lines,
        &features.filtered.rects,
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
    for item in vertical {
        col.push_non_overlapping_entry(TableBorderEntry {
            table: item.table,
            double_rule_ys: item.double_rule_ys,
            used_line_indices: item.used_line_indices,
            refinement: super::TableRefinement::RowsAndColumns,
        });
    }
    for grid in &features.detected_grids {
        if !grid.table.is_one_cell_table() {
            col.push_non_overlapping_entry(TableBorderEntry {
                table: grid.table.clone(),
                double_rule_ys: grid.double_rule_ys.clone(),
                used_line_indices: grid.used_line_indices.clone(),
                refinement: grid.refinement,
            });
        }
    }
    col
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

fn extract_new_proposals(
    features: &PageFeatures<'_>,
    collection: &TableBordersCollection,
    existing_boxes: &[BBox],
    source: TableProposalSource,
    confidence: Confidence,
) -> Vec<RegionProposal> {
    let filtered = features.filtered;
    let mut proposals = Vec::new();
    let mut next_id = 1u32;
    for entry in collection.entries() {
        let tb = entry.table.bbox;
        if existing_boxes.iter().any(|&b| b.is_close_to(tb, 0.5)) {
            continue;
        }
        let inside_framed_chart = features
            .framed_chart_boxes
            .iter()
            .any(|&frame| tb.intersection_percent(frame) > 0.55);
        if inside_framed_chart {
            continue;
        }
        let is_chart = chart_guard::looks_like_chart_plot_grid_with_coalesced(
            &entry.table,
            &filtered.spans,
            &filtered.rects,
            &features.coalesced_rects,
            &filtered.chart_line_arts,
            &features.caption_anchors,
        ) || table_has_math_matrix_delimiters(&entry.table, &filtered.spans);
        if is_chart {
            continue;
        }
        proposals.push(build_entry_proposal(
            &mut next_id,
            source,
            entry.clone(),
            entry.table.is_one_cell_table(),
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
    next_id: &mut u32,
    source: TableProposalSource,
    entry: TableBorderEntry,
    is_one_cell: bool,
    confidence: Confidence,
) -> RegionProposal {
    let bbox: BBox = entry.table.bbox;
    let id = ProposalId(*next_id);
    *next_id = next_id.saturating_add(1);
    RegionProposal {
        id,
        bbox,
        kind: ProposalKind::Table(Box::new(TableCandidate {
            source,
            entry: Some(entry),
            rotated: None,
            is_one_cell,
            is_chart_suspect: false,
        })),
        confidence,
    }
}
