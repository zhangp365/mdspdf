// SPDX-License-Identifier: MPL-2.0
// Derived in part from veraPDF-wcag-algs (https://github.com/veraPDF/veraPDF-wcag-algs),
// licensed under MPL-2.0 (see LICENSE-MPL-2.0).

use super::*;

pub(super) fn collect_candidate_horizontal_rules(
    lines: &[VectorLine],
    used_lines: &[bool],
    existing: &TableBordersCollection,
) -> Vec<HorizontalRule> {
    let mut raw: Vec<HorizontalRule> = Vec::new();
    for (idx, vl) in lines.iter().enumerate() {
        if used_lines.get(idx).copied().unwrap_or(false)
            || vl.orientation != LineOrientation::Horizontal
            || vl.thickness.0 > MAX_RULE_THICKNESS
        {
            continue;
        }
        let bbox = vl.bbox();
        if bbox.width().0 < 24.0 || overlaps_collection(bbox, existing) {
            continue;
        }
        raw.push(HorizontalRule {
            y: bbox.center().1.0,
            left: bbox.left.0,
            right: bbox.right.0,
            is_double: false,
            line_indices: vec![idx],
        });
    }
    merge_collinear_and_double_rules(raw)
}

pub(super) fn merge_collinear_and_double_rules(
    mut rules: Vec<HorizontalRule>,
) -> Vec<HorizontalRule> {
    rules.sort_by(|a, b| b.y.total_cmp(&a.y).then_with(|| a.left.total_cmp(&b.left)));
    let mut merged: Vec<HorizontalRule> = Vec::new();
    for rule in rules {
        if let Some(target) = merged.iter_mut().rev().find(|prev| {
            (prev.y - rule.y).abs() <= 1.2
                && rule.left <= prev.right + 4.0
                && prev.left <= rule.right + 4.0
        }) {
            target.left = target.left.min(rule.left);
            target.right = target.right.max(rule.right);
            target.line_indices.extend(rule.line_indices);
            continue;
        }
        merged.push(rule);
    }
    let mut collapsed: Vec<HorizontalRule> = Vec::with_capacity(merged.len());
    for rule in merged {
        if let Some(prev) = collapsed.iter_mut().rev().find(|prev| {
            (prev.y - rule.y).abs() <= DOUBLE_RULE_GAP && rules_horizontally_aligned(prev, &rule)
        }) {
            prev.y = 0.5 * (prev.y + rule.y);
            prev.left = prev.left.min(rule.left);
            prev.right = prev.right.max(rule.right);
            prev.is_double = true;
            prev.line_indices.extend(rule.line_indices);
            continue;
        }
        collapsed.push(rule);
    }
    collapsed
}

pub(super) fn rules_horizontally_aligned(a: &HorizontalRule, b: &HorizontalRule) -> bool {
    let overlap = (a.right.min(b.right) - a.left.max(b.left)).max(0.0);
    let max_w = a.width().max(b.width());
    if max_w <= 0.0 {
        return false;
    }
    (a.left - b.left).abs() <= RULE_EDGE_TOL
        && (a.right - b.right).abs() <= RULE_EDGE_TOL
        && overlap / max_w >= RULE_OVERLAP_MIN_RATIO
}

pub(super) fn group_aligned_full_rules(rules: &[HorizontalRule]) -> Vec<Vec<HorizontalRule>> {
    let full: Vec<&HorizontalRule> = rules
        .iter()
        .filter(|r| r.width() >= MIN_RULE_WIDTH)
        .collect();
    let mut groups: Vec<Vec<HorizontalRule>> = Vec::new();
    for rule in full {
        if let Some(group) = groups
            .iter_mut()
            .find(|g| rules_horizontally_aligned(&g[0], rule))
        {
            group.push(rule.clone());
        } else {
            groups.push(vec![rule.clone()]);
        }
    }
    for group in &mut groups {
        group.sort_by(|a, b| b.y.total_cmp(&a.y));
    }
    groups.retain(|g| g.len() >= 2);
    insert_collinear_cmidrule_dividers(&mut groups, rules);
    groups
}

