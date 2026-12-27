use super::{
    TableInputItem,
    header_detect::is_numeric_value,
    normalize::{MIN_UNDERSEGMENTED_COLUMNS, build_rows_from_grid, is_replacement_quality_better},
};
use crate::layout::{line, table::cluster};
use crate::model::{
    BBox, CellId, LayoutConfig, PageIndex, StyledSpan, Table, TableCell, TableRow, TextLine,
    is_pdf_whitespace,
};

struct CoarseSubBand {
    grouped_cols: Vec<(usize, usize)>,
    contents_by_col: Vec<Vec<TableInputItem>>,
    top_y: f32,
    bottom_y: f32,
    baseline: f32,
    font_size: f32,
    line_count: usize,
    occupied_cols: usize,
    has_numeric: bool,
}

struct RowGroupSplit {
    orig_start: usize,
    orig_end: usize,
    bands: Option<Vec<CoarseSubBand>>,
}

pub(super) fn normalize_undersegmented_coarse_rows(
    table: Table,
    orig_buckets: Vec<Vec<TableInputItem>>,
    config: &LayoutConfig,
) -> (Table, Vec<Vec<TableInputItem>>) {
    let mut groups: Vec<RowGroupSplit> = Vec::with_capacity(table.row_count());
    let mut any_split = false;
    let mut r = 0usize;
    while r < table.row_count() {
        let group_end = closed_row_span_group_end(&table, r);
        let bands = if table.rows[r].is_header_row {
            None
        } else if group_end == r + 1 {
            if is_splittable_coarse_row(&table, r) {
                detect_coarse_row_sub_bands(&table, r, &orig_buckets, config)
            } else if is_splittable_wide_coarse_row(&table, r) {
                detect_wide_coarse_row_sub_bands(&table, r, &orig_buckets, config)
            } else {
                None
            }
        } else if is_splittable_row_span_group(&table, r, group_end) {
            detect_row_span_group_sub_bands(&table, r, group_end, &orig_buckets, config)
        } else {
            None
        };
        any_split |= bands.is_some();
        groups.push(RowGroupSplit {
            orig_start: r,
            orig_end: group_end,
            bands,
        });
        r = group_end;
    }
    if !any_split {
        return (table, orig_buckets);
    }
    let Some((rebuilt, rebuilt_buckets)) =
        rebuild_table_with_split_groups(&table, &orig_buckets, groups)
    else {
        return (table, orig_buckets);
    };
    if !rebuilt.verify_topology()
        || !is_replacement_quality_better(&table, &orig_buckets, &rebuilt, &rebuilt_buckets, config)
    {
        return (table, orig_buckets);
    }
    (rebuilt, rebuilt_buckets)
}

fn closed_row_span_group_end(table: &Table, start: usize) -> usize {
    let mut end = start + 1;
    let mut cur = start;
    while cur < end && cur < table.row_count() {
        for &cid in &table.rows[cur].cell_ids {
            if let Some(c) = table.cells.get(cid.index()) {
                end = end.max((c.row + c.row_span).min(table.row_count()));
            }
        }
        cur += 1;
    }
    end
}

fn is_splittable_row_span_group(table: &Table, start: usize, end: usize) -> bool {
    if start == 0 || end <= start + 1 || end > table.row_count() {
        return false;
    }
    (start..end).all(|r| {
        !table.rows[r].is_header_row
            && table.rows[r].cell_ids.iter().all(|&cid| {
                table
                    .cells
                    .get(cid.index())
                    .is_some_and(|c| c.col_span == 1 && c.row >= start && c.row + c.row_span <= end)
            })
    })
}

fn detect_row_span_group_sub_bands(
    table: &Table,
    start: usize,
    end: usize,
    orig_buckets: &[Vec<TableInputItem>],
    config: &LayoutConfig,
) -> Option<Vec<CoarseSubBand>> {
    let col_count = table.col_count();
    let group_rows = end - start;
    let mut col_lines: Vec<Vec<TextLine>> = Vec::with_capacity(col_count);
    let mut col_non_text: Vec<Vec<TableInputItem>> = Vec::with_capacity(col_count);
    let mut col_counts: Vec<usize> = Vec::with_capacity(col_count);
    let mut spanned_col_overpacked = false;
    for c in 0..col_count {
        let mut seen = Vec::new();
        let mut combined = Vec::new();
        let mut has_row_span = false;
        for r in start..end {
            let cid = table.cell_id_at(r, c)?;
            if seen.contains(&cid) {
                continue;
            }
            seen.push(cid);
            if table
                .cells
                .get(cid.index())
                .is_some_and(|cell| cell.row_span > 1)
            {
                has_row_span = true;
            }
            if let Some(items) = orig_buckets.get(cid.index()) {
                combined.extend(items.iter().cloned());
            }
        }
        let (lines, non_text) = extract_coarse_cell_lines(table.page, &combined, config);
        if has_row_span && lines.len() > group_rows {
            spanned_col_overpacked = true;
        }
        col_counts.push(lines.len());
        col_lines.push(lines);
        col_non_text.push(non_text);
    }
    let overpacked_cols = col_counts.iter().filter(|&&n| n > group_rows).count();
    if overpacked_cols < 2 || !spanned_col_overpacked {
        return None;
    }
    let bands = cluster_coarse_row_lines(col_lines, col_non_text, col_count);
    if bands.len() <= group_rows {
        return None;
    }
    coarse_sub_bands_are_records(start, &bands, &col_counts).then_some(bands)
}

fn is_splittable_coarse_row(table: &Table, row_idx: usize) -> bool {
    let Some(row) = table.rows.get(row_idx) else {
        return false;
    };
    row.cell_ids.iter().all(|&cid| {
        table
            .cells
            .get(cid.index())
            .is_some_and(|c| c.row == row_idx && c.row_span == 1 && c.col_span == 1)
    })
}

