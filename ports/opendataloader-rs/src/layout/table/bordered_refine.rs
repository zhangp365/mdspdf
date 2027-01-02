use super::{
    bordered::{TableInputItem, is_numeric_value},
    cluster::{
        best_alignment_ratio, looks_numeric_or_quantity_cell, small_text_scale,
        split_span_by_wide_gaps,
    },
};
use crate::layout::numbers::is_atomic_number;
use crate::model::{BBox, CellId, StyledSpan, Table, TableCell, TableRow, is_pdf_whitespace};
use std::ops::Range;

const MIN_SUBCOL_GAP_PT: f32 = 3.0;
const MIN_SUBCOL_GAP_RATIO: f32 = 0.45;
const COMPACT_SUBCOL_GAP_PT: f32 = 2.0;
const SHORT_TABLE_GAP_PT: f32 = 5.0;
const SHORT_TABLE_GAP_RATIO: f32 = 0.65;
const SUBCOL_BASELINE_RATIO: f32 = 0.42;

#[derive(Clone, Debug)]
struct SubColToken {
    bbox: BBox,
    font_size: f32,
    is_bold: bool,
    text: String,
}

#[derive(Clone, Debug)]
struct SubColLine {
    row_idx: usize,
    baseline: f32,
    font_size: f32,
    tokens: Vec<SubColToken>,
}

#[derive(Clone, Debug)]
struct ColumnPlan {
    new_start: usize,
    bounds: Vec<f32>,
}

impl ColumnPlan {
    fn sub_count(&self) -> usize {
        self.bounds.len().saturating_sub(1).max(1)
    }
}

pub(super) fn subdivide_coarse_columns(
    table: Table,
    orig_buckets: Vec<Vec<TableInputItem>>,
    allow_col_subdivide: bool,
) -> (Table, Vec<Vec<TableInputItem>>) {
    if !allow_col_subdivide
        || table.is_text_block()
        || table.is_one_cell_table()
        || table.x_coords.len() != table.col_count() + 1
    {
        return (table, orig_buckets);
    }
    let plans = build_column_plans(&table, &orig_buckets);
    let total_new_cols: usize = plans.iter().map(ColumnPlan::sub_count).sum();
    if total_new_cols <= table.col_count() {
        return (table, orig_buckets);
    }
    match rebuild_table_with_subdivided_cols(&table, &orig_buckets, &plans, total_new_cols) {
        Some((rebuilt, buckets))
            if rebuilt.verify_topology()
                && subdivided_cols_produce_real_splits(&rebuilt, &buckets, &plans) =>
        {
            (rebuilt, buckets)
        }
        _ => (table, orig_buckets),
    }
}

fn subdivided_cols_produce_real_splits(
    rebuilt: &Table,
    buckets: &[Vec<TableInputItem>],
    plans: &[ColumnPlan],
) -> bool {
    for plan in plans {
        let sub_count = plan.sub_count();
        if sub_count < 2 {
            continue;
        }
        let col_end = plan.new_start + sub_count;
        let mut split_rows = 0usize;
        for row in &rebuilt.rows {
            let mut non_empty_parts = 0usize;
            let mut full_merged = false;
            let mut seen = Vec::new();
            for c in plan.new_start..col_end {
                let cid = row.cell_ids[c];
                if seen.contains(&cid) {
                    continue;
                }
                seen.push(cid);
                let cell = &rebuilt.cells[cid.index()];
                if cell.col <= plan.new_start && cell.col + cell.col_span >= col_end {
                    full_merged = true;
                    break;
                }
                if buckets
                    .get(cid.index())
                    .is_some_and(|items| items.iter().any(TableInputItem::is_meaningful))
                {
                    non_empty_parts += 1;
                }
            }
            if !full_merged && non_empty_parts >= 2 {
                split_rows += 1;
            }
        }
        if split_rows == 0 {
            return false;
        }
    }
    true
}

fn build_column_plans(table: &Table, buckets: &[Vec<TableInputItem>]) -> Vec<ColumnPlan> {
    let mut plans = Vec::with_capacity(table.col_count());
    let mut cursor = 0usize;
    for col in 0..table.col_count() {
        let col_left = table.x_coords[col];
        let col_right = table.x_coords[col + 1];
        let gutters = detect_column_sub_gutters(table, col, buckets);
        let mut bounds = Vec::with_capacity(gutters.len() + 2);
        bounds.push(col_left);
        bounds.extend(gutters);
        bounds.push(col_right);
        let sub_count = bounds.len() - 1;
        plans.push(ColumnPlan {
            new_start: cursor,
            bounds,
        });
        cursor += sub_count;
    }
    plans
}

fn detect_column_sub_gutters(
    table: &Table,
    col: usize,
    buckets: &[Vec<TableInputItem>],
) -> Vec<f32> {
    let all_lines = collect_column_lines(table, col, buckets);
    if all_lines.len() < 2 {
        return Vec::new();
    }
    let col_left = table.x_coords[col];
    let col_right = table.x_coords[col + 1];
    let col_width = (col_right - col_left).max(1.0);
    let filtered_lines = exclude_continuous_prose_banners(&all_lines, col_width);
    let lines = filtered_lines.as_deref().unwrap_or(&all_lines);
    if is_grouped_binary_word_column(lines) {
        return Vec::new();
    }
    if let Some(gutters) =
        sparse_numeric_schema(lines).or_else(|| header_anchored_numeric_subcols(lines))
    {
        return gutters;
    }
    let median_fs = median_line_font_size(lines);
    let scale = small_text_scale(median_fs);
    let projection = build_non_bridging_projection(lines, median_fs);
    if projection.len() < 2 {
        return Vec::new();
    }
    let mut gutters = Vec::new();
    for pair in projection.windows(2) {
        let gap_l = pair[0].1;
        let gap_r = pair[1].0;
        let mid = 0.5 * (gap_l + gap_r);
        if mid <= col_left + 2.0 || mid >= col_right - 2.0 {
            continue;
        }
        if is_valid_subcol_gutter(lines, gap_l, gap_r, median_fs, scale)
            && !gutter_has_too_many_body_crossings(lines, mid)
            && !gutter_cuts_wrapped_prose(&all_lines, mid)
        {
            gutters.push(mid);
        }
    }
    if gutters.is_empty() || !validate_subcol_partition(lines, &gutters, col_left, col_right) {
        return Vec::new();
    }
    gutters
}

