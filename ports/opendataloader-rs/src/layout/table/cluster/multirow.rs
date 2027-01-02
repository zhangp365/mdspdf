// SPDX-License-Identifier: MPL-2.0
// Derived in part from veraPDF-wcag-algs (https://github.com/veraPDF/veraPDF-wcag-algs),
// licensed under MPL-2.0 (see LICENSE-MPL-2.0).

use super::*;

pub(super) fn merge_script_sub_bands(bands: &mut Vec<RowBand>) {
    if bands.len() < 2 {
        return;
    }
    let mut i = 0usize;
    while i < bands.len() {
        let merge_down = i + 1 < bands.len()
            && is_superscript_band_for(
                &bands[i],
                &bands[i + 1],
                i.checked_sub(1).map(|p| &bands[p]),
            );
        if merge_down {
            let script = bands.remove(i);
            absorb_script_into_host(&mut bands[i], script);
            continue;
        }
        let merge_up = i > 0 && is_subscript_band_for(&bands[i], &bands[i - 1], bands.get(i + 1));
        if merge_up {
            let script = bands.remove(i);
            absorb_script_into_host(&mut bands[i - 1], script);
            continue;
        }
        i += 1;
    }
    peel_mixed_script_tokens(bands);
}

fn peel_mixed_script_tokens(bands: &mut [RowBand]) {
    for i in 0..bands.len() {
        if bands[i].raw_tokens.len() < 2 {
            continue;
        }
        if i + 1 < bands.len() && peel_mixed_scripts_into_neighbor(bands, i, i + 1, true) {
            continue;
        }
        if i > 0 {
            peel_mixed_scripts_into_neighbor(bands, i, i - 1, false);
        }
    }
}

fn peel_mixed_scripts_into_neighbor(
    bands: &mut [RowBand],
    src_idx: usize,
    dst_idx: usize,
    is_super: bool,
) -> bool {
    let host_fs = bands[dst_idx].font_size.max(4.0);
    let dy = if is_super {
        bands[src_idx].baseline - bands[dst_idx].baseline
    } else {
        bands[dst_idx].baseline - bands[src_idx].baseline
    };
    let max_dy = if is_super {
        host_fs * 0.95
    } else {
        host_fs * 0.68
    };
    if dy <= 0.0 || dy > max_dy {
        return false;
    }
    let x_tol = (host_fs * 0.85).max(5.5);
    let src_tokens = &bands[src_idx].raw_tokens;
    let dst_tokens = &bands[dst_idx].raw_tokens;
    let mut peel_flags = vec![false; src_tokens.len()];
    let mut peel_count = 0usize;
    for (idx, tok) in src_tokens.iter().enumerate() {
        if tok.font_size > host_fs * 0.82 || !is_attached_script_token(tok, dst_tokens, x_tol) {
            continue;
        }
        let near_same_band_host = src_tokens.iter().enumerate().any(|(j, other)| {
            j != idx
                && other.font_size > host_fs * 0.82
                && tok.bbox.left.0 <= other.bbox.right.0 + x_tol
                && tok.bbox.right.0 >= other.bbox.left.0 - x_tol
        });
        if !near_same_band_host {
            peel_flags[idx] = true;
            peel_count += 1;
        }
    }
    if peel_count == 0 || peel_count == src_tokens.len() {
        return false;
    }
    let mut moved = Vec::with_capacity(peel_count);
    let mut kept = Vec::with_capacity(src_tokens.len() - peel_count);
    for (tok, peeled) in std::mem::take(&mut bands[src_idx].raw_tokens)
        .into_iter()
        .zip(peel_flags)
    {
        if peeled {
            moved.push(tok);
        } else {
            kept.push(tok);
        }
    }
    bands[src_idx].raw_tokens = kept;
    rebuild_band_runs_from_raw(&mut bands[src_idx]);
    bands[dst_idx].raw_tokens.extend(moved);
    rebuild_band_runs_from_raw(&mut bands[dst_idx]);
    true
}

fn rebuild_band_runs_from_raw(band: &mut RowBand) {
    band.raw_tokens
        .sort_by(|a, b| a.bbox.left.0.total_cmp(&b.bbox.left.0));
    let mut top_y = f32::NEG_INFINITY;
    let mut bottom_y = f32::INFINITY;
    let mut max_fs = 1.0f32;
    for tok in &band.raw_tokens {
        top_y = top_y.max(tok.bbox.top.0);
        bottom_y = bottom_y.min(tok.bbox.bottom.0);
        max_fs = max_fs.max(tok.font_size);
    }
    if top_y.is_finite() {
        band.top_y = top_y;
        band.bottom_y = bottom_y;
        band.font_size = max_fs;
    }
    let mut runs: Vec<TokenRun> = Vec::new();
    for token in &band.raw_tokens {
        let merge_gap = cell_merge_gap(band.font_size.max(token.font_size));
        if let Some(last) = runs.last_mut()
            && token.bbox.left.0 - last.bbox.right.0 < merge_gap
        {
            merge_token_into_run(last, token);
            continue;
        }
        runs.push(token.clone());
    }
    band.runs = runs;
}

fn is_superscript_band_for(cand: &RowBand, host: &RowBand, above: Option<&RowBand>) -> bool {
    if cand.raw_tokens.is_empty() || host.raw_tokens.is_empty() {
        return false;
    }
    if cand.font_size > host.font_size * 0.82 {
        return false;
    }
    let dy = cand.baseline - host.baseline;
    if dy <= 0.0 || dy > host.font_size * 0.92 {
        return false;
    }
    if cand.bottom_y > host.top_y + host.font_size * 0.35 {
        return false;
    }
    if let Some(prev) = above
        && prev.baseline - cand.baseline < dy * 0.85
    {
        return false;
    }
    all_tokens_are_attached_scripts(cand, host)
}

