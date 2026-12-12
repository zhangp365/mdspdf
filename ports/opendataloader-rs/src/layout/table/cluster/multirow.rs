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

pub(super) fn collapse_centered_multirow_headers(
    bands: &mut Vec<RowBand>,
    mut header_rows: usize,
    cols: &[ColInterval],
    sub_rules: &[HorizontalRule],
) -> usize {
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
        if prim_hits == 0 && cand_hits == 1 {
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
