use super::{
    TableBorderEntry, TableRefinement,
    bordered::{
        TableInputItem, collect_table_span_buckets, detect_header_rows,
        normalize_table_structure_with_buckets,
    },
    scoring::score_table_candidate,
    split,
};
use crate::{
    layout::{
        arbiter::{ProposalId, ProposalKind, RegionProposal, TableCandidate},
        features::PageFeatures,
        filter::FilteredPage,
        line,
    },
    model::{BBox, LayoutConfig, LayoutNode, Table},
};

pub(crate) fn normalize_proposals_before_arbitration(
    features: &PageFeatures<'_>,
    config: &LayoutConfig,
    proposals: &mut Vec<RegionProposal>,
) {
    let table_boxes: Vec<(usize, BBox)> = proposals
        .iter()
        .enumerate()
        .filter_map(|(idx, p)| match &p.kind {
            ProposalKind::Table(t) if !t.is_one_cell => Some((idx, p.bbox)),
            _ => None,
        })
        .collect();
    if table_boxes.is_empty() {
        return;
    }
    let orig = std::mem::take(proposals);
    let mut out = Vec::with_capacity(orig.len());
    for (idx, mut proposal) in orig.into_iter().enumerate() {
        if !can_pre_normalize(&proposal, idx, &table_boxes, features.filtered) {
            out.push(proposal);
            continue;
        }
        let confidence = proposal.confidence;
        let ProposalKind::Table(ref mut cand) = proposal.kind else {
            out.push(proposal);
            continue;
        };
        let meta = PreSplitMeta {
            source: cand.source,
            detector: cand.detector,
            is_chart_suspect: cand.is_chart_suspect,
            confidence,
        };
        let Some(entry) = cand.entry.as_mut() else {
            out.push(proposal);
            continue;
        };
        let (buckets, raw_items) =
            collect_table_span_buckets(&entry.table, &features.filtered.spans);
        if raw_items.is_empty() {
            out.push(proposal);
            continue;
        }
        let (refined_table, active_buckets) = try_refine_entry(entry, buckets, &raw_items, config);
        let active_table = refined_table.as_ref().unwrap_or(&entry.table);
        let split_refinement = if refined_table.is_some() {
            TableRefinement::Preserve
        } else {
            entry.refinement
        };
        if let Some(split_proposals) = try_presplit_proposal(
            meta,
            entry,
            active_table,
            split_refinement,
            &active_buckets,
            features,
            config,
        ) {
            out.extend(split_proposals);
            continue;
        }
        if let Some(rebuilt) = refined_table {
            // Update the arbiter score and bbox from the refined geometry, while
            // keeping entry.table/refinement intact so finalize_single_table runs
            // normalization once and retains rebuilt_buckets (band assignments and
            // cleaned/split spans) without discarding them.
            let new_bbox = rebuilt.bbox;
            cand.quality = score_table_candidate(features, &rebuilt);
            proposal.bbox = new_bbox;
        }
        out.push(proposal);
    }
    *proposals = out;
}

fn can_pre_normalize(
    proposal: &RegionProposal,
    idx: usize,
    table_boxes: &[(usize, BBox)],
    filtered: &FilteredPage,
) -> bool {
    let ProposalKind::Table(cand) = &proposal.kind else {
        return false;
    };
    if cand.is_one_cell || cand.rotated.is_some() {
        return false;
    }
    let Some(entry) = &cand.entry else {
        return false;
    };
    let table = &entry.table;
    if table.is_one_cell_table() || table.is_text_block() {
        return false;
    }
    let eligible = entry.refinement != TableRefinement::Preserve
        || table.col_count() >= 4
        || table.row_count() >= 5;
    if !eligible {
        return false;
    }
    !has_non_text_overlap(table.bbox, filtered)
        && !contains_nested_table(idx, table.bbox, table_boxes)
}

fn has_non_text_overlap(bbox: BBox, filtered: &FilteredPage) -> bool {
    if filtered
        .images
        .iter()
        .any(|img| img.bbox.intersection_percent(bbox) > 0.25 || bbox.contains_center_of(img.bbox))
    {
        return true;
    }
    filtered.line_arts.iter().any(|&art| {
        !art.is_close_to(bbox, 1e-4)
            && (art.intersection_percent(bbox) > 0.25 || bbox.contains_center_of(art))
    })
}

