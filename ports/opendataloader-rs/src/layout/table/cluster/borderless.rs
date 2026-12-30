// SPDX-License-Identifier: MPL-2.0
// Derived in part from veraPDF-wcag-algs (https://github.com/veraPDF/veraPDF-wcag-algs),
// licensed under MPL-2.0 (see LICENSE-MPL-2.0).

use super::*;

pub(super) fn segment_borderless_blocks(bands: &[RowBand]) -> Vec<Vec<RowBand>> {
    let mut blocks: Vec<Vec<RowBand>> = Vec::new();
    let mut current: Vec<RowBand> = Vec::new();
    let mut pending: Vec<RowBand> = Vec::new();
    let mut typical_gap: Option<f32> = None;

    for band in bands {
        if is_tabular_row_band(band) {
            handle_tabular_band(
                band,
                &mut current,
                &mut pending,
                &mut typical_gap,
                &mut blocks,
            );
        } else if !current.is_empty() && band.runs.len() == 1 {
            handle_single_run_band(
                band,
                &mut current,
                &mut pending,
                &mut typical_gap,
                &mut blocks,
            );
        } else {
            finalize_trailing_pending(&mut current, &mut pending);
            flush_borderless_block(&mut current, &mut blocks);
            typical_gap = None;
        }
    }
    finalize_trailing_pending(&mut current, &mut pending);
    flush_borderless_block(&mut current, &mut blocks);
    blocks
}

pub(super) fn handle_tabular_band(
    band: &RowBand,
    current: &mut Vec<RowBand>,
    pending: &mut Vec<RowBand>,
    typical_gap: &mut Option<f32>,
    blocks: &mut Vec<Vec<RowBand>>,
) {
    if let Some(prev) = current.last() {
        let ref_band = pending.last().unwrap_or(prev);
        let step_gap = (ref_band.baseline - band.baseline).max(0.0);
        let max_gap = (band.font_size * MAX_BORDERLESS_ROW_GAP_RATIO).max(34.0);
        let gap_jump = typical_gap.is_some_and(|g| step_gap > (g * 2.2).max(24.0));
        let size_jump = (prev.font_size - band.font_size).abs() > prev.font_size * 0.4;
        let all_indented =
            !pending.is_empty() && pending.iter().all(|p| is_indented_subline(current, p));
        let anchor_ok =
            pending.is_empty() || bands_share_column_anchor(current, band, all_indented);
        let new_schema = current.len() >= 3
            && pending.is_empty()
            && typical_gap.is_some_and(|g| step_gap > g * 1.5)
            && band.runs.len() >= 3
            && band.runs.iter().all(|r| {
                r.text.chars().any(char::is_alphabetic)
                    && !crate::layout::numbers::is_formatted_number(r.text.trim())
            })
            && current
                .iter()
                .filter(|b| {
                    b.runs
                        .iter()
                        .filter(|r| crate::layout::numbers::is_formatted_number(r.text.trim()))
                        .count()
                        >= 2
                })
                .count()
                >= 2;
        if step_gap > max_gap
            || (current.len() >= 2 && (gap_jump || size_jump))
            || !anchor_ok
            || new_schema
        {
            finalize_trailing_pending(current, pending);
            flush_borderless_block(current, blocks);
            *typical_gap = None;
        } else {
            absorb_pending_into_block(current, pending);
            *typical_gap = Some(typical_gap.map_or(step_gap, |g| 0.5 * (g + step_gap)));
        }
    }
    current.push(band.clone());
}

pub(super) fn handle_single_run_band(
    band: &RowBand,
    current: &mut Vec<RowBand>,
    pending: &mut Vec<RowBand>,
    typical_gap: &mut Option<f32>,
    blocks: &mut Vec<Vec<RowBand>>,
) {
    if pending.is_empty() && can_attach_wrapped_line(current.last().unwrap(), band, *typical_gap) {
        attach_band_to_prev(current.last_mut().unwrap(), band);
        return;
    }
    let ref_band = pending.last().unwrap_or_else(|| current.last().unwrap());
    if pending.len() < 2 && can_buffer_pending_line(current, ref_band, band) {
        pending.push(band.clone());
    } else {
        finalize_trailing_pending(current, pending);
        flush_borderless_block(current, blocks);
        *typical_gap = None;
    }
}

