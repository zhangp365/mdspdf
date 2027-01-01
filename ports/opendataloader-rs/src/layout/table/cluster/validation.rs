// SPDX-License-Identifier: MPL-2.0
// Derived in part from veraPDF-wcag-algs (https://github.com/veraPDF/veraPDF-wcag-algs),
// licensed under MPL-2.0 (see LICENSE-MPL-2.0).

use super::*;

pub(super) fn has_dense_numeric_records(bands: &[RowBand], columns: usize) -> bool {
    columns >= 6
        && bands
            .iter()
            .filter(|band| {
                band.raw_tokens
                    .iter()
                    .filter(|token| looks_numeric_or_quantity_cell(token.text.trim()))
                    .count()
                    >= columns - 2
            })
            .count()
            >= 3
}

pub(super) fn passes_table_guardrails(
    bands: &[RowBand],
    cols: &[ColInterval],
    page_width: f32,
    has_horizontal_rules: bool,
) -> bool {
    if bands.len() < 2 || cols.len() < 2 {
        return false;
    }
    if !has_horizontal_rules && cols.len() == 2 && bands.len() < 3 {
        return false;
    }
    if !cols_have_valid_gaps(bands, cols, has_horizontal_rules) {
        return false;
    }
    let multi_col_rows = bands
        .iter()
        .filter(|b| count_occupied_cols(b, cols) >= 2)
        .count();
    let required_pct = if has_horizontal_rules { 50 } else { 70 };
    let blank_form = has_horizontal_rules
        && bands.len() >= 3
        && bands[0].runs.len() == cols.len()
        && bands[0].runs.iter().all(|r| r.is_bold)
        && bands[1..].iter().all(|b| {
            b.runs.len() == 1
                && band_occupies_col(b, cols[0])
                && b.runs[0].bbox.width().0 < cols[0].width() + 2.0
        });
    if multi_col_rows * 100 < bands.len() * required_pct && !blank_form {
        return false;
    }
    if !check_rows_monotonic(bands) {
        return false;
    }
    if cols.len() == 2
        && ((looks_like_two_col_list(bands, cols)
            && (!has_horizontal_rules || !has_tabular_two_col_signal(bands, cols)))
            || looks_like_numbered_code_listing(bands, cols))
    {
        return false;
    }
    if looks_like_multi_col_prose(bands, cols, page_width, has_horizontal_rules) {
        return false;
    }
    if looks_like_toc_leader_block(bands)
        || has_math_matrix_delimiters(bands)
        || looks_like_math_equation_block(bands, cols, has_horizontal_rules)
        || looks_like_rotated_chart_axis_table(bands, cols)
        || looks_like_bullet_column_layout(bands, cols)
    {
        return false;
    }
    if all_bands_numeric(bands) && (bands.len() <= 2 || !has_column_alignment(bands, cols)) {
        return false;
    }
    if !has_horizontal_rules {
        let min_fill = if is_structured_sparse_ledger(bands, cols, multi_col_rows) {
            0.36
        } else {
            0.5
        };
        if (cell_fill_ratio(bands, cols) < min_fill && !has_marker_matrix_evidence(bands, cols))
            || !has_column_alignment(bands, cols)
        {
            return false;
        }
    }
    if has_horizontal_rules
        && bands.len() <= 3
        && cols.len() <= 2
        && !has_column_alignment(bands, cols)
    {
        return false;
    }
    true
}

pub(super) fn has_math_matrix_delimiters(bands: &[RowBand]) -> bool {
    let mut hits = 0usize;
    for band in bands {
        for run in &band.runs {
            hits += run
                .text
                .chars()
                .filter(|&c| crate::layout::text_utils::is_tall_math_delimiter(c))
                .count();
            if hits >= 2 {
                return true;
            }
        }
    }
    false
}

pub(super) fn looks_like_bullet_column_layout(bands: &[RowBand], cols: &[ColInterval]) -> bool {
    if cols.len() < 3 || bands.len() < 6 || cols[0].width() < 120.0 {
        return false;
    }
    let mut col0_rows = 0usize;
    let mut bullet_rows = 0usize;
    for band in bands {
        let Some(first) = band
            .runs
            .iter()
            .find(|r| r.bbox.center().0.0 <= cols[0].right + 2.0 && !r.text.trim().is_empty())
        else {
            continue;
        };
        col0_rows += 1;
        let t = first.text.trim_start();
        if t.starts_with(['•', '▪', '◦', '‣', '–', '-'])
            && t.chars().nth(1).is_some_and(char::is_whitespace)
        {
            bullet_rows += 1;
        }
    }
    if col0_rows < 6 || bullet_rows < 4 || bullet_rows * 10 < col0_rows * 3 {
        return false;
    }
    let right_numeric_cols = cols[1..]
        .iter()
        .filter(|&&c| column_is_numeric(bands, c))
        .count();
    let narrow_right_cols = cols[1..].iter().filter(|c| c.width() < 35.0).count();
    right_numeric_cols == 0 || (narrow_right_cols >= 2 && cell_fill_ratio(bands, cols) < 0.72)
}

