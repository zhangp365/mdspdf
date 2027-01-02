// SPDX-License-Identifier: MPL-2.0
// Derived in part from veraPDF-wcag-algs (https://github.com/veraPDF/veraPDF-wcag-algs),
// licensed under MPL-2.0 (see LICENSE-MPL-2.0).

use super::*;

pub(super) fn resegment_block_by_aligned_gutters(block: &[RowBand]) -> Option<Vec<RowBand>> {
    let mut spanning_header = block.first().is_some_and(|b| {
        b.runs.len() == 1
            && b.runs[0].is_bold
            && block
                .iter()
                .skip(1)
                .any(|b| b.runs.iter().any(|r| !r.is_bold))
    });
    let mut merged = merge_raw_token_projection(&block[usize::from(spanning_header)..])?;
    if spanning_header && merged.len() < 2 {
        spanning_header = false;
        merged = merge_raw_token_projection(block)?;
    }
    let (gutters, has_compact_gutter) = collect_aligned_block_gutters(block, &merged);
    let splits_merged_run = block.iter().any(|b| {
        b.runs.iter().any(|r| {
            gutters
                .iter()
                .any(|&x| r.bbox.left.0 < x && r.bbox.right.0 > x)
        })
    });
    if !has_compact_gutter && !splits_merged_run {
        return None;
    }
    Some(
        block
            .iter()
            .enumerate()
            .map(|(i, b)| {
                if i == 0 && spanning_header {
                    b.clone()
                } else {
                    rebuild_band_runs_with_gutters(b, &gutters)
                }
            })
            .collect(),
    )
}

pub(super) fn merge_raw_token_projection(bands: &[RowBand]) -> Option<Vec<(f32, f32)>> {
    let intervals: Vec<(f32, f32)> = bands
        .iter()
        .flat_map(|b| b.raw_tokens.iter().map(|t| (t.bbox.left.0, t.bbox.right.0)))
        .collect();
    if intervals.len() < 4 {
        return None;
    }
    let cols = merge_x_intervals(intervals);
    Some(cols.into_iter().map(|c| (c.left, c.right)).collect())
}

pub(super) fn collect_aligned_block_gutters(
    block: &[RowBand],
    merged: &[(f32, f32)],
) -> (Vec<f32>, bool) {
    let mut gutters = Vec::new();
    let mut has_compact_gutter = false;
    let scale = block
        .iter()
        .map(|b| small_text_scale(b.font_size))
        .fold(1.0_f32, f32::min);
    for pair in merged.windows(2) {
        let (gap_l, gap_r) = (pair[0].1, pair[1].0);
        let gap = gap_r - gap_l;
        let mid = 0.5 * (gap_l + gap_r);
        if gutter_looks_like_false_split(block, mid, gap, scale) {
            continue;
        }
        let small_numeric_gap = scale < 1.0 && gutter_has_numeric_anchor(block, gap_l, gap_r);
        if gap >= MIN_COL_SEPARATOR_GAP
            || (gap >= MIN_COL_SEPARATOR_GAP * scale && small_numeric_gap)
        {
            gutters.push(mid);
        } else if gap >= 2.0 * scale
            && (gap >= 2.0 || small_numeric_gap)
            && gutter_has_strong_column_anchor(block, gap_l, gap_r)
        {
            gutters.push(mid);
            has_compact_gutter = true;
        }
    }
    (gutters, has_compact_gutter)
}

pub(super) fn gutter_has_numeric_anchor(block: &[RowBand], left: f32, right: f32) -> bool {
    block
        .iter()
        .filter(|b| {
            b.raw_tokens.iter().any(|t| {
                ((t.bbox.right.0 - left).abs() < 1.5 || (t.bbox.left.0 - right).abs() < 1.5)
                    && looks_numeric_cell(t.text.trim())
            })
        })
        .count()
        >= 3
}

pub(super) fn gutter_has_strong_column_anchor(block: &[RowBand], gap_l: f32, gap_r: f32) -> bool {
    let mid = 0.5 * (gap_l + gap_r);
    let mut right_lefts: Vec<f32> = Vec::new();
    let mut right_rights: Vec<f32> = Vec::new();
    let mut left_rights: Vec<f32> = Vec::new();
    for band in block {
        let mut tokens: Vec<&TokenRun> = band.raw_tokens.iter().collect();
        tokens.sort_by(|a, b| a.bbox.left.0.total_cmp(&b.bbox.left.0));
        if let Some(r_tok) = tokens.iter().find(|t| t.bbox.left.0 >= mid) {
            if r_tok.bbox.left.0 <= gap_r + 3.5 {
                right_lefts.push(r_tok.bbox.left.0);
            }
            if r_tok.bbox.left.0 <= gap_r + 24.0
                && looks_numeric_or_quantity_cell(r_tok.text.trim())
            {
                right_rights.push(r_tok.bbox.right.0);
            }
        }
        if let Some(l_tok) = tokens.iter().rev().find(|t| t.bbox.right.0 <= mid)
            && l_tok.bbox.right.0 >= gap_l - 3.5
        {
            left_rights.push(l_tok.bbox.right.0);
        }
    }
    let min_rows = 3.max(block.len().div_ceil(2));
    let right_left_aligned =
        right_lefts.len() >= min_rows && best_alignment_ratio(&right_lefts, 2.2) >= 0.75;
    let right_edge_aligned =
        right_rights.len() >= min_rows && best_alignment_ratio(&right_rights, 2.5) >= 0.75;
    let left_aligned =
        left_rights.len() >= min_rows && best_alignment_ratio(&left_rights, 2.2) >= 0.75;
    right_left_aligned || right_edge_aligned || left_aligned
}