// Projection may discard a wide token as a spanning banner. Several wrapped
// prose lines in multiple physical body cells are stronger evidence that the
// proposed gutter cuts a paragraph, rather than separating logical fields.
// Inspect the original lines, before banner filtering, without allocating per row.
fn gutter_cuts_wrapped_prose(lines: &[SubColLine], mid: f32) -> bool {
    let mut body_rows = 0usize;
    let mut prose_rows = 0usize;
    let mut current_row = None;
    let mut crossings = 0usize;
    for line in lines.iter().filter(|line| line.row_idx > 0) {
        if current_row != Some(line.row_idx) {
            prose_rows += usize::from(crossings >= 2);
            body_rows += 1;
            current_row = Some(line.row_idx);
            crossings = 0;
        }
        let continuous_sentence = line
            .tokens
            .iter()
            .flat_map(|token| token.text.split_whitespace())
            .take(6)
            .count()
            >= 6
            && line.tokens.windows(2).all(|pair| {
                pair[1].bbox.left.0 - pair[0].bbox.right.0 <= (line.font_size * 0.9).max(7.0)
            });
        crossings += usize::from(
            continuous_sentence
                && line.tokens.iter().any(|token| {
                    token.bbox.left.0 < mid - 1.5
                        && token.bbox.right.0 > mid + 1.5
                        && token.text.chars().any(char::is_alphabetic)
                }),
        );
    }
    prose_rows += usize::from(crossings >= 2);
    prose_rows >= 2 && prose_rows * 2 >= body_rows
}

#[derive(Clone, Copy)]
struct BinaryWordWidth(usize);

impl BinaryWordWidth {
    fn from_header(text: &str) -> Option<Self> {
        let (left, right) = text.split_once(':')?;
        let high: usize = left
            .rsplit(|c: char| !c.is_ascii_digit())
            .next()?
            .parse()
            .ok()?;
        let low: usize = right
            .trim_start_matches(|c: char| !c.is_ascii_digit())
            .split(|c: char| !c.is_ascii_digit())
            .next()?
            .parse()
            .ok()?;
        let width = high.checked_sub(low)?.checked_add(1)?;
        matches!(width, 8 | 16 | 32 | 64 | 128).then_some(Self(width))
    }
}

fn is_grouped_binary_word_column(lines: &[SubColLine]) -> bool {
    let Some(width) = lines
        .iter()
        .filter(|line| line.row_idx == 0)
        .flat_map(|line| &line.tokens)
        .find_map(|token| BinaryWordWidth::from_header(&token.text))
    else {
        return false;
    };
    let mut records = 0;
    for line in lines.iter().filter(|line| line.row_idx > 0) {
        if !line
            .tokens
            .iter()
            .any(|token| token.text.chars().any(char::is_alphanumeric))
        {
            continue;
        }
        let mut bits = 0;
        for token in &line.tokens {
            for ch in token.text.chars().filter(|&ch| !is_pdf_whitespace(ch)) {
                if !matches!(ch, '0' | '1') {
                    return false;
                }
                bits += 1;
            }
        }
        if bits != width.0 {
            return false;
        }
        records += 1;
    }
    records >= 3
}

// Ablation/parameter tables often change only one of many parameters per row.
// Requiring dense occupancy in most rows collapses those logical columns. A
// complete numeric record, repeated values and matching header anchors supply
// independent evidence for the otherwise sparse schema.
fn sparse_numeric_schema(lines: &[SubColLine]) -> Option<Vec<f32>> {
    let anchor = lines
        .iter()
        .filter(|line| {
            line.row_idx > 0
                && line.tokens.len() >= 4
                && line
                    .tokens
                    .iter()
                    .all(|token| is_subcol_numeric(&token.text) && token.text.chars().count() <= 12)
        })
        .max_by_key(|line| line.tokens.len())?;
    let gutters: Vec<f32> = anchor
        .tokens
        .windows(2)
        .map(|w| (w[0].bbox.right.0 + w[1].bbox.left.0) * 0.5)
        .collect();
    if anchor
        .tokens
        .windows(2)
        .any(|w| w[1].bbox.left.0 - w[0].bbox.right.0 < anchor.font_size * 0.4)
    {
        return None;
    }
    for token in &anchor.tokens {
        let cx = token.bbox.center().0.0;
        let matches =
            |other: &SubColToken| (other.bbox.center().0.0 - cx).abs() <= anchor.font_size * 0.7;
        if !lines
            .iter()
            .any(|line| line.row_idx == 0 && line.tokens.iter().any(matches))
            || !lines.iter().any(|line| {
                line.row_idx != anchor.row_idx
                    && line.row_idx > 0
                    && line
                        .tokens
                        .iter()
                        .any(|other| matches(other) && is_subcol_numeric(&other.text))
            })
        {
            return None;
        }
    }
    (!gutters
        .iter()
        .any(|&x| gutter_has_too_many_body_crossings(lines, x)))
    .then_some(gutters)
}

fn header_anchored_numeric_subcols(lines: &[SubColLine]) -> Option<Vec<f32>> {
    let header = lines.iter().find(|line| {
        line.row_idx <= 2
            && (2..=3).contains(&line.tokens.len())
            && line.tokens.iter().all(|t| is_param_subcol_header(&t.text))
            && line
                .tokens
                .windows(2)
                .all(|w| w[1].bbox.left.0 - w[0].bbox.right.0 >= line.font_size * 0.35)
    })?;
    let gutters: Vec<f32> = header
        .tokens
        .windows(2)
        .map(|w| (w[0].bbox.right.0 + w[1].bbox.left.0) * 0.5)
        .collect();
    let body_lines: Vec<SubColLine> = lines
        .iter()
        .filter(|l| l.row_idx >= header.row_idx)
        .cloned()
        .collect();
    if gutters
        .iter()
        .any(|&x| gutter_has_too_many_body_crossings(&body_lines, x))
    {
        return None;
    }
    let mut col_hits = vec![0usize; header.tokens.len()];
    let mut numeric_rows = 0usize;
    for line in lines.iter().filter(|l| l.row_idx > header.row_idx) {
        let mut row_matched = false;
        for token in &line.tokens {
            if !is_subcol_numeric(&token.text) && !matches!(token.text.trim(), "-" | "–" | "—")
            {
                continue;
            }
            let cx = token.bbox.center().0.0;
            let col_idx = gutters.iter().filter(|&&g| cx > g).count();
            if let Some(slot) = col_hits.get_mut(col_idx) {
                *slot += 1;
                row_matched = true;
            }
        }
        if row_matched {
            numeric_rows += 1;
        }
    }
    let active_cols = col_hits.iter().filter(|&&c| c >= 1).count();
    // A limit column can be intentionally empty throughout a specification.
    // Ordered MIN/TYP/MAX labels still define its position. Require a purely
    // numeric body before accepting a schema with only one populated column.
    let sparse_limit_schema = active_cols >= 1
        && numeric_rows >= 1
        && header
            .tokens
            .windows(2)
            .all(|pair| param_subcol_rank(&pair[0].text) < param_subcol_rank(&pair[1].text))
        && lines
            .iter()
            .filter(|line| line.row_idx > header.row_idx)
            .flat_map(|line| &line.tokens)
            .all(|token| {
                is_subcol_numeric(&token.text) || matches!(token.text.trim(), "-" | "–" | "—")
            });
    ((numeric_rows >= 2 && active_cols >= 2) || sparse_limit_schema).then_some(gutters)
}

fn param_subcol_rank(text: &str) -> u8 {
    match text
        .trim()
        .trim_end_matches('.')
        .to_ascii_uppercase()
        .as_str()
    {
        "MIN" | "LOW" => 0,
        "TYP" | "NOM" => 1,
        "MAX" | "HIGH" => 2,
        _ => u8::MAX,
    }
}