pub(super) fn attach_band_to_prev(prev: &mut RowBand, band: &RowBand) {
    prev.bottom_y = prev.bottom_y.min(band.bottom_y);
    prev.runs.extend(band.runs.iter().cloned());
    prev.raw_tokens.extend(band.raw_tokens.iter().cloned());
}

pub(super) fn can_buffer_pending_line(
    current: &[RowBand],
    ref_band: &RowBand,
    band: &RowBand,
) -> bool {
    let gap = (ref_band.baseline - band.baseline).max(0.0);
    let max_gap = (band.font_size * 2.5).max(20.0);
    if gap > max_gap {
        return false;
    }
    let prev_fs = current.last().map_or(band.font_size, |b| b.font_size);
    if (prev_fs - band.font_size).abs() > prev_fs * 0.4 {
        return false;
    }
    let (block_left, block_right) = bands_x_bounds(current);
    let block_w = (block_right - block_left).max(1.0);
    let run = &band.runs[0];
    run.bbox.left.0 >= block_left - 16.0
        && run.bbox.right.0 <= block_right + 16.0
        && run.bbox.width().0 <= block_w * 0.72
}

pub(super) fn bands_x_bounds(bands: &[RowBand]) -> (f32, f32) {
    let left = bands
        .iter()
        .flat_map(|b| b.runs.iter().map(|r| r.bbox.left.0))
        .fold(f32::INFINITY, f32::min);
    let right = bands
        .iter()
        .flat_map(|b| b.runs.iter().map(|r| r.bbox.right.0))
        .fold(f32::NEG_INFINITY, f32::max);
    (left, right)
}

pub(super) fn bands_share_column_anchor(
    current: &[RowBand],
    candidate: &RowBand,
    all_indented: bool,
) -> bool {
    let mut matches = 0usize;
    for run in &candidate.runs {
        let aligned = current.iter().any(|b| {
            b.runs.iter().any(|other| {
                (run.bbox.left.0 - other.bbox.left.0).abs() <= 10.0
                    || (run.bbox.right.0 - other.bbox.right.0).abs() <= 10.0
            })
        });
        if aligned {
            matches += 1;
        }
    }
    let required = if all_indented {
        1
    } else {
        2.min(candidate.runs.len())
    };
    matches >= required
}

pub(super) fn is_indented_subline(current: &[RowBand], band: &RowBand) -> bool {
    let Some(run) = band.runs.first() else {
        return false;
    };
    let (block_left, _) = bands_x_bounds(current);
    if run.bbox.left.0 <= block_left + 12.0 {
        return false;
    }
    current.iter().rev().take(3).any(|prev| {
        prev.runs
            .iter()
            .skip(1)
            .any(|r| (run.bbox.left.0 - r.bbox.left.0).abs() <= (band.font_size * 1.1).max(8.0))
    })
}

pub(super) fn absorb_pending_into_block(current: &mut Vec<RowBand>, pending: &mut Vec<RowBand>) {
    for p_band in pending.drain(..) {
        if is_indented_subline(current, &p_band)
            && let Some(last) = current.last_mut()
        {
            attach_band_to_prev(last, &p_band);
        } else {
            current.push(p_band);
        }
    }
}

pub(super) fn finalize_trailing_pending(current: &mut [RowBand], pending: &mut Vec<RowBand>) {
    if pending.len() == 1
        && is_indented_subline(current, &pending[0])
        && let Some(last) = current.last_mut()
    {
        attach_band_to_prev(last, &pending[0]);
    }
    pending.clear();
}

pub(super) fn is_tabular_row_band(band: &RowBand) -> bool {
    if band.runs.len() < 2 {
        return false;
    }
    let min_gap = (band.font_size * 1.15).max(9.0);
    band.runs
        .windows(2)
        .any(|w| w[1].bbox.left.0 - w[0].bbox.right.0 >= min_gap)
}

pub(super) fn can_attach_wrapped_line(
    prev: &RowBand,
    band: &RowBand,
    typical_gap: Option<f32>,
) -> bool {
    let gap = (prev.baseline - band.baseline).max(0.0);
    if gap > band.font_size * 1.45 {
        return false;
    }
    if typical_gap.is_some_and(|g| gap >= g * 0.85) {
        return false;
    }
    let run = &band.runs[0];
    prev.runs.iter().skip(1).any(|r| {
        (run.bbox.left.0 - r.bbox.left.0).abs() <= band.font_size * 0.8
            && run.bbox.right.0 <= r.bbox.right.0 + band.font_size * 2.0
    })
}