fn is_subscript_band_for(cand: &RowBand, host: &RowBand, below: Option<&RowBand>) -> bool {
    if cand.raw_tokens.is_empty() || host.raw_tokens.is_empty() {
        return false;
    }
    if cand.font_size > host.font_size * 0.82 {
        return false;
    }
    let dy = host.baseline - cand.baseline;
    if dy <= 0.0 || dy > host.font_size * 0.65 {
        return false;
    }
    if host.bottom_y - cand.top_y > host.font_size * 0.35 {
        return false;
    }
    if let Some(next) = below
        && cand.baseline - next.baseline < dy * 0.85
    {
        return false;
    }
    all_tokens_are_attached_scripts(cand, host)
}

fn all_tokens_are_attached_scripts(cand: &RowBand, host: &RowBand) -> bool {
    let x_tol = (host.font_size * 0.85).max(5.5);
    cand.raw_tokens
        .iter()
        .all(|tok| is_attached_script_token(tok, &host.raw_tokens, x_tol))
}

fn is_attached_script_token(tok: &TokenRun, host_tokens: &[TokenRun], x_tol: f32) -> bool {
    let trimmed = tok.text.trim();
    let non_ws = trimmed.chars().filter(|&c| !is_pdf_whitespace(c)).count();
    if non_ws == 0 || non_ws > 6 || trimmed.split_whitespace().count() > 2 {
        return false;
    }
    let looks_script = trimmed.chars().all(|c| {
        c.is_ascii_alphanumeric()
            || matches!(
                c,
                '+' | '-' | '−' | '–' | '*' | '∗' | '†' | '‡' | '°' | '◦' | '∘' | '˙' | '∧'
                    | '%' | '\'' | '′' | '(' | ')' | ',' | '.' | '/' | '·' | '×' | '∞'
                    | '®' | '™'
                    | 'α'..='ω' | 'Α'..='Ω'
            )
    });
    looks_script
        && host_tokens.iter().any(|h| {
            tok.bbox.left.0 <= h.bbox.right.0 + x_tol && tok.bbox.right.0 >= h.bbox.left.0 - x_tol
        })
}