fn is_param_subcol_header(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.chars().count() > 8 || is_subcol_numeric(trimmed) {
        return false;
    }
    matches!(
        trimmed.to_ascii_uppercase().as_str(),
        "MIN" | "TYP" | "NOM" | "MAX" | "MIN." | "TYP." | "NOM." | "MAX." | "LOW" | "HIGH"
    )
}

fn exclude_continuous_prose_banners(
    lines: &[SubColLine],
    col_width: f32,
) -> Option<Vec<SubColLine>> {
    if lines.len() < 5 {
        return None;
    }
    let mut skip = vec![false; lines.len()];
    let mut excluded = 0usize;
    for (idx, line) in lines.iter().enumerate() {
        if is_continuous_prose_banner_line(line, col_width) {
            skip[idx] = true;
            excluded += 1;
        }
    }
    if excluded == 0 {
        return None;
    }
    if skip.last().copied().unwrap_or(false) {
        let mut idx = lines.len().saturating_sub(1);
        while idx > 0 && skip[idx] {
            idx -= 1;
        }
        while idx > 0 && is_trailing_footnote_subline(&lines[idx]) {
            skip[idx] = true;
            excluded += 1;
            idx -= 1;
        }
    }
    let kept: Vec<SubColLine> = lines
        .iter()
        .enumerate()
        .filter(|&(i, _)| !skip[i])
        .map(|(_, l)| l.clone())
        .collect();
    (excluded > 0 && kept.len() >= 3).then_some(kept)
}

fn is_trailing_footnote_subline(line: &SubColLine) -> bool {
    if line.tokens.len() < 2 {
        return false;
    }
    let max_gap = line
        .tokens
        .windows(2)
        .map(|w| (w[1].bbox.left.0 - w[0].bbox.right.0).max(0.0))
        .fold(0.0_f32, f32::max);
    if max_gap > (line.font_size * 0.90).max(7.0) {
        return false;
    }
    let words: usize = line
        .tokens
        .iter()
        .map(|t| t.text.split_whitespace().count())
        .sum();
    let non_numeric = line
        .tokens
        .iter()
        .filter(|t| !is_subcol_numeric(&t.text))
        .count();
    let ends_sentence = line
        .tokens
        .last()
        .is_some_and(|t| t.text.trim_end().ends_with(['.', ';', '。']));
    words >= 3 && non_numeric * 2 >= line.tokens.len() && ends_sentence
}

fn is_continuous_prose_banner_line(line: &SubColLine, col_width: f32) -> bool {
    if line.tokens.len() < 4 {
        return false;
    }
    let left = line.tokens.first().unwrap().bbox.left.0;
    let right = line.tokens.last().unwrap().bbox.right.0;
    let span_w = right - left;
    if span_w < col_width * 0.45 {
        return false;
    }
    let max_gap = line
        .tokens
        .windows(2)
        .map(|w| (w[1].bbox.left.0 - w[0].bbox.right.0).max(0.0))
        .fold(0.0_f32, f32::max);
    if max_gap > (line.font_size * 0.90).max(7.0) {
        return false;
    }
    let non_numeric_tokens = line
        .tokens
        .iter()
        .filter(|t| !is_subcol_numeric(&t.text))
        .count();
    non_numeric_tokens * 2 >= line.tokens.len()
}

fn collect_column_lines(
    table: &Table,
    col: usize,
    buckets: &[Vec<TableInputItem>],
) -> Vec<SubColLine> {
    let mut out = Vec::new();
    let mut visited = Vec::new();
    for row in &table.rows {
        let Some(&cid) = row.cell_ids.get(col) else {
            continue;
        };
        if visited.contains(&cid) {
            continue;
        }
        visited.push(cid);
        let cell = &table.cells[cid.index()];
        if cell.col != col || cell.col_span != 1 {
            continue;
        }
        let items = buckets.get(cid.index()).map(Vec::as_slice).unwrap_or(&[]);
        let spans = extract_split_cell_spans(items);
        if spans.is_empty() {
            continue;
        }
        out.extend(cluster_spans_into_subcol_lines(&spans, cell.row));
    }
    out
}

fn extract_split_cell_spans(items: &[TableInputItem]) -> Vec<StyledSpan> {
    let mut raw = Vec::new();
    for item in items {
        match item {
            TableInputItem::Span(s)
                if !s.is_empty() && !s.is_whitespace_only() && !is_dot_leader_text(&s.text) =>
            {
                split_span_for_subcol(s, &mut raw);
            }
            TableInputItem::TextLine(l) => {
                for s in &l.spans {
                    if !s.is_empty() && !s.is_whitespace_only() && !is_dot_leader_text(&s.text) {
                        split_span_for_subcol(s, &mut raw);
                    }
                }
            }
            _ => {}
        }
    }
    raw.retain(|s| !is_dot_leader_text(&s.text));
    raw
}

fn is_dot_leader_text(text: &str) -> bool {
    let mut dots = 0usize;
    for ch in text.chars() {
        if is_pdf_whitespace(ch) {
            continue;
        }
        if matches!(ch, '.' | '·' | '…') {
            dots += if ch == '…' { 3 } else { 1 };
        } else {
            return false;
        }
    }
    dots >= 2
}

fn split_span_for_subcol(span: &StyledSpan, out: &mut Vec<StyledSpan>) {
    let before = out.len();
    split_span_by_wide_gaps(span, out);
    if out.len() > before + 1 || is_atomic_number(span) {
        return;
    }
    let Some(single) = out.pop() else {
        return;
    };
    let chars: Vec<char> = single.text.chars().collect();
    if chars.len() < 3 {
        out.push(single);
        return;
    }
    let min_gap = (single.font_size.0 * 0.85).max(5.5 * small_text_scale(single.font_size.0));
    let mut ranges = Vec::new();
    let mut seg_start = 0usize;
    let mut i = 0usize;
    while i < chars.len() {
        if is_pdf_whitespace(chars[i]) {
            let ws_start = i;
            while i < chars.len() && is_pdf_whitespace(chars[i]) {
                i += 1;
            }
            let ws_len = i - ws_start;
            let x0 = single.symbol_boundary_x(ws_start).unwrap_or(0.0);
            let x1 = single.symbol_boundary_x(i).unwrap_or(x0);
            if ws_start > seg_start && i < chars.len() && (ws_len >= 2 || x1 - x0 >= min_gap) {
                ranges.push((seg_start, ws_start));
                seg_start = i;
            }
        } else {
            i += 1;
        }
    }
    if ranges.is_empty() {
        out.push(single);
        return;
    }
    ranges.push((seg_start, chars.len()));
    for (s, e) in ranges {
        if let Some(part) = single.slice_chars(s, e).and_then(|p| p.trimmed()) {
            out.push(part);
        }
    }
}