pub(super) fn flush_borderless_block(current: &mut Vec<RowBand>, blocks: &mut Vec<Vec<RowBand>>) {
    if current.len() >= 2 {
        blocks.push(std::mem::take(current));
    } else {
        current.clear();
    }
}

pub(super) fn build_borderless_table_from_block(
    page: PageIndex,
    page_width: f32,
    block: &[RowBand],
    page_spans: &[StyledSpan],
    rects: &[FilledRect],
    precision: BorderlessPrecision,
) -> Option<Table> {
    let block = if block.first().is_some_and(is_numbered_table_intro) {
        &block[1..]
    } else {
        block
    };
    if block.len() < 2 {
        return None;
    }
    let refined_block = resegment_block_by_aligned_gutters(block);
    let active_block = refined_block.as_deref().unwrap_or(block);
    // Infer columns from quantitative records, not from left-aligned schema
    // labels above right-aligned values. A wrapped schema can occupy more
    // than one baseline and must not invent extra columns.
    let first_record = active_block
        .iter()
        .position(|b| {
            b.runs
                .iter()
                .filter(|r| {
                    crate::layout::numbers::is_formatted_number(
                        r.text.trim_start_matches(['*', '–']),
                    )
                })
                .count()
                >= 2
        })
        .filter(|&i| (2..=4).contains(&i))
        .unwrap_or(usize::from(active_block.len() >= 3));
    let legacy_header = usize::from(active_block.len() >= 3);
    build_borderless_with_schema(
        page,
        page_width,
        active_block,
        page_spans,
        rects,
        precision,
        legacy_header,
    )
    .or_else(|| {
        if first_record != legacy_header {
            build_borderless_with_schema(
                page,
                page_width,
                active_block,
                page_spans,
                rects,
                precision,
                first_record,
            )
        } else {
            None
        }
    })
}

pub(super) fn is_numbered_table_intro(band: &RowBand) -> bool {
    if band.runs.len() > 2 {
        return false;
    }
    let text = band.text();
    let Some((marker, rest)) = text
        .trim_start()
        .strip_prefix('(')
        .and_then(|line| line.split_once(')'))
    else {
        return false;
    };
    let marker = marker.trim();
    !marker.is_empty()
        && marker.len() <= 3
        && marker.bytes().all(|byte| byte.is_ascii_digit())
        && rest.trim_end().ends_with(':')
        && rest.split_whitespace().take(6).count() == 6
}

pub(super) fn build_borderless_with_schema(
    page: PageIndex,
    page_width: f32,
    active_block: &[RowBand],
    page_spans: &[StyledSpan],
    rects: &[FilledRect],
    precision: BorderlessPrecision,
    header_end: usize,
) -> Option<Table> {
    let (header_slice, body_slice) = active_block.split_at(header_end);
    let mut cols = extract_column_intervals(body_slice, active_block);
    if cols.len() >= 2 {
        refine_cols_with_header_runs(&mut cols, header_slice, &[]);
        insert_missing_header_cols(&mut cols, header_slice, &[]);
    }
    let wrapped_header = merge_wrapped_borderless_header(active_block, &cols);
    let collapsed_wrapped_header = wrapped_header.is_some();
    let active_block = wrapped_header.as_deref().unwrap_or(active_block);
    let offset_records = merge_offset_record_bands(active_block, &cols);
    let mut body_merged = offset_records.unwrap_or_else(|| active_block.to_vec());
    let pre_header_rows = usize::from(first_band_looks_like_header(&body_merged));
    multirow::merge_centered_body_sandwich_records(&mut body_merged, pre_header_rows, &cols);
    let active_block = body_merged.as_slice();
    if !passes_table_guardrails(active_block, &cols, page_width, false) {
        return None;
    }
    if looks_like_toc_block(active_block, &cols) && !has_label_value_records(active_block, &cols) {
        return None;
    }
    let block_bbox = bands_bounding_box(active_block)?;
    if looks_like_chart_candidate(block_bbox, active_block, &cols, page_spans, rects)
        || looks_like_math_formula_fragment(block_bbox, active_block, page_spans)
    {
        return None;
    }
    if precision == BorderlessPrecision::HighPrecision
        && !has_strong_borderless_table_evidence(active_block, &cols, block_bbox, page_width, rects)
    {
        return None;
    }
    let header_rows =
        if !collapsed_wrapped_header && is_borderless_multilevel_header(active_block, &cols) {
            2
        } else {
            usize::from(first_band_looks_like_header(active_block))
        };
    build_table_from_bands(page, active_block, &cols, None, header_rows, &[], &[], true)
}