pub(super) fn rebuild_band_runs_with_gutters(band: &RowBand, gutters: &[f32]) -> RowBand {
    let mut sorted = band.raw_tokens.clone();
    sorted.sort_by(|a, b| a.bbox.left.0.total_cmp(&b.bbox.left.0));
    let mut runs: Vec<TokenRun> = Vec::new();
    for token in sorted {
        let merge_gap = cell_merge_gap(token.font_size);
        if let Some(last) = runs.last_mut() {
            let crosses_gutter = gutters
                .iter()
                .any(|&gx| last.bbox.right.0 <= gx && token.bbox.left.0 >= gx);
            if !crosses_gutter && token.bbox.left.0 - last.bbox.right.0 < merge_gap {
                merge_token_into_run(last, &token);
                continue;
            }
        }
        runs.push(token);
    }
    RowBand {
        top_y: band.top_y,
        bottom_y: band.bottom_y,
        baseline: band.baseline,
        font_size: band.font_size,
        runs,
        raw_tokens: band.raw_tokens.clone(),
    }
}

pub(super) fn refine_ruled_segment_bands(
    bands: Vec<RowBand>,
    body_start: usize,
    initial_cols: &[ColInterval],
) -> Vec<RowBand> {
    if initial_cols.len() < 2 {
        return resegment_block_by_aligned_gutters(&bands).unwrap_or(bands);
    }
    let bridged_record = bands[body_start..].iter().any(|b| {
        b.runs.len() == 1
            && initial_cols
                .iter()
                .filter(|c| {
                    c.center() > b.runs[0].bbox.left.0 && c.center() < b.runs[0].bbox.right.0
                })
                .count()
                >= 2
    });
    let mut bands = if bridged_record {
        resegment_block_by_aligned_gutters(&bands[body_start..])
            .map(|body| {
                let mut result = bands[..body_start].to_vec();
                result.extend(body);
                result
            })
            .unwrap_or(bands)
    } else {
        bands
    };
    let body_gutters = collect_clear_body_gutters(&bands[body_start..]);
    let col_gutters: Vec<f32> = initial_cols
        .windows(2)
        .map(|w| 0.5 * (w[0].right + w[1].left))
        .collect();
    let split_xs = if !body_gutters.is_empty() {
        body_gutters
    } else {
        col_gutters
    };
    if split_xs.is_empty() {
        return bands;
    }
    for band in &mut bands {
        let rebuilt = rebuild_band_runs_at_x_boundaries(band, &split_xs);
        if rebuilt.runs.len() > band.runs.len() {
            *band = rebuilt;
        }
    }
    bands
}

pub(super) fn collect_clear_body_gutters(body: &[RowBand]) -> Vec<f32> {
    let multi_count = body.iter().filter(|b| b.runs.len() >= 2).count();
    let active: Vec<&RowBand> = if multi_count >= 2 {
        body.iter().filter(|b| b.runs.len() >= 2).collect()
    } else {
        body.iter().collect()
    };
    if active.len() < 2 {
        return Vec::new();
    }
    let mut intervals: Vec<(f32, f32)> = active
        .iter()
        .flat_map(|b| b.raw_tokens.iter().map(|t| (t.bbox.left.0, t.bbox.right.0)))
        .collect();
    if intervals.len() < 4 {
        return Vec::new();
    }
    intervals.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
    let mut merged: Vec<(f32, f32)> = Vec::new();
    for (left, right) in intervals {
        if let Some(last) = merged.last_mut()
            && left <= last.1
        {
            last.1 = last.1.max(right);
        } else {
            merged.push((left, right));
        }
    }
    let mut sizes: Vec<f32> = active.iter().map(|b| b.font_size.max(1.0)).collect();
    sizes.sort_by(f32::total_cmp);
    let median_fs = sizes[sizes.len() / 2];
    let scale = small_text_scale(median_fs);
    let min_gap = (median_fs * COL_BOUNDARY_SPLIT_GAP_RATIO).max(MIN_COL_SEPARATOR_GAP * scale);
    let compact_num_gap = (median_fs * 0.36).max(3.5 * scale);
    let mut gutters = Vec::new();
    for pair in merged.windows(2) {
        let gap_l = pair[0].1;
        let gap_r = pair[1].0;
        let gap = gap_r - gap_l;
        if gap < compact_num_gap {
            continue;
        }
        let mid = 0.5 * (gap_l + gap_r);
        if gutter_looks_like_false_split(body, mid, gap, scale) {
            continue;
        }
        if gap < min_gap && !is_compact_numeric_body_gutter(&active, mid, gap_l, gap_r) {
            continue;
        }
        let flanking_rows = active
            .iter()
            .filter(|b| {
                b.raw_tokens.iter().any(|t| t.bbox.right.0 <= mid)
                    && b.raw_tokens.iter().any(|t| t.bbox.left.0 >= mid)
            })
            .count();
        if flanking_rows >= 2 {
            gutters.push(mid);
        }
    }
    gutters
}

