// SPDX-License-Identifier: MPL-2.0
// Derived in part from veraPDF-wcag-algs (https://github.com/veraPDF/veraPDF-wcag-algs),
// licensed under MPL-2.0 (see LICENSE-MPL-2.0).

use super::*;

pub(super) enum ColumnAxis {
    Projected { outer: Option<(f32, f32)> },
    Explicit(Vec<f32>),
}

pub(super) enum RowAxis<'a> {
    FromBands {
        ruled: Option<(BBox, &'a [f32], Option<f32>)>,
    },
    Explicit(Vec<f32>),
}

pub(super) struct BandGridSpec<'a> {
    pub page: PageIndex,
    pub bands: &'a [RowBand],
    pub cols: &'a [ColInterval],
    pub x_axis: ColumnAxis,
    pub y_axis: RowAxis<'a>,
    pub header_rows: HeaderRowCount,
    pub sub_rules: &'a [HorizontalRule],
    pub group_spans: &'a [GroupRowSpan],
    pub is_borderless: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum HeaderCollapseMode {
    CenteredMultirow,
    SingleTierWrapped { in_shaded_header: bool },
}

pub(super) fn resolve_ruled_bands_and_columns(
    bands: Vec<RowBand>,
    body_start: usize,
    raw_header_rows: usize,
    sub_rules: &[HorizontalRule],
) -> Option<(Vec<RowBand>, Vec<ColInterval>)> {
    let initial_cols = extract_column_intervals(&bands[body_start..], &bands);
    let bands = refine_ruled_segment_bands(bands, body_start, &initial_cols);
    let cols = extract_ruled_columns(&bands, raw_header_rows, sub_rules)?;
    Some((bands, cols))
}

pub(super) fn collapse_and_group_ruled_bands(
    mut bands: Vec<RowBand>,
    raw_header_rows: usize,
    cols: &[ColInterval],
    sub_rules: &[HorizontalRule],
    rects: &[FilledRect],
    collapse_mode: HeaderCollapseMode,
) -> (Vec<RowBand>, usize, Vec<GroupRowSpan>) {
    let header_rows = match collapse_mode {
        HeaderCollapseMode::CenteredMultirow => multirow::collapse_centered_multirow_headers(
            &mut bands,
            raw_header_rows,
            cols,
            sub_rules,
        ),
        HeaderCollapseMode::SingleTierWrapped { in_shaded_header } => {
            multirow::collapse_single_tier_wrapped_header(
                &mut bands,
                raw_header_rows,
                cols,
                sub_rules,
                in_shaded_header,
            )
        }
    };
    let mut grouped = merge_wrapped_body_bands(bands, header_rows, cols, rects);
    let group_spans =
        multirow::absorb_centered_body_multirow_bands(&mut grouped, header_rows, cols);
    (grouped, header_rows, group_spans)
}

pub(super) fn collect_rule_slots<'a>(
    bands: &'a [RowBand],
    rules: &[HorizontalRule],
) -> Option<Vec<Vec<&'a RowBand>>> {
    let mut slots = Vec::with_capacity(rules.len().saturating_sub(1));
    for pair in rules.windows(2) {
        let slot: Vec<&RowBand> = bands
            .iter()
            .filter(|b| b.baseline < pair[0].y + 1.0 && b.baseline > pair[1].y - 1.0)
            .collect();
        if slot.is_empty() {
            return None;
        }
        slots.push(slot);
    }
    Some(slots)
}

pub(super) fn collect_rule_slot_rows(
    bands: &[RowBand],
    rules: &[HorizontalRule],
) -> Option<Vec<RowBand>> {
    let slots = collect_rule_slots(bands, rules)?;
    Some(
        slots
            .iter()
            .map(|slot| merge_row_band_slice(slot))
            .collect(),
    )
}