fn absorb_script_into_host(host: &mut RowBand, script: RowBand) {
    host.top_y = host.top_y.max(script.top_y);
    host.bottom_y = host.bottom_y.min(script.bottom_y);
    host.raw_tokens.extend(script.raw_tokens);
    rebuild_band_runs_from_raw(host);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct HeaderColSpan {
    pub start_col: usize,
    pub end_col: usize,
}

#[derive(Clone, Copy, Debug)]
struct RecordGapLimit(f32);

pub(super) fn collapse_centered_multirow_headers(
    bands: &mut Vec<RowBand>,
    mut header_rows: usize,
    cols: &[ColInterval],
    sub_rules: &[HorizontalRule],
) -> usize {
    header_rows = collapse_single_tier_wrapped_header(bands, header_rows, cols, sub_rules, false);
    if header_rows < 3 || cols.len() < 2 || header_rows > bands.len() {
        return header_rows;
    }
    let mut changed = true;
    while changed && header_rows >= 3 {
        changed = false;
        for mid in 1..header_rows - 1 {
            if is_centered_header_multirow_band(&bands[..header_rows], mid, cols, sub_rules) {
                let centered = bands.remove(mid);
                let next_top = bands[mid].top_y;
                merge_centered_band_into_upper(&mut bands[mid - 1], centered, next_top);
                header_rows -= 1;
                changed = true;
                break;
            }
        }
    }
    header_rows
}

pub(super) fn collapse_single_tier_wrapped_header(
    bands: &mut Vec<RowBand>,
    header_rows: usize,
    cols: &[ColInterval],
    sub_rules: &[HorizontalRule],
    in_shaded_header: bool,
) -> usize {
    if !(2..=6).contains(&header_rows) || header_rows > bands.len() || cols.len() < 2 {
        return header_rows;
    }
    let header = &bands[..header_rows];
    if header_has_internal_sub_rule(header, sub_rules)
        || header_has_multilevel_parent_span(header, cols)
        || !is_single_tier_wrapped_header(header, cols, in_shaded_header)
    {
        return header_rows;
    }
    let drained: Vec<RowBand> = bands.drain(0..header_rows).collect();
    let refs: Vec<&RowBand> = drained.iter().collect();
    let merged = merge_row_band_slice(&refs);
    bands.insert(0, merged);
    1
}

pub(super) fn detect_unruled_centered_header_rows(
    bands: &[RowBand],
    cols: &[ColInterval],
) -> usize {
    if bands.len() < 4 || cols.len() < 3 {
        return 1;
    }
    let max_scan = 5.min(bands.len().saturating_sub(2));
    let Some(first_data) = (2..=max_scan).find(|&idx| {
        band_is_numeric_data_row(&bands[idx], cols)
            && bands
                .get(idx + 1)
                .is_some_and(|next| band_is_numeric_data_row(next, cols))
    }) else {
        return 1;
    };
    let prefix = &bands[..first_data];
    if prefix.iter().any(|b| count_numeric_runs(b) >= 2) {
        return 1;
    }
    if header_has_multilevel_parent_span(prefix, cols) {
        return 1;
    }
    if has_vertically_centered_col(prefix, cols) && header_bands_compact(prefix) {
        first_data
    } else {
        1
    }
}

fn band_is_numeric_data_row(band: &RowBand, cols: &[ColInterval]) -> bool {
    count_occupied_cols(band, cols) >= 3.min(cols.len()) && count_numeric_runs(band) >= 2
}

fn count_numeric_runs(band: &RowBand) -> usize {
    band.runs
        .iter()
        .filter(|r| looks_numeric_or_quantity_cell(r.text.trim()))
        .count()
}

fn header_has_internal_sub_rule(header: &[RowBand], sub_rules: &[HorizontalRule]) -> bool {
    let (Some(first), Some(last)) = (header.first(), header.last()) else {
        return false;
    };
    sub_rules
        .iter()
        .any(|sr| sr.y < first.top_y - 0.5 && sr.y > last.bottom_y + 0.5)
}

fn header_bands_compact(header: &[RowBand]) -> bool {
    header.windows(2).all(|w| {
        let fs = w[0].font_size.max(w[1].font_size).max(6.0);
        let dy = (w[0].baseline - w[1].baseline).max(0.0);
        dy <= fs * 1.95
    })
}

fn is_single_tier_wrapped_header(
    header: &[RowBand],
    cols: &[ColInterval],
    in_shaded_header: bool,
) -> bool {
    if !header_bands_compact(header) {
        return false;
    }
    let occ_per_band: Vec<Vec<usize>> = header
        .iter()
        .map(|b| occupied_col_indices(b, cols))
        .collect();
    let max_single = occ_per_band.iter().map(Vec::len).max().unwrap_or(0);
    let mut union_mask = vec![false; cols.len()];
    for occ in &occ_per_band {
        for &c in occ {
            union_mask[c] = true;
        }
    }
    let union_cols = union_mask.iter().filter(|&&v| v).count();
    if union_cols < 2 {
        return false;
    }
    if has_vertically_centered_col(header, cols) {
        return true;
    }
    if in_shaded_header && union_cols >= max_single {
        return true;
    }
    header.len() <= 3 && union_cols > max_single && max_single < cols.len()
}

fn has_vertically_centered_col(header: &[RowBand], cols: &[ColInterval]) -> bool {
    if header.len() < 3 {
        return false;
    }
    let first = occupied_col_indices(&header[0], cols);
    let last = occupied_col_indices(&header[header.len() - 1], cols);
    (0..cols.len()).any(|c| {
        !first.contains(&c)
            && !last.contains(&c)
            && header[1..header.len() - 1]
                .iter()
                .any(|b| band_occupies_col(b, cols[c]))
    })
}

pub(super) fn header_has_multilevel_parent_span(header: &[RowBand], cols: &[ColInterval]) -> bool {
    if header.len() < 2 || cols.len() < 2 {
        return false;
    }
    let top = &header[0];
    if count_numeric_runs(top) > 0 {
        return false;
    }
    if top.runs.len() == 1 {
        let r = &top.runs[0];
        let covered = cols
            .iter()
            .filter(|c| r.bbox.right.0 > c.left + 2.0 && r.bbox.left.0 < c.right - 2.0)
            .count();
        if covered >= 2 {
            return true;
        }
    }
    let next = &header[1];
    if top
        .runs
        .iter()
        .enumerate()
        .any(|(idx, run)| infer_unruled_parent_col_span(run, idx, &top.runs, next, cols).is_some())
    {
        return true;
    }
    if header.len() >= 3 {
        let bottom = header.last().unwrap();
        if top.runs.iter().enumerate().any(|(idx, run)| {
            infer_unruled_parent_col_span(run, idx, &top.runs, bottom, cols).is_some()
        }) {
            return true;
        }
        return top_has_centered_parent_over_bottom(top, bottom, cols);
    }
    false
}

fn top_has_centered_parent_over_bottom(
    top: &RowBand,
    bottom: &RowBand,
    cols: &[ColInterval],
) -> bool {
    let top_occ = occupied_col_indices(top, cols);
    let bot_occ = occupied_col_indices(bottom, cols);
    if top_occ.is_empty() || bot_occ.len() < 2 || bot_occ.len() <= top_occ.len() {
        return false;
    }
    for run in &top.runs {
        let rcx = run.bbox.center().0.0;
        let Some(c_mid) = (0..cols.len()).min_by(|&a, &b| {
            (cols[a].center() - rcx)
                .abs()
                .total_cmp(&(cols[b].center() - rcx).abs())
        }) else {
            continue;
        };
        let mut s = c_mid;
        while s > 0 && !top_occ.contains(&(s - 1)) && bot_occ.contains(&(s - 1)) {
            s -= 1;
        }
        let mut e = c_mid;
        while e + 1 < cols.len() && !top_occ.contains(&(e + 1)) && bot_occ.contains(&(e + 1)) {
            e += 1;
        }
        if e > s && (s..=e).all(|c| bot_occ.contains(&c)) {
            let group_center = 0.5 * (cols[s].left + cols[e].right);
            let group_w = (cols[e].right - cols[s].left).max(1.0);
            if (rcx - group_center).abs() <= group_w * 0.25 {
                return true;
            }
        }
    }
    false
}

pub(super) fn infer_unruled_parent_col_span(
    run: &TokenRun,
    run_idx: usize,
    top_runs: &[TokenRun],
    next_band: &RowBand,
    cols: &[ColInterval],
) -> Option<HeaderColSpan> {
    if cols.len() < 2 || looks_numeric_or_quantity_cell(run.text.trim()) {
        return None;
    }
    if let Some(span) = physical_parent_col_span(run, next_band, cols) {
        return Some(span);
    }
    let rcx = run.bbox.center().0.0;
    let start_col = (0..cols.len()).min_by(|&a, &b| {
        (cols[a].center() - rcx)
            .abs()
            .total_cmp(&(cols[b].center() - rcx).abs())
    })?;
    if !band_occupies_col(next_band, cols[start_col]) {
        return None;
    }
    let end_col = extend_unruled_parent_end_col(run_idx, start_col, top_runs, next_band, cols);
    if end_col <= start_col {
        return None;
    }
    let group_left = cols[start_col].left;
    let group_right = cols[end_col].right;
    let group_center = 0.5 * (group_left + group_right);
    let group_w = (group_right - group_left).max(1.0);
    let centered_over_group = (rcx - group_center).abs() <= group_w * 0.36
        || (rcx >= cols[start_col].center() - 4.0 && rcx <= cols[end_col].center() + 4.0);
    let sub_labels_sibling = (start_col..=end_col).all(|c| {
        next_band.runs.iter().any(|r| {
            r.bbox.right.0 >= cols[c].left - 1.0
                && r.bbox.left.0 <= cols[c].right + 1.0
                && is_sub_header_label(r.text.trim())
        })
    });
    if centered_over_group && (sub_labels_sibling || (rcx - group_center).abs() <= group_w * 0.22) {
        Some(HeaderColSpan { start_col, end_col })
    } else {
        None
    }
}

fn physical_parent_col_span(
    run: &TokenRun,
    next_band: &RowBand,
    cols: &[ColInterval],
) -> Option<HeaderColSpan> {
    let s = (0..cols.len()).find(|&c| run.bbox.left.0 < cols[c].right - 1.0)?;
    let e = (0..cols.len())
        .rev()
        .find(|&c| run.bbox.right.0 > cols[c].left + 1.0)?;
    (e > s && (s..=e).all(|c| band_occupies_col(next_band, cols[c]))).then_some(HeaderColSpan {
        start_col: s,
        end_col: e,
    })
}

fn extend_unruled_parent_end_col(
    run_idx: usize,
    start_col: usize,
    top_runs: &[TokenRun],
    next_band: &RowBand,
    cols: &[ColInterval],
) -> usize {
    let next_run_left = top_runs
        .get(run_idx + 1)
        .map_or(f32::INFINITY, |nr| nr.bbox.left.0);
    let mut end_col = start_col;
    while end_col + 1 < cols.len() {
        let cand = end_col + 1;
        let occupied_in_top = top_runs.iter().enumerate().any(|(j, other)| {
            j != run_idx
                && other.bbox.right.0 >= cols[cand].left - 1.0
                && other.bbox.left.0 <= cols[cand].right + 1.0
        });
        if occupied_in_top
            || cols[cand].center() >= next_run_left - 2.0
            || !band_occupies_col(next_band, cols[cand])
        {
            break;
        }
        end_col = cand;
    }
    end_col
}

fn is_sub_header_label(text: &str) -> bool {
    let t = text.trim();
    if t.is_empty() || t.chars().count() > 16 {
        return false;
    }
    let bytes = t.as_bytes();
    let looks_year = bytes.len() >= 4
        && bytes.len() <= 6
        && ((bytes[0] == b'1' && bytes[1] == b'9') || (bytes[0] == b'2' && bytes[1] == b'0'))
        && bytes[2].is_ascii_digit()
        && bytes[3].is_ascii_digit();
    looks_year
        || t.contains("同比")
        || t.contains("环比")
        || t.contains("累计")
        || t.contains('%')
        || t.chars().count() <= 8
}

fn is_centered_header_multirow_band(
    header: &[RowBand],
    mid: usize,
    cols: &[ColInterval],
    sub_rules: &[HorizontalRule],
) -> bool {
    let prev = &header[mid - 1];
    let curr = &header[mid];
    let next = &header[mid + 1];
    let occ_curr = occupied_col_indices(curr, cols);
    if occ_curr.is_empty() || occ_curr.len() >= cols.len() {
        return false;
    }
    let occ_prev = header_occupied_col_indices(prev, cols, sub_rules);
    let occ_next = occupied_col_indices(next, cols);
    if occ_prev.is_empty() || occ_next.is_empty() {
        return false;
    }
    let disjoint_prev = occ_curr.iter().all(|c| !occ_prev.contains(c));
    let disjoint_next = occ_curr.iter().all(|c| !occ_next.contains(c));
    if !disjoint_prev || !disjoint_next {
        return false;
    }
    let gap_up = prev.baseline - curr.baseline;
    let gap_dn = curr.baseline - next.baseline;
    let total = prev.baseline - next.baseline;
    let fs = prev.font_size.max(next.font_size).max(6.0);
    if gap_up <= 0.5 || gap_dn <= 0.5 || total > fs * 4.8 {
        return false;
    }
    if gap_up > total * 0.80 || gap_dn > total * 0.80 {
        return false;
    }
    let blocked_by_sub_rule = occ_curr.iter().any(|&c| {
        let cx = cols[c].center();
        sub_rules.iter().any(|sr| {
            sr.y < prev.top_y && sr.y > next.bottom_y && sr.left <= cx + 2.0 && sr.right >= cx - 2.0
        })
    });
    !blocked_by_sub_rule
}

fn header_occupied_col_indices(
    band: &RowBand,
    cols: &[ColInterval],
    sub_rules: &[HorizontalRule],
) -> Vec<usize> {
    let mut occ = occupied_col_indices(band, cols);
    for run in &band.runs {
        let rcx = run.bbox.center().0.0;
        if let Some(sr) = sub_rules.iter().find(|sr| {
            rcx >= sr.left - 4.0
                && rcx <= sr.right + 4.0
                && sr.y < run.bbox.bottom.0 + 2.0
                && sr.y > run.bbox.bottom.0 - run.font_size * 2.5
        }) {
            for (c, col) in cols.iter().enumerate() {
                if col.center() >= sr.left - 4.0
                    && col.center() <= sr.right + 4.0
                    && !occ.contains(&c)
                {
                    occ.push(c);
                }
            }
            continue;
        }
        if let Some((best, _)) = cols.iter().enumerate().min_by(|(_, a), (_, b)| {
            (a.center() - rcx)
                .abs()
                .total_cmp(&(b.center() - rcx).abs())
        }) && !occ.contains(&best)
        {
            occ.push(best);
        }
    }
    occ.sort_unstable();
    occ
}

fn merge_centered_band_into_upper(upper: &mut RowBand, centered: RowBand, next_top: f32) {
    upper.top_y = upper.top_y.max(centered.top_y);
    let safe_bottom = centered.bottom_y.max(next_top + 0.5);
    upper.bottom_y = upper.bottom_y.min(safe_bottom);
    upper.runs.extend(centered.runs);
    upper
        .runs
        .sort_by(|a, b| a.bbox.left.0.total_cmp(&b.bbox.left.0));
    upper.raw_tokens.extend(centered.raw_tokens);
    upper
        .raw_tokens
        .sort_by(|a, b| a.bbox.left.0.total_cmp(&b.bbox.left.0));
}

pub(super) fn absorb_centered_body_multirow_bands(
    bands: &mut Vec<RowBand>,
    header_rows: usize,
    cols: &[ColInterval],
) -> Vec<GroupRowSpan> {
    if cols.len() < 3 || bands.len() <= header_rows + 2 {
        return Vec::new();
    }
    let median_gap = body_primary_median_gap(&bands[header_rows..], cols);
    if median_gap <= 1.0 {
        return Vec::new();
    }
    let mut group_spans: Vec<GroupRowSpan> = Vec::new();
    let mut i = header_rows + 1;
    while i + 1 < bands.len() {
        let Some(occ) = detect_centered_body_label_cols(bands, i, cols, median_gap) else {
            i += 1;
            continue;
        };
        let min_start = group_spans
            .iter()
            .filter(|s| occ.contains(&s.col))
            .map(|s| s.start_row + s.row_span)
            .fold(header_rows, usize::max);
        if i <= min_start {
            i += 1;
            continue;
        }
        let (start_row, row_span) = compute_centered_body_span(bands, min_start, i, &occ, cols);
        bands.remove(i);
        for col in occ {
            group_spans.push(GroupRowSpan {
                start_row,
                row_span,
                col,
            });
        }
    }
    group_spans
}

fn body_primary_median_gap(body: &[RowBand], cols: &[ColInterval]) -> f32 {
    let primary_ys: Vec<f32> = body
        .iter()
        .filter(|b| count_occupied_cols(b, cols) >= 2)
        .map(|b| b.baseline)
        .collect();
    if primary_ys.len() < 2 {
        return 0.0;
    }
    let mut gaps: Vec<f32> = primary_ys
        .windows(2)
        .map(|w| (w[0] - w[1]).max(0.0))
        .filter(|&g| g > 0.5)
        .collect();
    if gaps.is_empty() {
        return 0.0;
    }
    gaps.sort_by(f32::total_cmp);
    gaps[gaps.len() / 2]
}

fn detect_centered_body_label_cols(
    bands: &[RowBand],
    idx: usize,
    cols: &[ColInterval],
    median_gap: f32,
) -> Option<Vec<usize>> {
    let prev = &bands[idx - 1];
    let curr = &bands[idx];
    let next = &bands[idx + 1];
    let occ = occupied_col_indices(curr, cols);
    if occ.is_empty() || occ.len() > 2 || !occ.iter().all(|&c| c <= 1) {
        return None;
    }
    let prev_occ = occupied_col_indices(prev, cols);
    let next_occ = occupied_col_indices(next, cols);
    if prev_occ.len() < 2 || next_occ.len() < 2 {
        return None;
    }
    if occ
        .iter()
        .any(|c| prev_occ.contains(c) || next_occ.contains(c))
    {
        return None;
    }
    let gap_up = prev.baseline - curr.baseline;
    let gap_dn = curr.baseline - next.baseline;
    let max_half = median_gap * 0.82;
    if gap_up <= 0.5 || gap_dn <= 0.5 || gap_up > max_half || gap_dn > max_half {
        return None;
    }
    if gap_up.min(gap_dn) < gap_up.max(gap_dn) * 0.35 {
        return None;
    }
    Some(occ)
}

fn compute_centered_body_span(
    bands: &[RowBand],
    header_rows: usize,
    centered_idx: usize,
    occ: &[usize],
    cols: &[ColInterval],
) -> (usize, usize) {
    let mut up = 1usize;
    while centered_idx > header_rows + up {
        let candidate = &bands[centered_idx - up - 1];
        let cand_occ = occupied_col_indices(candidate, cols);
        if cand_occ.len() >= 2 && occ.iter().all(|c| !cand_occ.contains(c)) {
            up += 1;
        } else {
            break;
        }
    }
    let mut dn = 1usize;
    while centered_idx + dn + 1 < bands.len() {
        let candidate = &bands[centered_idx + dn + 1];
        let cand_occ = occupied_col_indices(candidate, cols);
        if cand_occ.len() >= 2 && occ.iter().all(|c| !cand_occ.contains(c)) {
            dn += 1;
        } else {
            break;
        }
    }
    let half = up.min(dn);
    let start_row = centered_idx - half;
    let row_span = half * 2;
    (start_row, row_span)
}

pub(super) fn split_grouped_slot_with_multirow(
    slot_bands: &[&RowBand],
    cols: &[ColInterval],
    start_row: usize,
) -> (Vec<RowBand>, Vec<GroupRowSpan>) {
    let max_occ = slot_bands
        .iter()
        .map(|b| occupied_col_indices(b, cols).len())
        .max()
        .unwrap_or(0);
    let mut primary: Vec<RowBand> = Vec::new();
    let mut candidates: Vec<(Vec<usize>, &RowBand)> = Vec::new();
    for &band in slot_bands {
        let occ = occupied_col_indices(band, cols);
        let is_low_occ_label = !occ.is_empty()
            && occ.len() <= 2
            && occ.len() < max_occ
            && occ.iter().all(|&c| c <= 1)
            && slot_bands
                .iter()
                .filter(|other| {
                    let o = occupied_col_indices(other, cols);
                    o.len() >= 2 && occ.iter().all(|c| !o.contains(c))
                })
                .count()
                >= 2;
        if occ.len() >= 2 && !is_low_occ_label {
            primary.push(band.clone());
        } else if !occ.is_empty() {
            candidates.push((occ, band));
        }
    }
    if primary.len() < 2 {
        return (vec![merge_row_band_slice(slot_bands)], Vec::new());
    }
    let mut group_spans = Vec::new();
    let mut label_cols = Vec::new();
    for (col, &col_interval) in cols.iter().enumerate() {
        let prim_hits = primary
            .iter()
            .filter(|b| band_occupies_col(b, col_interval))
            .count();
        let cand_hits = candidates.iter().filter(|(o, _)| o.contains(&col)).count();
        let wrapped_label = col == 0
            && prim_hits + cand_hits >= 1
            && ((prim_hits + cand_hits) * 2 <= primary.len()
                || (prim_hits == 0 && cand_hits >= 2 && cand_hits < primary.len())
                || (prim_hits == 2
                    && cand_hits == 0
                    && primary.len() == 2
                    && has_two_record_parenthetical_label(&primary[0], &primary[1], col_interval)))
            && is_compact_group_label(slot_bands, col_interval);
        if (prim_hits == 0 && cand_hits == 1) || wrapped_label {
            group_spans.push(GroupRowSpan {
                start_row,
                row_span: primary.len(),
                col,
            });
            label_cols.push(col);
        } else if col == 0 && prim_hits == 1 && cand_hits == 0 {
            group_spans.push(GroupRowSpan {
                start_row,
                row_span: primary.len(),
                col,
            });
        }
    }
    for (occ, band) in candidates {
        if occ.iter().all(|c| label_cols.contains(c)) {
            continue;
        }
        if let Some(target) = find_owner_record_above(&mut primary, band.baseline) {
            target.bottom_y = target.bottom_y.min(band.bottom_y);
            target.runs.extend(band.runs.iter().cloned());
            target.raw_tokens.extend(band.raw_tokens.iter().cloned());
        }
    }
    (primary, group_spans)
}

pub(super) fn has_two_record_parenthetical_label(
    first: &RowBand,
    second: &RowBand,
    column: ColInterval,
) -> bool {
    !has_parenthetical_label(first, column)
        && has_parenthetical_label(second, column)
        && [first, second].iter().all(|band| {
            band.raw_tokens.iter().any(|token| {
                token.bbox.center().0.0 > column.right && looks_numeric_cell(token.text.trim())
            })
        })
}

fn has_parenthetical_label(band: &RowBand, column: ColInterval) -> bool {
    let mut chars = band
        .raw_tokens
        .iter()
        .filter(|token| {
            let x = token.bbox.center().0.0;
            x >= column.left && x <= column.right
        })
        .flat_map(|token| token.text.chars())
        .filter(|c| !c.is_whitespace());
    if chars.next() != Some('(') {
        return false;
    }
    let mut depth = 1usize;
    let mut alphabetic = false;
    for c in chars {
        if depth == 0 {
            return false;
        }
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => alphabetic |= c.is_alphabetic(),
        }
    }
    depth == 0 && alphabetic
}