pub(super) fn is_compact_numeric_body_gutter(
    active: &[&RowBand],
    mid: f32,
    gap_l: f32,
    gap_r: f32,
) -> bool {
    let mut right_lefts = Vec::new();
    let mut right_rights = Vec::new();
    let mut left_rights = Vec::new();
    let mut left_num_right_lefts = Vec::new();
    let mut numeric_right = 0usize;
    let mut numeric_left = 0usize;
    let mut both_sides = 0usize;
    for band in active {
        let l_tok = band
            .raw_tokens
            .iter()
            .filter(|t| t.bbox.right.0 <= mid)
            .max_by(|a, b| a.bbox.right.0.total_cmp(&b.bbox.right.0));
        let r_tok = band
            .raw_tokens
            .iter()
            .filter(|t| t.bbox.left.0 >= mid)
            .min_by(|a, b| a.bbox.left.0.total_cmp(&b.bbox.left.0));
        let (Some(lt), Some(rt)) = (l_tok, r_tok) else {
            continue;
        };
        if lt.bbox.right.0 < gap_l - 12.0 || rt.bbox.left.0 > gap_r + 12.0 {
            continue;
        }
        both_sides += 1;
        let l_str = lt.text.trim();
        let r_str = rt.text.trim();
        if !r_str.starts_with(['(', '[']) && looks_numeric_or_quantity_cell(r_str) {
            numeric_right += 1;
            right_lefts.push(rt.bbox.left.0);
            right_rights.push(rt.bbox.right.0);
        }
        if !l_str.starts_with(['(', '['])
            && !r_str.starts_with(['(', '['])
            && !l_str.ends_with('/')
            && !r_str.starts_with('/')
            && looks_numeric_cell(l_str)
        {
            numeric_left += 1;
            left_rights.push(lt.bbox.right.0);
            left_num_right_lefts.push(rt.bbox.left.0);
        }
    }
    let right_anchored = both_sides >= 2
        && numeric_right >= 2
        && numeric_right * 4 >= both_sides * 3
        && (best_alignment_ratio(&right_lefts, 2.5) >= 0.70
            || best_alignment_ratio(&right_rights, 2.5) >= 0.70);
    let left_anchored = both_sides >= 3
        && numeric_left >= 3
        && numeric_left * 4 >= both_sides * 3
        && best_alignment_ratio(&left_rights, 2.5) >= 0.75
        && best_alignment_ratio(&left_num_right_lefts, 2.5) >= 0.75;
    right_anchored || left_anchored
}

pub(super) fn gutter_looks_like_false_split(
    block: &[RowBand],
    mid: f32,
    gap: f32,
    scale: f32,
) -> bool {
    let mut pairs = 0usize;
    let mut formula_or_list = 0usize;
    let mut prose_join = 0usize;
    let mut numeric_pairs = 0usize;
    for band in block {
        let l_tok = band
            .raw_tokens
            .iter()
            .filter(|t| t.bbox.right.0 <= mid)
            .max_by(|a, b| a.bbox.right.0.total_cmp(&b.bbox.right.0));
        let r_tok = band
            .raw_tokens
            .iter()
            .filter(|t| t.bbox.left.0 >= mid)
            .min_by(|a, b| a.bbox.left.0.total_cmp(&b.bbox.left.0));
        let (Some(lt), Some(rt)) = (l_tok, r_tok) else {
            continue;
        };
        pairs += 1;
        let band_fs = band.font_size.max(4.0);
        let l_str = lt.text.trim();
        let r_str = rt.text.trim();
        let l_num = looks_numeric_or_quantity_cell(l_str);
        let r_num = looks_numeric_or_quantity_cell(r_str);
        if l_num || r_num {
            numeric_pairs += 1;
        }
        if is_cluster_formula_or_list_split(l_str, r_str) {
            formula_or_list += 1;
        }
        if !l_num && !r_num && is_cluster_prose_word_join(l_str, r_str, gap, band_fs, scale) {
            prose_join += 1;
        }
    }
    if pairs < 2 {
        return false;
    }
    if formula_or_list * 2 >= pairs {
        return true;
    }
    prose_join * 2 >= pairs && numeric_pairs * 3 < pairs
}

pub(super) fn is_cluster_formula_or_list_split(lt: &str, rt: &str) -> bool {
    if lt.ends_with([',', ';', '、', '，']) {
        return true;
    }
    let is_op = |c: char| {
        matches!(
            c,
            '=' | '∈' | '≤' | '≥' | '→' | '←' | '↔' | '⇒' | '×' | '±' | '÷' | '/'
        )
    };
    if lt.chars().last().is_some_and(is_op)
        || rt.chars().next().is_some_and(is_op)
        || matches!(lt, "+" | "-" | "−" | "·" | "/")
        || matches!(rt, "+" | "−" | "·" | "/" | ")" | "]" | "}")
    {
        return true;
    }
    let open_delta = |s: &str| -> isize {
        s.chars().fold(0isize, |acc, c| match c {
            '(' | '[' | '{' => acc + 1,
            ')' | ']' | '}' => acc - 1,
            _ => acc,
        })
    };
    open_delta(lt) > 0
}

pub(super) fn is_cluster_prose_word_join(
    lt: &str,
    rt: &str,
    gap: f32,
    fs: f32,
    scale: f32,
) -> bool {
    let word_gap_limit = (fs * 0.52).max(4.8 * scale);
    if gap < word_gap_limit {
        return true;
    }
    let last_word = lt
        .split_whitespace()
        .last()
        .unwrap_or("")
        .to_ascii_lowercase();
    let connector = matches!(
        last_word.as_str(),
        "the"
            | "a"
            | "an"
            | "of"
            | "in"
            | "to"
            | "for"
            | "with"
            | "and"
            | "or"
            | "by"
            | "from"
            | "on"
            | "at"
            | "as"
    );
    let right_lower = rt.chars().next().is_some_and(char::is_lowercase);
    gap < MIN_COL_SEPARATOR_GAP && (connector || right_lower)
}