fn contains_nested_table(idx: usize, bbox: BBox, table_boxes: &[(usize, BBox)]) -> bool {
    let area = bbox.area().max(1.0);
    table_boxes.iter().any(|&(other_idx, other_box)| {
        other_idx != idx
            && other_box.area() < area * 0.9
            && other_box.intersection_percent(bbox) >= 0.85
    })
}

fn try_refine_entry(
    entry: &TableBorderEntry,
    buckets: Vec<Vec<TableInputItem>>,
    raw_items: &[TableInputItem],
    config: &LayoutConfig,
) -> (Option<Table>, Vec<Vec<TableInputItem>>) {
    if entry.refinement == TableRefinement::Preserve {
        return (None, buckets);
    }
    let orig_rows = entry.table.row_count();
    let orig_cols = entry.table.col_count();
    let (rebuilt, rebuilt_buckets) = normalize_table_structure_with_buckets(
        raw_items,
        entry.table.clone(),
        buckets,
        config,
        entry.refinement,
    );
    let improved = (rebuilt.row_count() > orig_rows || rebuilt.col_count() > orig_cols)
        && rebuilt.verify_topology()
        && rebuilt.verify_geometry();
    if improved {
        (Some(rebuilt), rebuilt_buckets)
    } else {
        (None, rebuilt_buckets)
    }
}

#[derive(Clone, Copy)]
struct PreSplitMeta {
    source: crate::layout::arbiter::TableProposalSource,
    detector: super::scoring::TableDetectorKind,
    is_chart_suspect: bool,
    confidence: crate::layout::arbiter::Confidence,
}

fn try_presplit_proposal(
    meta: PreSplitMeta,
    entry: &TableBorderEntry,
    active_table: &Table,
    split_refinement: TableRefinement,
    buckets: &[Vec<TableInputItem>],
    features: &PageFeatures<'_>,
    config: &LayoutConfig,
) -> Option<Vec<RegionProposal>> {
    if active_table.col_count() < 4 && active_table.row_count() < 5 {
        return None;
    }
    let preview = build_lightweight_preview_table(
        active_table,
        buckets,
        &entry.double_rule_ys,
        features,
        config,
    );
    let sub_tables = split::split_table_geometries(preview);
    if sub_tables.len() < 2
        || sub_tables
            .iter()
            .any(|t| t.is_one_cell_table() || t.is_text_block())
    {
        return None;
    }
    let mut out = Vec::with_capacity(sub_tables.len());
    for sub in sub_tables {
        let sub_bbox = sub.bbox;
        let sub_double_ys = entry
            .double_rule_ys
            .iter()
            .copied()
            .filter(|&y| y >= sub_bbox.bottom.0 - 2.0 && y <= sub_bbox.top.0 + 2.0)
            .collect();
        let sub_used_lines = filter_used_lines_for_bbox(
            &entry.used_line_indices,
            &features.filtered.lines,
            sub_bbox,
        );
        let quality = score_table_candidate(features, &sub);
        let sub_entry = TableBorderEntry {
            table: sub,
            double_rule_ys: sub_double_ys,
            used_line_indices: sub_used_lines,
            refinement: split_refinement,
        };
        out.push(RegionProposal {
            id: ProposalId(0),
            bbox: sub_bbox,
            kind: ProposalKind::Table(Box::new(TableCandidate {
                source: meta.source,
                detector: meta.detector,
                quality,
                entry: Some(sub_entry),
                rotated: None,
                is_one_cell: false,
                is_chart_suspect: meta.is_chart_suspect,
            })),
            confidence: meta.confidence,
        });
    }
    Some(out)
}

fn build_lightweight_preview_table(
    table: &Table,
    buckets: &[Vec<TableInputItem>],
    double_rule_ys: &[f32],
    features: &PageFeatures<'_>,
    config: &LayoutConfig,
) -> Table {
    let mut preview = table.clone();
    for (cell_idx, items) in buckets.iter().enumerate() {
        let Some(cell) = preview.cells.get_mut(cell_idx) else {
            continue;
        };
        let mut spans = Vec::new();
        let mut prebuilt = Vec::new();
        for item in items {
            match item {
                TableInputItem::Span(s) => spans.push(s.clone()),
                TableInputItem::TextLine(l) => prebuilt.push(l.clone()),
                _ => {}
            }
        }
        let mut lines = if spans.is_empty() {
            prebuilt
        } else {
            let mut built = line::process_text_lines(table.page, spans, &[], &[], config);
            built.extend(prebuilt);
            built
        };
        lines.retain(|l| !l.is_empty() && !l.is_whitespace_only());
        cell.contents = lines.into_iter().map(LayoutNode::TextLine).collect();
    }
    detect_header_rows(&mut preview, double_rule_ys, &features.filtered.rects);
    preview
}