fn is_compact_group_label(bands: &[&RowBand], column: ColInterval) -> bool {
    let mut bounds: Option<BBox> = None;
    let mut font = 0.0_f32;
    for token in bands.iter().flat_map(|b| &b.raw_tokens).filter(|t| {
        let x = t.bbox.center().0.0;
        x >= column.left && x <= column.right
    }) {
        if looks_numeric_cell(token.text.trim()) {
            return false;
        }
        bounds = Some(bounds.map_or(token.bbox, |b| b.union(token.bbox)));
        font = font.max(token.font_size);
    }
    let top = bands
        .iter()
        .map(|b| b.top_y)
        .fold(f32::NEG_INFINITY, f32::max);
    let bottom = bands
        .iter()
        .map(|b| b.bottom_y)
        .fold(f32::INFINITY, f32::min);
    bounds.is_some_and(|b| {
        b.height().0 <= font * 3.5 && (b.center().1.0 - (top + bottom) * 0.5).abs() <= font * 1.5
    })
}

pub(super) fn merge_centered_body_sandwich_records(
    bands: &mut Vec<RowBand>,
    header_rows: usize,
    cols: &[ColInterval],
) {
    if cols.len() < 3 || bands.len() < header_rows + 3 {
        return;
    }
    let mut out = Vec::with_capacity(bands.len());
    let drained = std::mem::take(bands);
    let mut i = 0usize;
    while i < drained.len() {
        if i >= header_rows && i + 2 < drained.len() && is_centered_body_sandwich(&drained, i, cols)
        {
            let refs = [&drained[i], &drained[i + 1], &drained[i + 2]];
            out.push(merge_row_band_slice(&refs));
            i += 3;
            continue;
        }
        out.push(drained[i].clone());
        i += 1;
    }
    *bands = out;
}