pub(super) fn tokens_split_at_col_boundary(
    left_tok: &TokenRun,
    right_tok: &TokenRun,
    x_boundaries: &[f32],
) -> bool {
    let gap = right_tok.bbox.left.0 - left_tok.bbox.right.0;
    let fs = left_tok.font_size.max(right_tok.font_size).max(1.0);
    let scale = small_text_scale(fs);
    let l_str = left_tok.text.trim();
    let r_str = right_tok.text.trim();
    let numeric_boundary = !r_str.starts_with(['(', '['])
        && (looks_numeric_or_quantity_cell(r_str)
            || (!l_str.starts_with(['(', '[']) && looks_numeric_cell(l_str)))
        && !is_cluster_formula_or_list_split(l_str, r_str);
    let min_gap = if numeric_boundary {
        (fs * 0.36).max(3.4 * scale)
    } else {
        (fs * COL_BOUNDARY_SPLIT_GAP_RATIO).max(MIN_COL_BOUNDARY_SPLIT_GAP * scale)
    };
    if gap < min_gap {
        return false;
    }
    let tol = (gap * 0.5).clamp(2.0, 6.0);
    let left_cx = left_tok.bbox.center().0.0;
    let right_cx = right_tok.bbox.center().0.0;
    x_boundaries.iter().any(|&gx| {
        left_cx < gx
            && right_cx > gx
            && gx >= left_tok.bbox.right.0 - tol
            && gx <= right_tok.bbox.left.0 + tol
    })
}

pub(super) fn rebuild_band_runs_at_x_boundaries(band: &RowBand, x_boundaries: &[f32]) -> RowBand {
    let mut sorted = band.raw_tokens.clone();
    sorted.sort_by(|a, b| a.bbox.left.0.total_cmp(&b.bbox.left.0));
    let mut runs: Vec<TokenRun> = Vec::new();
    let mut last_raw: Option<TokenRun> = None;
    for token in sorted {
        let merge_gap = cell_merge_gap(token.font_size);
        if let (Some(last), Some(prev_tok)) = (runs.last_mut(), last_raw.as_ref()) {
            let split = tokens_split_at_col_boundary(prev_tok, &token, x_boundaries);
            if !split && token.bbox.left.0 - last.bbox.right.0 < merge_gap {
                merge_token_into_run(last, &token);
                last_raw = Some(token);
                continue;
            }
        }
        last_raw = Some(token.clone());
        runs.push(token);
    }
    RowBand {
        top_y: band.top_y,
        bottom_y: band.bottom_y,
        baseline: band.baseline,
        font_size: band.font_size,
        runs,
        raw_tokens: band.raw_tokens.clone(),
    }
}

pub(super) fn split_run_at_x_boundaries(
    run: &TokenRun,
    raw_tokens: &[TokenRun],
    x_boundaries: &[f32],
) -> Vec<TokenRun> {
    if x_boundaries.is_empty() {
        return vec![run.clone()];
    }
    let mut members: Vec<&TokenRun> = raw_tokens
        .iter()
        .filter(|t| {
            t.bbox.left.0 >= run.bbox.left.0 - 1.5
                && t.bbox.right.0 <= run.bbox.right.0 + 1.5
                && (t.bbox.vertical_intersection_percent(run.bbox) >= 0.4
                    || run.bbox.vertical_intersection_percent(t.bbox) >= 0.4
                    || (t.bbox.center().1.0 - run.bbox.center().1.0).abs()
                        <= run.font_size.max(t.font_size) * 0.5)
        })
        .collect();
    if members.len() < 2 {
        return vec![run.clone()];
    }
    members.sort_by(|a, b| a.bbox.left.0.total_cmp(&b.bbox.left.0));
    let mut parts: Vec<TokenRun> = Vec::new();
    let mut prev_tok: Option<&TokenRun> = None;
    for tok in members {
        if let (Some(last), Some(prev)) = (parts.last_mut(), prev_tok)
            && !tokens_split_at_col_boundary(prev, tok, x_boundaries)
        {
            merge_token_into_run(last, tok);
            prev_tok = Some(tok);
            continue;
        }
        prev_tok = Some(tok);
        parts.push(tok.clone());
    }
    if parts.len() <= 1 {
        vec![run.clone()]
    } else {
        parts
    }
}

pub(super) fn bands_bounding_box(bands: &[RowBand]) -> Option<BBox> {
    let mut merged: Option<BBox> = None;
    for band in bands {
        for run in &band.runs {
            merged = Some(merged.map_or(run.bbox, |acc| acc.union(run.bbox)));
        }
    }
    merged
}

pub(super) fn looks_like_chart_candidate(
    bbox: BBox,
    bands: &[RowBand],
    cols: &[ColInterval],
    page_spans: &[StyledSpan],
    rects: &[FilledRect],
) -> bool {
    // A compact schema with several aligned numeric records is stronger evidence
    // than cell background fills, which otherwise resemble horizontal bars.
    let numeric_schema = cols.len() >= 3
        && bands.iter().take(2).any(|band| {
            band.raw_tokens
                .iter()
                .filter(|token| {
                    token.is_bold && token.text.chars().filter(|c| c.is_alphabetic()).count() >= 3
                })
                .count()
                >= 3
        })
        && bands
            .iter()
            .skip(1)
            .filter(|band| {
                band.raw_tokens
                    .iter()
                    .filter(|token| looks_numeric_or_quantity_cell(token.text.trim()))
                    .count()
                    >= 3
            })
            .count()
            >= 3
        && cell_fill_ratio(bands, cols) >= 0.7
        && has_column_alignment(bands, cols);
    if numeric_schema {
        return false;
    }
    // Header/bottom shading can resemble three horizontal bars, especially on
    // sparse comparison matrices. Repeated check cells with labelled rows are
    // stronger table evidence than those fills.
    if cols.len() >= 3 && bands.len() >= 3 && bands[0].runs.len() >= 3 {
        let mut checks = 0;
        let mut check_rows = 0;
        for band in bands.iter().skip(1) {
            let row_checks = band
                .runs
                .iter()
                .filter(|r| chart_guard::is_checkmark_cell(&r.text))
                .count();
            let has_label = band
                .runs
                .iter()
                .any(|r| r.text.chars().any(char::is_alphabetic));
            if row_checks > 0 && has_label {
                checks += row_checks;
                check_rows += 1;
            }
        }
        if checks >= 3 && check_rows >= 2 {
            return false;
        }
    }
    if chart_guard::has_chart_bar_rects(bbox, rects)
        || chart_guard::has_chart_area_polygons(bbox, rects)
    {
        return true;
    }
    let has_fig_caption = chart_guard::has_nearby_figure_caption(bbox, page_spans)
        || bands.first().is_some_and(|b| {
            b.runs
                .iter()
                .any(|r| crate::layout::caption::is_figure_caption_text(r.text.trim()))
        });
    if has_fig_caption {
        let all_num = all_bands_numeric(bands);
        let fill_ratio = cell_fill_ratio(bands, cols);
        if all_num
            || fill_ratio < 0.6
            || !has_column_alignment(bands, cols)
            || has_monotonic_axis_tick_columns(bands, cols)
        {
            return true;
        }
    }
    false
}