fn cluster_spans_into_subcol_lines(spans: &[StyledSpan], row_idx: usize) -> Vec<SubColLine> {
    let mut ordered: Vec<&StyledSpan> = spans.iter().collect();
    ordered.sort_by(|a, b| {
        b.baseline
            .0
            .total_cmp(&a.baseline.0)
            .then_with(|| a.bbox.left.0.total_cmp(&b.bbox.left.0))
    });
    let mut groups: Vec<Vec<&StyledSpan>> = Vec::new();
    for span in ordered {
        let target = groups.iter().rposition(|g| {
            let ref_s = g
                .iter()
                .copied()
                .max_by(|a, b| a.font_size.0.total_cmp(&b.font_size.0))
                .unwrap_or(g[0]);
            let max_fs = ref_s.font_size.0.max(span.font_size.0).max(1.0);
            let dy = (ref_s.baseline.0 - span.baseline.0).abs();
            if dy <= max_fs * SUBCOL_BASELINE_RATIO {
                return true;
            }
            let small_script = span.font_size.0 <= ref_s.font_size.0 * 0.8
                || ref_s.font_size.0 <= span.font_size.0 * 0.8;
            small_script && dy <= max_fs * 0.72
        });
        match target {
            Some(idx) => groups[idx].push(span),
            None => groups.push(vec![span]),
        }
    }
    let mut lines = Vec::with_capacity(groups.len());
    for mut g in groups {
        g.sort_by(|a, b| a.bbox.left.0.total_cmp(&b.bbox.left.0));
        lines.push(build_subcol_line(&g, row_idx));
    }
    lines.sort_by(|a, b| b.baseline.total_cmp(&a.baseline));
    lines
}

fn build_subcol_line(spans: &[&StyledSpan], row_idx: usize) -> SubColLine {
    let mut tokens: Vec<SubColToken> = Vec::new();
    let mut base_sum = 0.0f32;
    let mut fs_sum = 0.0f32;
    let mut weight_sum = 0.0f32;
    for &span in spans {
        let trimmed = span.text.trim();
        if trimmed.is_empty() || is_dot_leader_text(trimmed) {
            continue;
        }
        let w = trimmed.chars().count().max(1) as f32;
        base_sum += span.baseline.0 * w;
        fs_sum += span.font_size.0 * w;
        weight_sum += w;
        let tok = SubColToken {
            bbox: span.bbox,
            font_size: span.font_size.0,
            is_bold: span.is_bold || span.font_weight >= 600.0,
            text: trimmed.to_string(),
        };
        if let Some(last) = tokens.last_mut() {
            let gap = tok.bbox.left.0 - last.bbox.right.0;
            let tight_word_gap = (tok.font_size.max(last.font_size) * 0.36).min(4.2);
            if gap <= tight_word_gap {
                if gap > tok.font_size * 0.14 && !last.text.ends_with(' ') {
                    last.text.push(' ');
                }
                last.text.push_str(&tok.text);
                last.bbox = last.bbox.union(tok.bbox);
                last.font_size = last.font_size.max(tok.font_size);
                last.is_bold = last.is_bold && tok.is_bold;
                continue;
            }
        }
        tokens.push(tok);
    }
    tokens.retain(|t| !is_dot_leader_text(&t.text));
    strip_spaced_dot_leader_tokens(&mut tokens);
    let denom = weight_sum.max(1.0);
    SubColLine {
        row_idx,
        baseline: base_sum / denom,
        font_size: fs_sum / denom,
        tokens,
    }
}

fn strip_spaced_dot_leader_tokens(tokens: &mut Vec<SubColToken>) {
    let mut i = 0usize;
    while i < tokens.len() {
        let is_dot = |t: &SubColToken| matches!(t.text.as_str(), "." | "·" | "…");
        if is_dot(&tokens[i]) {
            let start = i;
            while i < tokens.len() && is_dot(&tokens[i]) {
                i += 1;
            }
            if i - start >= 2 {
                tokens.drain(start..i);
                i = start;
            }
        } else {
            i += 1;
        }
    }
}

fn median_line_font_size(lines: &[SubColLine]) -> f32 {
    let mut sizes: Vec<f32> = lines
        .iter()
        .map(|l| l.font_size)
        .filter(|&f| f > 0.0)
        .collect();
    if sizes.is_empty() {
        return 9.0;
    }
    sizes.sort_by(f32::total_cmp);
    sizes[sizes.len() / 2]
}

