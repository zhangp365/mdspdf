mod materialize;
mod proposal;
mod rules;

pub(crate) use materialize::materialize_page;
pub(crate) use proposal::{
    ArbitrationRule, Confidence, FigureCandidate, ProposalId, ProposalKind, ProposalState,
    RegionProposal, RegionProposer, RotatedTableBundle, TableCandidate, TableProposalSource,
};
pub(crate) use rules::{
    ChartGridHandoffRule, DeduplicateAndNestRule, ProtectTitleAndProseRule,
    StructuredTablePriorityRule,
};

use crate::{
    layout::{
        features::PageFeatures,
        figure::proposers::{
            AnnotatedImageProposer, CaptionedFigureProposer, FramedDiagramProposer,
            RasterSubCropProposer, VectorPlotProposer,
        },
        table::proposers::{
            BorderedGridTableProposer, BorderlessClusterTableProposer, RotatedTableProposer,
            RuledAndShadedTableProposer,
        },
    },
    model::{LayoutConfig, Table},
};

pub(crate) fn propose_and_arbitrate_page(
    features: &PageFeatures<'_>,
    config: &LayoutConfig,
) -> Vec<RegionProposal> {
    propose_and_arbitrate_with_observer(features, config, |_, _| {})
}

pub(crate) fn propose_and_arbitrate_with_observer(
    features: &PageFeatures<'_>,
    config: &LayoutConfig,
    mut observe: impl FnMut(&str, &[ProposalState]),
) -> Vec<RegionProposal> {
    let mut proposals = collect_page_proposals(features, config);
    assign_unique_proposal_ids(&mut proposals);
    let mut states: Vec<ProposalState> = proposals.into_iter().map(ProposalState::new).collect();
    observe("proposed", &states);
    resolve_with_observer(features, &mut states, &mut observe);
    states
        .into_iter()
        .filter(ProposalState::is_active)
        .map(|s| s.proposal)
        .collect()
}

fn collect_page_proposals(
    features: &PageFeatures<'_>,
    config: &LayoutConfig,
) -> Vec<RegionProposal> {
    let grid_and_figure_proposers: [&dyn RegionProposer; 7] = [
        &RotatedTableProposer,
        &BorderedGridTableProposer,
        &CaptionedFigureProposer,
        &AnnotatedImageProposer,
        &VectorPlotProposer,
        &RasterSubCropProposer,
        &FramedDiagramProposer,
    ];
    let mut proposals = Vec::new();
    for proposer in grid_and_figure_proposers {
        let _ = proposer.name();
        proposals.extend(proposer.propose(features, config));
    }
    let occupied_grids = collect_occupied_structured_tables(&proposals);
    let ruled = RuledAndShadedTableProposer::new(&occupied_grids);
    proposals.extend(ruled.propose(features, config));
    let occupied = collect_occupied_structured_tables(&proposals);
    let borderless = BorderlessClusterTableProposer::new(&occupied);
    proposals.extend(borderless.propose(features, config));
    crate::layout::table::column_labels::recover(features, &mut proposals);
    crate::layout::table::pre_arbiter::normalize_proposals_before_arbitration(
        features,
        config,
        &mut proposals,
    );
    proposals
}

fn collect_occupied_structured_tables(proposals: &[RegionProposal]) -> Vec<Table> {
    let mut tables = Vec::new();
    for proposal in proposals {
        let ProposalKind::Table(table) = &proposal.kind else {
            continue;
        };
        if table.is_one_cell {
            continue;
        }
        if let Some(entry) = &table.entry {
            tables.push(entry.table.clone());
        } else if let Some(rotated) = &table.rotated {
            for node in &rotated.nodes {
                if let crate::model::LayoutNode::Table(t) = node
                    && !t.is_text_block()
                {
                    tables.push(t.clone());
                }
            }
        }
    }
    tables
}

fn assign_unique_proposal_ids(proposals: &mut [RegionProposal]) {
    for (idx, proposal) in proposals.iter_mut().enumerate() {
        proposal.id = ProposalId((idx + 1) as u32);
    }
}