pub(super) fn is_borderless_multilevel_header(
    active_block: &[RowBand],
    cols: &[ColInterval],
) -> bool {
    if active_block.len() < 4 {
        return false;
    }
    let second = &active_block[1];
    let has_decimal_or_pct = second.runs.iter().any(|r| {
        let t = r.text.trim();
        looks_numeric_or_quantity_cell(t) && (t.contains('.') || t.contains('%'))
    });
    let non_numeric_runs = second
        .runs
        .iter()
        .filter(|r| !looks_numeric_cell(r.text.trim()))
        .count();
    if has_decimal_or_pct || non_numeric_runs * 2 < second.runs.len().max(1) {
        return false;
    }
    active_block[0]
        .runs
        .iter()
        .all(|r| !looks_numeric_or_quantity_cell(r.text.trim()))
        && multirow::header_has_multilevel_parent_span(&active_block[..2], cols)
        && active_block[2]
            .runs
            .iter()
            .filter(|r| looks_numeric_or_quantity_cell(r.text.trim()))
            .count()
            >= 2
}

pub(super) fn merge_offset_record_bands(
    bands: &[RowBand],
    cols: &[ColInterval],
) -> Option<Vec<RowBand>> {
    if cols.len() < 3 {
        return None;
    }
    let mut out = Vec::with_capacity(bands.len());
    let mut merged = false;
    let mut i = 0;
    while i < bands.len() {
        let label = &bands[i];
        if i + 1 < bands.len()
            && label
                .runs
                .iter()
                .all(|r| r.bbox.center().0.0 <= cols[0].right + 2.0)
            && label
                .runs
                .iter()
                .any(|r| r.text.chars().any(char::is_alphabetic))
        {
            let values = &bands[i + 1];
            let close = label.baseline - values.baseline < label.font_size * 0.85;
            let numeric = values
                .runs
                .iter()
                .filter(|r| crate::layout::numbers::is_formatted_number(r.text.trim()))
                .count();
            if close
                && numeric >= 2
                && values
                    .runs
                    .iter()
                    .all(|r| r.bbox.left.0 > cols[0].right + 2.0)
            {
                let mut parts = vec![label, values];
                i += 2;
                if let Some(suffix) = bands.get(i)
                    && values.baseline - suffix.baseline < suffix.font_size * 0.85
                    && suffix
                        .runs
                        .iter()
                        .all(|r| r.bbox.center().0.0 <= cols[0].right + 2.0)
                {
                    parts.push(suffix);
                    i += 1;
                }
                out.push(merge_row_band_slice(&parts));
                merged = true;
                continue;
            }
        }
        out.push(label.clone());
        i += 1;
    }
    merged.then_some(out)
}

pub(super) fn merge_wrapped_borderless_header(
    bands: &[RowBand],
    cols: &[ColInterval],
) -> Option<Vec<RowBand>> {
    // Locate the first quantitative record. Everything above it must form a
    // compact text-only header, rather than multiple evenly spaced text records.
    let first_data = bands.iter().position(|b| {
        b.runs
            .iter()
            .filter(|r| looks_numeric_or_quantity_cell(r.text.trim()))
            .count()
            >= 2
    })?;
    if !(2..=4).contains(&first_data) || cols.len() < 2 {
        return None;
    }
    let prefix = &bands[..first_data];
    if first_band_looks_like_header(prefix)
        || prefix
            .iter()
            .any(|b| b.runs.iter().any(|r| looks_numeric_cell(r.text.trim())))
        || prefix.windows(2).any(|w| {
            let font_size = w[0].font_size.max(w[1].font_size);
            w[0].bottom_y - w[1].top_y > font_size * 0.5
                || w[0].baseline - w[1].baseline > font_size * 1.5
        })
    {
        return None;
    }
    let header = merge_row_band_slice(&prefix.iter().collect::<Vec<_>>());
    let mut merged = Vec::with_capacity(bands.len() - first_data + 1);
    merged.push(header);
    merged.extend_from_slice(&bands[first_data..]);
    Some(merged)
}