pub(super) fn looks_like_toc_leader_block(bands: &[RowBand]) -> bool {
    if bands.len() < 2 {
        return false;
    }
    let leader_rows = bands
        .iter()
        .filter(|band| band_has_dot_leader(band))
        .count();
    (leader_rows >= 2 && leader_rows * 10 >= bands.len() * 5)
        || (leader_rows >= 3 && leader_rows * 10 >= bands.len() * 4)
}

fn looks_like_math_equation_block(
    bands: &[RowBand],
    cols: &[ColInterval],
    has_horizontal_rules: bool,
) -> bool {
    if has_horizontal_rules || bands.len() > 5 || cols.len() < 2 {
        return false;
    }
    let mut math_ops = 0usize;
    let mut big_ops = 0usize;
    let mut short_runs = 0usize;
    let mut total_runs = 0usize;
    for band in bands {
        for run in &band.runs {
            let trimmed = run.text.trim();
            if trimmed.is_empty() {
                continue;
            }
            total_runs += 1;
            if trimmed.chars().count() <= 3 {
                short_runs += 1;
            }
            for ch in trimmed.chars() {
                if matches!(ch, '∑' | '∫' | '∏') {
                    big_ops += 1;
                    math_ops += 1;
                } else if matches!(
                    ch,
                    '=' | '≤' | '≥' | '≠' | '≈' | '≡' | '∈' | '⊆' | '∥' | '⇒'
                ) {
                    math_ops += 1;
                }
            }
        }
    }
    if total_runs == 0 {
        return false;
    }
    let mostly_short = short_runs * 2 >= total_runs;
    (big_ops >= 1 && (math_ops >= 2 || mostly_short))
        || (math_ops >= 2 && mostly_short && cell_fill_ratio(bands, cols) < 0.78)
}

fn looks_like_rotated_chart_axis_table(bands: &[RowBand], cols: &[ColInterval]) -> bool {
    if bands.len() < 4 || cols.len() < 2 || cols.len() > 4 {
        return false;
    }
    let mut fragment_runs = 0usize;
    let mut numeric_runs = 0usize;
    for band in bands {
        for run in &band.runs {
            let t = run.text.trim();
            if t.is_empty() {
                continue;
            }
            if looks_numeric_cell(t) {
                numeric_runs += 1;
            } else if is_unbalanced_axis_fragment(t) {
                fragment_runs += 1;
            }
        }
    }
    fragment_runs >= 3 && numeric_runs >= 3 && cell_fill_ratio(bands, cols) < 0.72
}

fn is_unbalanced_axis_fragment(t: &str) -> bool {
    let chars = t.chars().count();
    if chars == 0 || chars > 4 {
        return false;
    }
    let open = t.chars().filter(|&c| matches!(c, '(' | '[')).count();
    let close = t.chars().filter(|&c| matches!(c, ')' | ']')).count();
    open != close || t == "|" || t.ends_with('|')
}

fn band_has_dot_leader(band: &RowBand) -> bool {
    let mut consecutive = 0usize;
    for run in &band.runs {
        for ch in run.text.chars() {
            if matches!(ch, '.' | '·' | '•' | '…' | '．' | '⋯') {
                consecutive += if matches!(ch, '…' | '⋯') { 3 } else { 1 };
                if consecutive >= 5 {
                    return true;
                }
            } else if !is_pdf_whitespace(ch) {
                consecutive = 0;
            }
        }
    }
    false
}

pub(super) fn all_bands_numeric(bands: &[RowBand]) -> bool {
    let mut non_empty = 0usize;
    for band in bands {
        for run in &band.runs {
            let trimmed = run.text.trim();
            if trimmed.is_empty() {
                continue;
            }
            non_empty += 1;
            if !looks_numeric_cell(trimmed) {
                return false;
            }
        }
    }
    non_empty > 0
}