pub(super) fn build_table_from_spec(spec: BandGridSpec<'_>) -> Option<Table> {
    let row_count = spec.bands.len();
    let col_count = spec.cols.len();
    let x_coords = match &spec.x_axis {
        ColumnAxis::Projected { outer } => compute_x_coords(spec.cols, *outer),
        ColumnAxis::Explicit(xs) => xs.clone(),
    };
    let y_coords = match &spec.y_axis {
        RowAxis::FromBands { ruled } => compute_y_coords(spec.bands, *ruled, spec.header_rows.0),
        RowAxis::Explicit(ys) => ys.clone(),
    };
    if x_coords.len() != col_count + 1 || y_coords.len() != row_count + 1 {
        return None;
    }
    let mut cells: Vec<TableCell> = Vec::with_capacity(row_count * col_count);
    let mut grid: Vec<Vec<Option<CellId>>> = vec![vec![None; col_count]; row_count];
    populate_band_grid_cells(&spec, &x_coords, &y_coords, &mut cells, &mut grid);
    GridSolver::assemble_grid(
        spec.page,
        x_coords,
        y_coords,
        cells,
        &grid,
        spec.header_rows,
        spec.is_borderless,
    )
}

fn populate_band_grid_cells(
    spec: &BandGridSpec<'_>,
    x_coords: &[f32],
    y_coords: &[f32],
    cells: &mut Vec<TableCell>,
    grid: &mut [Vec<Option<CellId>>],
) {
    let header_rows = spec.header_rows.0;
    if header_rows >= 2
        || (header_rows == 1 && spec.cols.len() == 2 && spec.bands[0].runs.len() == 1)
    {
        populate_spanning_header_cells(
            spec.page,
            &spec.bands[..header_rows],
            spec.cols,
            x_coords,
            y_coords,
            spec.sub_rules,
            cells,
            grid,
        );
    }
    populate_group_row_spans(spec.page, spec.group_spans, x_coords, y_coords, cells, grid);
    if spec.is_borderless {
        populate_shared_parameter_values(
            spec.page,
            spec.bands,
            header_rows,
            x_coords,
            y_coords,
            cells,
            grid,
        );
        populate_spanning_body_cells(
            spec.page,
            spec.bands,
            header_rows,
            x_coords,
            y_coords,
            cells,
            grid,
        );
    }
    fill_remaining_grid_cells(spec.page, header_rows, x_coords, y_coords, cells, grid);
}

#[allow(clippy::too_many_arguments)]
pub(super) fn build_table_from_bands(
    page: PageIndex,
    bands: &[RowBand],
    cols: &[ColInterval],
    ruled: Option<(BBox, &[f32], Option<f32>)>,
    header_rows: usize,
    sub_rules: &[HorizontalRule],
    group_spans: &[GroupRowSpan],
    is_borderless: bool,
) -> Option<Table> {
    build_table_from_spec(BandGridSpec {
        page,
        bands,
        cols,
        x_axis: ColumnAxis::Projected {
            outer: ruled.map(|(b, _, _)| (b.left.0, b.right.0)),
        },
        y_axis: RowAxis::FromBands { ruled },
        header_rows: HeaderRowCount(header_rows),
        sub_rules,
        group_spans,
        is_borderless,
    })
}

fn populate_shared_parameter_values(
    page: PageIndex,
    bands: &[RowBand],
    header_rows: usize,
    xs: &[f32],
    ys: &[f32],
    cells: &mut Vec<TableCell>,
    grid: &mut [Vec<Option<CellId>>],
) {
    let count = xs.len().saturating_sub(1);
    if header_rows == 0 || !has_dense_numeric_records(&bands[header_rows..], count) {
        return;
    }
    let (left, right) = (xs[2], xs[count]);
    for (row, band) in bands.iter().enumerate().skip(header_rows) {
        let labelled = band.raw_tokens.iter().any(|t| {
            let x = t.bbox.center().0.0;
            x >= xs[0] && x < left && t.text.chars().any(char::is_alphabetic)
        });
        if !labelled || grid[row][2..].iter().any(Option::is_some) {
            continue;
        }
        let mut value: Option<BBox> = None;
        for token in band
            .raw_tokens
            .iter()
            .filter(|t| t.bbox.center().0.0 >= left)
        {
            value = Some(value.map_or(token.bbox, |b| b.union(token.bbox)));
        }
        let Some(value) = value else {
            continue;
        };
        if value.width().0 > (right - left) * 0.65
            || (value.center().0.0 - (left + right) * 0.5).abs() > band.font_size * 1.5
        {
            continue;
        }
        let id = CellId::new(cells.len());
        cells.push(TableCell::new(
            page,
            row,
            2,
            1,
            count - 2,
            BBox::new(left, ys[row + 1], right, ys[row]),
        ));
        grid[row][2..].fill(Some(id));
    }
}