fn is_centered_body_sandwich(bands: &[RowBand], idx: usize, cols: &[ColInterval]) -> bool {
    let top = &bands[idx];
    let mid = &bands[idx + 1];
    let bot = &bands[idx + 2];
    let occ_top = occupied_col_indices(top, cols);
    let occ_mid = occupied_col_indices(mid, cols);
    let occ_bot = occupied_col_indices(bot, cols);
    if occ_top.is_empty() || occ_mid.is_empty() || occ_bot.is_empty() {
        return false;
    }
    let mid_disjoint = occ_mid
        .iter()
        .all(|c| !occ_top.contains(c) && !occ_bot.contains(c));
    let top_bot_shared = occ_top.iter().any(|c| occ_bot.contains(c));
    if !mid_disjoint || !top_bot_shared {
        return false;
    }
    if count_numeric_runs(bot) >= 2 || occ_mid.iter().all(|&c| c == 0) {
        return false;
    }
    if !occ_top.contains(&0) && !occ_bot.contains(&0) {
        return false;
    }
    let mut union_mask = vec![false; cols.len()];
    for &c in occ_top.iter().chain(&occ_mid).chain(&occ_bot) {
        union_mask[c] = true;
    }
    let union_cols = union_mask.iter().filter(|&&v| v).count();
    let max_part = occ_top.len().max(occ_mid.len()).max(occ_bot.len());
    if union_cols < 3 || union_cols <= max_part {
        return false;
    }
    let dy1 = top.baseline - mid.baseline;
    let dy2 = mid.baseline - bot.baseline;
    let total = dy1 + dy2;
    let fs = top.font_size.max(mid.font_size).max(bot.font_size).max(6.0);
    if dy1 <= 0.5 || dy2 <= 0.5 || dy1 > fs * 1.65 || dy2 > fs * 1.65 || total > fs * 2.75 {
        return false;
    }
    if dy1.min(dy2) < dy1.max(dy2) * 0.35 {
        return false;
    }
    if let Some(after) = bands.get(idx + 3)
        && bot.baseline - after.baseline < total * 0.45
    {
        return false;
    }
    true
}