pub(super) fn cell_fill_ratio(bands: &[RowBand], cols: &[ColInterval]) -> f32 {
    let total = (bands.len() * cols.len()).max(1);
    let filled: usize = bands.iter().map(|b| count_occupied_cols(b, cols)).sum();
    filled as f32 / total as f32
}

pub(super) fn is_structured_sparse_ledger(
    bands: &[RowBand],
    cols: &[ColInterval],
    multi_col_rows: usize,
) -> bool {
    if cols.len() < 4 || bands.len() < 5 || multi_col_rows * 100 < bands.len() * 80 {
        return false;
    }
    let numeric_cols = cols
        .iter()
        .filter(|&&col| column_is_numeric(bands, col))
        .count();
    numeric_cols >= 2
}

pub(super) fn looks_like_multi_col_prose(
    bands: &[RowBand],
    cols: &[ColInterval],
    page_width: f32,
    has_horizontal_rules: bool,
) -> bool {
    if cols.len() == 2 && looks_like_two_col_prose(bands, cols, page_width, has_horizontal_rules) {
        return true;
    }
    let wide_threshold = (page_width * 0.24).clamp(120.0, 155.0);
    let mut wide_prose_cols = 0usize;
    let mut very_long_prose_cols = 0usize;
    let mut non_numeric_text_cols = 0usize;
    for &col in cols {
        let (avg_chars, is_prose) = column_text_profile(bands, col);
        if col.width() >= wide_threshold && is_prose && avg_chars >= 14.0 {
            wide_prose_cols += 1;
        }
        if col.width() >= 150.0 && is_prose && avg_chars >= 26.0 {
            very_long_prose_cols += 1;
        }
        if avg_chars >= 8.0 && !column_is_numeric(bands, col) {
            non_numeric_text_cols += 1;
        }
    }
    if wide_prose_cols >= 2 {
        if has_horizontal_rules && cols.len() >= 3 {
            let numeric_cols = cols
                .iter()
                .filter(|&&col| column_is_numeric_or_quantity(bands, col))
                .count();
            if numeric_cols >= 2 || numeric_cols * 2 >= cols.len() {
                return false;
            }
        }
        return true;
    }
    let cjk_stats = count_cjk_prose_columns(bands, cols);
    if !has_horizontal_rules
        && cols.len() >= 3
        && bands.len() >= 6
        && cols
            .iter()
            .filter(|&&col| {
                let (chars, prose) = column_text_profile(bands, col);
                chars >= 18.0 && prose && !column_is_numeric_or_quantity(bands, col)
            })
            .count()
            == cols.len()
    {
        return true;
    }
    if cjk_stats.prose_cols >= 3
        || (cjk_stats.prose_cols >= 2
            && bands.len() >= 8
            && cjk_stats.period_cols >= 2
            && cols.iter().all(|&col| !column_is_numeric(bands, col)))
    {
        return true;
    }
    !has_horizontal_rules
        && bands.len() <= 3
        && very_long_prose_cols >= 1
        && non_numeric_text_cols == cols.len()
        && has_large_cross_col_font_disparity(bands)
}

pub(super) struct CjkProseColumnStats {
    pub(super) prose_cols: usize,
    pub(super) period_cols: usize,
    pub(super) total_punct: usize,
}

pub(super) fn count_cjk_prose_columns(
    bands: &[RowBand],
    cols: &[ColInterval],
) -> CjkProseColumnStats {
    let mut prose_cols = 0usize;
    let mut period_cols = 0usize;
    let mut total_punct = 0usize;
    for col in cols {
        let mut weighted_chars = 0.0f32;
        let mut row_hits = 0usize;
        let mut punct_hits = 0usize;
        let mut period_hits = 0usize;
        for band in bands {
            let mut line_w = 0.0f32;
            for run in &band.runs {
                let cx = run.bbox.center().0.0;
                if cx < col.left - 2.0 || cx > col.right + 2.0 {
                    continue;
                }
                for ch in run.text.chars() {
                    if is_pdf_whitespace(ch) {
                        continue;
                    }
                    let is_cjk = (0x3400..=0x9FFF).contains(&(ch as u32));
                    line_w += if is_cjk { 2.2 } else { 1.0 };
                    if matches!(ch, '。' | '，' | '；' | '？' | '！') {
                        punct_hits += 1;
                        total_punct += 1;
                        if matches!(ch, '。' | '？' | '！') {
                            period_hits += 1;
                        }
                    }
                }
            }
            if line_w > 0.0 {
                weighted_chars += line_w;
                row_hits += 1;
            }
        }
        if row_hits >= 3 && weighted_chars / row_hits as f32 >= 24.0 && punct_hits >= 2 {
            prose_cols += 1;
            if period_hits >= 1 {
                period_cols += 1;
            }
        }
    }
    CjkProseColumnStats {
        prose_cols,
        period_cols,
        total_punct,
    }
}