pub(super) fn populate_group_row_spans(
    page: PageIndex,
    group_spans: &[GroupRowSpan],
    x_coords: &[f32],
    y_coords: &[f32],
    cells: &mut Vec<TableCell>,
    grid: &mut [Vec<Option<CellId>>],
) {
    let row_count = grid.len();
    let col_count = grid.first().map_or(0, Vec::len);
    for span in group_spans {
        if span.row_span < 2 || span.col >= col_count || span.start_row + span.row_span > row_count
        {
            continue;
        }
        let range = span.start_row..span.start_row + span.row_span;
        if range.clone().any(|r| grid[r][span.col].is_some()) {
            continue;
        }
        let cid = CellId::new(cells.len());
        let bbox = BBox::new(
            x_coords[span.col],
            y_coords[span.start_row + span.row_span],
            x_coords[span.col + 1],
            y_coords[span.start_row],
        );
        cells.push(TableCell::new(
            page,
            span.start_row,
            span.col,
            span.row_span,
            1,
            bbox,
        ));
        for row in grid.iter_mut().skip(span.start_row).take(span.row_span) {
            row[span.col] = Some(cid);
        }
    }
}

pub(super) fn populate_spanning_body_cells(
    page: PageIndex,
    bands: &[RowBand],
    header_rows: usize,
    x_coords: &[f32],
    y_coords: &[f32],
    cells: &mut Vec<TableCell>,
    grid: &mut [Vec<Option<CellId>>],
) {
    let col_count = grid.first().map_or(0, Vec::len);
    let inner_xs = if x_coords.len() > 2 {
        &x_coords[1..x_coords.len() - 1]
    } else {
        &[]
    };
    for (r, band) in bands.iter().enumerate().skip(header_rows) {
        for run in &band.runs {
            let sub_runs = split_run_at_x_boundaries(run, &band.raw_tokens, inner_xs);
            for sub in &sub_runs {
                let Some(c_start) =
                    (0..col_count).find(|&c| sub.bbox.left.0 < x_coords[c + 1] - 2.0)
                else {
                    continue;
                };
                let Some(c_end) = (0..col_count)
                    .rev()
                    .find(|&c| sub.bbox.right.0 > x_coords[c] + 2.0)
                else {
                    continue;
                };
                if c_end <= c_start || (c_start..=c_end).any(|c| grid[r][c].is_some()) {
                    continue;
                }
                let conflicts_other = band.runs.iter().any(|other| {
                    !std::ptr::eq(other, run)
                        && other.bbox.right.0 > x_coords[c_start] + 2.0
                        && other.bbox.left.0 < x_coords[c_end + 1] - 2.0
                }) || sub_runs.iter().any(|other| {
                    !std::ptr::eq(other, sub)
                        && other.bbox.right.0 > x_coords[c_start] + 2.0
                        && other.bbox.left.0 < x_coords[c_end + 1] - 2.0
                });
                if conflicts_other {
                    continue;
                }
                let cid = CellId::new(cells.len());
                let bbox = BBox::new(
                    x_coords[c_start],
                    y_coords[r + 1],
                    x_coords[c_end + 1],
                    y_coords[r],
                );
                cells.push(TableCell::new(
                    page,
                    r,
                    c_start,
                    1,
                    c_end - c_start + 1,
                    bbox,
                ));
                for slot in grid[r].iter_mut().skip(c_start).take(c_end - c_start + 1) {
                    *slot = Some(cid);
                }
            }
        }
    }
}