fn is_splittable_wide_coarse_row(table: &Table, row_idx: usize) -> bool {
    let Some(row) = table.rows.get(row_idx) else {
        return false;
    };
    if table.x_coords.len() != table.col_count() + 1
        || table.col_count() < MIN_UNDERSEGMENTED_COLUMNS
    {
        return false;
    }
    let mut has_wide = false;
    for &cid in &row.cell_ids {
        let Some(c) = table.cells.get(cid.index()) else {
            return false;
        };
        if c.row != row_idx || c.row_span != 1 {
            return false;
        }
        if c.col_span >= 2 {
            has_wide = true;
        }
    }
    has_wide
}

struct WideRowColumnItems {
    spans: Vec<Vec<StyledSpan>>,
    non_text: Vec<Vec<TableInputItem>>,
}

fn detect_wide_coarse_row_sub_bands(
    table: &Table,
    row_idx: usize,
    orig_buckets: &[Vec<TableInputItem>],
    config: &LayoutConfig,
) -> Option<Vec<CoarseSubBand>> {
    let col_count = table.col_count();
    let row = table.rows.get(row_idx)?;
    let collected = collect_wide_row_column_items(table, row, orig_buckets)?;
    let (col_lines, dense_cols) = build_wide_row_column_lines(table.page, collected.spans, config);
    if dense_cols < 3 {
        return None;
    }
    let mut bands = cluster_coarse_row_lines(col_lines, collected.non_text, col_count);
    merge_wrapped_label_sub_bands(&mut bands);
    let multi_col = bands.iter().filter(|b| b.occupied_cols >= 3).count();
    let numeric_multi = bands
        .iter()
        .filter(|b| b.occupied_cols >= 3 && b.has_numeric)
        .count();
    let valid = bands.len() >= 4
        && multi_col >= 3
        && numeric_multi * 2 >= multi_col
        && multi_col * 10 >= bands.len() * 4;
    valid.then_some(bands)
}

fn collect_wide_row_column_items(
    table: &Table,
    row: &TableRow,
    orig_buckets: &[Vec<TableInputItem>],
) -> Option<WideRowColumnItems> {
    let col_count = table.col_count();
    let mut col_spans: Vec<Vec<StyledSpan>> = vec![Vec::new(); col_count];
    let mut col_non_text: Vec<Vec<TableInputItem>> = vec![Vec::new(); col_count];
    let mut visited_cells = Vec::new();
    for &cid in &row.cell_ids {
        if visited_cells.contains(&cid) {
            continue;
        }
        visited_cells.push(cid);
        let cell = table.cells.get(cid.index())?;
        let items = orig_buckets
            .get(cid.index())
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        if cell.col_span == 1 {
            push_single_col_wide_items(items, cell.col, &mut col_spans, &mut col_non_text);
        } else {
            let col_end = (cell.col + cell.col_span).min(col_count);
            push_spanning_wide_items(
                items,
                &table.x_coords,
                cell.col,
                col_end,
                &mut col_spans,
                &mut col_non_text,
            );
        }
    }
    Some(WideRowColumnItems {
        spans: col_spans,
        non_text: col_non_text,
    })
}

fn push_single_col_wide_items(
    items: &[TableInputItem],
    col: usize,
    col_spans: &mut [Vec<StyledSpan>],
    col_non_text: &mut [Vec<TableInputItem>],
) {
    for item in items {
        match item {
            TableInputItem::Span(s) if !s.is_empty() && !s.is_whitespace_only() => {
                col_spans[col].push(s.clone());
            }
            TableInputItem::TextLine(l) => {
                for s in &l.spans {
                    if !s.is_empty() && !s.is_whitespace_only() {
                        col_spans[col].push(s.clone());
                    }
                }
            }
            TableInputItem::Image(_) | TableInputItem::LineArt(_) => {
                col_non_text[col].push(item.clone());
            }
            _ => {}
        }
    }
}

fn push_spanning_wide_items(
    items: &[TableInputItem],
    x_coords: &[f32],
    col_start: usize,
    col_end: usize,
    col_spans: &mut [Vec<StyledSpan>],
    col_non_text: &mut [Vec<TableInputItem>],
) {
    let mut assign_span = |s: &StyledSpan| {
        if s.is_empty() || s.is_whitespace_only() {
            return;
        }
        for piece in split_span_for_wide_table_cell(s, x_coords, col_start, col_end) {
            if let Some(target_col) = assign_span_to_grid_col(&piece, x_coords, col_start, col_end)
            {
                col_spans[target_col].push(piece);
            }
        }
    };
    for item in items {
        match item {
            TableInputItem::Span(s) => assign_span(s),
            TableInputItem::TextLine(l) => {
                for s in &l.spans {
                    assign_span(s);
                }
            }
            TableInputItem::Image(_) | TableInputItem::LineArt(_) => {
                let cx = item.bbox().center().0.0;
                let target = closest_grid_col_for_x(cx, x_coords, col_start, col_end);
                col_non_text[target].push(item.clone());
            }
            _ => {}
        }
    }
}

fn build_wide_row_column_lines(
    page: PageIndex,
    col_spans: Vec<Vec<StyledSpan>>,
    config: &LayoutConfig,
) -> (Vec<Vec<TextLine>>, usize) {
    let mut col_lines: Vec<Vec<TextLine>> = Vec::with_capacity(col_spans.len());
    let mut dense_cols = 0usize;
    for spans in col_spans {
        let mut lines = if spans.is_empty() {
            Vec::new()
        } else {
            line::process_text_lines(page, spans, &[], &[], config)
        };
        lines.retain(|l| !l.is_empty() && !l.is_whitespace_only());
        if lines.len() >= 3 {
            dense_cols += 1;
        }
        col_lines.push(lines);
    }
    (col_lines, dense_cols)
}