pub(super) fn merge_bimodal_multiline_records(
    bands: &mut Vec<RowBand>,
    header_rows: usize,
    cols: &[ColInterval],
) {
    if cols.len() < 3 || bands.len() < header_rows + 6 {
        return;
    }
    let body = &bands[header_rows..];
    if has_dense_numeric_records(body, cols.len()) {
        return;
    }
    let Some(limit) = compute_bimodal_wrap_gap_limit(body) else {
        return;
    };
    let numeric_rows = body.iter().filter(|b| count_numeric_runs(b) >= 2).count();
    if numeric_rows * 2 >= body.len() {
        return;
    }
    let col0_rows = body
        .iter()
        .filter(|b| band_occupies_col(b, cols[0]))
        .count();
    let col0_sparse = col0_rows * 2 < body.len();

    let mut out: Vec<RowBand> = Vec::with_capacity(bands.len());
    let mut last_baseline: Option<f32> = None;
    for (idx, band) in std::mem::take(bands).into_iter().enumerate() {
        if idx > header_rows
            && let Some(prev_base) = last_baseline
            && let Some(prev) = out.last_mut()
            && should_merge_bimodal_continuation(prev, &band, prev_base, limit, cols, col0_sparse)
        {
            last_baseline = Some(band.baseline);
            prev.bottom_y = prev.bottom_y.min(band.bottom_y);
            prev.runs.extend(band.runs);
            prev.raw_tokens.extend(band.raw_tokens);
            continue;
        }
        last_baseline = Some(band.baseline);
        out.push(band);
    }
    *bands = out;
}

