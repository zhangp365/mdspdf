use super::{TableBorderEntry, cluster::looks_numeric_or_quantity_cell};
use crate::{
    layout::{
        arbiter::{
            Confidence, ProposalId, ProposalKind, RegionProposal, TableCandidate,
            TableProposalSource,
        },
        features::{BaseLine, PageFeatures, group_spans_into_lines},
    },
    model::{BBox, Table, TableCell, TableCellKind},
};

/// Reuse established column geometry for nearby date headers and independent
/// summary records. Font or shading changes alone must not turn aligned data
/// into an ordinary paragraph.
pub(crate) fn recover(features: &PageFeatures<'_>, proposals: &mut Vec<RegionProposal>) {
    let lines = group_spans_into_lines(features.page_box, &features.filtered.spans);
    for proposal in proposals.iter_mut() {
        let ProposalKind::Table(candidate) = &mut proposal.kind else {
            continue;
        };
        let Some(entry) = &mut candidate.entry else {
            continue;
        };
        let table = &entry.table;
        if table.col_count() < 4
            || table.row_count() < 2
            || table.x_coords.len() != table.col_count() + 1
        {
            continue;
        }
        let header = lines.iter().rev().find(|line| {
            let gap = line.bbox.bottom.0 - table.bbox.top.0;
            gap > -line.font_size * 0.35
                && line.bbox.center().1.0 > table.bbox.top.0
                && gap < line.font_size * 3.5
                && column_texts(features, line, table)
                    .iter()
                    .skip(1)
                    .filter(|text| is_date_label(text))
                    .count()
                    >= 3
        });
        let Some(header) = header else { continue };
        let mut cells = table.cells.clone();
        for cell in &mut cells {
            cell.row += 1;
        }
        for col in 0..table.col_count() {
            let mut cell = TableCell::new(
                table.page,
                0,
                col,
                1,
                1,
                BBox::new(
                    table.x_coords[col],
                    table.bbox.top.0,
                    table.x_coords[col + 1],
                    header.bbox.top.0 + 1.0,
                ),
            );
            cell.kind = TableCellKind::Header;
            cells.push(cell);
        }
        if let Some(mut recovered) =
            Table::from_cells(table.page, table.row_count() + 1, table.col_count(), cells)
        {
            recovered.is_borderless = table.is_borderless;
            recovered.x_coords.clone_from(&table.x_coords);
            recovered.x_widths.clone_from(&table.x_widths);
            entry.table = recovered;
            proposal.bbox = entry.table.bbox;
        }
    }
    let mut summaries = Vec::new();
    for line in &lines {
        if line
            .span_indices
            .iter()
            .filter(|i| {
                features.filtered.spans[i.0]
                    .text
                    .chars()
                    .any(|c| c.is_ascii_digit())
            })
            .count()
            < 3
            || proposals.iter().any(|p| {
                matches!(p.kind, ProposalKind::Table(_))
                    && line.bbox.intersection_percent(p.bbox) > 0.5
            })
            || features
                .diagram_regions
                .iter()
                .chain(&features.math_regions)
                .any(|&b| b.contains_center_of(line.bbox))
        {
            continue;
        }
        let template = proposals
            .iter()
            .filter_map(|p| match &p.kind {
                ProposalKind::Table(t) => t.entry.as_ref().map(|e| &e.table),
                _ => None,
            })
            .filter(|table| {
                (4..=12).contains(&table.col_count())
                    && table.x_coords.len() == table.col_count() + 1
            })
            .filter(|table| {
                let cells = column_texts(features, line, table);
                let label = cells[0].trim();
                label.chars().filter(|c| c.is_alphabetic()).count() >= 2
                    && label.chars().count() <= 120
                    && cells.iter().skip(1).all(|text| is_value(text))
                    && cells
                        .iter()
                        .skip(1)
                        .filter(|text| text.chars().any(|c| c.is_ascii_digit()))
                        .count()
                        >= 3
            })
            .min_by(|a, b| {
                a.bbox
                    .vertical_gap(line.bbox)
                    .total_cmp(&b.bbox.vertical_gap(line.bbox))
            });
        let Some(template) = template else { continue };
        // Neighboring table bounds include font padding. Trim that padding at
        // an empty seam instead of letting the arbiter reject a distinct row
        // because its ascender/descender envelope slightly overlaps a table.
        let center_y = line.bbox.center().1.0;
        let mut bottom = line.bbox.bottom.0 - 1.0;
        let mut top = line.bbox.top.0 + 1.0;
        for proposal in proposals.iter().chain(&summaries) {
            if !matches!(proposal.kind, ProposalKind::Table(_)) {
                continue;
            }
            if proposal.bbox.bottom.0 > center_y {
                top = top.min(proposal.bbox.bottom.0);
            }
            if proposal.bbox.top.0 < center_y {
                bottom = bottom.max(proposal.bbox.top.0);
            }
        }
        let cells = (0..template.col_count())
            .map(|col| {
                TableCell::new(
                    template.page,
                    0,
                    col,
                    1,
                    1,
                    BBox::new(
                        template.x_coords[col],
                        bottom,
                        template.x_coords[col + 1],
                        top,
                    ),
                )
            })
            .collect();
        let Some(mut table) = Table::from_cells(template.page, 1, template.col_count(), cells)
        else {
            continue;
        };
        table.is_borderless = true;
        summaries.push(RegionProposal {
            id: ProposalId(0),
            bbox: table.bbox,
            kind: ProposalKind::Table(Box::new(TableCandidate {
                source: TableProposalSource::BorderlessCluster,
                entry: Some(TableBorderEntry {
                    table,
                    double_rule_ys: Vec::new(),
                    used_line_indices: Vec::new(),
                    allow_col_subdivide: false,
                }),
                rotated: None,
                is_one_cell: false,
                is_chart_suspect: false,
            })),
            confidence: Confidence::new(780),
        });
    }
    proposals.extend(summaries);
}

fn column_texts(features: &PageFeatures<'_>, line: &BaseLine, table: &Table) -> Vec<String> {
    let mut cells = vec![String::new(); table.col_count()];
    for index in &line.span_indices {
        let span = &features.filtered.spans[index.0];
        let x = span.bbox.center().0.0;
        if let Some(col) = table
            .x_coords
            .windows(2)
            .position(|w| x >= w[0] - 1.0 && x <= w[1] + 1.0)
        {
            cells[col].push_str(&span.text);
        }
    }
    cells
}

fn is_date_label(text: &str) -> bool {
    text.contains(['-', '/', '.'])
        && text.chars().any(|c| c.is_ascii_digit())
        && text.chars().any(|c| c.is_ascii_alphabetic())
}
fn is_value(text: &str) -> bool {
    let text = text.trim();
    !text.is_empty() && (looks_numeric_or_quantity_cell(text) || matches!(text, "-" | "—" | "–"))
}