pub(super) fn has_strong_borderless_table_evidence(
    bands: &[RowBand],
    cols: &[ColInterval],
    block_bbox: BBox,
    page_width: f32,
    rects: &[FilledRect],
) -> bool {
    if bands.len() < 3 || cols.len() < 2 {
        return false;
    }
    // Reject blocks whose runs contain inline figure callouts (e.g. "Figure 8: ...").
    if bands.iter().any(|b| {
        b.runs.iter().any(|r| {
            let t = r.text.trim();
            t.starts_with("Figure ") || t.starts_with("Fig. ")
        })
    }) {
        return false;
    }
    let data_cols = count_borderless_data_columns(bands, cols);
    if has_marker_matrix_evidence(bands, cols) {
        return true;
    }
    if data_cols >= 2 {
        return true;
    }
    if data_cols == 1 && has_label_value_records(bands, cols) {
        return true;
    }
    if data_cols == 1 && has_contact_register_records(bands, cols) {
        return true;
    }
    let has_shading = has_table_shading_rects(block_bbox, bands, rects);
    if has_shading && (data_cols >= 1 || (cols.len() >= 3 && !has_prose_wall_column(bands, cols))) {
        return true;
    }
    has_glossary_pair_records(bands, cols, page_width)
}

pub(super) fn has_glossary_pair_records(
    bands: &[RowBand],
    cols: &[ColInterval],
    page_width: f32,
) -> bool {
    if cols.len() != 2 || bands.len() < 3 || !has_column_alignment(bands, cols) {
        return false;
    }
    let gap = cols[1].left - cols[0].right;
    if gap < 16.0
        || cols[0].width() > (page_width * 0.25).min(130.0)
        || cols[0].width() >= cols[1].width()
    {
        return false;
    }
    let mut valid_rows = 0usize;
    let mut left_chars = 0usize;
    let mut right_chars = 0usize;
    let mut left_cells: Vec<&str> = Vec::with_capacity(bands.len());
    let mut right_cells: Vec<&str> = Vec::with_capacity(bands.len());
    for band in bands {
        if band.runs.len() != 2 {
            continue;
        }
        let left = band.runs[0].text.trim();
        let right = band.runs[1].text.trim();
        left_cells.push(left);
        right_cells.push(right);
        if is_glossary_term_cell(left) && is_glossary_definition_cell(right) {
            valid_rows += 1;
            left_chars += left.chars().count();
            right_chars += right.chars().count();
        }
    }
    if valid_rows < 3 || valid_rows * 5 < bands.len() * 4 || right_chars <= left_chars {
        return false;
    }
    !looks_like_wrapped_prose_column(&left_cells, false)
        && !looks_like_wrapped_prose_column(&right_cells, true)
}

pub(super) fn looks_like_wrapped_prose_column(cells: &[&str], require_prose_punct: bool) -> bool {
    if cells.len() < 3 {
        return false;
    }
    let mut wraps = 0usize;
    let mut punct_rows = 0usize;
    for (idx, &cur) in cells.iter().enumerate() {
        if cur.contains(". ") || cur.ends_with(['.', ',', ';', '?', '!', '-', '。', '，', '；'])
        {
            punct_rows += 1;
        }
        if idx == 0 {
            continue;
        }
        let prev = cells[idx - 1];
        let prev_continues =
            !prev.ends_with(['.', '?', '!', ':', ';', '。', '？', '！', '：', '；']);
        let cur_lower = cur.chars().next().is_some_and(|c| c.is_ascii_lowercase());
        let has_multi_word = prev.contains(' ') || cur.contains(' ');
        if prev_continues && cur_lower && has_multi_word {
            wraps += 1;
        }
    }
    wraps >= 2 && wraps * 3 >= cells.len() && (!require_prose_punct || punct_rows >= 2)
}

pub(super) fn is_glossary_term_cell(text: &str) -> bool {
    let chars = text.chars().count();
    if chars == 0 || chars > 24 || text.split_whitespace().count() > 3 {
        return false;
    }
    if looks_numeric_cell(text)
        || text.ends_with(['.', '?', '!', '。', '？', '！', ':', '：'])
        || text.starts_with(['•', '·', '-', '–', '—', '*'])
        || text
            .split_whitespace()
            .next()
            .is_some_and(list_labels::is_list_marker_token)
    {
        return false;
    }
    text.chars().any(char::is_alphabetic)
}