fn build_non_bridging_projection(lines: &[SubColLine], median_fs: f32) -> Vec<(f32, f32)> {
    let split_sep = (median_fs * 0.38).max(2.2 * small_text_scale(median_fs));
    let mut intervals = Vec::new();
    for line in lines {
        for tok in &line.tokens {
            if !token_bridges_other_lines(tok, line, lines, split_sep) {
                intervals.push((tok.bbox.left.0, tok.bbox.right.0));
            }
        }
    }
    if intervals.len() < 2 {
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
    merged
}

fn token_bridges_other_lines(
    tok: &SubColToken,
    owner: &SubColLine,
    lines: &[SubColLine],
    split_sep: f32,
) -> bool {
    let rl = tok.bbox.left.0 - 1.5;
    let rr = tok.bbox.right.0 + 1.5;
    let mut witnesses = 0usize;
    for other in lines {
        if std::ptr::eq(other, owner) {
            continue;
        }
        let mut inside: Vec<(f32, f32)> = other
            .tokens
            .iter()
            .filter(|t| t.bbox.right.0 > rl && t.bbox.left.0 < rr)
            .map(|t| (t.bbox.left.0, t.bbox.right.0))
            .collect();
        if inside.len() < 2 {
            continue;
        }
        inside.sort_by(|a, b| a.0.total_cmp(&b.0));
        if inside.windows(2).any(|w| w[1].0 - w[0].1 >= split_sep) {
            witnesses += 1;
        }
    }
    let required = if lines.len() >= 4 { 2 } else { 1 };
    witnesses >= required
}

fn is_valid_subcol_gutter(
    lines: &[SubColLine],
    gap_l: f32,
    gap_r: f32,
    median_fs: f32,
    scale: f32,
) -> bool {
    let gap = gap_r - gap_l;
    let mid = 0.5 * (gap_l + gap_r);
    let min_gap = (median_fs * MIN_SUBCOL_GAP_RATIO).max(MIN_SUBCOL_GAP_PT * scale);
    if gap < COMPACT_SUBCOL_GAP_PT * scale {
        return false;
    }
    let stats = measure_gutter_neighbors(lines, mid, gap_l, gap_r);
    if stats.both_sides < 2 {
        return false;
    }
    if lines.len() <= 3 {
        let short_min = (median_fs * SHORT_TABLE_GAP_RATIO).max(SHORT_TABLE_GAP_PT * scale);
        if gap < short_min && !stats.has_strong_numeric {
            return false;
        }
    }
    if stats.looks_like_prose_join || stats.looks_like_formula_split {
        return false;
    }
    if stats.is_cjk_heavy && gap < (median_fs * 1.15).max(10.0) {
        return false;
    }
    if gap >= min_gap {
        return stats.has_alignment || stats.has_strong_numeric || stats.short_label_pair;
    }
    stats.has_strong_numeric && stats.has_alignment && !stats.right_is_parenthetical_group
}

struct GutterNeighborStats {
    both_sides: usize,
    has_alignment: bool,
    has_strong_numeric: bool,
    short_label_pair: bool,
    looks_like_prose_join: bool,
    looks_like_formula_split: bool,
    is_cjk_heavy: bool,
    right_is_parenthetical_group: bool,
}

fn measure_gutter_neighbors(
    lines: &[SubColLine],
    mid: f32,
    gap_l: f32,
    gap_r: f32,
) -> GutterNeighborStats {
    let mut both_sides = 0usize;
    let mut left_rights = Vec::new();
    let mut right_lefts = Vec::new();
    let mut right_rights = Vec::new();
    let mut left_numeric = 0usize;
    let mut right_numeric = 0usize;
    let mut prose_connectors = 0usize;
    let mut formula_splits = 0usize;
    let mut cjk_pairs = 0usize;
    let mut short_pairs = 0usize;
    let mut right_paren_pairs = 0usize;

    for line in lines {
        let l_tok = line.tokens.iter().rev().find(|t| t.bbox.right.0 <= mid);
        let r_tok = line.tokens.iter().find(|t| t.bbox.left.0 >= mid);
        if let Some(lt) = l_tok {
            if lt.bbox.right.0 >= gap_l - 8.0 {
                left_rights.push(lt.bbox.right.0);
            }
            left_numeric += usize::from(is_subcol_numeric(&lt.text));
        }
        if let Some(rt) = r_tok {
            if rt.bbox.left.0 <= gap_r + 8.0 {
                right_lefts.push(rt.bbox.left.0);
            }
            if is_subcol_numeric(&rt.text) {
                right_numeric += 1;
                right_rights.push(rt.bbox.right.0);
            }
        }
        if let (Some(lt), Some(rt)) = (l_tok, r_tok) {
            both_sides += 1;
            short_pairs +=
                usize::from(lt.text.chars().count() <= 18 && rt.text.chars().count() <= 18);
            prose_connectors += usize::from(looks_like_prose_continuation(&lt.text, &rt.text));
            // A narrow relation glyph can straddle the proposed gutter and be
            // skipped by both neighbor searches. It still belongs to the
            // condition expression and must prevent a column split.
            let cuts_relation = line.tokens.iter().any(|token| {
                token.bbox.left.0 < mid
                    && token.bbox.right.0 > mid
                    && token
                        .text
                        .trim()
                        .chars()
                        .all(|ch| matches!(ch, '=' | '<' | '>' | '≤' | '≥' | '≠' | '≈'))
            });
            formula_splits += usize::from(
                cuts_relation
                    || lt
                        .text
                        .trim()
                        .chars()
                        .all(|c| matches!(c, '•' | '▪' | '◦' | '‣'))
                    || looks_like_formula_or_bracket_split(line, mid, lt, rt),
            );
            cjk_pairs += usize::from(contains_cjk(&lt.text) || contains_cjk(&rt.text));
            right_paren_pairs += usize::from(rt.text.trim_start().starts_with(['(', '[']));
        }
    }
    let min_aligned = 2.max(both_sides.div_ceil(2));
    let has_alignment = [
        left_rights.as_slice(),
        right_lefts.as_slice(),
        right_rights.as_slice(),
    ]
    .iter()
    .any(|vals| vals.len() >= min_aligned && best_alignment_ratio(vals, 3.0) >= 0.65);
    let has_strong_numeric = left_numeric >= 2
        || right_numeric >= 2
        || (both_sides == 2 && (left_numeric + right_numeric) >= 2);
    let short_label_pair = both_sides >= 2 && short_pairs * 4 >= both_sides * 3;
    let is_cjk_heavy = both_sides >= 2 && cjk_pairs * 2 >= both_sides;
    let looks_like_prose_join = both_sides >= 2
        && prose_connectors * 2 >= both_sides
        && (!has_strong_numeric || both_sides * 2 < lines.len() || is_cjk_heavy);
    let looks_like_formula_split = both_sides >= 2 && formula_splits * 2 >= both_sides;
    let right_is_parenthetical_group = both_sides >= 2 && right_paren_pairs * 2 >= both_sides;
    GutterNeighborStats {
        both_sides,
        has_alignment,
        has_strong_numeric,
        short_label_pair,
        looks_like_prose_join,
        looks_like_formula_split,
        is_cjk_heavy,
        right_is_parenthetical_group,
    }
}

fn contains_cjk(text: &str) -> bool {
    text.chars().any(is_cjk_char)
}

fn is_cjk_char(ch: char) -> bool {
    matches!(
        ch as u32,
        0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x3000..=0x303F | 0xFF00..=0xFFEF
    )
}

fn is_subcol_numeric(text: &str) -> bool {
    looks_numeric_or_quantity_cell(text) || is_numeric_value(text)
}

fn looks_like_formula_or_bracket_split(
    line: &SubColLine,
    mid: f32,
    left_tok: &SubColToken,
    right_tok: &SubColToken,
) -> bool {
    let lt = left_tok.text.trim();
    let rt = right_tok.text.trim();
    if lt.is_empty() || rt.is_empty() {
        return false;
    }
    let is_formula_op = |c: char| {
        matches!(
            c,
            '=' | '∈'
                | '≤'
                | '≥'
                | '<'
                | '>'
                | '≈'
                | '∼'
                | '→'
                | '←'
                | '↔'
                | '⇒'
                | '×'
                | '±'
        )
    };
    let pair_gap = (right_tok.bbox.left.0 - left_tok.bbox.right.0).max(0.0);
    let pair_fs = left_tok.font_size.max(right_tok.font_size).max(6.0);
    let right_is_prefixed_inequality = rt
        .chars()
        .next()
        .is_some_and(|c| matches!(c, '<' | '>' | '≤' | '≥'))
        && rt.chars().skip(1).any(|c| c.is_ascii_digit())
        && pair_gap >= (pair_fs * 1.15).max(10.0);
    if lt.chars().last().is_some_and(is_formula_op)
        || (rt.chars().next().is_some_and(is_formula_op) && !right_is_prefixed_inequality)
    {
        return true;
    }
    if matches!(lt, "+" | "-" | "−" | "÷" | "·") || matches!(rt, "+" | "−" | "÷" | "·") {
        return true;
    }
    let decimal_split = lt.ends_with(['.', '．'])
        && lt.chars().rev().nth(1).is_some_and(|c| c.is_ascii_digit())
        && rt.chars().next().is_some_and(|c| c.is_ascii_digit());
    if decimal_split || lt.ends_with([',', ';', '、', '，']) {
        return true;
    }
    let left_delta = unclosed_bracket_delta(lt);
    let right_delta = unclosed_bracket_delta(rt);
    if left_delta != 0 || right_delta > 0 {
        return true;
    }
    if right_delta < 0 {
        let prefix_delta: isize = line
            .tokens
            .iter()
            .filter(|t| t.bbox.right.0 <= mid)
            .map(|t| unclosed_bracket_delta(&t.text))
            .sum();
        return prefix_delta > 0 || !is_subcol_numeric(lt);
    }
    is_cm_math_bracket_glyph_split(line, mid, lt)
}

fn is_cm_math_bracket_glyph_split(line: &SubColLine, mid: f32, lt: &str) -> bool {
    let opens_cm_bracket = lt == "h" || lt.ends_with(" h");
    if !opens_cm_bracket {
        return false;
    }
    line.tokens
        .iter()
        .rev()
        .find(|t| t.bbox.left.0 >= mid)
        .is_some_and(|t| {
            let txt = t.text.trim();
            txt == "i" || txt.ends_with(" i")
        })
}

fn unclosed_bracket_delta(text: &str) -> isize {
    let mut delta = 0isize;
    for ch in text.chars() {
        match ch {
            '(' | '[' | '{' | '（' | '【' | '《' | '“' => delta += 1,
            ')' | ']' | '}' | '）' | '】' | '》' | '”' => delta -= 1,
            _ => {}
        }
    }
    delta
}

fn gutter_has_too_many_body_crossings(lines: &[SubColLine], mid: f32) -> bool {
    let max_row = lines.iter().map(|l| l.row_idx).max().unwrap_or(0);
    let mut body_lines = 0usize;
    let mut body_crossings = 0usize;
    for line in lines {
        let is_header_tier = max_row >= 2 && line.row_idx < 2 && line.row_idx < max_row;
        let is_single_banner = line.tokens.len() == 1;
        if is_header_tier || is_single_banner {
            continue;
        }
        body_lines += 1;
        let crosses = line
            .tokens
            .iter()
            .any(|t| t.bbox.left.0 < mid - 1.5 && t.bbox.right.0 > mid + 1.5);
        if crosses {
            body_crossings += 1;
        }
    }
    body_lines > 0 && body_crossings * 5 > body_lines
}

fn looks_like_prose_continuation(left: &str, right: &str) -> bool {
    let last_word = left.split_whitespace().last().unwrap_or("");
    let lower_last = last_word.to_ascii_lowercase();
    let connector = matches!(
        lower_last.as_str(),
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
            | "is"
            | "are"
            | "that"
            | "from"
            | "by"
            | "on"
            | "at"
            | "as"
    );
    let right_trimmed = right.trim_start();
    let right_lower = right_trimmed.chars().next().is_some_and(char::is_lowercase);
    let parenthetical_note = right_trimmed.starts_with(['(', '['])
        && !looks_numeric_or_quantity_cell(left)
        && !is_numeric_value(left)
        && !looks_numeric_or_quantity_cell(right_trimmed);
    let cjk_continuation =
        left.trim_end()
            .chars()
            .last()
            .is_some_and(|c| is_cjk_char(c) || matches!(c, '，' | '、' | '；' | '：' | '（' | '“'))
            && right_trimmed.chars().next().is_some_and(|c| {
                is_cjk_char(c) || matches!(c, '，' | '。' | '、' | '；' | '）' | '”')
            });
    let long_sentence = left.split_whitespace().count() >= 4
        && right.split_whitespace().count() >= 4
        && !left.trim_end().ends_with(['.', ':', ';']);
    connector || parenthetical_note || cjk_continuation || (long_sentence && right_lower)
}

fn validate_subcol_partition(
    lines: &[SubColLine],
    gutters: &[f32],
    col_left: f32,
    col_right: f32,
) -> bool {
    let mut bounds = Vec::with_capacity(gutters.len() + 2);
    bounds.push(col_left);
    bounds.extend_from_slice(gutters);
    bounds.push(col_right);
    let sub_count = bounds.len() - 1;
    let mut multi_sub_lines = 0usize;
    let mut distinct_rows: Vec<usize> = Vec::new();
    let mut multi_rows: Vec<usize> = Vec::new();
    for line in lines {
        if !distinct_rows.contains(&line.row_idx) {
            distinct_rows.push(line.row_idx);
        }
        let mut hit = vec![false; sub_count];
        for tok in &line.tokens {
            let cx = tok.bbox.center().0.0;
            let idx = locate_subcol_index(cx, &bounds);
            hit[idx] = true;
        }
        if hit.into_iter().filter(|&b| b).count() >= 2 {
            multi_sub_lines += 1;
            if !multi_rows.contains(&line.row_idx) {
                multi_rows.push(line.row_idx);
            }
        }
    }
    let single_banner_rows = distinct_rows
        .iter()
        .filter(|&&r| {
            let row_lines: Vec<&SubColLine> = lines.iter().filter(|l| l.row_idx == r).collect();
            row_lines.len() == 1 && row_lines[0].tokens.len() == 1
        })
        .count();
    let effective_rows = distinct_rows.len().saturating_sub(single_banner_rows);
    let min_multi = if effective_rows >= 4 {
        3.min(lines.len())
    } else {
        2
    };
    if multi_sub_lines < min_multi || multi_sub_lines * 10 < lines.len() * 4 {
        return false;
    }
    if effective_rows >= 4 {
        return multi_rows.len() >= 3 && multi_rows.len() * 10 >= distinct_rows.len() * 4;
    }
    true
}

fn locate_subcol_index(x: f32, bounds: &[f32]) -> usize {
    let sub_count = bounds.len().saturating_sub(1);
    for idx in 0..sub_count {
        if x < bounds[idx + 1] {
            return idx;
        }
    }
    sub_count.saturating_sub(1)
}

fn rebuild_table_with_subdivided_cols(
    original: &Table,
    orig_buckets: &[Vec<TableInputItem>],
    plans: &[ColumnPlan],
    total_new_cols: usize,
) -> Option<(Table, Vec<Vec<TableInputItem>>)> {
    let (x_coords, x_widths) = build_subdivided_x_coords(original, plans, total_new_cols);
    let row_count = original.row_count();
    let mut cells: Vec<TableCell> = Vec::with_capacity(row_count * total_new_cols);
    let mut buckets: Vec<Vec<TableInputItem>> = Vec::with_capacity(row_count * total_new_cols);
    let mut grid: Vec<Vec<Option<CellId>>> = vec![vec![None; total_new_cols]; row_count];

    for (orig_idx, orig_cell) in original.cells.iter().enumerate() {
        let items = orig_buckets.get(orig_idx).map(Vec::as_slice).unwrap_or(&[]);
        let new_col_start = plans[orig_cell.col].new_start;
        let new_col_end = plans[orig_cell.col + orig_cell.col_span - 1].new_start
            + plans[orig_cell.col + orig_cell.col_span - 1].sub_count();
        let new_col_span = new_col_end - new_col_start;
        if orig_cell.col_span > 1 || plans[orig_cell.col].sub_count() == 1 {
            emit_merged_subcol_cell(
                original,
                orig_cell,
                new_col_start,
                new_col_span,
                &x_coords,
                &x_widths,
                items.to_vec(),
                &mut cells,
                &mut buckets,
                &mut grid,
            );
            continue;
        }
        emit_subdivided_single_col_cell(
            original,
            orig_cell,
            &plans[orig_cell.col],
            &x_coords,
            &x_widths,
            items,
            &mut cells,
            &mut buckets,
            &mut grid,
        );
    }
    let rows = build_subdivided_rows(original, &grid)?;
    let rebuilt = Table {
        id: original.id,
        page: original.page,
        end_page: original.end_page,
        bbox: original.bbox,
        col_count: total_new_cols,
        x_coords,
        x_widths,
        y_coords: original.y_coords.clone(),
        y_widths: original.y_widths.clone(),
        page_segments: Vec::new(),
        rows,
        cells,
        is_borderless: original.is_borderless,
        is_text_block: false,
        level: original.level,
        previous_table_id: original.previous_table_id,
        next_table_id: original.next_table_id,
    };
    Some((rebuilt, buckets))
}

fn build_subdivided_x_coords(
    original: &Table,
    plans: &[ColumnPlan],
    total_new_cols: usize,
) -> (Vec<f32>, Vec<f32>) {
    let mut xs = Vec::with_capacity(total_new_cols + 1);
    let mut xw = Vec::with_capacity(total_new_cols + 1);
    xs.push(original.x_coords[0]);
    xw.push(original.x_widths.first().copied().unwrap_or(0.0));
    for (col, plan) in plans.iter().enumerate() {
        for &gx in &plan.bounds[1..plan.bounds.len() - 1] {
            xs.push(gx);
            xw.push(0.0);
        }
        xs.push(original.x_coords[col + 1]);
        xw.push(original.x_widths.get(col + 1).copied().unwrap_or(0.0));
    }
    (xs, xw)
}

#[allow(clippy::too_many_arguments)]
fn emit_merged_subcol_cell(
    original: &Table,
    orig_cell: &TableCell,
    new_col: usize,
    new_col_span: usize,
    x_coords: &[f32],
    x_widths: &[f32],
    items: Vec<TableInputItem>,
    cells: &mut Vec<TableCell>,
    buckets: &mut Vec<Vec<TableInputItem>>,
    grid: &mut [Vec<Option<CellId>>],
) {
    let cid = CellId::new(cells.len());
    let left = x_coords[new_col] - 0.5 * x_widths[new_col];
    let right = x_coords[new_col + new_col_span] + 0.5 * x_widths[new_col + new_col_span];
    let mut cell = TableCell::new(
        original.page,
        orig_cell.row,
        new_col,
        orig_cell.row_span,
        new_col_span,
        BBox::new(left, orig_cell.bbox.bottom.0, right, orig_cell.bbox.top.0),
    );
    cell.kind = orig_cell.kind;
    cells.push(cell);
    buckets.push(items);
    for grid_row in grid.iter_mut().skip(orig_cell.row).take(orig_cell.row_span) {
        for slot in grid_row.iter_mut().skip(new_col).take(new_col_span) {
            *slot = Some(cid);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_subdivided_single_col_cell(
    original: &Table,
    orig_cell: &TableCell,
    plan: &ColumnPlan,
    x_coords: &[f32],
    x_widths: &[f32],
    items: &[TableInputItem],
    cells: &mut Vec<TableCell>,
    buckets: &mut Vec<Vec<TableInputItem>>,
    grid: &mut [Vec<Option<CellId>>],
) {
    let sub_count = plan.sub_count();
    if should_keep_cell_spanning_all_subcols(original, orig_cell, plan, items) {
        emit_merged_subcol_cell(
            original,
            orig_cell,
            plan.new_start,
            sub_count,
            x_coords,
            x_widths,
            items.to_vec(),
            cells,
            buckets,
            grid,
        );
        return;
    }
    if try_emit_grouped_subcol_header_cells(
        original, orig_cell, plan, x_coords, x_widths, items, cells, buckets, grid,
    ) {
        return;
    }
    let distributed = distribute_items_to_subcols(items, &plan.bounds);
    for (sub_idx, sub_items) in distributed.into_iter().enumerate() {
        emit_merged_subcol_cell(
            original,
            orig_cell,
            plan.new_start + sub_idx,
            1,
            x_coords,
            x_widths,
            sub_items,
            cells,
            buckets,
            grid,
        );
    }
}

fn should_keep_cell_spanning_all_subcols(
    original: &Table,
    orig_cell: &TableCell,
    plan: &ColumnPlan,
    items: &[TableInputItem],
) -> bool {
    let spans = extract_split_cell_spans(items);
    if spans.is_empty() {
        return false;
    }
    let lines = cluster_spans_into_subcol_lines(&spans, orig_cell.row);
    if lines.is_empty() || lines.iter().any(|l| l.tokens.is_empty()) {
        return false;
    }
    let gutters = &plan.bounds[1..plan.bounds.len() - 1];
    let col_left = plan.bounds[0];
    let col_right = *plan.bounds.last().unwrap();
    let col_w = (col_right - col_left).max(1.0);
    if lines.len() > 1 {
        return is_multi_line_footer_prose(original, orig_cell, &lines, col_w);
    }
    let first_left = lines[0].tokens.first().unwrap().bbox.left.0;
    let last_right = lines[0].tokens.last().unwrap().bbox.right.0;
    let max_inner_gap = lines[0]
        .tokens
        .windows(2)
        .map(|w| (w[1].bbox.left.0 - w[0].bbox.right.0).max(0.0))
        .fold(0.0_f32, f32::max);
    let crossed_gutters = gutters
        .iter()
        .filter(|&&gx| first_left < gx - 1.5 && last_right > gx + 1.5)
        .count();
    let is_single_phrase = lines[0].tokens.len() == 1
        || max_inner_gap <= (lines[0].font_size * 0.65).max(4.5)
        || (crossed_gutters >= 2 && is_continuous_prose_banner_line(&lines[0], col_w));
    if !is_single_phrase {
        return false;
    }
    let text = lines[0]
        .tokens
        .iter()
        .map(|t| t.text.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    if is_numeric_value(text.trim()) {
        return false;
    }
    let crosses_gutter = crossed_gutters > 0;
    let phrase_cx = 0.5 * (first_left + last_right);
    let col_cx = 0.5 * (col_left + col_right);
    let centered_in_col = (phrase_cx - col_cx).abs() <= col_w * 0.22;
    let in_header_zone = orig_cell.row == 0 && original.row_count() >= 2;
    crosses_gutter || (in_header_zone && centered_in_col)
}

fn is_multi_line_footer_prose(
    original: &Table,
    orig_cell: &TableCell,
    lines: &[SubColLine],
    col_w: f32,
) -> bool {
    let is_footer_cell = orig_cell.row + 1 == original.row_count() && original.row_count() >= 3;
    if !is_footer_cell {
        return false;
    }
    let all_continuous = lines.iter().all(|l| {
        let gap = l
            .tokens
            .windows(2)
            .map(|w| (w[1].bbox.left.0 - w[0].bbox.right.0).max(0.0))
            .fold(0.0_f32, f32::max);
        l.tokens.len() == 1 || gap <= (l.font_size * 0.90).max(7.0)
    });
    all_continuous
        && lines
            .iter()
            .any(|l| is_continuous_prose_banner_line(l, col_w))
}

#[allow(clippy::too_many_arguments)]
fn try_emit_grouped_subcol_header_cells(
    original: &Table,
    orig_cell: &TableCell,
    plan: &ColumnPlan,
    x_coords: &[f32],
    x_widths: &[f32],
    items: &[TableInputItem],
    cells: &mut Vec<TableCell>,
    buckets: &mut Vec<Vec<TableInputItem>>,
    grid: &mut [Vec<Option<CellId>>],
) -> bool {
    let sub_count = plan.sub_count();
    if sub_count < 3 || orig_cell.row >= 2 || orig_cell.row + 1 >= original.row_count() {
        return false;
    }
    let spans = extract_split_cell_spans(items);
    let lines = cluster_spans_into_subcol_lines(&spans, orig_cell.row);
    if lines.len() != 1 || lines[0].tokens.len() < 2 || lines[0].tokens.len() >= sub_count {
        return false;
    }
    let tokens = &lines[0].tokens;
    let any_crosses = tokens.iter().any(|t| {
        plan.bounds[1..sub_count]
            .iter()
            .any(|&gx| t.bbox.left.0 < gx - 1.5 && t.bbox.right.0 > gx + 1.5)
    });
    if !any_crosses {
        return false;
    }
    let Some(groups) = assign_header_tokens_to_subcol_groups(tokens, &plan.bounds) else {
        return false;
    };
    let group_buckets = distribute_items_to_header_groups(items, &groups, &plan.bounds);
    let mut cursor = 0usize;
    for ((start, end), g_items) in groups.into_iter().zip(group_buckets) {
        emit_empty_subcol_range(
            original,
            orig_cell,
            plan.new_start,
            cursor..start,
            x_coords,
            x_widths,
            cells,
            buckets,
            grid,
        );
        emit_merged_subcol_cell(
            original,
            orig_cell,
            plan.new_start + start,
            end - start + 1,
            x_coords,
            x_widths,
            g_items,
            cells,
            buckets,
            grid,
        );
        cursor = end + 1;
    }
    emit_empty_subcol_range(
        original,
        orig_cell,
        plan.new_start,
        cursor..sub_count,
        x_coords,
        x_widths,
        cells,
        buckets,
        grid,
    );
    true
}

fn distribute_items_to_header_groups(
    items: &[TableInputItem],
    groups: &[(usize, usize)],
    bounds: &[f32],
) -> Vec<Vec<TableInputItem>> {
    let mut group_buckets = vec![Vec::new(); groups.len()];
    for item in items {
        let cx = item.bbox().center().0.0;
        let best = groups
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| {
                let ca = 0.5 * (bounds[a.0] + bounds[a.1 + 1]);
                let cb = 0.5 * (bounds[b.0] + bounds[b.1 + 1]);
                (ca - cx).abs().total_cmp(&(cb - cx).abs())
            })
            .map(|(idx, _)| idx)
            .unwrap_or(0);
        group_buckets[best].push(item.clone());
    }
    group_buckets
}

#[allow(clippy::too_many_arguments)]
fn emit_empty_subcol_range(
    original: &Table,
    orig_cell: &TableCell,
    new_start: usize,
    range: Range<usize>,
    x_coords: &[f32],
    x_widths: &[f32],
    cells: &mut Vec<TableCell>,
    buckets: &mut Vec<Vec<TableInputItem>>,
    grid: &mut [Vec<Option<CellId>>],
) {
    for idx in range {
        emit_merged_subcol_cell(
            original,
            orig_cell,
            new_start + idx,
            1,
            x_coords,
            x_widths,
            Vec::new(),
            cells,
            buckets,
            grid,
        );
    }
}

fn assign_header_tokens_to_subcol_groups(
    tokens: &[SubColToken],
    bounds: &[f32],
) -> Option<Vec<(usize, usize)>> {
    let sub_count = bounds.len().saturating_sub(1);
    let mut groups: Vec<(usize, usize)> = Vec::with_capacity(tokens.len());
    for tok in tokens {
        let start = (0..sub_count).find(|&i| tok.bbox.left.0 < bounds[i + 1] - 1.5)?;
        let end = (0..sub_count)
            .rev()
            .find(|&i| tok.bbox.right.0 > bounds[i] + 1.5)?;
        if end < start {
            return None;
        }
        if let Some(&(_, prev_end)) = groups.last()
            && start <= prev_end
        {
            return None;
        }
        groups.push((start, end));
    }
    groups.iter().any(|&(s, e)| e > s).then_some(groups)
}

fn distribute_items_to_subcols(
    items: &[TableInputItem],
    bounds: &[f32],
) -> Vec<Vec<TableInputItem>> {
    let sub_count = bounds.len().saturating_sub(1).max(1);
    let mut out = vec![Vec::new(); sub_count];
    for item in items {
        match item {
            TableInputItem::Span(span) => {
                let mut pieces = Vec::new();
                split_span_for_subcol(span, &mut pieces);
                for piece in pieces {
                    assign_span_piece_to_subcols(piece, bounds, &mut out);
                }
            }
            TableInputItem::TextLine(line) => {
                for span in &line.spans {
                    if span.is_empty() || span.is_whitespace_only() {
                        continue;
                    }
                    let mut pieces = Vec::new();
                    split_span_for_subcol(span, &mut pieces);
                    for piece in pieces {
                        assign_span_piece_to_subcols(piece, bounds, &mut out);
                    }
                }
            }
            other => {
                let idx = locate_subcol_index(other.bbox().center().0.0, bounds);
                out[idx].push(other.clone());
            }
        }
    }
    out
}

fn assign_span_piece_to_subcols(
    piece: StyledSpan,
    bounds: &[f32],
    out: &mut [Vec<TableInputItem>],
) {
    let sub_count = out.len();
    let crosses = (1..sub_count)
        .any(|i| piece.bbox.left.0 < bounds[i] - 1.5 && piece.bbox.right.0 > bounds[i] + 1.5);
    if !crosses || is_atomic_number(&piece) || !piece.text.chars().any(is_pdf_whitespace) {
        let idx = locate_subcol_index(piece.bbox.center().0.0, bounds);
        out[idx].push(TableInputItem::Span(piece));
        return;
    }
    let mut placed = false;
    for (idx, bucket) in out.iter_mut().enumerate() {
        if let Some(sliced) = piece.slice_x_range(bounds[idx], bounds[idx + 1], true)
            && !sliced.is_empty()
            && !sliced.is_whitespace_only()
        {
            bucket.push(TableInputItem::Span(sliced));
            placed = true;
        }
    }
    if !placed {
        let idx = locate_subcol_index(piece.bbox.center().0.0, bounds);
        out[idx].push(TableInputItem::Span(piece));
    }
}

fn build_subdivided_rows(original: &Table, grid: &[Vec<Option<CellId>>]) -> Option<Vec<TableRow>> {
    let mut rows = Vec::with_capacity(grid.len());
    for (r, slots) in grid.iter().enumerate() {
        let cell_ids: Option<Vec<CellId>> = slots.iter().copied().collect();
        rows.push(TableRow {
            id: None,
            row_index: r,
            bbox: original.rows[r].bbox,
            cell_ids: cell_ids?,
            is_header_row: original.rows[r].is_header_row,
        });
    }
    Some(rows)
}