pub(super) fn insert_collinear_cmidrule_dividers(
    groups: &mut [Vec<HorizontalRule>],
    all_rules: &[HorizontalRule],
) {
    for group in groups.iter_mut() {
        let (Some(top), Some(bot)) = (group.first(), group.last()) else {
            continue;
        };
        let (top_y, bot_y) = (top.y, bot.y);
        let g_left = group.iter().map(|r| r.left).fold(f32::INFINITY, f32::min);
        let g_right = group
            .iter()
            .map(|r| r.right)
            .fold(f32::NEG_INFINITY, f32::max);
        let mut subs: Vec<&HorizontalRule> = all_rules
            .iter()
            .filter(|r| {
                r.y < top_y - 1.5
                    && r.y > bot_y + 1.5
                    && r.left >= g_left - 4.0
                    && r.right <= g_right + 4.0
                    && !group.iter().any(|g| (g.y - r.y).abs() <= 1.5)
            })
            .collect();
        if subs.len() < 2 {
            continue;
        }
        subs.sort_by(|a, b| b.y.total_cmp(&a.y).then_with(|| a.left.total_cmp(&b.left)));
        let mut y_clusters: Vec<Vec<&HorizontalRule>> = Vec::new();
        for s in subs {
            if let Some(last) = y_clusters.last_mut()
                && (last[0].y - s.y).abs() <= 1.2
            {
                last.push(s);
            } else {
                y_clusters.push(vec![s]);
            }
        }
        let mut added = false;
        for cluster in y_clusters {
            if let Some(merged) = try_merge_cmidrule_cluster(cluster, g_left, g_right) {
                group.push(merged);
                added = true;
            }
        }
        if added {
            group.sort_by(|a, b| b.y.total_cmp(&a.y));
        }
    }
}

pub(super) fn try_merge_cmidrule_cluster(
    mut cluster: Vec<&HorizontalRule>,
    g_left: f32,
    g_right: f32,
) -> Option<HorizontalRule> {
    if cluster.len() < 2 {
        return None;
    }
    cluster.sort_by(|a, b| a.left.total_cmp(&b.left));
    if cluster[0].left > g_left + 4.0 {
        return None;
    }
    let mut running_right = cluster[0].right;
    for seg in cluster.iter().skip(1) {
        if seg.left - running_right > 7.0 {
            return None;
        }
        running_right = running_right.max(seg.right);
    }
    if running_right < g_right - 4.0 {
        return None;
    }
    let avg_y = cluster.iter().map(|r| r.y).sum::<f32>() / cluster.len() as f32;
    let line_indices = cluster
        .iter()
        .flat_map(|r| r.line_indices.iter().copied())
        .collect();
    Some(HorizontalRule {
        y: avg_y,
        left: cluster[0].left,
        right: running_right,
        is_double: false,
        line_indices,
    })
}

pub(super) struct RuleSegment {
    pub(super) rules: Vec<HorizontalRule>,
    pub(super) shared_top: bool,
    pub(super) shared_bottom: bool,
}

pub(super) fn partition_rule_group(
    group: &[HorizontalRule],
    all_rules: &[HorizontalRule],
    spans: &[StyledSpan],
) -> Vec<RuleSegment> {
    let mut segments: Vec<RuleSegment> = Vec::new();
    let mut current: Vec<HorizontalRule> = vec![group[0].clone()];
    let mut shared_top = false;
    for pair in group.windows(2) {
        let upper = &pair[0];
        let lower = &pair[1];
        if should_split_between_rules(upper, lower, spans) {
            if current.len() >= 2 {
                segments.push(RuleSegment {
                    rules: current,
                    shared_top,
                    shared_bottom: false,
                });
            }
            current = vec![lower.clone()];
            shared_top = false;
        } else if is_shared_subtable_boundary(&current, upper, lower, all_rules) {
            segments.push(RuleSegment {
                rules: current,
                shared_top,
                shared_bottom: true,
            });
            current = vec![upper.clone(), lower.clone()];
            shared_top = true;
        } else {
            current.push(lower.clone());
        }
    }
    if current.len() >= 2 {
        segments.push(RuleSegment {
            rules: current,
            shared_top,
            shared_bottom: false,
        });
    }
    segments
}

pub(super) fn is_shared_subtable_boundary(
    current: &[HorizontalRule],
    upper: &HorizontalRule,
    lower: &HorizontalRule,
    all_rules: &[HorizontalRule],
) -> bool {
    if current.len() < 3 {
        return false;
    }
    let prev_gap = current[current.len() - 2].y - upper.y;
    let next_gap = upper.y - lower.y;
    if prev_gap < 30.0 || !(10.0..=52.0).contains(&next_gap) {
        return false;
    }
    let left = upper.left.min(lower.left);
    let right = upper.right.max(lower.right);
    let width = (right - left).max(1.0);
    let cmidrule_count = all_rules
        .iter()
        .filter(|r| {
            r.y < upper.y - 1.5
                && r.y > lower.y + 1.5
                && r.left >= left - 4.0
                && r.right <= right + 4.0
                && r.width() < width * 0.85
        })
        .count();
    cmidrule_count >= 2
}