fn split_span_for_wide_table_cell(
    span: &StyledSpan,
    x_coords: &[f32],
    col_start: usize,
    col_end: usize,
) -> Vec<StyledSpan> {
    let text = span.text.as_str();
    if text.chars().count() <= 1 || crate::layout::numbers::is_atomic_number(span) {
        return vec![span.clone()];
    }
    let crosses_col = (col_start + 1..col_end).any(|c| {
        let x = x_coords[c];
        span.bbox.left.0 < x - 2.0 && span.bbox.right.0 > x + 2.0
    });
    if !crosses_col {
        return vec![span.clone()];
    }
    let ranges = collect_wide_cell_split_ranges(span, x_coords, col_start, col_end);
    let mut out = Vec::with_capacity(ranges.len());
    for (ci_start, ci_end) in ranges {
        if let Some(piece) = span.slice_chars(ci_start, ci_end).and_then(|s| s.trimmed())
            && !is_dot_leader_only(&piece.text)
        {
            out.push(piece);
        }
    }
    out
}

fn collect_wide_cell_split_ranges(
    span: &StyledSpan,
    x_coords: &[f32],
    col_start: usize,
    col_end: usize,
) -> Vec<(usize, usize)> {
    let chars: Vec<(usize, char)> = span.text.char_indices().collect();
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    let mut seg_start: Option<usize> = None;
    let mut i = 0usize;
    while i < chars.len() {
        if let Some(next_i) = scan_dot_leader_end(&chars, i) {
            if let Some(s) = seg_start.take() {
                ranges.push((s, i));
            }
            i = next_i;
            continue;
        }
        if let Some(next_i) = scan_wide_gap_end(span, &chars, i, x_coords, col_start, col_end) {
            if let Some(s) = seg_start.take() {
                ranges.push((s, i));
            }
            i = next_i;
            continue;
        }
        if seg_start.is_none() {
            seg_start = Some(i);
        }
        i += 1;
    }
    if let Some(s) = seg_start {
        ranges.push((s, chars.len()));
    }
    ranges
}

fn scan_dot_leader_end(chars: &[(usize, char)], start: usize) -> Option<usize> {
    if !matches!(chars[start].1, '.' | '·' | '…') {
        return None;
    }
    let mut j = start;
    let mut dot_count = 0usize;
    while j < chars.len()
        && (matches!(chars[j].1, '.' | '·' | '…') || is_pdf_whitespace(chars[j].1))
    {
        if matches!(chars[j].1, '.' | '·' | '…') {
            dot_count += if chars[j].1 == '…' { 3 } else { 1 };
        }
        j += 1;
    }
    (dot_count >= 3).then_some(j)
}

fn scan_wide_gap_end(
    span: &StyledSpan,
    chars: &[(usize, char)],
    start: usize,
    x_coords: &[f32],
    col_start: usize,
    col_end: usize,
) -> Option<usize> {
    if !is_pdf_whitespace(chars[start].1) {
        return None;
    }
    let mut j = start;
    while j < chars.len() && is_pdf_whitespace(chars[j].1) {
        j += 1;
    }
    let gap_left = span.symbol_boundary_x(start).unwrap_or(span.bbox.left.0);
    let gap_right = span.symbol_boundary_x(j).unwrap_or(gap_left);
    let near_boundary = (col_start + 1..col_end)
        .any(|c| gap_left <= x_coords[c] + 2.0 && gap_right >= x_coords[c] - 2.0);
    (j - start >= 2 || near_boundary).then_some(j)
}

fn is_dot_leader_only(text: &str) -> bool {
    let mut dots = 0usize;
    for ch in text.chars() {
        if ch == '.' || ch == '·' || ch == '…' {
            dots += 1;
        } else if !is_pdf_whitespace(ch) {
            return false;
        }
    }
    dots >= 2
}

fn assign_span_to_grid_col(
    span: &StyledSpan,
    x_coords: &[f32],
    col_start: usize,
    col_end: usize,
) -> Option<usize> {
    let trimmed = span.text.trim();
    if trimmed.is_empty() || is_dot_leader_only(trimmed) {
        return None;
    }
    // Keep non-numeric descriptive row labels that start in the leftmost column anchored to col_start.
    if col_start == 0
        && col_end > 1
        && span.bbox.left.0 < x_coords[1] - 2.0
        && !is_numeric_value(trimmed)
        && trimmed.chars().any(char::is_alphabetic)
    {
        return Some(0);
    }
    Some(closest_grid_col_for_x(
        span.bbox.center().0.0,
        x_coords,
        col_start,
        col_end,
    ))
}

fn closest_grid_col_for_x(x: f32, x_coords: &[f32], col_start: usize, col_end: usize) -> usize {
    for c in col_start..col_end {
        if x >= x_coords[c] - 1.0 && x <= x_coords[c + 1] + 1.0 {
            return c;
        }
    }
    if x < x_coords[col_start] {
        col_start
    } else {
        col_end.saturating_sub(1)
    }
}