pub(super) fn column_is_numeric(bands: &[RowBand], col: ColInterval) -> bool {
    let mut total = 0usize;
    let mut numeric = 0usize;
    for band in bands {
        for run in &band.runs {
            let cx = run.bbox.center().0.0;
            if cx >= col.left - 2.0 && cx <= col.right + 2.0 {
                let t = run.text.trim();
                if !t.is_empty() {
                    total += 1;
                    if looks_numeric_cell(t) {
                        numeric += 1;
                    }
                }
            }
        }
    }
    total > 0 && numeric * 2 >= total
}

pub(super) fn has_large_cross_col_font_disparity(bands: &[RowBand]) -> bool {
    bands.iter().any(|b| {
        let mut min_fs = f32::INFINITY;
        let mut max_fs = 0.0f32;
        for run in &b.runs {
            if !run.text.trim().is_empty() && run.font_size > 0.0 {
                min_fs = min_fs.min(run.font_size);
                max_fs = max_fs.max(run.font_size);
            }
        }
        min_fs.is_finite() && max_fs >= min_fs * 1.35
    })
}

pub(super) fn looks_like_numbered_code_listing(bands: &[RowBand], cols: &[ColInterval]) -> bool {
    if cols.len() != 2 || cols[0].width() > 36.0 {
        return false;
    }
    let mut non_empty_left = 0usize;
    let mut numbered_rows = 0usize;
    let mut mono_right_rows = 0usize;
    let mut prev_num: Option<u32> = None;
    let mut has_seq_increment = false;
    for band in bands {
        let left_run = band
            .runs
            .iter()
            .find(|r| r.bbox.center().0.0 <= cols[0].right + 2.0 && !r.text.trim().is_empty());
        let Some(left) = left_run else {
            continue;
        };
        non_empty_left += 1;
        let trimmed = left.text.trim();
        let Ok(num) = trimmed.parse::<u32>() else {
            prev_num = None;
            continue;
        };
        if num == 0 || num > 9999 {
            prev_num = None;
            continue;
        }
        if prev_num.is_some_and(|p| num == p + 1) {
            has_seq_increment = true;
        }
        prev_num = Some(num);
        numbered_rows += 1;
        let right_has_mono = band
            .runs
            .iter()
            .any(|r| r.bbox.center().0.0 >= cols[1].left - 2.0 && r.is_monospace);
        if right_has_mono {
            mono_right_rows += 1;
        }
    }
    numbered_rows >= 2
        && non_empty_left > 0
        && numbered_rows * 10 >= non_empty_left * 8
        && has_seq_increment
        && mono_right_rows * 10 >= numbered_rows * 6
}

pub(super) fn looks_like_math_formula_fragment(
    bbox: BBox,
    bands: &[RowBand],
    page_spans: &[StyledSpan],
) -> bool {
    if bands.len() > 3 || bbox.width().0 > 120.0 {
        return false;
    }
    let mut run_count = 0usize;
    let mut tiny_math_runs = 0usize;
    let mut total_chars = 0usize;
    let mut has_italic_var = false;
    let mut has_symbol_font = false;
    let mut min_fs = f32::INFINITY;
    let mut max_fs = 0.0f32;
    for band in bands {
        for run in &band.runs {
            let trimmed = run.text.trim();
            if trimmed.is_empty() {
                continue;
            }
            let chars: Vec<char> = trimmed.chars().filter(|&c| !is_pdf_whitespace(c)).collect();
            run_count += 1;
            total_chars += chars.len();
            min_fs = min_fs.min(run.font_size);
            max_fs = max_fs.max(run.font_size);
            if run.is_symbol {
                has_symbol_font = true;
            }
            if chars.len() <= 2
                && chars
                    .iter()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '=' | '/' | '^'))
            {
                tiny_math_runs += 1;
                if run.is_italic && chars.iter().any(|c| c.is_ascii_alphabetic()) {
                    has_italic_var = true;
                }
            }
        }
    }
    if run_count == 0 {
        return false;
    }
    let size_spread = min_fs.is_finite() && min_fs > 0.0 && max_fs >= min_fs * 1.25;
    if tiny_math_runs == run_count && (has_italic_var || has_symbol_font || size_spread) {
        return true;
    }
    total_chars <= run_count * 2 && has_adjacent_math_operator(bbox, page_spans)
}