pub(super) fn should_split_between_rules(
    upper: &HorizontalRule,
    lower: &HorizontalRule,
    spans: &[StyledSpan],
) -> bool {
    let gap_y = upper.y - lower.y;
    if gap_y <= 2.0 {
        return false;
    }
    let left = upper.left.min(lower.left) - 4.0;
    let right = upper.right.max(lower.right) + 4.0;
    let between: Vec<StyledSpan> = spans
        .iter()
        .filter(|s| {
            let (cx, cy) = s.bbox.center();
            cy.0 < upper.y - 0.5 && cy.0 > lower.y + 0.5 && cx.0 >= left && cx.0 <= right
        })
        .cloned()
        .collect();
    if between.is_empty() {
        return gap_y > 15.0;
    }
    let raw_bands = build_row_bands(&between);
    let rule_w = (right - left).max(1.0);
    if looks_like_inter_table_prose(&raw_bands, upper, lower, rule_w) {
        return true;
    }
    let refined = resegment_block_by_aligned_gutters(&raw_bands);
    let bands = refined.as_deref().unwrap_or(&raw_bands);
    if has_caption_or_wide_single_run(bands, upper, lower, rule_w)
        || is_single_non_banner_prose(bands, upper, lower, rule_w)
        || is_sparse_non_header_block(bands, gap_y, rule_w)
    {
        return true;
    }
    if let (Some(first), Some(last)) = (bands.first(), bands.last()) {
        let max_edge_gap = (first.font_size * MAX_RULE_EDGE_TEXT_GAP_RATIO).max(36.0);
        if upper.y - first.top_y > max_edge_gap || last.bottom_y - lower.y > max_edge_gap {
            return true;
        }
    }
    has_excessive_vertical_gap(bands, MAX_BODY_ROW_GAP_RATIO, MAX_BODY_ROW_GAP_PT)
}

pub(super) fn has_caption_or_wide_single_run(
    bands: &[RowBand],
    upper: &HorizontalRule,
    lower: &HorizontalRule,
    rule_w: f32,
) -> bool {
    bands.iter().any(|band| {
        let text = band.text();
        let caption_like_layout = band.runs.len() == 1
            || band_max_raw_token_gap(band) <= (band.font_size * 1.6).max(14.0);
        (caption_like_layout && caption::is_caption_or_note_text(text.trim()))
            || (band.runs.len() == 1
                && band.runs[0].bbox.width().0 > rule_w * 0.72
                && !band.runs[0].is_bold
                && !(bands.len() == 1
                    && (single_band_looks_like_compact_header(band, rule_w)
                        || is_tight_table_section_banner(band, upper, lower, rule_w))))
    })
}

pub(super) fn is_single_non_banner_prose(
    bands: &[RowBand],
    upper: &HorizontalRule,
    lower: &HorizontalRule,
    rule_w: f32,
) -> bool {
    bands.len() == 1
        && bands[0].runs.len() == 1
        && is_left_aligned_non_banner(&bands[0].runs[0], upper.left, upper.right)
        && !single_band_looks_like_compact_header(&bands[0], rule_w)
        && !is_tight_table_section_banner(&bands[0], upper, lower, rule_w)
}

pub(super) fn is_tight_table_section_banner(
    band: &RowBand,
    upper: &HorizontalRule,
    lower: &HorizontalRule,
    rule_w: f32,
) -> bool {
    let fs = band.font_size.max(6.0);
    let top_pad = (upper.y - band.top_y).max(0.0);
    let bot_pad = (band.bottom_y - lower.y).max(0.0);
    let gap_y = (upper.y - lower.y).max(0.0);
    if top_pad > (fs * 1.45).max(13.0)
        || bot_pad > (fs * 1.45).max(13.0)
        || gap_y > (fs * 3.4).max(34.0)
    {
        return false;
    }
    let text = band.text();
    let trimmed = text.trim();
    if trimmed.is_empty()
        || caption::is_caption_or_note_text(trimmed)
        || trimmed.ends_with(['.', '?', '!', '。', ';'])
        || count_sentence_boundaries(trimmed) > 0
        || looks_like_numbered_section_heading(trimmed)
    {
        return false;
    }
    let words = trimmed.split_whitespace().count();
    let width_ok = band.runs[0].bbox.width().0 <= rule_w * 0.72
        || band.runs[0].is_bold
        || band.runs[0].is_italic;
    (1..=8).contains(&words) && width_ok
}