fn merge_wrapped_label_sub_bands(bands: &mut Vec<CoarseSubBand>) {
    if bands.len() < 2 {
        return;
    }
    let mut merged: Vec<CoarseSubBand> = Vec::with_capacity(bands.len());
    let mut i = 0usize;
    while i < bands.len() {
        if i + 1 < bands.len()
            && bands[i].occupied_cols == 1
            && !bands[i].contents_by_col[0].is_empty()
            && !bands[i].has_numeric
            && bands[i + 1].occupied_cols >= 3
            && bands[i + 1].has_numeric
            && !bands[i + 1].contents_by_col[0].is_empty()
        {
            let gap = (bands[i].bottom_y - bands[i + 1].top_y).max(0.0);
            let max_gap = (bands[i].font_size.max(bands[i + 1].font_size) * 1.4).max(8.0);
            let next_first_char =
                bands[i + 1].contents_by_col[0]
                    .first()
                    .and_then(|item| match item {
                        TableInputItem::TextLine(l) => l.text().trim_start().chars().next(),
                        _ => None,
                    });
            let looks_like_unit_or_cont = matches!(next_first_char, Some('(' | '['))
                || next_first_char.is_some_and(char::is_lowercase);
            if gap <= max_gap && looks_like_unit_or_cont {
                let mut head = std::mem::take(&mut bands[i].contents_by_col[0]);
                head.extend(std::mem::take(&mut bands[i + 1].contents_by_col[0]));
                bands[i + 1].contents_by_col[0] = head;
                bands[i + 1].top_y = bands[i + 1].top_y.max(bands[i].top_y);
                i += 1;
                continue;
            }
        }
        merged.push(std::mem::replace(
            &mut bands[i],
            CoarseSubBand {
                grouped_cols: Vec::new(),
                contents_by_col: Vec::new(),
                top_y: 0.0,
                bottom_y: 0.0,
                baseline: 0.0,
                font_size: 1.0,
                line_count: 0,
                occupied_cols: 0,
                has_numeric: false,
            },
        ));
        i += 1;
    }
    *bands = merged;
}

fn detect_coarse_row_sub_bands(
    table: &Table,
    row_idx: usize,
    orig_buckets: &[Vec<TableInputItem>],
    config: &LayoutConfig,
) -> Option<Vec<CoarseSubBand>> {
    let col_count = table.col_count();
    let mut col_lines: Vec<Vec<TextLine>> = Vec::with_capacity(col_count);
    let mut col_non_text: Vec<Vec<TableInputItem>> = Vec::with_capacity(col_count);
    let mut col_counts: Vec<usize> = Vec::with_capacity(col_count);
    for c in 0..col_count {
        let cid = table.cell_id_at(row_idx, c)?;
        let items = orig_buckets
            .get(cid.index())
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let (lines, non_text) = extract_coarse_cell_lines(table.page, items, config);
        col_counts.push(lines.len());
        col_lines.push(lines);
        col_non_text.push(non_text);
    }
    let dense_cols = col_counts.iter().filter(|&&n| n >= 2).count();
    if dense_cols < 2 {
        return None;
    }
    let bands = cluster_coarse_row_lines(col_lines, col_non_text, col_count);
    coarse_sub_bands_are_records(row_idx, &bands, &col_counts).then_some(bands)
}

fn extract_coarse_cell_lines(
    page: PageIndex,
    items: &[TableInputItem],
    config: &LayoutConfig,
) -> (Vec<TextLine>, Vec<TableInputItem>) {
    let mut spans = Vec::new();
    let mut existing_lines = Vec::new();
    let mut non_text = Vec::new();
    for item in items {
        match item {
            TableInputItem::Span(s) if !s.is_empty() && !s.is_whitespace_only() => {
                spans.push(s.clone());
            }
            TableInputItem::TextLine(l) if !l.is_empty() && !l.is_whitespace_only() => {
                existing_lines.push(l.clone());
            }
            TableInputItem::Image(_) | TableInputItem::LineArt(_) => non_text.push(item.clone()),
            _ => {}
        }
    }
    let mut lines = if spans.is_empty() {
        existing_lines
    } else {
        let mut built = line::process_text_lines(page, spans, &[], &[], config);
        built.extend(existing_lines);
        built
    };
    lines.retain(|l| !l.is_empty() && !l.is_whitespace_only());
    for line in &mut lines {
        if let Some(host) = line
            .spans
            .iter()
            .filter(|s| !s.is_whitespace_only())
            .max_by(|a, b| a.font_size.0.total_cmp(&b.font_size.0))
        {
            line.baseline = host.baseline;
        }
    }
    (lines, non_text)
}

fn cluster_coarse_row_lines(
    col_lines: Vec<Vec<TextLine>>,
    col_non_text: Vec<Vec<TableInputItem>>,
    col_count: usize,
) -> Vec<CoarseSubBand> {
    let mut tagged: Vec<(usize, TextLine)> = col_lines
        .into_iter()
        .enumerate()
        .flat_map(|(c, lines)| lines.into_iter().map(move |l| (c, l)))
        .collect();
    let mut sizes: Vec<f32> = tagged.iter().map(|(_, line)| line.font_size.0).collect();
    sizes.sort_by(f32::total_cmp);
    let body_size = sizes.get(sizes.len() / 2).copied().unwrap_or(1.0);
    tagged.sort_by(|a, b| {
        let a_script = a.1.font_size.0 < body_size * 0.82;
        let b_script = b.1.font_size.0 < body_size * 0.82;
        a_script.cmp(&b_script).then_with(|| {
            b.1.baseline
                .0
                .total_cmp(&a.1.baseline.0)
                .then_with(|| a.0.cmp(&b.0))
        })
    });
    let mut bands: Vec<CoarseSubBand> = Vec::new();
    for (col, text_line) in tagged {
        let target = bands.iter().position(|band| {
            let min_fs = band.font_size.min(text_line.font_size.0).max(4.0);
            let max_fs = band.font_size.max(text_line.font_size.0).max(4.0);
            let dy = (band.baseline - text_line.baseline.0).abs();
            let tol = (min_fs * 0.45).min(3.5);
            if dy <= tol {
                return true;
            }
            let is_script = text_line.font_size.0 <= band.font_size * 0.78
                || band.font_size <= text_line.font_size.0 * 0.78;
            is_script && dy <= max_fs * 0.72 && text_line.text().trim().chars().count() <= 6
        });
        let idx = match target {
            Some(i) => i,
            None => {
                bands.push(CoarseSubBand {
                    grouped_cols: Vec::new(),
                    contents_by_col: vec![Vec::new(); col_count],
                    top_y: text_line.bbox.top.0,
                    bottom_y: text_line.bbox.bottom.0,
                    baseline: text_line.baseline.0,
                    font_size: text_line.font_size.0.max(1.0),
                    line_count: 0,
                    occupied_cols: 0,
                    has_numeric: false,
                });
                bands.len() - 1
            }
        };
        push_line_to_coarse_band(&mut bands[idx], col, text_line);
    }
    attach_non_text_to_coarse_bands(&mut bands, col_non_text);
    bands.sort_by(|a, b| b.baseline.total_cmp(&a.baseline));
    merge_coarse_script_sub_bands(&mut bands);
    merge_indented_continuation_sub_bands(&mut bands);
    attach_centered_record_labels(&mut bands);
    bands
}