pub(super) fn expand_spans_by_wide_gaps(
    spans: &[StyledSpan],
    existing: &TableBordersCollection,
) -> Vec<StyledSpan> {
    let median_h = median_span_height(spans);
    let mut out = Vec::with_capacity(spans.len());
    for span in spans {
        if span.is_empty()
            || span.is_whitespace_only()
            || (10.0..170.0).contains(&span.rotation.value().rem_euclid(180.0))
            || is_background_overlay_span(span, spans, median_h)
            || overlaps_collection(span.bbox, existing)
        {
            continue;
        }
        split_span_by_wide_gaps(span, &mut out);
    }
    out
}

pub(crate) fn split_span_by_wide_gaps(span: &StyledSpan, out: &mut Vec<StyledSpan>) {
    let chars: Vec<char> = span.text.chars().collect();
    if chars.len() < 4 || crate::layout::numbers::is_atomic_number(span) {
        out.push(span.clone());
        return;
    }
    let min_gap = (span.font_size.0 * WIDE_SPACE_GAP_RATIO).max(MIN_WIDE_SPACE_GAP);
    let mut split_ranges: Vec<(usize, usize)> = Vec::new();
    let mut seg_start = 0usize;
    let mut i = 0usize;
    while i < chars.len() {
        if is_pdf_whitespace(chars[i]) {
            let ws_start = i;
            while i < chars.len() && is_pdf_whitespace(chars[i]) {
                i += 1;
            }
            let ws_len = i - ws_start;
            let x_start = span.symbol_boundary_x(ws_start).unwrap_or(0.0);
            let x_end = span.symbol_boundary_x(i).unwrap_or(x_start);
            let ws_gap = x_end - x_start;
            let compact_num_split = ws_start > seg_start
                && i < chars.len()
                && ws_gap
                    >= (span.font_size.0 * 0.36).max(3.4 * small_text_scale(span.font_size.0))
                && compact_span_space_separates_table_cells(&chars, seg_start, ws_start, i);
            if ws_start > seg_start
                && i < chars.len()
                && (ws_len >= 3 || ws_gap >= min_gap || compact_num_split)
            {
                split_ranges.push((seg_start, ws_start));
                seg_start = i;
            }
        } else {
            i += 1;
        }
    }
    if split_ranges.is_empty() {
        out.push(span.clone());
        return;
    }
    split_ranges.push((seg_start, chars.len()));
    for (s, e) in split_ranges {
        if let Some(part) = span.slice_chars(s, e)
            && let Some(trimmed) = part.trimmed()
        {
            out.push(trimmed);
        }
    }
}

pub(super) fn compact_span_space_separates_table_cells(
    chars: &[char],
    seg_start: usize,
    ws_start: usize,
    next_start: usize,
) -> bool {
    let mut lt_start = ws_start;
    while lt_start > seg_start && !is_pdf_whitespace(chars[lt_start - 1]) {
        lt_start -= 1;
    }
    let mut rt_end = next_start;
    while rt_end < chars.len() && !is_pdf_whitespace(chars[rt_end]) {
        rt_end += 1;
    }
    if lt_start >= ws_start || next_start >= rt_end {
        return false;
    }
    let left_tok: String = chars[lt_start..ws_start].iter().collect();
    let right_tok: String = chars[next_start..rt_end].iter().collect();
    if left_tok.ends_with(['.', ',', ';', ':', '-', '+', '−', '×', '±', '=']) {
        return false;
    }
    let right_is_decimal = (right_tok.contains('.') || right_tok.ends_with('%'))
        && looks_numeric_or_quantity_cell(&right_tok);
    if !right_is_decimal {
        return false;
    }
    let left_is_decimal = (left_tok.contains('.') || left_tok.ends_with('%'))
        && looks_numeric_or_quantity_cell(&left_tok);
    left_is_decimal || left_tok.ends_with([')', ']'])
}

pub(super) fn build_row_bands(spans: &[StyledSpan]) -> Vec<RowBand> {
    let mut ordered: Vec<&StyledSpan> = spans.iter().collect();
    ordered.sort_by(|a, b| {
        b.baseline
            .0
            .total_cmp(&a.baseline.0)
            .then_with(|| a.bbox.left.0.total_cmp(&b.bbox.left.0))
    });
    let mut grouped: Vec<(f32, f32, Vec<&StyledSpan>)> = Vec::new();
    for span in ordered {
        let mut target = None;
        for idx in (0..grouped.len()).rev() {
            let (base, max_h, ref row) = grouped[idx];
            if spans_share_row(row[0], span) {
                target = Some(idx);
                break;
            }
            if base - span.baseline.0 > max_h.max(span.bbox.height().0) * 1.6 + 8.0 {
                break;
            }
        }
        if let Some(idx) = target {
            grouped[idx].1 = grouped[idx].1.max(span.bbox.height().0);
            grouped[idx].2.push(span);
        } else {
            grouped.push((span.baseline.0, span.bbox.height().0, vec![span]));
        }
    }
    let mut bands = Vec::with_capacity(grouped.len());
    for (_, _, mut row) in grouped {
        row.sort_by(|a, b| a.bbox.left.0.total_cmp(&b.bbox.left.0));
        bands.push(coalesce_row_runs(&row));
    }
    bands.sort_by(|a, b| b.baseline.total_cmp(&a.baseline));
    multirow::merge_script_sub_bands(&mut bands);
    bands
}