pub(super) fn looks_like_numbered_section_heading(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    if lower.starts_with("section ")
        || lower.starts_with("appendix ")
        || lower.starts_with("chapter ")
    {
        return true;
    }
    let cn_section = text.starts_with(['一', '二', '三', '四', '五', '六', '七', '八', '九', '十'])
        && text
            .chars()
            .nth(1)
            .is_some_and(|c| matches!(c, '、' | '.' | '．'));
    if cn_section {
        return true;
    }
    let Some(first) = text.split_whitespace().next() else {
        return false;
    };
    let stripped = first.trim_end_matches('.');
    !stripped.is_empty()
        && stripped.chars().all(|c| c.is_ascii_digit() || c == '.')
        && first.contains('.')
        && text.split_whitespace().count() >= 2
}

pub(super) fn is_sparse_non_header_block(bands: &[RowBand], gap_y: f32, rule_w: f32) -> bool {
    if bands.len() < 3 {
        return false;
    }
    let multi_run = bands.iter().filter(|b| b.runs.len() >= 2).count();
    let blank_form = bands[0].runs.len() >= 2
        && bands[0].runs.iter().all(|r| r.is_bold)
        && bands[1..]
            .iter()
            .all(|b| b.runs.len() == 1 && b.runs[0].bbox.width().0 < rule_w * 0.4);
    multi_run * 3 < bands.len()
        && !blank_form
        && !looks_like_compact_multilevel_header(bands, gap_y, rule_w)
}

pub(super) fn is_left_aligned_non_banner(run: &TokenRun, rule_left: f32, rule_right: f32) -> bool {
    let rule_w = (rule_right - rule_left).max(1.0);
    let rule_center = 0.5 * (rule_left + rule_right);
    let run_center = run.bbox.center().0.0;
    let is_centered = (run_center - rule_center).abs() <= rule_w * 0.12;
    let is_left_anchored = (run.bbox.left.0 - rule_left).abs() <= rule_w * 0.15;
    is_left_anchored && !is_centered
}

pub(super) fn looks_like_inter_table_prose(
    bands: &[RowBand],
    upper: &HorizontalRule,
    lower: &HorizontalRule,
    rule_w: f32,
) -> bool {
    if bands.is_empty() {
        return false;
    }
    if has_aligned_numeric_tails(bands) {
        return false;
    }
    let rule_left = upper.left.min(lower.left);
    if has_multi_column_narrative_prose(bands, rule_left, rule_w) {
        return true;
    }
    if bands_have_clear_two_col_table_gutter(bands, rule_left, rule_w) {
        return false;
    }
    if bands.iter().any(|b| band_has_hard_prose_line(b, rule_w))
        || has_hyphen_wrapped_prose(bands, rule_w)
    {
        return true;
    }
    let has_tabular_numeric_row = bands.iter().any(|b| {
        b.runs
            .iter()
            .filter(|r| looks_numeric_or_quantity_cell(r.text.trim()))
            .count()
            >= 2
    });
    if has_tabular_numeric_row {
        return false;
    }
    if has_indented_prose_paragraph(bands, rule_left, rule_w) {
        return true;
    }
    let mut sentence_breaks = 0usize;
    let mut sentence_ending_lines = 0usize;
    let mut wide_non_bold = 0usize;
    for band in bands {
        let max_word_gap = (band.font_size * 0.88).max(7.0);
        if band.runs.iter().all(|r| r.is_bold)
            || band_span_width(band) <= rule_w * 0.55
            || band_max_raw_token_gap(band) > max_word_gap
        {
            continue;
        }
        let text = band.text();
        let trimmed = text.trim();
        wide_non_bold += 1;
        sentence_breaks += count_sentence_boundaries(trimmed);
        if trimmed.ends_with(['.', '?', '!', '。']) && trimmed.split_whitespace().count() >= 5 {
            sentence_ending_lines += 1;
        }
    }
    (sentence_breaks >= 2 && wide_non_bold >= 1) || sentence_ending_lines >= 2
}