fn attach_centered_record_labels(bands: &mut Vec<CoarseSubBand>) {
    if bands.len() != 3
        || !bands[0].has_numeric
        || !bands[2].has_numeric
        || bands[0].occupied_cols < 2
        || bands[2].occupied_cols < 2
        || bands[1].occupied_cols != 1
        || bands[1].contents_by_col[0].is_empty()
        || !bands[0].contents_by_col[0].is_empty()
        || !bands[2].contents_by_col[0].is_empty()
        || pair_looks_like_wrapped_prose(&bands[0], &bands[2])
    {
        return;
    }
    let label = bands.remove(1);
    absorb_coarse_script_band(&mut bands[0], label);
    bands[0].grouped_cols.push((0, 2));
}

fn merge_indented_continuation_sub_bands(bands: &mut Vec<CoarseSubBand>) {
    if bands.len() < 2 {
        return;
    }
    let mut i = 1usize;
    while i < bands.len() {
        if is_indented_col_continuation(&bands[i - 1], &bands[i]) {
            let cont = bands.remove(i);
            absorb_coarse_script_band(&mut bands[i - 1], cont);
            continue;
        }
        i += 1;
    }
}

fn is_indented_col_continuation(prev: &CoarseSubBand, curr: &CoarseSubBand) -> bool {
    if curr.occupied_cols != 1
        || !curr.contents_by_col[0].is_empty()
        || prev.contents_by_col[0].is_empty()
    {
        return false;
    }
    let Some(col_idx) = curr.contents_by_col.iter().position(|c| !c.is_empty()) else {
        return false;
    };
    if prev.contents_by_col[col_idx].is_empty() {
        return false;
    }
    let gap = (prev.bottom_y - curr.top_y).max(0.0);
    let max_gap = prev.font_size.max(curr.font_size).max(6.0) * 1.15;
    if gap > max_gap {
        return false;
    }
    let txt = collect_bucket_plain_text(&curr.contents_by_col[col_idx]);
    let trimmed = txt.trim();
    if trimmed.is_empty() || is_numeric_value(trimmed) {
        return false;
    }
    let prev_txt = collect_bucket_plain_text(&prev.contents_by_col[col_idx]);
    let prev_trim = prev_txt.trim_end();
    let has_cjk = trimmed
        .chars()
        .chain(prev_trim.chars())
        .any(|c| (0x4E00..=0x9FFF).contains(&(c as u32)));
    trimmed.chars().next().is_some_and(char::is_lowercase)
        || prev_trim.ends_with(['-', ',', '('])
        || (!has_cjk && !curr.has_numeric && prev_trim.split_whitespace().count() >= 4)
}

fn merge_coarse_script_sub_bands(bands: &mut Vec<CoarseSubBand>) {
    if bands.len() < 2 {
        return;
    }
    let mut i = 0usize;
    while i < bands.len() {
        let down = i + 1 < bands.len() && is_coarse_script_band_for(&bands[i], &bands[i + 1], true);
        if down {
            let script = bands.remove(i);
            absorb_coarse_script_band(&mut bands[i], script);
            continue;
        }
        let up = i > 0 && is_coarse_script_band_for(&bands[i], &bands[i - 1], false);
        if up {
            let script = bands.remove(i);
            absorb_coarse_script_band(&mut bands[i - 1], script);
            continue;
        }
        i += 1;
    }
}

fn is_coarse_script_band_for(cand: &CoarseSubBand, host: &CoarseSubBand, is_above: bool) -> bool {
    if cand.occupied_cols == 0 || host.occupied_cols == 0 {
        return false;
    }
    if cand.font_size > host.font_size * 0.82 {
        return false;
    }
    let dy = if is_above {
        cand.baseline - host.baseline
    } else {
        host.baseline - cand.baseline
    };
    let max_dy = if is_above {
        host.font_size * 0.92
    } else {
        host.font_size * 0.68
    };
    if dy <= 0.0 || dy > max_dy {
        return false;
    }
    cand.contents_by_col.iter().enumerate().all(|(c, items)| {
        if items.is_empty() {
            return true;
        }
        let txt = collect_bucket_plain_text(items);
        let non_ws = txt.chars().filter(|&ch| !is_pdf_whitespace(ch)).count();
        non_ws <= 6 && !host.contents_by_col[c].is_empty()
    })
}

fn absorb_coarse_script_band(host: &mut CoarseSubBand, script: CoarseSubBand) {
    host.top_y = host.top_y.max(script.top_y);
    host.bottom_y = host.bottom_y.min(script.bottom_y);
    host.has_numeric |= script.has_numeric;
    for (c, items) in script.contents_by_col.into_iter().enumerate() {
        if items.is_empty() {
            continue;
        }
        if host.contents_by_col[c].is_empty() {
            host.occupied_cols += 1;
        }
        host.contents_by_col[c].extend(items);
    }
}

