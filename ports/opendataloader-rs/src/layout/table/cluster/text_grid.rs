use super::*;

/// Recover text-heavy comparison tables whose ruling is part of a background
/// image. A bold schema and a repeated bold row-label column provide independent
/// evidence; ordinary newspaper columns and quantitative tables use other paths.
pub(super) fn detect(
    page: PageIndex,
    spans: &[StyledSpan],
    existing: &TableBordersCollection,
) -> Vec<DetectedClusterTable> {
    let candidates = build_row_bands(spans);
    detect_from_bands(page, &candidates, spans, existing)
}

pub(super) fn detect_from_bands(
    page: PageIndex,
    candidates: &[RowBand],
    spans: &[StyledSpan],
    existing: &TableBordersCollection,
) -> Vec<DetectedClusterTable> {
    let mut found = Vec::new();
    for header in candidates {
        if !(3..=8).contains(&header.runs.len())
            || !header.runs.iter().all(|r| r.is_bold)
            || overlaps_collection(
                bands_bounding_box(std::slice::from_ref(header)).unwrap(),
                existing,
            )
        {
            continue;
        }
        if let Some(table) = build(page, header, spans)
            && !overlaps_existing_or_detected(table.bbox, existing, &found)
        {
            found.push(DetectedClusterTable {
                table,
                double_rule_ys: Vec::new(),
                used_line_indices: Vec::new(),
            });
        }
    }
    found
}

fn build(page: PageIndex, header: &RowBand, spans: &[StyledSpan]) -> Option<Table> {
    let starts: Vec<_> = header.runs.iter().map(|r| r.bbox.left.0).collect();
    let stop = spans
        .iter()
        .filter(|s| {
            s.bbox.top.0 < header.bottom_y - header.font_size
                && s.font_size.0 > header.font_size * 1.3
        })
        .map(|s| s.bbox.top.0)
        .fold(f32::NEG_INFINITY, f32::max);
    let body: Vec<_> = spans
        .iter()
        .filter(|s| {
            !s.is_empty()
                && !s.is_whitespace_only()
                && s.bbox.top.0 < header.bottom_y
                && s.bbox.bottom.0 > stop
                && s.bbox.left.0 >= starts[0] - 2.0
        })
        .collect();
    let mut by_col: Vec<Vec<StyledSpan>> = vec![Vec::new(); starts.len()];
    for s in &body {
        let col = starts
            .partition_point(|&x| s.bbox.left.0 >= x - 2.0)
            .saturating_sub(1);
        by_col[col].push((*s).clone());
    }
    let mut anchor_groups = Vec::new();
    for column in by_col.iter().skip(1) {
        if column.is_empty() || column.iter().filter(|s| s.is_bold).count() * 5 < column.len() * 4 {
            continue;
        }
        let lines = build_row_bands(column);
        let mut groups: Vec<BBox> = Vec::new();
        for line in lines {
            let bbox = bands_bounding_box(std::slice::from_ref(&line))?;
            if let Some(prev) = groups.last_mut()
                && prev.bottom.0 - bbox.top.0 <= prev.height().0.min(bbox.height().0) * 0.75
            {
                *prev = prev.union(bbox);
            } else {
                groups.push(bbox);
            }
        }
        if groups.len() > anchor_groups.len() {
            anchor_groups = groups;
        }
    }
    if anchor_groups.len() < 3 || by_col.iter().filter(|c| !c.is_empty()).count() != starts.len() {
        return None;
    }
    // Descriptions must repeatedly align with the row labels. This prevents a
    // line of bold section headings over continuous columns from passing.
    let descriptive_cols = by_col
        .iter()
        .filter(|c| {
            c.iter().filter(|s| !s.is_bold).count() * 2 > c.len()
                && anchor_groups
                    .iter()
                    .filter(|g| {
                        c.iter()
                            .any(|s| (s.bbox.top.0 - g.top.0).abs() < header.font_size)
                    })
                    .count()
                    * 4
                    >= anchor_groups.len() * 3
        })
        .count();
    if descriptive_cols < 2 {
        return None;
    }
    let right = body
        .iter()
        .map(|s| s.bbox.right.0)
        .chain(header.runs.iter().map(|r| r.bbox.right.0))
        .fold(0.0, f32::max)
        + 3.0;
    let mut xs: Vec<_> = starts.iter().map(|x| x - 3.0).collect();
    xs.push(right);
    if xs.windows(2).any(|w| w[1] <= w[0]) {
        return None;
    }
    let mut ys = vec![header.top_y + 2.0];
    let first_top = body.iter().map(|s| s.bbox.top.0).fold(0.0, f32::max);
    ys.push((header.bottom_y + first_top) * 0.5);
    for pair in anchor_groups.windows(2) {
        let next_top = pair[1].top.0;
        let prev_bottom = body
            .iter()
            .filter(|s| {
                s.bbox.top.0 > next_top + header.font_size * 0.5
                    && s.bbox.bottom.0 > next_top
                    && s.bbox.bottom.0 < pair[0].bottom.0
            })
            .map(|s| s.bbox.bottom.0)
            .fold(pair[0].bottom.0, f32::min);
        ys.push((prev_bottom + next_top) * 0.5);
    }
    ys.push(
        body.iter()
            .map(|s| s.bbox.bottom.0)
            .fold(f32::INFINITY, f32::min)
            - 2.0,
    );
    let mut cells = Vec::with_capacity((ys.len() - 1) * starts.len());
    for row in 0..ys.len() - 1 {
        for col in 0..starts.len() {
            let mut cell = TableCell::new(
                page,
                row,
                col,
                1,
                1,
                BBox::new(xs[col], ys[row + 1], xs[col + 1], ys[row]),
            );
            if row == 0 {
                cell.kind = TableCellKind::Header;
            }
            cells.push(cell);
        }
    }
    let mut table = Table::from_cells(page, ys.len() - 1, starts.len(), cells)?;
    table.is_borderless = true;
    Some(table)
}