// Missing measurements are still cells. A prose-like method name next to
// several aligned values/dashes must not split a ruled results table.
fn numeric_tail(band: &RowBand) -> &[TokenRun] {
    let count = band
        .runs
        .iter()
        .rev()
        .take_while(|run| {
            let text = run.text.trim();
            matches!(text, "-" | "–" | "—") || looks_numeric_cell(text)
        })
        .count();
    &band.runs[band.runs.len() - count..]
}

fn has_aligned_numeric_tails(bands: &[RowBand]) -> bool {
    let Some(anchor) = bands.iter().map(numeric_tail).find(|tail| tail.len() >= 3) else {
        return false;
    };
    let matching = bands
        .iter()
        .filter(|band| {
            let tail = numeric_tail(band);
            tail.len() == anchor.len()
                && tail.iter().any(|run| looks_numeric_cell(run.text.trim()))
                && tail.iter().zip(anchor).all(|(run, reference)| {
                    let tolerance = band.font_size.max(6.0) * 0.8;
                    (run.bbox.center().0.0 - reference.bbox.center().0.0).abs() <= tolerance
                        || (run.bbox.right.0 - reference.bbox.right.0).abs() <= tolerance
                })
        })
        .count();
    matching >= 3 && matching * 4 >= bands.len() * 3
}

pub(super) struct SideProseMetrics {
    non_empty_lines: usize,
    prose_lines: usize,
    max_consecutive_prose: usize,
    sentence_breaks: usize,
    multi_run_lines: usize,
}

pub(super) fn has_multi_column_narrative_prose(
    bands: &[RowBand],
    rule_left: f32,
    rule_w: f32,
) -> bool {
    if bands.len() < 6 || rule_w < 300.0 {
        return false;
    }
    let Some(split_x) = find_dominant_vertical_split(bands, rule_left, rule_w) else {
        return false;
    };
    let left_m = measure_side_prose(bands, rule_left, split_x);
    let right_m = measure_side_prose(bands, split_x, rule_left + rule_w);
    let both_prose = left_m.prose_lines >= 3
        && right_m.prose_lines >= 3
        && left_m.max_consecutive_prose >= 2
        && right_m.max_consecutive_prose >= 2
        && left_m.sentence_breaks + right_m.sentence_breaks >= 3;
    if both_prose {
        return true;
    }
    let total = bands.len();
    let one_side_with_sidebar = |prose: &SideProseMetrics, other: &SideProseMetrics| {
        prose.prose_lines >= 6
            && prose.max_consecutive_prose >= 4
            && prose.prose_lines * 100 >= prose.non_empty_lines.max(1) * 35
            && (other.multi_run_lines >= 3 || other.non_empty_lines * 100 <= total * 55)
    };
    one_side_with_sidebar(&right_m, &left_m) || one_side_with_sidebar(&left_m, &right_m)
}

pub(super) fn find_dominant_vertical_split(
    bands: &[RowBand],
    rule_left: f32,
    rule_w: f32,
) -> Option<f32> {
    let min_x = rule_left + rule_w * 0.24;
    let max_x = rule_left + rule_w * 0.76;
    let mut best: Option<(f32, usize, f32)> = None;
    let steps = 26usize;
    for i in 0..=steps {
        let x = min_x + (max_x - min_x) * (i as f32 / steps as f32);
        let mut crossings = 0usize;
        let mut min_clear_gap = f32::INFINITY;
        let mut both_sides = 0usize;
        for band in bands {
            if band
                .raw_tokens
                .iter()
                .any(|t| t.bbox.left.0 < x - 1.0 && t.bbox.right.0 > x + 1.0)
            {
                crossings += 1;
                continue;
            }
            let l_max = band
                .raw_tokens
                .iter()
                .filter(|t| t.bbox.right.0 <= x + 1.0)
                .map(|t| t.bbox.right.0)
                .fold(f32::NEG_INFINITY, f32::max);
            let r_min = band
                .raw_tokens
                .iter()
                .filter(|t| t.bbox.left.0 >= x - 1.0)
                .map(|t| t.bbox.left.0)
                .fold(f32::INFINITY, f32::min);
            if l_max.is_finite() && r_min.is_finite() {
                both_sides += 1;
                min_clear_gap = min_clear_gap.min(r_min - l_max);
            }
        }
        if crossings * 100 > bands.len() * 15 || both_sides < 3 || min_clear_gap < 10.0 {
            continue;
        }
        if best.is_none_or(|(_, bc, bg)| crossings < bc || (crossings == bc && min_clear_gap > bg))
        {
            best = Some((x, crossings, min_clear_gap));
        }
    }
    best.map(|(x, _, _)| x)
}