fn push_line_to_coarse_band(band: &mut CoarseSubBand, col: usize, text_line: TextLine) {
    let was_empty = band.contents_by_col[col].is_empty();
    let trimmed = text_line.text();
    let t = trimmed.trim();
    if is_numeric_value(t)
        || cluster::looks_numeric_or_quantity_cell(t)
        || (t.split_whitespace().count() <= 3
            && !t.ends_with(',')
            && !t
                .split_whitespace()
                .any(|w| w.trim_matches(|c: char| !c.is_alphabetic()).chars().count() >= 4)
            && text_line
                .spans
                .iter()
                .any(|s| !s.is_whitespace_only() && is_numeric_value(s.text.trim())))
    {
        band.has_numeric = true;
    }
    let n = band.line_count as f32;
    band.baseline = (band.baseline * n + text_line.baseline.0) / (n + 1.0);
    band.font_size = (band.font_size * n + text_line.font_size.0.max(1.0)) / (n + 1.0);
    band.top_y = band.top_y.max(text_line.bbox.top.0);
    band.bottom_y = band.bottom_y.min(text_line.bbox.bottom.0);
    band.line_count += 1;
    if was_empty {
        band.occupied_cols += 1;
    }
    band.contents_by_col[col].push(TableInputItem::TextLine(text_line));
}

fn attach_non_text_to_coarse_bands(
    bands: &mut [CoarseSubBand],
    col_non_text: Vec<Vec<TableInputItem>>,
) {
    if bands.is_empty() {
        return;
    }
    for (col, items) in col_non_text.into_iter().enumerate() {
        for item in items {
            let cy = item.bbox().center().1.0;
            if let Some((idx, _)) = bands.iter().enumerate().min_by(|(_, a), (_, b)| {
                (a.baseline - cy).abs().total_cmp(&(b.baseline - cy).abs())
            }) {
                bands[idx].contents_by_col[col].push(item);
            }
        }
    }
}

fn coarse_sub_bands_are_records(
    row_idx: usize,
    bands: &[CoarseSubBand],
    col_counts: &[usize],
) -> bool {
    if bands.len() == 2 {
        return two_sub_bands_are_distinct_records(row_idx, bands);
    }
    if bands.len() < 3
        || is_centered_sandwich_sub_bands(bands)
        || sub_bands_look_like_multiline_wrap(bands)
    {
        return false;
    }
    let multi_col = bands.iter().filter(|b| b.occupied_cols >= 2).count();
    if multi_col < 3 || multi_col * 10 < bands.len() * 6 {
        return false;
    }
    let numeric_multi = bands
        .iter()
        .filter(|b| b.occupied_cols >= 2 && b.has_numeric)
        .count();
    if numeric_multi * 2 >= multi_col {
        return true;
    }
    if bands
        .windows(2)
        .all(|w| w[0].baseline - w[1].baseline <= w[0].font_size.max(w[1].font_size) * 1.6)
        && !bands_look_like_compact_short_records(row_idx, bands)
        && !bands_look_like_key_value_records(row_idx, bands)
    {
        return false;
    }
    let non_empty_cols = col_counts.iter().filter(|&&n| n > 0).count();
    let aligned_cols = col_counts
        .iter()
        .filter(|&&n| n * 10 >= bands.len() * 7)
        .count();
    row_idx > 0
        && bands.len() >= 3
        && non_empty_cols >= 2
        && aligned_cols * 10 >= non_empty_cols * 7
        && !bands_look_like_hyphenated_header(bands)
        && !bands_look_like_wrapped_prose(bands)
}

fn is_centered_sandwich_sub_bands(bands: &[CoarseSubBand]) -> bool {
    if bands.len() != 3 {
        return false;
    }
    let col_count = bands[0].contents_by_col.len();
    let mid_disjoint = (0..col_count).all(|c| {
        bands[1].contents_by_col[c].is_empty()
            || (bands[0].contents_by_col[c].is_empty() && bands[2].contents_by_col[c].is_empty())
    });
    let top_bot_shared = (0..col_count).any(|c| {
        !bands[0].contents_by_col[c].is_empty() && !bands[2].contents_by_col[c].is_empty()
    });
    mid_disjoint && top_bot_shared
}

fn sub_bands_look_like_multiline_wrap(bands: &[CoarseSubBand]) -> bool {
    let cont_rows = bands
        .iter()
        .skip(1)
        .filter(|b| {
            !b.has_numeric
                && b.contents_by_col.first().is_some_and(Vec::is_empty)
                && b.contents_by_col.iter().skip(1).any(|bucket| {
                    let txt = collect_bucket_plain_text(bucket);
                    txt.trim()
                        .chars()
                        .next()
                        .is_some_and(|c| c.is_ascii_lowercase() || matches!(c, '•' | '·'))
                })
        })
        .count();
    cont_rows >= 2 && cont_rows * 2 >= bands.len().saturating_sub(1)
}

fn bands_look_like_key_value_records(row_idx: usize, bands: &[CoarseSubBand]) -> bool {
    if row_idx == 0 || bands.len() < 3 {
        return false;
    }
    let mut keyed = 0usize;
    for band in bands {
        if band.occupied_cols < 2 || band.contents_by_col[0].is_empty() {
            continue;
        }
        let key_txt = collect_bucket_plain_text(&band.contents_by_col[0]);
        let key = key_txt.trim();
        let has_long_prose_val = band.contents_by_col.iter().skip(1).any(|bucket| {
            let v = collect_bucket_plain_text(bucket);
            let vt = v.trim();
            vt.contains('。') || vt.chars().count() > 55
        });
        if has_long_prose_val {
            return false;
        }
        let prose_words = key
            .split_whitespace()
            .filter(|w| w.chars().count() >= 2 && w.chars().all(char::is_alphabetic))
            .count();
        let key_ok = !key.is_empty()
            && key.chars().count() <= 28
            && !key.ends_with(['.', ',', ';', '-'])
            && (key.split_whitespace().count() <= 5 || prose_words <= 2);
        if key_ok {
            keyed += 1;
        }
    }
    keyed >= 3 && keyed * 10 >= bands.len() * 8
}