pub(super) fn spans_share_row(a: &StyledSpan, b: &StyledSpan) -> bool {
    let min_fs = a.font_size.0.min(b.font_size.0).max(1.0);
    if (a.baseline.0 - b.baseline.0).abs() <= min_fs * ROW_BASELINE_RATIO {
        return true;
    }
    a.bbox.vertical_intersection_percent(b.bbox) >= 0.5
        && b.bbox.vertical_intersection_percent(a.bbox) >= 0.5
}

pub(super) fn token_run_from_span(span: &StyledSpan) -> TokenRun {
    let bold = span.is_bold || span.font_weight >= 600.0;
    let total_chars = span.text.chars().filter(|&c| !is_pdf_whitespace(c)).count();
    let mono_chars = if span.is_monospace { total_chars } else { 0 };
    TokenRun {
        bbox: span.bbox,
        font_size: span.font_size.0,
        is_bold: bold,
        is_monospace: span.is_monospace,
        is_italic: span.is_italic,
        is_symbol: span_is_math_symbol(span),
        mono_chars,
        total_chars,
        text: span.text.clone(),
    }
}

pub(super) fn span_is_math_symbol(span: &StyledSpan) -> bool {
    let font_lower = span.font_name.to_ascii_lowercase();
    if font_lower.contains("symbol")
        || font_lower.contains("cmmi")
        || font_lower.contains("cmsy")
        || font_lower.contains("math")
    {
        return true;
    }
    span.text.chars().any(|ch| {
        ('\u{F000}'..='\u{F0FF}').contains(&ch)
            || matches!(
                ch,
                '∑' | '∫'
                    | '√'
                    | '∞'
                    | '±'
                    | '×'
                    | '÷'
                    | '≤'
                    | '≥'
                    | '≠'
                    | '≈'
                    | '→'
                    | '←'
                    | '−'
            )
    })
}

pub(super) fn merge_token_into_run(last: &mut TokenRun, token: &TokenRun) {
    if token.bbox.left.0 - last.bbox.right.0 > token.font_size * 0.16
        && !last.text.ends_with(char::is_whitespace)
        && !token.text.starts_with(char::is_whitespace)
    {
        last.text.push(' ');
    }
    last.text.push_str(&token.text);
    last.bbox = last.bbox.union(token.bbox);
    last.is_bold = last.is_bold && token.is_bold;
    last.is_italic = last.is_italic || token.is_italic;
    last.is_symbol = last.is_symbol || token.is_symbol;
    last.mono_chars += token.mono_chars;
    last.total_chars += token.total_chars;
    last.is_monospace = last.total_chars > 0 && last.mono_chars * 2 >= last.total_chars;
}

pub(super) fn coalesce_row_runs(row: &[&StyledSpan]) -> RowBand {
    let mut runs: Vec<TokenRun> = Vec::new();
    let mut raw_tokens: Vec<TokenRun> = Vec::with_capacity(row.len());
    let mut top_y = f32::NEG_INFINITY;
    let mut bottom_y = f32::INFINITY;
    let mut baseline_sum = 0.0f32;
    let mut fs_sum = 0.0f32;

    for &span in row {
        let fs = span.font_size.0;
        let (eff_bottom, eff_top) = if fs > 0.0
            && span.bbox.height().0 > fs * 1.8
            && span.baseline.0 >= span.bbox.bottom.0
            && span.baseline.0 <= span.bbox.top.0
        {
            (
                span.bbox.bottom.0.max(span.baseline.0 - fs * 0.35),
                span.bbox.top.0.min(span.baseline.0 + fs * 0.95),
            )
        } else {
            (span.bbox.bottom.0, span.bbox.top.0)
        };
        top_y = top_y.max(eff_top);
        bottom_y = bottom_y.min(eff_bottom);
        baseline_sum += span.baseline.0;
        fs_sum += fs;
        let token = token_run_from_span(span);
        raw_tokens.push(token.clone());
        let merge_gap = cell_merge_gap(span.font_size.0);
        if let Some(last) = runs.last_mut()
            && span.bbox.left.0 - last.bbox.right.0 < merge_gap
        {
            merge_token_into_run(last, &token);
            continue;
        }
        runs.push(token);
    }
    let n = row.len().max(1) as f32;
    RowBand {
        top_y,
        bottom_y,
        baseline: baseline_sum / n,
        font_size: fs_sum / n,
        runs,
        raw_tokens,
    }
}