pub(super) fn measure_side_prose(bands: &[RowBand], x_min: f32, x_max: f32) -> SideProseMetrics {
    let side_w = (x_max - x_min).max(1.0);
    let mut metrics = SideProseMetrics {
        non_empty_lines: 0,
        prose_lines: 0,
        max_consecutive_prose: 0,
        sentence_breaks: 0,
        multi_run_lines: 0,
    };
    let mut streak = 0usize;
    for band in bands {
        let toks: Vec<&TokenRun> = band
            .raw_tokens
            .iter()
            .filter(|t| {
                let cx = t.bbox.center().0.0;
                cx >= x_min && cx <= x_max
            })
            .collect();
        if toks.is_empty() {
            continue;
        }
        metrics.non_empty_lines += 1;
        let run_count = band
            .runs
            .iter()
            .filter(|r| {
                let cx = r.bbox.center().0.0;
                cx >= x_min && cx <= x_max
            })
            .count();
        if run_count >= 2 {
            metrics.multi_run_lines += 1;
        }
        let is_prose = side_tokens_look_like_prose(&toks, band.font_size, side_w);
        if is_prose {
            metrics.prose_lines += 1;
            streak += 1;
            metrics.max_consecutive_prose = metrics.max_consecutive_prose.max(streak);
            let joined = join_side_tokens(&toks);
            metrics.sentence_breaks +=
                count_sentence_boundaries(&joined) + usize::from(joined.contains(['。', '；']));
        } else {
            streak = 0;
        }
    }
    metrics
}

pub(super) fn side_tokens_look_like_prose(toks: &[&TokenRun], font_size: f32, side_w: f32) -> bool {
    if toks.iter().all(|t| t.is_bold) {
        return false;
    }
    let left = toks
        .iter()
        .map(|t| t.bbox.left.0)
        .fold(f32::INFINITY, f32::min);
    let right = toks
        .iter()
        .map(|t| t.bbox.right.0)
        .fold(f32::NEG_INFINITY, f32::max);
    if right - left < side_w * 0.55 {
        return false;
    }
    let max_gap = toks
        .windows(2)
        .map(|w| (w[1].bbox.left.0 - w[0].bbox.right.0).max(0.0))
        .fold(0.0_f32, f32::max);
    if max_gap > (font_size * 1.45).max(13.0) {
        return false;
    }
    let joined = join_side_tokens(toks);
    let cjk = joined
        .chars()
        .filter(|c| ('\u{4e00}'..='\u{9fff}').contains(c))
        .count();
    let has_cjk_punct = joined.contains(['。', '，', '；', '：']);
    if cjk >= 22 || (cjk >= 15 && has_cjk_punct) {
        return true;
    }
    let words = joined.split_whitespace().count();
    let trimmed = joined.trim_end();
    let has_en_prose = count_sentence_boundaries(trimmed) >= 1
        || trimmed.ends_with(['.', ',', ';', '-'])
        || joined.contains(", ");
    words >= 6 && has_en_prose
}

pub(super) fn join_side_tokens(toks: &[&TokenRun]) -> String {
    let mut out = String::new();
    for tok in toks {
        let t = tok.text.trim();
        if t.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(t);
    }
    out
}