pub(super) fn has_adjacent_math_operator(bbox: BBox, page_spans: &[StyledSpan]) -> bool {
    page_spans.iter().any(|s| {
        if s.is_empty() || s.is_whitespace_only() || !span_is_math_symbol(s) {
            return false;
        }
        let v_overlap = s.bbox.bottom.0 < bbox.top.0 + 4.0 && s.bbox.top.0 > bbox.bottom.0 - 4.0;
        let h_near = s.bbox.right.0 >= bbox.left.0 - 24.0 && s.bbox.left.0 <= bbox.right.0 + 24.0;
        v_overlap && h_near
    })
}

pub(super) fn cols_have_valid_gaps(
    bands: &[RowBand],
    cols: &[ColInterval],
    has_horizontal_rules: bool,
) -> bool {
    let scale = bands
        .iter()
        .map(|b| small_text_scale(b.font_size))
        .fold(1.0_f32, f32::min);
    let min_gap = if has_horizontal_rules {
        MIN_COL_SEPARATOR_GAP * 0.5
    } else {
        MIN_COL_SEPARATOR_GAP
    };
    cols.windows(2).all(|w| {
        let gap = w[1].left - w[0].right;
        gap >= min_gap * scale
            || (gap >= 2.0 * scale && gutter_has_strong_column_anchor(bands, w[0].right, w[1].left))
    })
}

pub(super) fn count_occupied_cols(band: &RowBand, cols: &[ColInterval]) -> usize {
    cols.iter()
        .filter(|col| {
            band.runs
                .iter()
                .any(|r| r.bbox.right.0 >= col.left - 1.0 && r.bbox.left.0 <= col.right + 1.0)
        })
        .count()
}

pub(super) fn check_rows_monotonic(bands: &[RowBand]) -> bool {
    bands
        .windows(2)
        .all(|w| w[0].baseline > w[1].baseline + 0.5)
}

pub(super) fn looks_like_two_col_list(bands: &[RowBand], cols: &[ColInterval]) -> bool {
    let mut label_rows = 0usize;
    let mut total = 0usize;
    for band in bands {
        let Some(first_run) = band
            .runs
            .iter()
            .find(|r| r.bbox.center().0.0 <= cols[0].right + 2.0)
        else {
            continue;
        };
        total += 1;
        let t = first_run.text.trim();
        if is_list_marker_token(t) {
            label_rows += 1;
        }
    }
    total >= 2 && label_rows * 10 >= total * 6
}

pub(super) fn is_list_marker_token(text: &str) -> bool {
    list_labels::is_list_marker_token(text)
}

pub(super) fn looks_like_two_col_prose(
    bands: &[RowBand],
    cols: &[ColInterval],
    page_width: f32,
    has_horizontal_rules: bool,
) -> bool {
    let wide_threshold = (page_width * 0.28).max(150.0);
    let both_wide = cols[0].width() >= wide_threshold && cols[1].width() >= wide_threshold;
    let (avg_chars_0, prose_0) = column_text_profile(bands, cols[0]);
    let (avg_chars_1, prose_1) = column_text_profile(bands, cols[1]);
    if both_wide && avg_chars_0 >= 14.0 && avg_chars_1 >= 14.0 {
        return true;
    }
    if !has_horizontal_rules && prose_0 && prose_1 && avg_chars_0 >= 12.0 && avg_chars_1 >= 12.0 {
        return true;
    }
    if !has_horizontal_rules
        && bands.len() <= 3
        && !has_tabular_two_col_signal(bands, cols)
        && !has_glossary_pair_records(bands, cols, page_width)
    {
        return true;
    }
    false
}

pub(super) fn column_text_profile(bands: &[RowBand], col: ColInterval) -> (f32, bool) {
    let mut char_total = 0usize;
    let mut count = 0usize;
    let mut sentence_like = 0usize;
    for band in bands {
        let mut text = String::new();
        for run in &band.runs {
            let cx = run.bbox.center().0.0;
            if cx >= col.left - 2.0 && cx <= col.right + 2.0 {
                if !text.is_empty() {
                    text.push(' ');
                }
                text.push_str(run.text.trim());
            }
        }
        let non_ws = text.chars().filter(|&c| !is_pdf_whitespace(c)).count();
        if non_ws == 0 {
            continue;
        }
        count += 1;
        char_total += non_ws;
        if non_ws >= 12 && !looks_numeric_cell(&text) {
            sentence_like += 1;
        }
    }
    if count == 0 {
        return (0.0, false);
    }
    (char_total as f32 / count as f32, sentence_like * 2 >= count)
}