fn compute_bimodal_wrap_gap_limit(body: &[RowBand]) -> Option<RecordGapLimit> {
    let mut gaps: Vec<f32> = body
        .windows(2)
        .map(|w| (w[0].baseline - w[1].baseline).max(0.0))
        .filter(|&g| g > 0.5)
        .collect();
    if gaps.len() < 5 {
        return None;
    }
    gaps.sort_by(f32::total_cmp);
    let tight_gap = gaps[gaps.len() / 4];
    if tight_gap <= 1.0 {
        return None;
    }
    let large_gaps = gaps
        .iter()
        .filter(|&&g| g >= tight_gap * 1.45 && g >= tight_gap + 4.0)
        .count();
    let tight_count = gaps.iter().filter(|&&g| g <= tight_gap * 1.25).count();
    if large_gaps < 2 || tight_count * 10 < gaps.len() * 4 {
        return None;
    }
    Some(RecordGapLimit((tight_gap * 1.35).min(tight_gap + 5.5)))
}

fn should_merge_bimodal_continuation(
    prev: &RowBand,
    curr: &RowBand,
    prev_base: f32,
    limit: RecordGapLimit,
    cols: &[ColInterval],
    col0_sparse: bool,
) -> bool {
    let gap = (prev_base - curr.baseline).max(0.0);
    if gap > limit.0 || count_numeric_runs(curr) >= 2 {
        return false;
    }
    let has_col0 = band_occupies_col(curr, cols[0]);
    if has_col0 {
        if col0_sparse {
            return false;
        }
        let col0_lower = curr.runs.iter().any(|r| {
            r.bbox.right.0 >= cols[0].left - 1.0
                && r.bbox.left.0 <= cols[0].right + 1.0
                && r.text.trim().chars().next().is_some_and(char::is_lowercase)
        });
        if !col0_lower {
            return false;
        }
    }
    let has_continuation_cue = curr.runs.iter().any(|r| {
        let t = r.text.trim();
        t.chars()
            .next()
            .is_some_and(|c| c.is_lowercase() || matches!(c, '•' | '·' | '-' | '–' | '('))
    });
    let shared_text_cols = cols
        .iter()
        .filter(|&&c| band_occupies_col(prev, c) && band_occupies_col(curr, c))
        .count();
    has_continuation_cue || shared_text_cols >= 2
}