fn two_sub_bands_are_distinct_records(row_idx: usize, bands: &[CoarseSubBand]) -> bool {
    if row_idx == 0 || bands.len() != 2 {
        return false;
    }
    if bands[0].occupied_cols < 2 || bands[1].occupied_cols < 2 {
        return false;
    }
    if !bands[0].has_numeric || !bands[1].has_numeric {
        return false;
    }
    !bands_look_like_hyphenated_header(bands) && !bands_look_like_wrapped_prose(bands)
}

fn bands_look_like_compact_short_records(row_idx: usize, bands: &[CoarseSubBand]) -> bool {
    if row_idx == 0 || bands.len() < 3 {
        return false;
    }
    let mut cell_count = 0usize;
    let mut short_cells = 0usize;
    for band in bands {
        for col_items in &band.contents_by_col {
            if col_items.is_empty() {
                continue;
            }
            let text = collect_bucket_plain_text(col_items);
            let trimmed = text.trim();
            if trimmed.is_empty() {
                continue;
            }
            cell_count += 1;
            if trimmed.chars().count() <= 32 && !trimmed.ends_with(['.', ';', ',']) {
                short_cells += 1;
            }
        }
    }
    cell_count >= 6 && short_cells * 10 >= cell_count * 8
}

fn bands_look_like_wrapped_prose(bands: &[CoarseSubBand]) -> bool {
    bands
        .windows(2)
        .any(|pair| pair_looks_like_wrapped_prose(&pair[0], &pair[1]))
}

fn pair_looks_like_wrapped_prose(upper_band: &CoarseSubBand, lower_band: &CoarseSubBand) -> bool {
    let mut continuations = 0usize;
    let mut shared_cols = 0usize;
    for (upper, lower) in upper_band
        .contents_by_col
        .iter()
        .zip(&lower_band.contents_by_col)
    {
        if upper.is_empty() || lower.is_empty() {
            continue;
        }
        let u_txt = collect_bucket_plain_text(upper);
        let l_txt = collect_bucket_plain_text(lower);
        let ut = u_txt.trim();
        let lt = l_txt.trim();
        if ut.is_empty() || lt.is_empty() {
            continue;
        }
        shared_cols += 1;
        let starts_lower = lt.chars().next().is_some_and(char::is_lowercase);
        let ends_cont = ut.ends_with(['-', ','])
            || ut.split_whitespace().last().is_some_and(|w| {
                matches!(
                    w,
                    "the" | "of" | "and" | "in" | "to" | "for" | "with" | "a" | "an" | "or"
                )
            });
        let multi_word_wrap = ut.split_whitespace().count() >= 4
            && !ut.ends_with(['.', '。', '!', '?', ':'])
            && !is_numeric_value(ut)
            && !is_numeric_value(lt);
        if ends_cont || (starts_lower && ut.split_whitespace().count() >= 4) || multi_word_wrap {
            continuations += 1;
        }
    }
    shared_cols > 0 && continuations >= 1 && continuations * 2 >= shared_cols
}

fn collect_bucket_plain_text(items: &[TableInputItem]) -> String {
    let mut out = String::new();
    for item in items {
        let s = match item {
            TableInputItem::TextLine(l) => l.text(),
            TableInputItem::Span(s) => s.text.clone(),
            _ => continue,
        };
        let t = s.trim();
        if !t.is_empty() {
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(t);
        }
    }
    out
}

fn bands_look_like_hyphenated_header(bands: &[CoarseSubBand]) -> bool {
    let hyphen_lines: usize = bands
        .iter()
        .flat_map(|b| b.contents_by_col.iter().flatten())
        .filter(|item| match item {
            TableInputItem::TextLine(l) => {
                let text = l.text();
                let mut chars = text.trim_end().chars().rev();
                chars.next() == Some('-') && chars.next().is_some_and(char::is_alphabetic)
            }
            _ => false,
        })
        .count();
    hyphen_lines >= 2
}

fn rebuild_table_with_split_groups(
    original: &Table,
    orig_buckets: &[Vec<TableInputItem>],
    groups: Vec<RowGroupSplit>,
) -> Option<(Table, Vec<Vec<TableInputItem>>)> {
    let col_count = original.col_count();
    let total_rows: usize = groups
        .iter()
        .map(|g| g.bands.as_ref().map_or(g.orig_end - g.orig_start, Vec::len))
        .sum();
    let (y_coords, y_widths) = build_split_group_y_coords(original, &groups)?;
    let mut cells: Vec<TableCell> = Vec::with_capacity(total_rows * col_count);
    let mut buckets: Vec<Vec<TableInputItem>> = Vec::with_capacity(total_rows * col_count);
    let mut grid: Vec<Vec<Option<CellId>>> = vec![vec![None; col_count]; total_rows];

    let mut new_r = 0usize;
    for group in groups {
        match group.bands {
            None => {
                for orig_r in group.orig_start..group.orig_end {
                    copy_unsplit_coarse_row(
                        original,
                        orig_buckets,
                        orig_r,
                        new_r,
                        &y_coords,
                        &y_widths,
                        &mut cells,
                        &mut buckets,
                        &mut grid,
                    );
                    new_r += 1;
                }
            }
            Some(bands) => {
                let count = bands.len();
                emit_split_coarse_row(
                    original,
                    new_r,
                    bands,
                    &y_coords,
                    &y_widths,
                    &mut cells,
                    &mut buckets,
                    &mut grid,
                );
                new_r += count;
            }
        }
    }
    let rows = build_rows_from_grid(original, &y_coords, &y_widths, &grid)?;
    let rebuilt = clone_table_shell_with_rows(original, y_coords, y_widths, rows, cells);
    Some((rebuilt, buckets))
}