pub(super) fn fill_remaining_grid_cells(
    page: PageIndex,
    header_rows: usize,
    x_coords: &[f32],
    y_coords: &[f32],
    cells: &mut Vec<TableCell>,
    grid: &mut [Vec<Option<CellId>>],
) {
    for (r, row_slots) in grid.iter_mut().enumerate() {
        for (c, slot) in row_slots.iter_mut().enumerate() {
            if slot.is_some() {
                continue;
            }
            let cid = CellId::new(cells.len());
            let mut cell = TableCell::new(
                page,
                r,
                c,
                1,
                1,
                BBox::new(x_coords[c], y_coords[r + 1], x_coords[c + 1], y_coords[r]),
            );
            cell.kind = if r < header_rows {
                TableCellKind::Header
            } else {
                TableCellKind::Data
            };
            cells.push(cell);
            *slot = Some(cid);
        }
    }
}

pub(super) fn compute_x_coords(cols: &[ColInterval], outer: Option<(f32, f32)>) -> Vec<f32> {
    let mut xs = Vec::with_capacity(cols.len() + 1);
    let left_edge = outer.map_or(cols[0].left - 2.0, |(l, _)| l.min(cols[0].left - 1.0));
    let right_edge = outer.map_or(cols[cols.len() - 1].right + 2.0, |(_, r)| {
        r.max(cols[cols.len() - 1].right + 1.0)
    });
    xs.push(left_edge);
    for pair in cols.windows(2) {
        xs.push(0.5 * (pair[0].right + pair[1].left));
    }
    xs.push(right_edge);
    xs
}

pub(super) fn compute_y_coords(
    bands: &[RowBand],
    ruled: Option<(BBox, &[f32], Option<f32>)>,
    header_rows: usize,
) -> Vec<f32> {
    if let Some((_, fixed_ys, _)) = ruled
        && fixed_ys.len() == bands.len() + 1
    {
        return fixed_ys.to_vec();
    }
    let mut ys = Vec::with_capacity(bands.len() + 1);
    let top_edge = ruled.map_or(bands[0].top_y + 0.8, |(b, _, _)| {
        b.top.0.max(bands[0].top_y + 1.0)
    });
    let bot_edge = ruled.map_or(bands[bands.len() - 1].bottom_y - 0.8, |(b, _, _)| {
        b.bottom.0.min(bands[bands.len() - 1].bottom_y - 1.0)
    });
    let mut prev_y = top_edge;
    ys.push(top_edge);
    for pair in bands.windows(2) {
        let raw_mid = 0.5 * (pair[0].bottom_y + pair[1].top_y);
        let base_mid = 0.5 * (pair[0].baseline + pair[1].baseline);
        let candidate = if raw_mid < prev_y - 0.1 && raw_mid > bot_edge + 0.1 {
            raw_mid
        } else {
            base_mid
        };
        let clamped = candidate.clamp(bot_edge + 0.1, (prev_y - 0.1).max(bot_edge + 0.1));
        ys.push(clamped);
        prev_y = clamped;
    }
    ys.push(bot_edge);
    if let Some((_, _, Some(hy))) = ruled
        && header_rows > 0
        && header_rows < bands.len()
        && hy <= bands[header_rows - 1].bottom_y + 2.0
        && hy >= bands[header_rows].top_y - 2.0
        && hy < ys[header_rows - 1] - 0.2
        && hy > ys[header_rows + 1] + 0.2
    {
        ys[header_rows] = hy;
    }
    ys
}