pub(super) fn is_glossary_definition_cell(text: &str) -> bool {
    let chars = text.chars().count();
    chars >= 3
        && !looks_numeric_cell(text)
        && !text.contains("...")
        && !text.contains(". . .")
        && text.chars().any(char::is_alphabetic)
}

pub(super) fn has_contact_register_records(bands: &[RowBand], cols: &[ColInterval]) -> bool {
    if !(3..=6).contains(&cols.len()) || bands.len() < 4 {
        return false;
    }
    let email_rows = bands
        .iter()
        .filter(|band| {
            band.runs.iter().any(|run| {
                let text = run.text.trim();
                let Some((local, domain)) = text.split_once('@') else {
                    return false;
                };
                !local.is_empty()
                    && !domain.contains('@')
                    && domain.contains('.')
                    && domain
                        .chars()
                        .last()
                        .is_some_and(|c| c.is_ascii_alphabetic())
                    && text.chars().count() <= 80
            })
        })
        .count();
    email_rows >= 3 && email_rows * 5 >= bands.len() * 3 && has_column_alignment(bands, cols)
}

pub(super) fn has_marker_matrix_evidence(bands: &[RowBand], cols: &[ColInterval]) -> bool {
    if cols.len() < 3 || !has_column_alignment(bands, cols) {
        return false;
    }
    let mut rows = 0;
    let mut marks = 0;
    for band in bands {
        let count = band
            .runs
            .iter()
            .filter(|run| matches!(run.text.trim(), "√" | "✓" | "✔" | "X" | "×" | "✗"))
            .count();
        marks += count;
        rows += usize::from(count > 0);
    }
    rows >= 3 && marks >= 9
}

pub(super) fn has_label_value_records(bands: &[RowBand], cols: &[ColInterval]) -> bool {
    if cols.len() != 2 || bands.len() < 4 || !has_column_alignment(bands, cols) {
        return false;
    }
    let mut records = 0;
    let mut formatted = 0;
    let mut measured = 0;
    for band in bands {
        if band.runs.len() != 2 {
            continue;
        }
        let label = band.runs[0].text.trim();
        let value = band.runs[1].text.trim();
        if label.chars().any(char::is_alphabetic)
            && label.chars().count() <= 72
            && label.split_whitespace().count() <= 9
            && !label.ends_with(['.', '?', '!', ':'])
            && (looks_numeric_or_quantity_cell(value) || is_currency_record(value))
        {
            records += 1;
            measured += usize::from(
                (label.contains('(') && label.contains(')'))
                    || (label.contains('（') && label.contains('）')),
            );
            formatted += usize::from(
                value.contains([',', '.', '€', '$', '£', '%'])
                    || value.split_whitespace().count() > 1,
            );
        }
    }
    // Decimal/amount syntax separates a quantitative register from a ToC,
    // numbered list, date sidebar or two prose columns.
    records >= 3
        && records * 5 >= (bands.len() - 1) * 4
        && (formatted * 5 >= records * 4 || (measured >= 3 && formatted >= 1))
}

pub(super) fn is_currency_record(value: &str) -> bool {
    value.split('/').all(|amount| {
        amount.split('-').all(|part| {
            let part = part.trim();
            let Some(number) = ["Rmb", "RMB", "US$", "USD", "EUR", "HK$", "HKD", "CNY"]
                .iter()
                .find_map(|prefix| part.strip_prefix(prefix))
            else {
                return false;
            };
            let number = ["mn", "bn", "m", "b", "k"]
                .iter()
                .find_map(|suffix| number.strip_suffix(suffix))
                .unwrap_or(number);
            crate::layout::numbers::is_formatted_number(number.trim())
        })
    })
}