fn clone_table_shell_with_rows(
    original: &Table,
    y_coords: Vec<f32>,
    y_widths: Vec<f32>,
    rows: Vec<TableRow>,
    cells: Vec<TableCell>,
) -> Table {
    Table {
        id: original.id,
        page: original.page,
        end_page: original.end_page,
        bbox: original.bbox,
        col_count: original.col_count(),
        x_coords: original.x_coords.clone(),
        x_widths: original.x_widths.clone(),
        y_coords,
        y_widths,
        page_segments: Vec::new(),
        rows,
        cells,
        is_borderless: original.is_borderless,
        is_text_block: false,
        level: original.level,
        previous_table_id: original.previous_table_id,
        next_table_id: original.next_table_id,
    }
}

fn build_split_group_y_coords(
    original: &Table,
    groups: &[RowGroupSplit],
) -> Option<(Vec<f32>, Vec<f32>)> {
    if original.y_coords.len() != original.row_count() + 1 {
        return None;
    }
    let mut ys = vec![original.y_coords[0]];
    let mut yw = vec![original.y_widths[0]];
    for group in groups {
        match &group.bands {
            None => {
                for r in group.orig_start..group.orig_end {
                    ys.push(original.y_coords[r + 1]);
                    yw.push(original.y_widths[r + 1]);
                }
            }
            Some(bands) => {
                let upper = original.y_coords[group.orig_start];
                let lower = original.y_coords[group.orig_end];
                let mut prev = upper;
                for i in 0..bands.len().saturating_sub(1) {
                    let raw_mid = 0.5 * (bands[i].bottom_y + bands[i + 1].top_y);
                    let base_mid = 0.5 * (bands[i].baseline + bands[i + 1].baseline);
                    let candidate = if raw_mid < prev - 0.05 && raw_mid > lower + 0.05 {
                        raw_mid
                    } else {
                        base_mid
                    };
                    let clamped = candidate.clamp(lower + 0.05, (prev - 0.05).max(lower + 0.05));
                    ys.push(clamped);
                    yw.push(0.0);
                    prev = clamped;
                }
                ys.push(lower);
                yw.push(original.y_widths[group.orig_end]);
            }
        }
    }
    Some((ys, yw))
}

#[allow(clippy::too_many_arguments)]
fn copy_unsplit_coarse_row(
    original: &Table,
    orig_buckets: &[Vec<TableInputItem>],
    orig_r: usize,
    new_r: usize,
    y_coords: &[f32],
    y_widths: &[f32],
    cells: &mut Vec<TableCell>,
    buckets: &mut Vec<Vec<TableInputItem>>,
    grid: &mut [Vec<Option<CellId>>],
) {
    let row = &original.rows[orig_r];
    for c in 0..original.col_count() {
        let old_cid = row.cell_ids[c];
        let old_cell = &original.cells[old_cid.index()];
        if old_cell.row != orig_r || old_cell.col != c {
            continue;
        }
        let cid = CellId::new(cells.len());
        let top = y_coords[new_r] + 0.5 * y_widths[new_r];
        let bottom =
            y_coords[new_r + old_cell.row_span] - 0.5 * y_widths[new_r + old_cell.row_span];
        let bbox = BBox::new(
            original.col_left(c),
            bottom,
            original.col_right(c + old_cell.col_span - 1),
            top,
        );
        let mut cell = TableCell::new(
            original.page,
            new_r,
            c,
            old_cell.row_span,
            old_cell.col_span,
            bbox,
        );
        cell.kind = old_cell.kind;
        cells.push(cell);
        buckets.push(
            orig_buckets
                .get(old_cid.index())
                .cloned()
                .unwrap_or_default(),
        );
        for grid_row in grid.iter_mut().skip(new_r).take(old_cell.row_span) {
            for slot in grid_row.iter_mut().skip(c).take(old_cell.col_span) {
                *slot = Some(cid);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_split_coarse_row(
    original: &Table,
    start_row: usize,
    bands: Vec<CoarseSubBand>,
    y_coords: &[f32],
    y_widths: &[f32],
    cells: &mut Vec<TableCell>,
    buckets: &mut Vec<Vec<TableInputItem>>,
    grid: &mut [Vec<Option<CellId>>],
) {
    for (offset, band) in bands.into_iter().enumerate() {
        let r = start_row + offset;
        let top = y_coords[r] + 0.5 * y_widths[r];
        let bottom = y_coords[r + 1] - 0.5 * y_widths[r + 1];
        for (c, col_items) in band.contents_by_col.into_iter().enumerate() {
            if grid[r][c].is_some() {
                continue;
            }
            let row_span = band
                .grouped_cols
                .iter()
                .find(|&&(col, _)| col == c)
                .map_or(1, |&(_, count)| count);
            let cid = CellId::new(cells.len());
            let bottom = if row_span == 1 {
                bottom
            } else {
                y_coords[r + row_span]
            };
            let bbox = BBox::new(original.col_left(c), bottom, original.col_right(c), top);
            cells.push(TableCell::new(original.page, r, c, row_span, 1, bbox));
            buckets.push(col_items);
            for row in grid.iter_mut().skip(r).take(row_span) {
                row[c] = Some(cid);
            }
        }
    }
}