pub(super) fn merge_zebra_block_multiline_records(
    bands: &mut Vec<RowBand>,
    header_rows: usize,
    cols: &[ColInterval],
    rects: &[FilledRect],
) {
    if cols.len() < 3 || bands.len() < header_rows + 5 || rects.is_empty() {
        return;
    }
    let body = &bands[header_rows..];
    let numeric_rows = body.iter().filter(|b| count_numeric_runs(b) >= 2).count();
    if numeric_rows * 2 >= body.len() {
        return;
    }
    let table_left = cols.first().map_or(0.0, |c| c.left);
    let table_right = cols.last().map_or(0.0, |c| c.right);
    let table_w = (table_right - table_left).max(1.0);
    let pitch = median_body_baseline_pitch(body);
    if pitch <= 1.0 {
        return;
    }
    let blocks =
        collect_multiline_zebra_blocks(body, rects, table_left, table_right, table_w, pitch);
    if blocks.len() < 2 {
        return;
    }
    let mut out: Vec<RowBand> = Vec::with_capacity(bands.len());
    let mut prev_zone: Option<i32> = None;
    for (idx, band) in std::mem::take(bands).into_iter().enumerate() {
        let cy = 0.5 * (band.top_y + band.bottom_y);
        let zone = zebra_zone_id(cy, &blocks);
        if idx > header_rows
            && prev_zone == Some(zone)
            && let Some(prev) = out.last_mut()
            && should_merge_zebra_zone_continuation(&band, cols)
        {
            prev.bottom_y = prev.bottom_y.min(band.bottom_y);
            prev.runs.extend(band.runs);
            prev.raw_tokens.extend(band.raw_tokens);
            continue;
        }
        prev_zone = Some(zone);
        out.push(band);
    }
    *bands = out;
}

fn median_body_baseline_pitch(body: &[RowBand]) -> f32 {
    let mut gaps: Vec<f32> = body
        .windows(2)
        .map(|w| (w[0].baseline - w[1].baseline).max(0.0))
        .filter(|&g| g > 0.5)
        .collect();
    if gaps.is_empty() {
        return 0.0;
    }
    gaps.sort_by(f32::total_cmp);
    gaps[gaps.len() / 2]
}

fn collect_multiline_zebra_blocks(
    body: &[RowBand],
    rects: &[FilledRect],
    table_left: f32,
    table_right: f32,
    table_w: f32,
    pitch: f32,
) -> Vec<(f32, f32)> {
    let top_y = body.first().map_or(0.0, |b| b.top_y) + 4.0;
    let bot_y = body.last().map_or(0.0, |b| b.bottom_y) - 4.0;
    let mut blocks: Vec<(f32, f32)> = Vec::new();
    for rect in rects {
        if rect.color_uncertain
            || rect.fill_color.is_transparent()
            || (rect.fill_color.r >= 248 && rect.fill_color.g >= 248 && rect.fill_color.b >= 248)
        {
            continue;
        }
        let rb = rect.bbox;
        let ov_x = (rb.right.0.min(table_right) - rb.left.0.max(table_left)).max(0.0);
        if ov_x < table_w * 0.80
            || rb.height().0 < pitch * 2.2
            || rb.top.0 > top_y
            || rb.bottom.0 < bot_y
        {
            continue;
        }
        let inside = body
            .iter()
            .filter(|b| {
                let cy = 0.5 * (b.top_y + b.bottom_y);
                cy <= rb.top.0 + 1.0 && cy >= rb.bottom.0 - 1.0
            })
            .count();
        if inside >= 2 {
            blocks.push((rb.bottom.0, rb.top.0));
        }
    }
    blocks.sort_by(|a, b| b.1.total_cmp(&a.1));
    blocks
}

fn zebra_zone_id(cy: f32, blocks: &[(f32, f32)]) -> i32 {
    for (i, &(bot, top)) in blocks.iter().enumerate() {
        if cy > top + 1.0 {
            return (i as i32) * 2;
        }
        if cy >= bot - 1.0 {
            return (i as i32) * 2 + 1;
        }
    }
    (blocks.len() as i32) * 2
}

fn should_merge_zebra_zone_continuation(curr: &RowBand, cols: &[ColInterval]) -> bool {
    if count_numeric_runs(curr) >= 2 {
        return false;
    }
    if band_occupies_col(curr, cols[0]) {
        return false;
    }
    let starts_new_labeled_item = curr.runs.iter().any(|r| {
        let cx = r.bbox.center().0.0;
        if cx < cols[1].left - 2.0 || cx > cols[1].right + 2.0 {
            return false;
        }
        let t = r.text.trim();
        t.ends_with(':') && t.chars().any(|c| c.is_ascii_digit())
    });
    !starts_new_labeled_item
}