pub(super) fn has_tabular_two_col_signal(bands: &[RowBand], cols: &[ColInterval]) -> bool {
    let header_bold = bands[0].runs.iter().all(|r| r.is_bold)
        && bands[1..].iter().any(|b| b.runs.iter().any(|r| !r.is_bold));
    if header_bold {
        return true;
    }
    let col1_numeric = bands[1..]
        .iter()
        .filter(|b| {
            b.runs.iter().any(|r| {
                r.bbox.center().0.0 >= cols[1].left - 2.0 && looks_numeric_cell(r.text.trim())
            })
        })
        .count();
    col1_numeric * 2 >= bands.len().saturating_sub(1)
}

pub(super) fn looks_numeric_cell(text: &str) -> bool {
    let mut digits = 0usize;
    let mut total = 0usize;
    for ch in text.chars() {
        if is_pdf_whitespace(ch) {
            continue;
        }
        total += 1;
        if ch.is_ascii_digit() || ('\u{FF10}'..='\u{FF19}').contains(&ch) {
            digits += 1;
        }
    }
    digits > 0 && digits * 2 >= total
}

pub(super) fn has_column_alignment(bands: &[RowBand], cols: &[ColInterval]) -> bool {
    let mut aligned_cols = 0usize;
    for col in cols {
        let mut lefts = Vec::new();
        let mut rights = Vec::new();
        let mut centers = Vec::new();
        let mut tol = 6.0f32;
        for band in bands {
            let mut l = f32::INFINITY;
            let mut r = f32::NEG_INFINITY;
            for run in &band.runs {
                let cx = run.bbox.center().0.0;
                if cx >= col.left - 2.0 && cx <= col.right + 2.0 {
                    l = l.min(run.bbox.left.0);
                    r = r.max(run.bbox.right.0);
                    tol = (run.font_size * ALIGN_TOL_RATIO).max(4.0);
                }
            }
            if l.is_finite() {
                lefts.push(l);
                rights.push(r);
                centers.push(0.5 * (l + r));
            }
        }
        if lefts.len() < 2 {
            continue;
        }
        let best = best_alignment_ratio(&lefts, tol)
            .max(best_alignment_ratio(&rights, tol))
            .max(best_alignment_ratio(&centers, tol));
        if best >= 0.65 {
            aligned_cols += 1;
        }
    }
    aligned_cols >= cols.len().saturating_sub(1).max(2).min(cols.len())
}

pub(crate) fn best_alignment_ratio(values: &[f32], tol: f32) -> f32 {
    if values.is_empty() {
        return 0.0;
    }
    let best_count = values
        .iter()
        .map(|&anchor| {
            values
                .iter()
                .filter(|&&v| (v - anchor).abs() <= tol)
                .count()
        })
        .max()
        .unwrap_or(0);
    best_count as f32 / values.len() as f32
}

pub(super) fn has_excessive_vertical_gap(bands: &[RowBand], ratio: f32, max_pt: f32) -> bool {
    if bands.windows(2).any(|w| {
        let gap = (w[0].bottom_y - w[1].top_y).max(0.0);
        let limit = (w[0].font_size * ratio).min(max_pt);
        gap > limit
    }) {
        return true;
    }
    if bands.len() < 3 {
        return false;
    }
    let mut pitches: Vec<f32> = bands
        .windows(2)
        .map(|w| (w[0].baseline - w[1].baseline).max(0.0))
        .filter(|&p| p > 1.0)
        .collect();
    if pitches.len() < 2 {
        return false;
    }
    pitches.sort_by(f32::total_cmp);
    let median_pitch = pitches[pitches.len() / 2];
    bands.windows(2).any(|w| {
        let fs = w[0].font_size.max(w[1].font_size).max(6.0);
        let gap = (w[0].bottom_y - w[1].top_y).max(0.0);
        let pitch = (w[0].baseline - w[1].baseline).max(0.0);
        gap >= (fs * 2.8).max(24.0) && pitch >= (median_pitch * 2.4).max(32.0)
    })
}