pub(super) fn looks_like_toc_block(bands: &[RowBand], cols: &[ColInterval]) -> bool {
    if bands.len() < 2 || cols.len() < 2 || cols.len() > 3 {
        return false;
    }
    let last_col = *cols.last().unwrap();
    let mut non_empty_last = 0usize;
    let mut page_tokens = 0usize;
    let mut arabic_pages: Vec<u32> = Vec::new();
    for band in bands {
        let mut cell_text = String::new();
        for run in &band.runs {
            let cx = run.bbox.center().0.0;
            if cx >= last_col.left - 2.0 && cx <= last_col.right + 2.0 {
                let t = run.text.trim();
                if !t.is_empty() {
                    if !cell_text.is_empty() {
                        cell_text.push(' ');
                    }
                    cell_text.push_str(t);
                }
            }
        }
        let trimmed = cell_text.trim();
        if trimmed.is_empty() {
            continue;
        }
        non_empty_last += 1;
        if let Some(num) = parse_toc_page_token(trimmed) {
            page_tokens += 1;
            if let Some(n) = num {
                arabic_pages.push(n);
            }
        }
    }
    if non_empty_last < 2 || page_tokens * 10 < non_empty_last * 6 {
        return false;
    }
    // Check that preceding columns are not numeric data columns.
    let earlier_data_cols = cols[..cols.len() - 1]
        .iter()
        .enumerate()
        .filter(|&(idx, &col)| {
            !(idx == 0 && is_sequential_index_column(bands, col))
                && column_numeric_or_quantity_count(bands, col).0 >= 2
                && column_is_numeric_or_quantity(bands, col)
        })
        .count();
    if earlier_data_cols >= 1 {
        return false;
    }
    if arabic_pages.len() >= 2 {
        let non_dec = arabic_pages.windows(2).filter(|w| w[1] >= w[0]).count();
        return non_dec * 4 >= (arabic_pages.len() - 1) * 3;
    }
    // Pure roman numeral ToC (e.g. v, vi, vii, viii).
    page_tokens >= 3
}

pub(super) fn parse_toc_page_token(text: &str) -> Option<Option<u32>> {
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.len() > 8 {
        return None;
    }
    if trimmed.chars().all(|c| c.is_ascii_digit()) {
        let val = trimmed.parse::<u32>().ok()?;
        return (1..=9999).contains(&val).then_some(Some(val));
    }
    if trimmed.len() <= 7
        && trimmed
            .chars()
            .all(|c| matches!(c, 'i' | 'v' | 'x' | 'l' | 'c' | 'I' | 'V' | 'X' | 'L' | 'C'))
    {
        return Some(None);
    }
    None
}

pub(super) fn count_borderless_data_columns(bands: &[RowBand], cols: &[ColInterval]) -> usize {
    let body = if bands.len() >= 4 && first_band_looks_like_header(bands) {
        &bands[1..]
    } else {
        bands
    };
    let mut data_cols = 0usize;
    for (idx, &col) in cols.iter().enumerate() {
        if idx == 0 && is_sequential_index_column(body, col) {
            continue;
        }
        let (num_count, total_count) = column_numeric_or_quantity_count(body, col);
        if num_count >= 2 && total_count > 0 && num_count * 2 >= total_count {
            data_cols += 1;
        }
    }
    data_cols
}

pub(super) fn is_sequential_index_column(bands: &[RowBand], col: ColInterval) -> bool {
    let mut nums = Vec::new();
    let mut non_empty = 0usize;
    for band in bands {
        let mut cell = String::new();
        for run in &band.runs {
            let cx = run.bbox.center().0.0;
            if cx >= col.left - 2.0 && cx <= col.right + 2.0 {
                let t = run.text.trim();
                if !t.is_empty() {
                    if !cell.is_empty() {
                        cell.push(' ');
                    }
                    cell.push_str(t);
                }
            }
        }
        let trimmed = cell.trim().trim_end_matches('.');
        if trimmed.is_empty() {
            continue;
        }
        non_empty += 1;
        if let Ok(v) = trimmed.parse::<u32>() {
            nums.push(v);
        }
    }
    if nums.len() < 3 || nums.len() * 10 < non_empty * 7 {
        return false;
    }
    let step_one = nums.windows(2).filter(|w| w[1] == w[0] + 1).count();
    step_one * 10 >= (nums.len() - 1) * 7
}

pub(super) fn column_is_numeric_or_quantity(bands: &[RowBand], col: ColInterval) -> bool {
    let (num, total) = column_numeric_or_quantity_count(bands, col);
    total > 0 && num * 2 >= total
}