pub(super) fn extract_column_intervals(
    primary_bands: &[RowBand],
    all_bands: &[RowBand],
) -> Vec<ColInterval> {
    let block_left = all_bands
        .iter()
        .flat_map(|b| b.runs.iter().map(|r| r.bbox.left.0))
        .fold(f32::INFINITY, f32::min);
    let block_right = all_bands
        .iter()
        .flat_map(|b| b.runs.iter().map(|r| r.bbox.right.0))
        .fold(f32::NEG_INFINITY, f32::max);
    let block_w = (block_right - block_left).max(1.0);

    let mut intervals: Vec<(f32, f32)> = Vec::new();
    for band in primary_bands {
        for run in &band.runs {
            let skip_wide_banner =
                band.runs.len() == 1 && run.bbox.width().0 > block_w * MAX_WIDE_RUN_RATIO;
            if !skip_wide_banner && !run_bridges_split_columns(run, all_bands) {
                intervals.push((run.bbox.left.0, run.bbox.right.0));
            }
        }
    }
    if intervals.is_empty() {
        for band in all_bands {
            for run in &band.runs {
                intervals.push((run.bbox.left.0, run.bbox.right.0));
            }
        }
    }
    merge_x_intervals(intervals)
}

pub(super) fn run_bridges_split_columns(run: &TokenRun, all_bands: &[RowBand]) -> bool {
    if all_bands.len() < 4 {
        return false;
    }
    let rl = run.bbox.left.0 - 2.0;
    let rr = run.bbox.right.0 + 2.0;
    let mut split_witnesses = 0usize;
    for band in all_bands {
        let mut overlapping: Vec<(f32, f32)> = band
            .runs
            .iter()
            .filter(|r| r.bbox.right.0 > rl && r.bbox.left.0 < rr)
            .map(|r| (r.bbox.left.0, r.bbox.right.0))
            .collect();
        if overlapping.len() < 2 {
            continue;
        }
        overlapping.sort_by(|a, b| a.0.total_cmp(&b.0));
        if overlapping
            .windows(2)
            .any(|w| w[1].0 - w[0].1 >= MIN_COL_SEPARATOR_GAP)
        {
            split_witnesses += 1;
        }
    }
    split_witnesses >= 3
}

/// A ruled body group can split the method column into a centered group label
/// and per-record settings, even when earlier method names span both columns.
pub(super) fn refine_group_label_column(
    bands: &[RowBand],
    rules: &[HorizontalRule],
    cols: &mut Vec<ColInterval>,
) {
    if cols.len() < 3 || rules.len() < 3 {
        return;
    }
    let first = cols[0];
    for pair in rules.windows(2).skip(1) {
        let mut records = 0;
        let mut record_left = f32::INFINITY;
        let mut label: Option<BBox> = None;
        let mut font = 0.0_f32;
        for band in bands
            .iter()
            .filter(|band| band.baseline < pair[0].y && band.baseline > pair[1].y)
        {
            if band
                .runs
                .iter()
                .filter(|run| looks_numeric_cell(run.text.trim()))
                .count()
                >= 2
            {
                if let Some(run) = band.runs.iter().find(|run| {
                    run.bbox.right.0 <= first.right + 1.0 && !looks_numeric_cell(run.text.trim())
                }) {
                    records += 1;
                    record_left = record_left.min(run.bbox.left.0);
                }
            } else if band
                .runs
                .iter()
                .all(|run| run.bbox.right.0 <= first.right + 1.0)
                && band
                    .runs
                    .iter()
                    .any(|run| run.text.chars().any(char::is_alphabetic))
            {
                for run in &band.runs {
                    label = Some(label.map_or(run.bbox, |bounds| bounds.union(run.bbox)));
                }
                font = font.max(band.font_size);
            }
        }
        if records >= 3
            && let Some(label) = label
            && record_left - label.right.0 >= MIN_COL_SEPARATOR_GAP
            && label.height().0 <= font * 3.5
            && (label.center().1.0 - (pair[0].y + pair[1].y) * 0.5).abs() <= font * 1.5
        {
            cols[0].right = label.right.0;
            cols.insert(
                1,
                ColInterval {
                    left: record_left,
                    right: first.right,
                },
            );
            return;
        }
    }
}

pub(super) fn insert_missing_header_cols(
    cols: &mut Vec<ColInterval>,
    header_bands: &[RowBand],
    sub_rules: &[HorizontalRule],
) {
    let last_idx = header_bands.len().saturating_sub(1);
    for (band_idx, band) in header_bands.iter().enumerate() {
        let is_upper_tier = header_bands.len() >= 2 && band_idx < last_idx;
        for run in &band.runs {
            if is_upper_tier && header_run_looks_like_group_span(run, cols, sub_rules) {
                continue;
            }
            let overlaps_any = cols.iter().any(|c| {
                run.bbox.right.0 >= c.left - MIN_COL_SEPARATOR_GAP
                    && run.bbox.left.0 <= c.right + MIN_COL_SEPARATOR_GAP
            });
            if !overlaps_any && !run.text.trim().is_empty() {
                cols.push(ColInterval {
                    left: run.bbox.left.0,
                    right: run.bbox.right.0,
                });
            }
        }
    }
    cols.sort_by(|a, b| a.left.total_cmp(&b.left));
}

pub(super) fn refine_cols_with_header_runs(
    cols: &mut [ColInterval],
    header_bands: &[RowBand],
    sub_rules: &[HorizontalRule],
) {
    if cols.len() < 2 || header_bands.is_empty() {
        return;
    }
    let scale = header_bands
        .iter()
        .map(|b| small_text_scale(b.font_size))
        .fold(1.0_f32, f32::min);
    let min_gap = (MIN_COL_SEPARATOR_GAP * 0.5 * scale).max(3.0);
    let last_header_idx = header_bands.len() - 1;
    for (band_idx, band) in header_bands.iter().enumerate() {
        let is_upper_tier = band_idx < last_header_idx;
        for run in &band.runs {
            if is_upper_tier && header_run_looks_like_group_span(run, cols, sub_rules) {
                continue;
            }
            let cx = run.bbox.center().0.0;
            let Some((best_idx, _)) = cols.iter().enumerate().min_by(|(_, a), (_, b)| {
                (cx - a.center()).abs().total_cmp(&(cx - b.center()).abs())
            }) else {
                continue;
            };
            let clear_left = best_idx == 0 || run.bbox.left.0 >= cols[best_idx - 1].right + min_gap;
            let clear_right =
                best_idx + 1 == cols.len() || run.bbox.right.0 <= cols[best_idx + 1].left - min_gap;
            if clear_left && clear_right {
                cols[best_idx].left = cols[best_idx].left.min(run.bbox.left.0);
                cols[best_idx].right = cols[best_idx].right.max(run.bbox.right.0);
            }
        }
    }
}