#[allow(clippy::too_many_arguments)]
fn populate_spanning_header_cells(
    page: PageIndex,
    header_bands: &[RowBand],
    cols: &[ColInterval],
    x_coords: &[f32],
    y_coords: &[f32],
    sub_rules: &[HorizontalRule],
    cells: &mut Vec<TableCell>,
    grid: &mut [Vec<Option<CellId>>],
) {
    let inner_xs = if x_coords.len() > 2 {
        &x_coords[1..x_coords.len() - 1]
    } else {
        &[]
    };
    for (r, band) in header_bands.iter().enumerate() {
        let sub_runs: Vec<TokenRun> = band
            .runs
            .iter()
            .flat_map(|run| {
                let centered_parent = r == 0
                    && sub_rules.iter().any(|rule| {
                        rule.y < run.bbox.bottom.0 + 2.0
                            && rule.y > run.bbox.bottom.0 - run.font_size * 2.0
                            && (run.bbox.center().0.0 - (rule.left + rule.right) * 0.5).abs()
                                < run.font_size * 2.0
                            && cols
                                .iter()
                                .filter(|c| c.center() >= rule.left && c.center() <= rule.right)
                                .count()
                                >= 2
                    });
                if centered_parent {
                    vec![run.clone()]
                } else {
                    split_run_at_x_boundaries(run, &band.raw_tokens, inner_xs)
                }
            })
            .collect();
        if r == 0
            && header_bands.len() >= 2
            && sub_runs.len() == 1
            && cols.len() >= 3
            && header_top_run_is_full_banner(band, &sub_runs[0], cols)
        {
            push_spanning_header_cell(page, 0, 0, cols.len() - 1, x_coords, y_coords, cells, grid);
            continue;
        }
        populate_header_row_sub_runs(
            page,
            r,
            &sub_runs,
            header_bands,
            cols,
            x_coords,
            y_coords,
            sub_rules,
            cells,
            grid,
        );
    }
    populate_vertical_header_spans(
        page,
        header_bands,
        cols.len(),
        x_coords,
        y_coords,
        sub_rules,
        cells,
        grid,
    );
}

#[allow(clippy::too_many_arguments)]
fn populate_header_row_sub_runs(
    page: PageIndex,
    row: usize,
    sub_runs: &[TokenRun],
    header_bands: &[RowBand],
    cols: &[ColInterval],
    x_coords: &[f32],
    y_coords: &[f32],
    sub_rules: &[HorizontalRule],
    cells: &mut Vec<TableCell>,
    grid: &mut [Vec<Option<CellId>>],
) {
    for (sub_idx, sub) in sub_runs.iter().enumerate() {
        let Some((c_start, c_end)) = resolve_header_run_col_span(
            sub,
            sub_idx,
            sub_runs,
            header_bands,
            row,
            cols,
            x_coords,
            sub_rules,
            row == 0,
        ) else {
            continue;
        };
        if c_end <= c_start || (c_start..=c_end).any(|c| grid[row][c].is_some()) {
            continue;
        }
        push_spanning_header_cell(page, row, c_start, c_end, x_coords, y_coords, cells, grid);
    }
}

#[allow(clippy::too_many_arguments)]
fn push_spanning_header_cell(
    page: PageIndex,
    row: usize,
    c_start: usize,
    c_end: usize,
    x_coords: &[f32],
    y_coords: &[f32],
    cells: &mut Vec<TableCell>,
    grid: &mut [Vec<Option<CellId>>],
) {
    let cid = CellId::new(cells.len());
    let mut cell = TableCell::new(
        page,
        row,
        c_start,
        1,
        c_end - c_start + 1,
        BBox::new(
            x_coords[c_start],
            y_coords[row + 1],
            x_coords[c_end + 1],
            y_coords[row],
        ),
    );
    cell.kind = TableCellKind::Header;
    cells.push(cell);
    for slot in grid[row].iter_mut().skip(c_start).take(c_end - c_start + 1) {
        *slot = Some(cid);
    }
}