fn filter_used_lines_for_bbox(
    used_line_indices: &[usize],
    lines: &[crate::model::VectorLine],
    bbox: BBox,
) -> Vec<usize> {
    let expanded = BBox::new(
        bbox.left.0 - 2.0,
        bbox.bottom.0 - 2.0,
        bbox.right.0 + 2.0,
        bbox.top.0 + 2.0,
    );
    used_line_indices
        .iter()
        .copied()
        .filter(|&idx| {
            lines
                .get(idx)
                .is_some_and(|vl| vl.bbox().overlaps(expanded))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        layout::{
            arbiter::{Confidence, TableProposalSource},
            features::prepare_page_decorations_and_grids,
            table::scoring::TableDetectorKind,
        },
        model::{
            FontSize, HiddenTextAudit, LooseBBox, PageIndex, PaintOrder, Pt, Rgba, RotationDeg,
            StyledSpan, TableCell, TextFormat, TextRenderMode,
        },
    };

    fn make_span(
        text: &str,
        left: f32,
        bottom: f32,
        right: f32,
        top: f32,
        bold: bool,
    ) -> StyledSpan {
        let bbox = BBox::new(left, bottom, right, top);
        StyledSpan {
            text: text.to_string(),
            bbox,
            loose_bbox: LooseBBox::new(bbox),
            origin_x: bbox.left,
            baseline: Pt(bottom + 2.0),
            font_name: if bold { "Helvetica-Bold" } else { "Helvetica" }.to_string(),
            font_size: FontSize(10.0),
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

    #[test]
    fn pre_arbiter_refines_coarse_table_and_updates_quality_score() {
        let page = PageIndex::from_zero_based(0);
        let spans = vec![
            make_span("Metric", 60.0, 504.0, 120.0, 516.0, true),
            make_span("Value", 220.0, 504.0, 270.0, 516.0, true),
            make_span("Alpha", 60.0, 474.0, 110.0, 486.0, false),
            make_span("12.5", 220.0, 474.0, 260.0, 486.0, false),
            make_span("Beta", 60.0, 454.0, 105.0, 466.0, false),
            make_span("18.2", 220.0, 454.0, 260.0, 466.0, false),
            make_span("Gamma", 60.0, 434.0, 115.0, 446.0, false),
            make_span("24.0", 220.0, 434.0, 260.0, 446.0, false),
            make_span("Delta", 60.0, 414.0, 108.0, 426.0, false),
            make_span("31.4", 220.0, 414.0, 260.0, 426.0, false),
        ];
        let mut filtered = make_filtered(spans);
        let config = LayoutConfig::default();
        let prepared = prepare_page_decorations_and_grids(&mut filtered, &config);
        let features = PageFeatures::from_prepared(&filtered, prepared);

        let mut coarse = Table::from_cells(
            page,
            2,
            2,
            vec![
                TableCell::new(page, 0, 0, 1, 1, BBox::new(50.0, 496.0, 200.0, 524.0)),
                TableCell::new(page, 0, 1, 1, 1, BBox::new(200.0, 496.0, 300.0, 524.0)),
                TableCell::new(page, 1, 0, 1, 1, BBox::new(50.0, 406.0, 200.0, 496.0)),
                TableCell::new(page, 1, 1, 1, 1, BBox::new(200.0, 406.0, 300.0, 496.0)),
            ],
        )
        .unwrap();
        coarse.x_coords = vec![50.0, 200.0, 300.0];
        coarse.x_widths = vec![1.0, 1.0, 1.0];
        coarse.y_coords = vec![524.0, 496.0, 406.0];
        coarse.y_widths = vec![1.0, 1.0, 1.0];
        let initial_quality = score_table_candidate(&features, &coarse);
        let mut proposals = vec![RegionProposal {
            id: ProposalId(1),
            bbox: coarse.bbox,
            kind: ProposalKind::Table(Box::new(TableCandidate {
                source: TableProposalSource::BorderedGrid,
                detector: TableDetectorKind::BorderedGrid,
                quality: initial_quality,
                entry: Some(TableBorderEntry {
                    table: coarse,
                    double_rule_ys: Vec::new(),
                    used_line_indices: Vec::new(),
                    refinement: TableRefinement::RowsAndColumns,
                }),
                rotated: None,
                is_one_cell: false,
                is_chart_suspect: false,
            })),
            confidence: Confidence::new(900),
        }];

        normalize_proposals_before_arbitration(&features, &config, &mut proposals);

        assert_eq!(proposals.len(), 1);
        let ProposalKind::Table(cand) = &proposals[0].kind else {
            panic!("expected table proposal");
        };
        let entry = cand.entry.as_ref().unwrap();
        assert_eq!(entry.table.row_count(), 2);
        assert_eq!(entry.refinement, TableRefinement::RowsAndColumns);
        assert!(cand.quality.total() > initial_quality.total());
    }

    #[test]
    fn pre_arbiter_splits_side_by_side_table_into_independent_proposals() {
        let page = PageIndex::from_zero_based(0);
        let spans = vec![
            make_span("Item", 55.0, 504.0, 95.0, 516.0, true),
            make_span("Score", 150.0, 504.0, 190.0, 516.0, true),
            make_span("Metric", 315.0, 504.0, 360.0, 516.0, true),
            make_span("Count", 415.0, 504.0, 455.0, 516.0, true),
            make_span("Alpha", 55.0, 480.0, 95.0, 492.0, false),
            make_span("12.3", 150.0, 480.0, 185.0, 492.0, false),
            make_span("Delta", 315.0, 480.0, 355.0, 492.0, false),
            make_span("44", 415.0, 480.0, 440.0, 492.0, false),
            make_span("Beta", 55.0, 456.0, 90.0, 468.0, false),
            make_span("18.9", 150.0, 456.0, 185.0, 468.0, false),
            make_span("Epsilon", 315.0, 456.0, 365.0, 468.0, false),
            make_span("57", 415.0, 456.0, 440.0, 468.0, false),
            make_span("Gamma", 55.0, 432.0, 100.0, 444.0, false),
            make_span("21.4", 150.0, 432.0, 185.0, 444.0, false),
            make_span("Zeta", 315.0, 432.0, 350.0, 444.0, false),
            make_span("63", 415.0, 432.0, 440.0, 444.0, false),
        ];
        let mut filtered = make_filtered(spans);
        let config = LayoutConfig::default();
        let prepared = prepare_page_decorations_and_grids(&mut filtered, &config);
        let features = PageFeatures::from_prepared(&filtered, prepared);

        let xs = [50.0, 140.0, 260.0, 405.0, 470.0];
        let ys = [522.0, 498.0, 474.0, 450.0, 426.0];
        let mut cells = Vec::new();
        for r in 0..4 {
            for c in 0..4 {
                cells.push(TableCell::new(
                    page,
                    r,
                    c,
                    1,
                    1,
                    BBox::new(xs[c], ys[r + 1], xs[c + 1], ys[r]),
                ));
            }
        }
        let mut wide = Table::from_cells(page, 4, 4, cells).unwrap();
        wide.x_coords = xs.to_vec();
        wide.x_widths = vec![0.0; 5];
        wide.y_coords = ys.to_vec();
        wide.y_widths = vec![0.0; 5];
        wide.is_borderless = true;
        let quality = score_table_candidate(&features, &wide);
        let mut proposals = vec![RegionProposal {
            id: ProposalId(1),
            bbox: wide.bbox,
            kind: ProposalKind::Table(Box::new(TableCandidate {
                source: TableProposalSource::BorderlessCluster,
                detector: TableDetectorKind::BorderlessCluster,
                quality,
                entry: Some(TableBorderEntry {
                    table: wide,
                    double_rule_ys: Vec::new(),
                    used_line_indices: Vec::new(),
                    refinement: TableRefinement::Preserve,
                }),
                rotated: None,
                is_one_cell: false,
                is_chart_suspect: false,
            })),
            confidence: Confidence::new(760),
        }];

        normalize_proposals_before_arbitration(&features, &config, &mut proposals);

        assert_eq!(proposals.len(), 2);
        assert!(proposals[0].bbox.right.0 <= proposals[1].bbox.left.0 + 1.0);
        for p in &proposals {
            let ProposalKind::Table(cand) = &p.kind else {
                panic!("expected table proposal");
            };
            let entry = cand.entry.as_ref().unwrap();
            assert_eq!(entry.table.col_count(), 2);
            assert_eq!(entry.table.row_count(), 4);
            assert!(entry.table.cells.iter().all(|c| c.contents.is_empty()));
        }
    }
}