pub(super) fn column_numeric_or_quantity_count(
    bands: &[RowBand],
    col: ColInterval,
) -> (usize, usize) {
    let mut total = 0usize;
    let mut numeric = 0usize;
    for band in bands {
        let mut cell = String::new();
        for run in &band.runs {
            let cx = run.bbox.center().0.0;
            if cx >= col.left - 2.0 && cx <= col.right + 2.0 {
                let t = run.text.trim();
                if !t.is_empty() {
                    if !cell.is_empty() {
                        cell.push(' ');
                    }
                    cell.push_str(t);
                }
            }
        }
        let t = cell.trim();
        if !t.is_empty() {
            total += 1;
            if looks_numeric_or_quantity_cell(t) {
                numeric += 1;
            }
        }
    }
    (numeric, total)
}

pub(crate) fn looks_numeric_or_quantity_cell(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return false;
    }
    // Reject form item labels like "3(a) $", "4(b) $", "2(c)".
    let bytes = trimmed.as_bytes();
    for w in bytes.windows(3) {
        if w[0] == b'(' && w[1].is_ascii_alphabetic() && w[2] == b')' {
            return false;
        }
    }
    if looks_numeric_cell(trimmed) {
        return true;
    }
    // Short measurement/quantity cell like "*8 ml", "24 ml", "130 ft", "1.8X", "12.5万".
    let mut digits = 0usize;
    let mut unit_chars = 0usize;
    let mut total_non_ws = 0usize;
    for ch in trimmed.chars() {
        if is_pdf_whitespace(ch) {
            continue;
        }
        total_non_ws += 1;
        if ch.is_ascii_digit() || ('\u{FF10}'..='\u{FF19}').contains(&ch) {
            digits += 1;
        } else if matches!(
            ch,
            '.' | ','
                | '-'
                | '+'
                | '%'
                | '$'
                | '€'
                | '£'
                | '¥'
                | '*'
                | '~'
                | '<'
                | '>'
                | '±'
                | '/'
                | '('
                | ')'
                | '–'
                | '—'
                | '↑'
                | '↓'
        ) {
            // numeric punctuation/marker
        } else {
            unit_chars += 1;
        }
    }
    digits >= 1 && total_non_ws <= 12 && unit_chars <= 4 && digits + unit_chars <= 10
}

pub(super) fn has_table_shading_rects(
    block_bbox: BBox,
    bands: &[RowBand],
    rects: &[FilledRect],
) -> bool {
    if rects.is_empty() {
        return false;
    }
    let bw = block_bbox.width().0.max(1.0);
    let bh = block_bbox.height().0.max(1.0);
    let mut row_strips: Vec<(f32, f32)> = Vec::new();
    let mut has_header_strip = false;
    let header_cy = 0.5 * (bands[0].top_y + bands[0].bottom_y);

    for rect in rects {
        if rect.fill_color.is_transparent() {
            continue;
        }
        // Ignore pure white / near-white page background rects.
        if rect.fill_color.r >= 250 && rect.fill_color.g >= 250 && rect.fill_color.b >= 250 {
            continue;
        }
        let rb = rect.bbox;
        let overlap_x =
            (rb.right.0.min(block_bbox.right.0) - rb.left.0.max(block_bbox.left.0)).max(0.0);
        let overlap_y = (rb.top.0.min(block_bbox.top.0 + 4.0)
            - rb.bottom.0.max(block_bbox.bottom.0 - 4.0))
        .max(0.0);
        if overlap_x < bw * 0.60 || overlap_y <= 0.0 {
            continue;
        }
        let rh = rb.height().0;
        if rh < 6.0 || rh > (bh * 0.45).min(48.0) {
            continue;
        }
        let cy = rb.center().1.0;
        if header_cy >= rb.bottom.0 - 2.0 && header_cy <= rb.top.0 + 2.0 {
            has_header_strip = true;
        }
        if !row_strips
            .iter()
            .any(|&(prev_cy, _)| (prev_cy - cy).abs() <= 4.0)
        {
            row_strips.push((cy, rh));
        }
    }
    row_strips.len() >= 2 || has_header_strip
}

pub(super) fn has_prose_wall_column(bands: &[RowBand], cols: &[ColInterval]) -> bool {
    cols.iter().any(|&col| {
        let (avg_chars, is_prose) = column_text_profile(bands, col);
        is_prose && avg_chars >= 28.0
    })
}