pub(super) fn bands_have_clear_two_col_table_gutter(
    bands: &[RowBand],
    rule_left: f32,
    rule_w: f32,
) -> bool {
    if bands.len() < 4 || rule_w < 80.0 {
        return false;
    }
    let mut intervals: Vec<(f32, f32)> = bands
        .iter()
        .flat_map(|b| b.raw_tokens.iter().map(|t| (t.bbox.left.0, t.bbox.right.0)))
        .collect();
    if intervals.len() < 6 {
        return false;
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
    let mut sizes: Vec<f32> = bands.iter().map(|b| b.font_size.max(4.0)).collect();
    sizes.sort_by(f32::total_cmp);
    let min_gap = (sizes[sizes.len() / 2] * 0.75).max(7.5);
    for pair in merged.windows(2) {
        let gap_l = pair[0].1;
        let gap_r = pair[1].0;
        let mid = 0.5 * (gap_l + gap_r);
        if gap_r - gap_l < min_gap || mid < rule_left + 14.0 || mid > rule_left + rule_w * 0.52 {
            continue;
        }
        if is_valid_two_col_glossary_gutter(bands, mid, rule_w) {
            return true;
        }
    }
    false
}

pub(super) fn is_valid_two_col_glossary_gutter(bands: &[RowBand], mid: f32, rule_w: f32) -> bool {
    let mut both_sides = 0usize;
    let mut right_lefts: Vec<f32> = Vec::new();
    let mut left_chars_total = 0usize;
    let mut left_count = 0usize;
    for band in bands {
        let l_tokens: Vec<&TokenRun> = band
            .raw_tokens
            .iter()
            .filter(|t| t.bbox.right.0 <= mid)
            .collect();
        let r_min = band
            .raw_tokens
            .iter()
            .filter(|t| t.bbox.left.0 >= mid)
            .map(|t| t.bbox.left.0)
            .fold(f32::INFINITY, f32::min);
        if r_min.is_finite() {
            right_lefts.push(r_min);
        }
        if !l_tokens.is_empty() {
            let l_min = l_tokens
                .iter()
                .map(|t| t.bbox.left.0)
                .fold(f32::INFINITY, f32::min);
            let l_max = l_tokens
                .iter()
                .map(|t| t.bbox.right.0)
                .fold(f32::NEG_INFINITY, f32::max);
            if l_max - l_min > rule_w * 0.40 {
                return false;
            }
            let chars: usize = l_tokens
                .iter()
                .map(|t| t.text.chars().filter(|&c| !is_pdf_whitespace(c)).count())
                .sum();
            left_chars_total += chars;
            left_count += 1;
            if r_min.is_finite() {
                both_sides += 1;
            }
        }
    }
    both_sides >= 3
        && right_lefts.len() >= 4
        && right_lefts.len() * 10 >= bands.len() * 8
        && best_alignment_ratio(&right_lefts, 3.0) >= 0.85
        && left_count > 0
        && (left_chars_total as f32 / left_count as f32) <= 18.0
}

pub(super) fn band_has_hard_prose_line(band: &RowBand, rule_w: f32) -> bool {
    if band.runs.is_empty() || band.runs.iter().all(|r| r.is_bold) {
        return false;
    }
    if band_span_width(band) <= rule_w * 0.58 {
        return false;
    }
    if band_max_raw_token_gap(band) > (band.font_size * 1.45).max(13.0) {
        return false;
    }
    let text = band.text();
    count_sentence_boundaries(&text) >= 1 && text.split_whitespace().count() >= 4
}

pub(super) fn has_hyphen_wrapped_prose(bands: &[RowBand], rule_w: f32) -> bool {
    bands.windows(2).any(|w| {
        if w[0].runs.iter().all(|r| r.is_bold) {
            return false;
        }
        let t0 = w[0].text();
        let t1 = w[1].text();
        let trimmed0 = t0.trim_end();
        let ends_hyphen = trimmed0.ends_with('-')
            && trimmed0
                .chars()
                .rev()
                .nth(1)
                .is_some_and(char::is_alphabetic);
        let starts_lower = t1
            .trim_start()
            .chars()
            .next()
            .is_some_and(char::is_lowercase);
        ends_hyphen
            && starts_lower
            && band_max_raw_token_gap(&w[0]) <= (w[0].font_size * 1.25).max(11.0)
            && band_span_width(&w[0]) > rule_w * 0.55
    })
}

pub(super) fn has_indented_prose_paragraph(bands: &[RowBand], rule_left: f32, rule_w: f32) -> bool {
    if bands.len() < 2 || bands.iter().any(|b| b.runs.iter().all(|r| r.is_bold)) {
        return false;
    }
    let first_left = band_min_left(&bands[0]);
    let second_left = band_min_left(&bands[1]);
    let indent = first_left - second_left;
    let max_indent = (bands[0].font_size * 3.2).max(28.0);
    let max_gap0 = (bands[0].font_size * 1.25).max(11.0);
    let max_gap1 = (bands[1].font_size * 1.25).max(11.0);
    let has_sentence_punct = bands[..2].iter().any(|b| {
        let t = b.text();
        let trimmed = t.trim();
        count_sentence_boundaries(trimmed) >= 1 || trimmed.ends_with(['.', '?', '!', '。'])
    });
    indent > 6.0
        && indent <= max_indent
        && second_left <= rule_left + 12.0
        && band_max_raw_token_gap(&bands[0]) <= max_gap0
        && band_max_raw_token_gap(&bands[1]) <= max_gap1
        && band_span_width(&bands[0]) > rule_w * 0.55
        && band_span_width(&bands[1]) > rule_w * 0.55
        && has_sentence_punct
}

pub(super) fn band_max_raw_token_gap(band: &RowBand) -> f32 {
    band.raw_tokens
        .windows(2)
        .map(|w| (w[1].bbox.left.0 - w[0].bbox.right.0).max(0.0))
        .fold(0.0_f32, f32::max)
}

pub(super) fn band_min_left(band: &RowBand) -> f32 {
    band.runs
        .iter()
        .map(|r| r.bbox.left.0)
        .fold(f32::INFINITY, f32::min)
}

pub(super) fn band_span_width(band: &RowBand) -> f32 {
    let left = band_min_left(band);
    let right = band
        .runs
        .iter()
        .map(|r| r.bbox.right.0)
        .fold(f32::NEG_INFINITY, f32::max);
    if left.is_finite() && right.is_finite() {
        (right - left).max(0.0)
    } else {
        0.0
    }
}

pub(super) fn count_sentence_boundaries(text: &str) -> usize {
    let chars: Vec<char> = text.chars().collect();
    let mut count = 0usize;
    for i in 0..chars.len() {
        if chars[i] == '。' {
            count += 1;
            continue;
        }
        if matches!(chars[i], '.' | '?' | '!')
            && i >= 2
            && chars[i - 1].is_ascii_lowercase()
            && i + 2 < chars.len()
            && chars[i + 1] == ' '
            && chars[i + 2].is_ascii_uppercase()
        {
            count += 1;
        }
    }
    count
}

pub(super) fn single_band_looks_like_compact_header(band: &RowBand, rule_w: f32) -> bool {
    let text = band.text();
    let trimmed = text.trim();
    if band.raw_tokens.len() < 2
        || count_sentence_boundaries(trimmed) > 0
        || trimmed.ends_with(['.', '?', '!', '。'])
    {
        return false;
    }
    let span_w = band_span_width(band);
    if span_w < rule_w * 0.65 {
        return false;
    }
    if band.raw_tokens.len() >= 3 {
        let separated = band
            .raw_tokens
            .windows(2)
            .filter(|w| w[1].bbox.left.0 - w[0].bbox.right.0 >= band.font_size * 0.45)
            .count();
        return separated >= 2;
    }
    let gap = band.raw_tokens[1].bbox.left.0 - band.raw_tokens[0].bbox.right.0;
    gap >= band.font_size * 0.80
        && band.raw_tokens[0].text.split_whitespace().count() <= 3
        && band.raw_tokens[1].text.split_whitespace().count() <= 3
}

pub(super) fn looks_like_compact_multilevel_header(
    bands: &[RowBand],
    gap_y: f32,
    rule_w: f32,
) -> bool {
    if bands.len() > 4 {
        return false;
    }
    let fs = bands.first().map_or(10.0, |b| b.font_size).max(6.0);
    if gap_y > fs * 5.2 {
        return false;
    }
    if bands
        .iter()
        .any(|b| count_sentence_boundaries(&b.text()) > 0)
    {
        return false;
    }
    let has_multi_token_band = bands.iter().any(|b| {
        b.raw_tokens.len() >= 3
            && b.raw_tokens
                .windows(2)
                .filter(|w| w[1].bbox.left.0 - w[0].bbox.right.0 >= fs * 0.45)
                .count()
                >= 2
    });
    let distinct_x_zones = bands
        .windows(2)
        .any(|w| (band_min_left(&w[0]) - band_min_left(&w[1])).abs() >= rule_w * 0.25);
    has_multi_token_band && distinct_x_zones
}

pub(super) fn collect_sub_rules(
    all_rules: &[HorizontalRule],
    segment: &[HorizontalRule],
) -> Vec<HorizontalRule> {
    let top_y = segment.first().map_or(0.0, |r| r.y);
    let bot_y = segment.last().map_or(0.0, |r| r.y);
    let left = segment.iter().map(|r| r.left).fold(f32::INFINITY, f32::min);
    let right = segment
        .iter()
        .map(|r| r.right)
        .fold(f32::NEG_INFINITY, f32::max);
    let full_w = (right - left).max(1.0);
    all_rules
        .iter()
        .filter(|r| {
            r.y < top_y - 1.5
                && r.y > bot_y + 1.5
                && r.left >= left - RULE_EDGE_TOL
                && r.right <= right + RULE_EDGE_TOL
                && r.width() < full_w * RULE_OVERLAP_MIN_RATIO
        })
        .cloned()
        .collect()
}