/// Body values may be narrower than their leaf headers. Use ordinary word gaps
/// to recover those labels before locating the final gutters. Spanning parent
/// labels cover several body-column centers and do not constrain leaf columns.
pub(super) fn refine_cols_with_compact_header_groups(
    cols: &mut [ColInterval],
    header: &[RowBand],
    body: &[RowBand],
    sub_rules: &[HorizontalRule],
) {
    if cols.len() < 6
        || header.len() < 2
        || body
            .iter()
            .filter(|b| count_occupied_cols(b, cols) + 1 >= cols.len())
            .count()
            < 3
    {
        return;
    }
    for band in header {
        let mut groups: Vec<BBox> = Vec::new();
        for token in &band.raw_tokens {
            if let Some(last) = groups.last_mut()
                && token.bbox.left.0 - last.right.0 <= band.font_size * 0.5
            {
                *last = last.union(token.bbox);
            } else {
                groups.push(token.bbox);
            }
        }
        for group in groups {
            let center = group.center().0.0;
            if sub_rules.iter().any(|sr| {
                center >= sr.left - 4.0
                    && center <= sr.right + 4.0
                    && sr.y < group.bottom.0 + 2.0
                    && sr.y > group.bottom.0 - band.font_size * 2.5
            }) {
                continue;
            }
            if cols
                .iter()
                .filter(|c| c.center() >= group.left.0 && c.center() <= group.right.0)
                .count()
                >= 2
            {
                continue;
            }
            let Some((index, _)) = cols.iter().enumerate().min_by(|(_, a), (_, b)| {
                (a.center() - center)
                    .abs()
                    .total_cmp(&(b.center() - center).abs())
            }) else {
                continue;
            };
            if (index == 0 || group.left.0 > cols[index - 1].right + 1.5)
                && (index + 1 == cols.len() || group.right.0 < cols[index + 1].left - 1.5)
            {
                cols[index].left = cols[index].left.min(group.left.0);
                cols[index].right = cols[index].right.max(group.right.0);
            }
        }
    }
}

pub(super) fn header_run_looks_like_group_span(
    run: &TokenRun,
    cols: &[ColInterval],
    sub_rules: &[HorizontalRule],
) -> bool {
    let cx = run.bbox.center().0.0;
    if sub_rules.iter().any(|sr| {
        cx >= sr.left - 4.0
            && cx <= sr.right + 4.0
            && sr.y < run.bbox.bottom.0 + 2.0
            && sr.y > run.bbox.bottom.0 - run.font_size * 2.5
    }) {
        return true;
    }
    let covered_centers = cols
        .iter()
        .filter(|c| c.center() >= run.bbox.left.0 - 2.0 && c.center() <= run.bbox.right.0 + 2.0)
        .count();
    if covered_centers >= 2 {
        return true;
    }
    cols.windows(2).any(|w| {
        let gap_mid = 0.5 * (w[0].right + w[1].left);
        (cx - gap_mid).abs() <= (w[1].left - w[0].right).max(6.0) * 0.65
            || (run.bbox.left.0 < gap_mid && run.bbox.right.0 > gap_mid)
    })
}

pub(super) fn merge_x_intervals(mut intervals: Vec<(f32, f32)>) -> Vec<ColInterval> {
    if intervals.is_empty() {
        return Vec::new();
    }
    intervals.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
    let mut cols: Vec<ColInterval> = Vec::new();
    for (left, right) in intervals {
        if let Some(last) = cols.last_mut()
            && left <= last.right + 1.0
        {
            last.right = last.right.max(right);
        } else {
            cols.push(ColInterval { left, right });
        }
    }
    cols
}

/// Dual-axis or single-axis plot frames under a figure caption can align evenly
/// spaced monotonic numeric Y-axis ticks (e.g. 3.30, 3.20, ..., 2.70) below
/// legend text lines. Reject such 1-4 column tick stacks as chart candidates.
fn has_monotonic_axis_tick_columns(bands: &[RowBand], cols: &[ColInterval]) -> bool {
    if cols.is_empty() || cols.len() > 4 || bands.len() < 4 {
        return false;
    }
    let mut tick_cols = 0usize;
    for col in cols {
        let mut vals: Vec<f64> = Vec::new();
        for band in bands {
            let mut tokens = band.raw_tokens.iter().filter(|t| {
                let cx = t.bbox.center().0.0;
                cx >= col.left - 2.0 && cx <= col.right + 2.0
            });
            let Some(first) = tokens.next() else {
                continue;
            };
            if tokens.next().is_some() {
                continue;
            }
            let cleaned = first.text.trim().trim_end_matches('%').replace(',', "");
            if let Ok(v) = cleaned.parse::<f64>() {
                vals.push(v);
            }
        }
        if vals.len() >= 4 {
            let diffs: Vec<f64> = vals.windows(2).map(|w| w[1] - w[0]).collect();
            let first_step = diffs[0];
            if first_step < -1e-6
                && diffs
                    .iter()
                    .all(|&d| d < -1e-6 && (d - first_step).abs() <= first_step.abs() * 0.15 + 1e-4)
            {
                tick_cols += 1;
            }
        }
    }
    tick_cols >= 1 && tick_cols == cols.len()
}