#[cfg(test)]
pub(crate) fn run_arbitration_rules(features: &PageFeatures<'_>, states: &mut [ProposalState]) {
    resolve_with_observer(features, states, &mut |_, _| {});
}

fn resolve_with_observer(
    features: &PageFeatures<'_>,
    states: &mut [ProposalState],
    observe: &mut impl FnMut(&str, &[ProposalState]),
) {
    let rules: [&dyn ArbitrationRule; 4] = [
        &ProtectTitleAndProseRule,
        &ChartGridHandoffRule,
        &StructuredTablePriorityRule,
        &DeduplicateAndNestRule,
    ];
    let names = [
        "protect_text",
        "chart_handoff",
        "table_priority",
        "deduplicate",
    ];
    for (rule, name) in rules.into_iter().zip(names) {
        rule.resolve(features, states);
        observe(name, states);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        layout::{
            features::{PageFeatures, prepare_page_decorations_and_grids},
            filter::FilteredPage,
            table::TableBorderEntry,
        },
        model::{
            BBox, FigureOrigin, FontSize, HiddenTextAudit, ImageSlot, LineOrientation, LooseBBox,
            PageIndex, PaintOrder, Pt, RawRasterCandidate, Rgba, RotationDeg, StyledSpan, Table,
            TableCell, TextFormat, TextRenderMode, VectorLine,
        },
    };

    fn make_span(text: &str, bbox: BBox, size: f32, bold: bool) -> StyledSpan {
        StyledSpan {
            text: text.to_string(),
            bbox,
            loose_bbox: LooseBBox::new(bbox),
            origin_x: bbox.left,
            baseline: Pt(bbox.bottom.0 + 2.0),
            font_name: if bold { "Helvetica-Bold" } else { "Helvetica" }.to_string(),
            font_size: FontSize(size),
            font_weight: if bold { 700.0 } else { 400.0 },
            is_bold: bold,
            is_italic: false,
            is_monospace: false,
            rotation: RotationDeg::ZERO,
            fill_color: Rgba::BLACK,
            stroke_color: None,
            render_mode: TextRenderMode::Fill,
            paint_order: PaintOrder::new(1),
            format: TextFormat::Normal,
            is_strikethrough: false,
            is_underlined: false,
            is_hidden: false,
            symbol_ends: Vec::new(),
            glyph_boxes: Vec::new(),
            preceded_by_space: false,
            followed_by_space: false,
            ends_with_pdf_hyphen: false,
            uri: None,
        }
    }

    fn make_filtered(spans: Vec<StyledSpan>) -> FilteredPage {
        FilteredPage {
            page: PageIndex::from_zero_based(0),
            page_box: BBox::new(0.0, 0.0, 600.0, 800.0),
            spans,
            lines: Vec::new(),
            rects: Vec::new(),
            line_arts: Vec::new(),
            chart_line_arts: Vec::new(),
            images: Vec::new(),
            raster_candidates: Vec::new(),
            links: Vec::new(),
            replacement_char_ratio: 0.0,
            hidden_text: HiddenTextAudit::default(),
            has_dense_math: false,
        }
    }

    fn make_figure_proposal(
        id: u32,
        bbox: BBox,
        origin: FigureOrigin,
        confidence: u16,
    ) -> ProposalState {
        let caption_anchored = matches!(origin, FigureOrigin::CaptionedComposite);
        ProposalState::new(RegionProposal {
            id: ProposalId(id),
            bbox,
            kind: ProposalKind::Figure(FigureCandidate {
                origin,
                alt_text: None,
                caption_anchored,
                is_framed_card: false,
            }),
            confidence: Confidence::new(confidence),
        })
    }

    #[test]
    fn r1_trims_raster_subcrop_to_protect_large_heading_and_r3_prioritizes_structured_table() {
        let mut filtered = make_filtered(vec![
            make_span(
                "1. Executive Overview of System Architecture",
                BBox::new(60.0, 700.0, 420.0, 720.0),
                18.0,
                true,
            ),
            make_span(
                "This body line establishes baseline font size for the document.",
                BBox::new(60.0, 660.0, 420.0, 670.0),
                10.0,
                false,
            ),
            make_span(
                "Second body line ensures body font median remains ten points.",
                BBox::new(60.0, 646.0, 420.0, 656.0),
                10.0,
                false,
            ),
        ]);
        let prepared = prepare_page_decorations_and_grids(&mut filtered, &LayoutConfig::default());
        let features = PageFeatures::from_prepared(&filtered, prepared);

        let page = PageIndex::from_zero_based(0);
        let table = Table::from_cells(
            page,
            2,
            2,
            vec![
                TableCell::new(page, 0, 0, 1, 1, BBox::new(60.0, 280.0, 280.0, 360.0)),
                TableCell::new(page, 0, 1, 1, 1, BBox::new(280.0, 280.0, 500.0, 360.0)),
                TableCell::new(page, 1, 0, 1, 1, BBox::new(60.0, 200.0, 280.0, 280.0)),
                TableCell::new(page, 1, 1, 1, 1, BBox::new(280.0, 200.0, 500.0, 280.0)),
            ],
        )
        .unwrap();
        let mut states = vec![
            make_figure_proposal(
                1,
                BBox::new(50.0, 450.0, 450.0, 730.0),
                FigureOrigin::RasterSubCrop {
                    source_slot: ImageSlot::new(0),
                },
                740,
            ),
            ProposalState::new(RegionProposal {
                id: ProposalId(2),
                bbox: table.bbox,
                kind: ProposalKind::Table(Box::new(TableCandidate {
                    source: TableProposalSource::BorderlessCluster,
                    detector: crate::layout::table::scoring::TableDetectorKind::BorderlessCluster,
                    quality: crate::layout::table::scoring::TableQualityScore::default(),
                    entry: Some(TableBorderEntry {
                        table,
                        double_rule_ys: Vec::new(),
                        used_line_indices: Vec::new(),
                        refinement: crate::layout::table::TableRefinement::Rows,
                    }),
                    rotated: None,
                    is_one_cell: false,
                    is_chart_suspect: false,
                })),
                confidence: Confidence::new(760),
            }),
            make_figure_proposal(
                3,
                BBox::new(55.0, 195.0, 505.0, 365.0),
                FigureOrigin::CaptionedComposite,
                860,
            ),
        ];
        run_arbitration_rules(&features, &mut states);
        assert!(states[0].is_active());
        assert!(states[0].proposal.bbox.top.0 < 646.0);
        assert!(states[1].is_active());
        assert!(!states[2].is_active());
    }

    #[test]
    fn raster_candidate_materializes_subcrop_and_absorbs_only_short_labels() {
        let mut filtered = make_filtered(vec![
            make_span(
                "Outer paragraph above diagram.",
                BBox::new(60.0, 560.0, 320.0, 572.0),
                10.0,
                false,
            ),
            make_span("Step A", BBox::new(200.0, 420.0, 240.0, 430.0), 10.0, false),
            make_span("Step B", BBox::new(200.0, 320.0, 240.0, 330.0), 10.0, false),
        ]);
        filtered.raster_candidates.push(RawRasterCandidate {
            source_slot: Some(ImageSlot::new(0)),
            bbox: BBox::new(0.0, 0.0, 600.0, 800.0),
            is_white_background: true,
            grid_lines: Vec::new(),
            residual_boxes: vec![BBox::new(120.0, 260.0, 480.0, 500.0)],
            should_strip_source: true,
        });
        let config = LayoutConfig::default();
        let prepared = prepare_page_decorations_and_grids(&mut filtered, &config);
        let (accepted, mut used_lines, base_lines, text_roles) = {
            let features = PageFeatures::from_prepared(&filtered, prepared);
            let accepted = propose_and_arbitrate_page(&features, &config);
            (
                accepted,
                features.used_lines,
                features.base_lines,
                features.text_roles,
            )
        };
        let nodes = materialize_page(
            &mut filtered,
            &mut used_lines,
            &base_lines,
            &text_roles,
            accepted,
            &config,
            false,
            false,
        );
        let text: String = nodes.iter().map(crate::model::LayoutNode::text).collect();
        assert!(text.contains("Outer paragraph above diagram."));
        assert!(!text.contains("Step A"));
        assert!(!text.contains("Step B"));
        assert!(nodes.iter().any(|n| matches!(
            n,
            crate::model::LayoutNode::Figure(f)
                if matches!(f.origin, FigureOrigin::RasterSubCrop { .. })
        )));
    }

    #[test]
    fn upper_ruled_table_above_lower_bordered_grid_is_not_dropped_by_sort_order() {
        let hline = |x0: f32, x1: f32, y: f32| VectorLine {
            start: (Pt(x0), Pt(y)),
            end: (Pt(x1), Pt(y)),
            thickness: Pt(0.8),
            orientation: LineOrientation::Horizontal,
            color: Rgba::BLACK,
            is_dashed: false,
            is_stroked: true,
        };
        let vline = |x: f32, y0: f32, y1: f32| VectorLine {
            start: (Pt(x), Pt(y0)),
            end: (Pt(x), Pt(y1)),
            thickness: Pt(0.8),
            orientation: LineOrientation::Vertical,
            color: Rgba::BLACK,
            is_dashed: false,
            is_stroked: true,
        };
        let mut filtered = make_filtered(vec![
            make_span("Class", BBox::new(66.0, 725.0, 96.0, 735.0), 9.5, true),
            make_span("Score", BBox::new(180.0, 725.0, 215.0, 735.0), 9.5, true),
            make_span("DREB", BBox::new(66.0, 705.0, 96.0, 715.0), 9.5, false),
            make_span("0.89", BBox::new(180.0, 705.0, 205.0, 715.0), 9.5, false),
            make_span("OREB", BBox::new(66.0, 685.0, 96.0, 695.0), 9.5, false),
            make_span("0.87", BBox::new(180.0, 685.0, 205.0, 695.0), 9.5, false),
            make_span("A", BBox::new(80.0, 265.0, 90.0, 275.0), 9.5, true),
            make_span("B", BBox::new(180.0, 265.0, 190.0, 275.0), 9.5, true),
            make_span("1", BBox::new(80.0, 225.0, 90.0, 235.0), 9.5, false),
            make_span("2", BBox::new(180.0, 225.0, 190.0, 235.0), 9.5, false),
        ]);
        filtered.lines = vec![
            hline(60.0, 250.0, 742.0),
            hline(60.0, 250.0, 720.0),
            hline(60.0, 250.0, 678.0),
            hline(60.0, 260.0, 290.0),
            hline(60.0, 260.0, 250.0),
            hline(60.0, 260.0, 210.0),
            vline(60.0, 210.0, 290.0),
            vline(160.0, 210.0, 290.0),
            vline(260.0, 210.0, 290.0),
        ];
        let config = LayoutConfig::default();
        let prepared = prepare_page_decorations_and_grids(&mut filtered, &config);
        let features = PageFeatures::from_prepared(&filtered, prepared);
        let accepted = propose_and_arbitrate_page(&features, &config);
        let tables: Vec<BBox> = accepted
            .iter()
            .filter_map(|p| matches!(p.kind, ProposalKind::Table(_)).then_some(p.bbox))
            .collect();
        assert_eq!(tables.len(), 2);
        assert!(tables.iter().any(|b| b.top.0 > 700.0));
        assert!(tables.iter().any(|b| b.top.0 < 320.0));
    }

    fn make_table_proposal_state(
        id: u32,
        source: TableProposalSource,
        detector: crate::layout::table::scoring::TableDetectorKind,
        quality: crate::layout::table::scoring::TableQualityScore,
        table: Table,
        refinement: crate::layout::table::TableRefinement,
        confidence: u16,
    ) -> ProposalState {
        ProposalState::new(RegionProposal {
            id: ProposalId(id),
            bbox: table.bbox,
            kind: ProposalKind::Table(Box::new(TableCandidate {
                source,
                detector,
                quality,
                entry: Some(TableBorderEntry {
                    table,
                    double_rule_ys: Vec::new(),
                    used_line_indices: Vec::new(),
                    refinement,
                }),
                rotated: None,
                is_one_cell: false,
                is_chart_suspect: false,
            })),
            confidence: Confidence::new(confidence),
        })
    }

    #[test]
    fn quality_score_and_arbiter_prefer_clean_ruled_candidate_over_sliced_bordered_grid() {
        let hline = |y: f32| VectorLine {
            start: (Pt(60.0), Pt(y)),
            end: (Pt(290.0), Pt(y)),
            thickness: Pt(0.8),
            orientation: LineOrientation::Horizontal,
            color: Rgba::BLACK,
            is_dashed: false,
            is_stroked: true,
        };
        let mut filtered = make_filtered(vec![
            make_span("Metric", BBox::new(66.0, 525.0, 110.0, 535.0), 10.0, true),
            make_span("Value", BBox::new(220.0, 525.0, 260.0, 535.0), 10.0, true),
            make_span("Latency", BBox::new(66.0, 495.0, 118.0, 505.0), 10.0, false),
            make_span("12.4", BBox::new(220.0, 495.0, 248.0, 505.0), 10.0, false),
            make_span(
                "Throughput",
                BBox::new(66.0, 465.0, 134.0, 475.0),
                10.0,
                false,
            ),
            make_span("980.0", BBox::new(220.0, 465.0, 252.0, 475.0), 10.0, false),
        ]);
        filtered.lines = vec![hline(542.0), hline(515.0), hline(455.0)];
        let config = LayoutConfig::default();
        let prepared = prepare_page_decorations_and_grids(&mut filtered, &config);
        let features = PageFeatures::from_prepared(&filtered, prepared);
        let page = PageIndex::from_zero_based(0);
        let bad_grid = Table::from_cells(
            page,
            2,
            2,
            vec![
                TableCell::new(page, 0, 0, 1, 1, BBox::new(60.0, 515.0, 95.0, 542.0)),
                TableCell::new(page, 0, 1, 1, 1, BBox::new(95.0, 515.0, 290.0, 542.0)),
                TableCell::new(page, 1, 0, 1, 1, BBox::new(60.0, 455.0, 95.0, 515.0)),
                TableCell::new(page, 1, 1, 1, 1, BBox::new(95.0, 455.0, 290.0, 515.0)),
            ],
        )
        .unwrap();
        let good_ruled = Table::from_cells(
            page,
            3,
            2,
            vec![
                TableCell::new(page, 0, 0, 1, 1, BBox::new(60.0, 515.0, 180.0, 542.0)),
                TableCell::new(page, 0, 1, 1, 1, BBox::new(180.0, 515.0, 290.0, 542.0)),
                TableCell::new(page, 1, 0, 1, 1, BBox::new(60.0, 485.0, 180.0, 515.0)),
                TableCell::new(page, 1, 1, 1, 1, BBox::new(180.0, 485.0, 290.0, 515.0)),
                TableCell::new(page, 2, 0, 1, 1, BBox::new(60.0, 455.0, 180.0, 485.0)),
                TableCell::new(page, 2, 1, 1, 1, BBox::new(180.0, 455.0, 290.0, 485.0)),
            ],
        )
        .unwrap();
        let bad_score = crate::layout::table::scoring::score_table_candidate(&features, &bad_grid);
        let good_score =
            crate::layout::table::scoring::score_table_candidate(&features, &good_ruled);
        assert!(good_score.cleanliness > bad_score.cleanliness);
        assert!(good_score.total() > bad_score.total());

        let mut states = vec![
            make_table_proposal_state(
                1,
                TableProposalSource::BorderedGrid,
                crate::layout::table::scoring::TableDetectorKind::BorderedGrid,
                bad_score,
                bad_grid,
                crate::layout::table::TableRefinement::RowsAndColumns,
                900,
            ),
            make_table_proposal_state(
                2,
                TableProposalSource::RuledOrShaded,
                crate::layout::table::scoring::TableDetectorKind::HorizontalRule,
                good_score,
                good_ruled,
                crate::layout::table::TableRefinement::Rows,
                820,
            ),
        ];
        run_arbitration_rules(&features, &mut states);
        assert!(!states[0].is_active());
        assert!(states[1].is_active());
    }

    fn make_uniform_table(page: PageIndex, bbox: BBox, rows: usize, cols: usize) -> Table {
        let mut cells = Vec::with_capacity(rows * cols);
        let dx = (bbox.right.0 - bbox.left.0) / cols as f32;
        let dy = (bbox.top.0 - bbox.bottom.0) / rows as f32;
        for r in 0..rows {
            let top = bbox.top.0 - dy * r as f32;
            let bottom = bbox.top.0 - dy * (r + 1) as f32;
            for c in 0..cols {
                let left = bbox.left.0 + dx * c as f32;
                let right = bbox.left.0 + dx * (c + 1) as f32;
                cells.push(TableCell::new(
                    page,
                    r,
                    c,
                    1,
                    1,
                    BBox::new(left, bottom, right, top),
                ));
            }
        }
        Table::from_cells(page, rows, cols, cells).unwrap()
    }

    fn synthetic_quality(
        visual: u16,
        cleanliness: u16,
        occupancy: u16,
        semantic: u16,
    ) -> crate::layout::table::scoring::TableQualityScore {
        crate::layout::table::scoring::TableQualityScore {
            visual_support: visual,
            cleanliness,
            occupancy_alignment: occupancy,
            semantic_signal: semantic,
            prose_penalty: 0,
        }
    }

    #[test]
    fn narrow_and_short_partial_slices_do_not_defeat_healthy_full_width_table() {
        let mut filtered = make_filtered(Vec::new());
        let config = LayoutConfig::default();
        let prepared = prepare_page_decorations_and_grids(&mut filtered, &config);
        let features = PageFeatures::from_prepared(&filtered, prepared);
        let page = PageIndex::from_zero_based(0);

        let full_table = make_uniform_table(page, BBox::new(20.0, 100.0, 560.0, 660.0), 20, 4);
        // Narrow right-side numeric fragment straddling the top edge (like Apple p34 / Boeing p97).
        let narrow_slice = make_uniform_table(page, BBox::new(420.0, 550.0, 560.0, 690.0), 6, 3);
        // Short vertical subtotal strip inside the table (like Amazon p65).
        let short_strip = make_uniform_table(page, BBox::new(260.0, 400.0, 590.0, 445.0), 3, 4);

        let mut states = vec![
            make_table_proposal_state(
                1,
                TableProposalSource::RuledOrShaded,
                crate::layout::table::scoring::TableDetectorKind::HorizontalRule,
                synthetic_quality(190, 250, 160, 90),
                narrow_slice,
                crate::layout::table::TableRefinement::Rows,
                820,
            ),
            make_table_proposal_state(
                2,
                TableProposalSource::RuledOrShaded,
                crate::layout::table::scoring::TableDetectorKind::CrossedSingleRule,
                synthetic_quality(225, 250, 200, 35),
                short_strip,
                crate::layout::table::TableRefinement::Rows,
                820,
            ),
            make_table_proposal_state(
                3,
                TableProposalSource::RuledOrShaded,
                crate::layout::table::scoring::TableDetectorKind::ShadedHeader,
                synthetic_quality(125, 250, 90, 35),
                full_table,
                crate::layout::table::TableRefinement::Rows,
                820,
            ),
        ];
        run_arbitration_rules(&features, &mut states);
        assert!(!states[0].is_active(), "narrow top-edge slice should yield");
        assert!(!states[1].is_active(), "short vertical strip should yield");
        assert!(states[2].is_active(), "healthy full-width table should win");
    }

    #[test]
    fn defeated_superset_does_not_prematurely_reject_non_overlapping_subtables() {
        let mut filtered = make_filtered(Vec::new());
        let config = LayoutConfig::default();
        let prepared = prepare_page_decorations_and_grids(&mut filtered, &config);
        let features = PageFeatures::from_prepared(&filtered, prepared);
        let page = PageIndex::from_zero_based(0);

        // Higher-tier bordered table overlapping only the upper half of the superset.
        let top_bordered = make_uniform_table(page, BBox::new(40.0, 420.0, 560.0, 680.0), 8, 4);
        // Full-page ruled superset that loses to top_bordered.
        let superset = make_uniform_table(page, BBox::new(40.0, 100.0, 560.0, 660.0), 20, 4);
        // Independent lower subtable fully inside superset, but disjoint from top_bordered.
        let lower_sub = make_uniform_table(page, BBox::new(360.0, 120.0, 560.0, 260.0), 5, 3);

        let mut states = vec![
            make_table_proposal_state(
                1,
                TableProposalSource::BorderedGrid,
                crate::layout::table::scoring::TableDetectorKind::BorderedGrid,
                synthetic_quality(240, 250, 180, 90),
                top_bordered,
                crate::layout::table::TableRefinement::RowsAndColumns,
                920,
            ),
            make_table_proposal_state(
                2,
                TableProposalSource::RuledOrShaded,
                crate::layout::table::scoring::TableDetectorKind::ShadedHeader,
                synthetic_quality(130, 250, 100, 35),
                superset,
                crate::layout::table::TableRefinement::Rows,
                820,
            ),
            make_table_proposal_state(
                3,
                TableProposalSource::RuledOrShaded,
                crate::layout::table::scoring::TableDetectorKind::HorizontalRule,
                synthetic_quality(190, 250, 160, 90),
                lower_sub,
                crate::layout::table::TableRefinement::Rows,
                820,
            ),
        ];
        run_arbitration_rules(&features, &mut states);
        assert!(states[0].is_active(), "bordered table should win");
        assert!(!states[1].is_active(), "overlapping superset should lose");
        assert!(
            states[2].is_active(),
            "disjoint lower subtable must survive when superset is defeated"
        );
    }

    #[test]
    fn low_visual_support_diagram_superset_does_not_suppress_high_score_inner_table() {
        let mut filtered = make_filtered(Vec::new());
        let config = LayoutConfig::default();
        let prepared = prepare_page_decorations_and_grids(&mut filtered, &config);
        let features = PageFeatures::from_prepared(&filtered, prepared);
        let page = PageIndex::from_zero_based(0);

        let diagram_grid = make_uniform_table(page, BBox::new(68.0, 304.0, 532.0, 679.0), 25, 5);
        let inner_shaded = make_uniform_table(page, BBox::new(80.0, 547.0, 229.0, 636.0), 4, 3);

        let mut states = vec![
            make_table_proposal_state(
                1,
                TableProposalSource::RuledOrShaded,
                crate::layout::table::scoring::TableDetectorKind::HorizontalRule,
                synthetic_quality(101, 245, 79, 35),
                diagram_grid,
                crate::layout::table::TableRefinement::Rows,
                820,
            ),
            make_table_proposal_state(
                2,
                TableProposalSource::RuledOrShaded,
                crate::layout::table::scoring::TableDetectorKind::ShadedHeader,
                synthetic_quality(240, 250, 136, 35),
                inner_shaded,
                crate::layout::table::TableRefinement::Rows,
                820,
            ),
        ];
        run_arbitration_rules(&features, &mut states);
        assert!(
            !states[0].is_active(),
            "low-visual-support diagram grid should not dominate"
        );
        assert!(states[1].is_active(), "high-score inner table should win");
    }

    #[test]
    fn multi_column_horizontal_numeric_collapse_yields_to_properly_split_columns() {
        let hline = |y: f32| VectorLine {
            start: (Pt(116.0), Pt(y)),
            end: (Pt(496.0), Pt(y)),
            thickness: Pt(0.8),
            orientation: LineOrientation::Horizontal,
            color: Rgba::BLACK,
            is_dashed: false,
            is_stroked: true,
        };
        let mut spans = vec![
            make_span(
                "Hyperparameters",
                BBox::new(120.0, 695.0, 190.0, 705.0),
                9.0,
                true,
            ),
            make_span(
                "Fine-Tune",
                BBox::new(210.0, 695.0, 248.0, 705.0),
                9.0,
                true,
            ),
            make_span("PreEmbed", BBox::new(260.0, 695.0, 300.0, 705.0), 9.0, true),
            make_span("PreLayer", BBox::new(312.0, 695.0, 350.0, 705.0), 9.0, true),
            make_span("BitFit", BBox::new(362.0, 695.0, 392.0, 705.0), 9.0, true),
            make_span("AdapterH", BBox::new(404.0, 695.0, 444.0, 705.0), 9.0, true),
            make_span("LoRA", BBox::new(456.0, 695.0, 488.0, 705.0), 9.0, true),
        ];
        let shared_rows = [
            ("Optimizer", "AdamW", 680.0),
            ("Batch Size", "128", 666.0),
            ("# Epoch", "2", 652.0),
            ("Warmup Tokens", "250,000", 638.0),
            ("LR Schedule", "Linear", 624.0),
        ];
        for (label, val, y) in shared_rows {
            spans.push(make_span(
                label,
                BBox::new(120.0, y, 185.0, y + 9.0),
                9.0,
                false,
            ));
            spans.push(make_span(
                val,
                BBox::new(330.0, y, 368.0, y + 9.0),
                9.0,
                false,
            ));
        }
        spans.push(make_span(
            "Learning Rate",
            BBox::new(120.0, 610.0, 185.0, 619.0),
            9.0,
            false,
        ));
        for (val, x0, x1) in [
            ("5.00E-06", 210.0, 248.0),
            ("5.00E-04", 260.0, 298.0),
            ("1.00E-04", 312.0, 350.0),
            ("1.6E-03", 362.0, 394.0),
            ("1.00E-04", 404.0, 442.0),
            ("2.00E-04", 456.0, 492.0),
        ] {
            spans.push(make_span(val, BBox::new(x0, 610.0, x1, 619.0), 9.0, false));
        }
        let mut filtered = make_filtered(spans);
        filtered.lines = vec![hline(708.0), hline(691.0), hline(606.0)];
        let config = LayoutConfig::default();
        let prepared = prepare_page_decorations_and_grids(&mut filtered, &config);
        let features = PageFeatures::from_prepared(&filtered, prepared);
        let page = PageIndex::from_zero_based(0);

        let y_edges = [708.0, 691.0, 677.0, 663.0, 649.0, 635.0, 621.0, 606.0];
        let build_grid = |x_edges: &[f32]| -> Table {
            let rows = y_edges.len() - 1;
            let cols = x_edges.len() - 1;
            let mut cells = Vec::with_capacity(rows * cols);
            for r in 0..rows {
                for c in 0..cols {
                    cells.push(TableCell::new(
                        page,
                        r,
                        c,
                        1,
                        1,
                        BBox::new(x_edges[c], y_edges[r + 1], x_edges[c + 1], y_edges[r]),
                    ));
                }
            }
            Table::from_cells(page, rows, cols, cells).unwrap()
        };
        let collapsed_2col = build_grid(&[116.0, 200.0, 496.0]);
        let split_7col = build_grid(&[116.0, 200.0, 254.0, 306.0, 356.0, 399.0, 450.0, 496.0]);

        let collapsed_score =
            crate::layout::table::scoring::score_table_candidate(&features, &collapsed_2col);
        let split_score =
            crate::layout::table::scoring::score_table_candidate(&features, &split_7col);
        assert!(
            split_score.total() > collapsed_score.total(),
            "split={split_score:?} should beat collapsed={collapsed_score:?}"
        );
    }
}