pub(super) fn header_top_run_is_full_banner(
    band: &RowBand,
    run: &TokenRun,
    cols: &[ColInterval],
) -> bool {
    let max_gap = band_max_raw_token_gap(band);
    if max_gap > (band.font_size * 0.95).max(8.0) {
        return false;
    }
    let covered = cols
        .iter()
        .filter(|c| run.bbox.right.0 > c.left + 2.0 && run.bbox.left.0 < c.right - 2.0)
        .count();
    covered >= 2 && run.bbox.left.0 <= cols[0].right
}

#[allow(clippy::too_many_arguments)]
pub(super) fn populate_vertical_header_spans(
    page: PageIndex,
    header_bands: &[RowBand],
    col_count: usize,
    x_coords: &[f32],
    y_coords: &[f32],
    sub_rules: &[HorizontalRule],
    cells: &mut Vec<TableCell>,
    grid: &mut [Vec<Option<CellId>>],
) {
    let header_rows = header_bands.len();
    let header_top = y_coords[0];
    let header_bot = y_coords[header_rows];
    let has_header_sub_rules = sub_rules
        .iter()
        .any(|sr| sr.y < header_top - 1.0 && sr.y > header_bot + 1.0);
    let has_spanning_parent = cells.iter().any(|cell| {
        cell.kind == TableCellKind::Header && cell.col_span >= 2 && cell.col_span < col_count
    });
    for c in 0..col_count {
        if (0..header_rows).any(|r| grid[r][c].is_some()) {
            continue;
        }
        let col_has_top = band_has_run_in_col(&header_bands[0], x_coords[c], x_coords[c + 1]);
        let below_empty = (1..header_rows)
            .all(|r| !band_has_run_in_col(&header_bands[r], x_coords[c], x_coords[c + 1]));
        let col_cx = 0.5 * (x_coords[c] + x_coords[c + 1]);
        let col_subdivided_by_rule = sub_rules.iter().any(|sr| {
            sr.y < header_top - 1.0
                && sr.y > header_bot + 1.0
                && sr.left <= col_cx + 2.0
                && sr.right >= col_cx - 2.0
        });
        let occupied_rows = (0..header_rows)
            .filter(|&r| band_has_run_in_col(&header_bands[r], x_coords[c], x_coords[c + 1]))
            .count();
        let unsplit_wrapped_header = (has_header_sub_rules || has_spanning_parent)
            && !col_subdivided_by_rule
            && header_rows >= 2
            && (occupied_rows >= 2 || (has_spanning_parent && occupied_rows == 1));
        if (col_has_top && below_empty) || unsplit_wrapped_header {
            let cid = CellId::new(cells.len());
            let mut cell = TableCell::new(
                page,
                0,
                c,
                header_rows,
                1,
                BBox::new(
                    x_coords[c],
                    y_coords[header_rows],
                    x_coords[c + 1],
                    y_coords[0],
                ),
            );
            cell.kind = TableCellKind::Header;
            cells.push(cell);
            for row in grid.iter_mut().take(header_rows) {
                row[c] = Some(cid);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn resolve_header_run_col_span(
    run: &TokenRun,
    run_idx: usize,
    band_runs: &[TokenRun],
    header_bands: &[RowBand],
    row_idx: usize,
    cols: &[ColInterval],
    x_coords: &[f32],
    sub_rules: &[HorizontalRule],
    allow_sub_rule: bool,
) -> Option<(usize, usize)> {
    if allow_sub_rule
        && let Some(rule) = sub_rules.iter().find(|sr| {
            run.bbox.center().0.0 >= sr.left - 4.0
                && run.bbox.center().0.0 <= sr.right + 4.0
                && sr.y < run.bbox.bottom.0 + 2.0
                && sr.y > run.bbox.bottom.0 - run.font_size * 2.0
        })
    {
        let start = (0..cols.len()).find(|&c| cols[c].center() >= rule.left - 4.0)?;
        let end = (0..cols.len())
            .rev()
            .find(|&c| cols[c].center() <= rule.right + 4.0)?;
        if end > start {
            if let Some(partitioned) =
                partition_shared_sub_rule_span(run_idx, band_runs, cols, rule, start, end)
            {
                return Some(partitioned);
            }
            return Some((start, end));
        }
    }
    if allow_sub_rule
        && let Some(next_band) = header_bands.get(row_idx + 1)
        && let Some(inferred) =
            multirow::infer_unruled_parent_col_span(run, run_idx, band_runs, next_band, cols)
    {
        return Some((inferred.start_col, inferred.end_col));
    }
    let start = (0..cols.len()).find(|&c| run.bbox.left.0 < x_coords[c + 1] - 1.0)?;
    let end = (0..cols.len())
        .rev()
        .find(|&c| run.bbox.right.0 > x_coords[c] + 1.0)?;
    Some((start, end))
}

pub(super) fn partition_shared_sub_rule_span(
    run_idx: usize,
    band_runs: &[TokenRun],
    cols: &[ColInterval],
    rule: &HorizontalRule,
    rule_start: usize,
    rule_end: usize,
) -> Option<(usize, usize)> {
    let mut in_rule: Vec<(usize, f32, f32)> = band_runs
        .iter()
        .enumerate()
        .filter_map(|(i, r)| {
            let cx = r.bbox.center().0.0;
            (cx >= rule.left - 4.0 && cx <= rule.right + 4.0).then_some((
                i,
                r.bbox.left.0,
                r.bbox.right.0,
            ))
        })
        .collect();
    if in_rule.len() < 2 {
        return None;
    }
    in_rule.sort_by(|a, b| a.1.total_cmp(&b.1));
    let mut groups: Vec<(Vec<usize>, f32, f32)> = Vec::new();
    for (idx, left, right) in in_rule {
        if let Some(last) = groups.last_mut()
            && left <= last.2 + 2.0
        {
            last.0.push(idx);
            last.2 = last.2.max(right);
        } else {
            groups.push((vec![idx], left, right));
        }
    }
    if groups.len() < 2 {
        return None;
    }
    let my_group = groups.iter().position(|g| g.0.contains(&run_idx))?;
    let mut owned_start: Option<usize> = None;
    let mut owned_end: Option<usize> = None;
    for (c, col) in cols.iter().enumerate().take(rule_end + 1).skip(rule_start) {
        let ccx = col.center();
        let owner = groups
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| {
                let ca = 0.5 * (a.1 + a.2);
                let cb = 0.5 * (b.1 + b.2);
                (ca - ccx).abs().total_cmp(&(cb - ccx).abs())
            })?
            .0;
        if owner == my_group {
            owned_start = Some(owned_start.map_or(c, |prev| prev.min(c)));
            owned_end = Some(owned_end.map_or(c, |prev| prev.max(c)));
        }
    }
    let (s, e) = (owned_start?, owned_end?);
    Some((s, e))
}

pub(super) fn band_has_run_in_col(band: &RowBand, left: f32, right: f32) -> bool {
    band.raw_tokens.iter().any(|r| {
        let cx = r.bbox.center().0.0;
        cx >= left && cx <= right
    })
}

pub(super) fn overlaps_collection(bbox: BBox, collection: &TableBordersCollection) -> bool {
    collection.entries().iter().any(|entry| {
        entry.table.bbox.intersection_percent(bbox) > TABLE_OVERLAP_THRESHOLD
            || bbox.intersection_percent(entry.table.bbox) > TABLE_OVERLAP_THRESHOLD
    })
}

pub(super) fn overlaps_existing_or_detected(
    bbox: BBox,
    existing: &TableBordersCollection,
    detected: &[DetectedClusterTable],
) -> bool {
    overlaps_collection(bbox, existing)
        || detected.iter().any(|d| {
            d.table.bbox.intersection_percent(bbox) > TABLE_OVERLAP_THRESHOLD
                || bbox.intersection_percent(d.table.bbox) > TABLE_OVERLAP_THRESHOLD
        })
}
