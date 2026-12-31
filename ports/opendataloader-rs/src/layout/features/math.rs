use super::BaseLine;
use crate::{
    layout::{filter::FilteredPage, line::is_math_font_name, text_utils::is_tall_math_delimiter},
    model::{BBox, LineOrientation, StyledSpan},
};

const MAX_EQUATION_HEIGHT_FACTOR: f32 = 13.5;
const BARRIER_OVERLAP_LIMIT: f32 = 0.05;

pub(super) fn display_regions(
    page: &FilteredPage,
    lines: &[BaseLine],
    tables: &[BBox],
    protected_barriers: &[BBox],
) -> Vec<BBox> {
    let mut regions: Vec<BBox> = Vec::new();
    let frac_seeds = collect_vector_fraction_seeds(page, lines, tables, protected_barriers);
    for seed in frac_seeds {
        push_or_merge_region(&mut regions, seed);
    }
    let nonlinear_seeds = collect_nonlinear_math_seeds(page, lines, tables, protected_barriers);
    for seed in nonlinear_seeds {
        push_or_merge_region(&mut regions, seed);
    }
    let tall_seeds = collect_tall_delimiter_math_seeds(page, lines, tables, protected_barriers);
    for seed in tall_seeds {
        push_or_merge_region(&mut regions, seed);
    }
    regions
}

pub(super) fn page_has_dense_math(filtered: &FilteredPage, math_regions: &[BBox]) -> bool {
    if math_regions.len() >= 2 {
        return true;
    }
    if !math_regions.is_empty() && filtered.has_dense_math {
        return true;
    }
    filtered.has_dense_math && count_math_operator_chars(&filtered.spans) >= 8
}

fn count_math_operator_chars(spans: &[StyledSpan]) -> usize {
    spans
        .iter()
        .flat_map(|s| s.text.chars())
        .filter(|&ch| is_explicit_math_operator(ch))
        .count()
}

fn is_explicit_math_operator(ch: char) -> bool {
    is_tall_math_delimiter(ch)
        || matches!(
            ch,
            '∑' | '∏'
                | '∫'
                | '≤'
                | '≥'
                | '≠'
                | '≈'
                | '≡'
                | '∈'
                | '∉'
                | '⊂'
                | '⊆'
                | '∪'
                | '∩'
                | '∀'
                | '∃'
                | '∂'
                | '∇'
                | '→'
                | '⇒'
                | '⇔'
                | '∞'
                | '√'
                | '⃓'
                | '≜'
        )
}

fn is_tall_delimiter_piece(ch: char) -> bool {
    is_tall_math_delimiter(ch) || matches!(ch, '⃓' | '︂' | '︃')
}

fn is_tall_math_delimiter_span(span: &StyledSpan) -> bool {
    span.text.chars().any(is_tall_delimiter_piece)
        || (span.font_size.0 >= 15.0
            && span.bbox.height().0 >= 16.0
            && span.text.chars().any(|c| matches!(c, '\x03' | '\x04')))
}

fn collect_vector_fraction_seeds(
    page: &FilteredPage,
    lines: &[BaseLine],
    tables: &[BBox],
    barriers: &[BBox],
) -> Vec<BBox> {
    let page_w = page.page_box.width().0.max(1.0);
    let mut seeds = Vec::new();
    for (idx, line) in page.lines.iter().enumerate() {
        if line.orientation != LineOrientation::Horizontal || line.thickness.0 > 2.6 {
            continue;
        }
        let lb = line.bbox();
        let len = lb.width().0;
        if len < 6.0 || len > page_w * 0.48 {
            continue;
        }
        if tables.iter().any(|&t| t.contains_center_of(lb))
            || barriers.iter().any(|&b| b.overlap_area(lb) > 0.0)
            || is_parallel_table_rule(page, idx, lb)
        {
            continue;
        }
        let Some((seed_box, host_fs)) = fraction_bar_cluster(page, lines, lb, barriers) else {
            continue;
        };
        let expanded = expand_equation_box(page, lines, seed_box, host_fs, tables, barriers);
        if (has_equation_relation_in_box(page, expanded)
            || has_legacy_fraction_equation_signal(page, expanded, host_fs))
            && is_valid_equation_box(expanded, host_fs, tables, barriers)
        {
            seeds.push(expanded);
        }
    }
    seeds
}

fn is_parallel_table_rule(page: &FilteredPage, self_idx: usize, bar: BBox) -> bool {
    let bw = bar.width().0;
    let by = bar.center().1.0;
    let mut same_span_count = 0usize;
    let mut enclosing_count = 0usize;
    for (idx, other) in page.lines.iter().enumerate() {
        if idx == self_idx || other.orientation != LineOrientation::Horizontal {
            continue;
        }
        let ob = other.bbox();
        let dy = (ob.center().1.0 - by).abs();
        if !(8.0..=160.0).contains(&dy) {
            continue;
        }
        let same_span = bw >= 65.0
            && (ob.left.0 - bar.left.0).abs() <= 6.0
            && (ob.right.0 - bar.right.0).abs() <= 6.0;
        let enclosed_by_wider = ob.width().0 >= bw * 1.4
            && ob.left.0 <= bar.left.0 + 6.0
            && ob.right.0 >= bar.right.0 - 6.0;
        if same_span {
            same_span_count += 1;
        } else if enclosed_by_wider {
            enclosing_count += 1;
        }
        if same_span_count >= 2 || enclosing_count >= 2 {
            return true;
        }
    }
    false
}

fn has_legacy_fraction_equation_signal(page: &FilteredPage, bbox: BBox, host_fs: f32) -> bool {
    let mut has_ctrl_or_fffd = false;
    let mut has_tall_delim = false;
    for span in &page.spans {
        if span.is_whitespace_only() || !bbox.contains_center_of(span.bbox) {
            continue;
        }
        if span
            .text
            .chars()
            .any(|c| matches!(c, '\x01' | '\x03' | '\x04' | '\u{FFFD}'))
        {
            has_ctrl_or_fffd = true;
        }
        if is_tall_math_delimiter_span(span) || span.bbox.height().0 >= host_fs * 1.7 {
            has_tall_delim = true;
        }
    }
    has_ctrl_or_fffd && (has_tall_delim || has_right_aligned_eq_number(page, bbox))
}

fn has_right_aligned_eq_number(page: &FilteredPage, bbox: BBox) -> bool {
    page.spans.iter().any(|span| {
        let t = span.text.trim();
        let cy = span.bbox.center().1.0;
        span.bbox.left.0 >= bbox.right.0 - 4.0
            && cy >= bbox.bottom.0 - 8.0
            && cy <= bbox.top.0 + 8.0
            && t.starts_with('(')
            && t.ends_with(')')
            && t.len() >= 3
            && t.len() <= 6
            && t[1..t.len() - 1].bytes().all(|b| b.is_ascii_digit())
    })
}

fn has_equation_relation_in_box(page: &FilteredPage, bbox: BBox) -> bool {
    page.spans.iter().any(|s| {
        !s.is_whitespace_only() && bbox.contains_center_of(s.bbox) && has_equation_relation(&s.text)
    })
}

fn fraction_bar_cluster(
    page: &FilteredPage,
    lines: &[BaseLine],
    bar: BBox,
    barriers: &[BBox],
) -> Option<(BBox, f32)> {
    let y = bar.center().1.0;
    let mut above_spans: Vec<BBox> = Vec::new();
    let mut below_spans: Vec<BBox> = Vec::new();
    let mut host_fs = 0.0_f32;
    for span in &page.spans {
        if span.is_whitespace_only()
            || span.bbox.horizontal_overlap(bar) <= 0.0
            || !is_fraction_term_span(span)
            || is_in_prose_or_barrier(span.bbox, lines, barriers)
        {
            continue;
        }
        let fs = span.font_size.0.max(6.0);
        let max_gap = fs * 1.7;
        if span.bbox.bottom.0 >= y - fs * 0.35 && span.bbox.bottom.0 <= y + max_gap {
            above_spans.push(span.bbox);
            host_fs = host_fs.max(fs);
        } else if span.bbox.top.0 <= y + fs * 0.35 && span.bbox.top.0 >= y - max_gap {
            below_spans.push(span.bbox);
            host_fs = host_fs.max(fs);
        }
    }
    if above_spans.is_empty() || below_spans.is_empty() {
        return None;
    }
    let fs = host_fs.max(8.0);
    if has_wide_column_gap(&above_spans, fs) || has_wide_column_gap(&below_spans, fs) {
        return None;
    }
    let a = above_spans.into_iter().reduce(BBox::union)?;
    let b = below_spans.into_iter().reduce(BBox::union)?;
    Some((bar.union(a).union(b), fs))
}

fn has_wide_column_gap(boxes: &[BBox], fs: f32) -> bool {
    if boxes.len() < 2 {
        return false;
    }
    let mut sorted = boxes.to_vec();
    sorted.sort_by(|a, b| a.left.0.total_cmp(&b.left.0));
    sorted
        .windows(2)
        .any(|w| w[1].left.0 - w[0].right.0 > fs * 2.5)
}

fn is_fraction_term_span(span: &StyledSpan) -> bool {
    let trimmed = span.text.trim();
    if trimmed.is_empty() || trimmed.chars().count() > 42 {
        return false;
    }
    !super::is_body_prose(trimmed) && !trimmed.ends_with(['.', '。', ';', '；', ':'])
}

fn collect_nonlinear_math_seeds(
    page: &FilteredPage,
    lines: &[BaseLine],
    tables: &[BBox],
    barriers: &[BBox],
) -> Vec<BBox> {
    let mut seeds = Vec::new();
    let equation_lines = super::group_spans_into_lines(page.page_box, &page.spans);
    for line in &equation_lines {
        if !has_equation_relation(&line.text)
            || super::is_body_prose(&line.text)
            || tables.iter().any(|&b| b.contains_center_of(line.bbox))
            || barriers
                .iter()
                .any(|&b| line.bbox.intersection_percent(b) > BARRIER_OVERLAP_LIMIT)
        {
            continue;
        }
        let spans: Vec<_> = line
            .span_indices
            .iter()
            .filter_map(|i| page.spans.get(i.0))
            .collect();
        let math_chars: usize = spans
            .iter()
            .filter(|s| is_math_font_name(&s.font_name) || has_corrupted_math_run(&s.text))
            .map(|s| s.char_len())
            .sum();
        if math_chars < 3 || spans.iter().any(|s| !math_component(s, line.font_size)) {
            continue;
        }
        let expanded =
            expand_equation_box(page, lines, line.bbox, line.font_size, tables, barriers);
        if !has_nonlinear_or_corrupted_math(page, expanded, line.font_size) {
            continue;
        }
        if is_valid_equation_box(expanded, line.font_size, tables, barriers) {
            seeds.push(expanded);
        }
    }
    seeds
}

fn collect_tall_delimiter_math_seeds(
    page: &FilteredPage,
    lines: &[BaseLine],
    tables: &[BBox],
    barriers: &[BBox],
) -> Vec<BBox> {
    let pieces: Vec<(BBox, f32)> = page
        .spans
        .iter()
        .filter(|s| {
            !s.is_whitespace_only()
                && is_tall_math_delimiter_span(s)
                && !tables.iter().any(|&t| t.contains_center_of(s.bbox))
                && !barriers
                    .iter()
                    .any(|&b| s.bbox.intersection_percent(b) > BARRIER_OVERLAP_LIMIT)
        })
        .map(|s| (s.bbox, s.font_size.0.max(7.0)))
        .collect();
    if pieces.len() < 2 {
        return Vec::new();
    }
    let mut visited = vec![false; pieces.len()];
    let mut seeds = Vec::new();
    for start in 0..pieces.len() {
        if visited[start] {
            continue;
        }
        visited[start] = true;
        let mut queue = vec![start];
        let mut cluster_box = pieces[start].0;
        let mut host_fs = pieces[start].1;
        let mut cursor = 0;
        while cursor < queue.len() {
            let cur = pieces[queue[cursor]].0;
            cursor += 1;
            let probe = BBox::new(
                cur.left.0 - 48.0,
                cur.bottom.0 - 20.0,
                cur.right.0 + 48.0,
                cur.top.0 + 20.0,
            );
            for (other, &(ob, ofs)) in pieces.iter().enumerate() {
                if !visited[other] && probe.overlaps(ob) {
                    visited[other] = true;
                    cluster_box = cluster_box.union(ob);
                    host_fs = host_fs.max(ofs);
                    queue.push(other);
                }
            }
        }
        if queue.len() < 2 {
            continue;
        }
        let expanded = expand_equation_box(page, lines, cluster_box, host_fs, tables, barriers);
        if is_valid_equation_box(expanded, host_fs, tables, barriers) {
            seeds.push(expanded);
        }
    }
    seeds
}

fn expand_equation_box(
    page: &FilteredPage,
    lines: &[BaseLine],
    seed: BBox,
    host_fs: f32,
    tables: &[BBox],
    barriers: &[BBox],
) -> BBox {
    let mut bbox = seed;
    let pad_x = host_fs.max(6.0) * 2.2;
    let pad_y = host_fs.max(6.0) * 1.15;
    let page_h = page.page_box.height().0.max(1.0);
    let body_top = page.page_box.top.0 - page_h * 0.085;
    let body_bottom = page.page_box.bottom.0 + page_h * 0.07;
    for _ in 0..3 {
        let probe = BBox::new(
            bbox.left.0 - pad_x,
            (bbox.bottom.0 - pad_y).max(body_bottom),
            bbox.right.0 + pad_x,
            (bbox.top.0 + pad_y).min(body_top),
        );
        let previous = bbox;
        for span in &page.spans {
            if span.is_whitespace_only()
                || span.bbox.top.0 > body_top
                || span.bbox.bottom.0 < body_bottom
                || !probe.overlaps(span.bbox)
                || !equation_neighbor_span(span, host_fs)
                || is_in_prose_or_barrier(span.bbox, lines, barriers)
                || tables.iter().any(|&t| t.contains_center_of(span.bbox))
            {
                continue;
            }
            let next_box = bbox.union(span.bbox);
            if !barriers
                .iter()
                .any(|&b| b.intersection_percent(next_box) > BARRIER_OVERLAP_LIMIT)
            {
                bbox = next_box;
            }
        }
        for line in &page.lines {
            let lb = line.bbox();
            if line.orientation == LineOrientation::Horizontal
                && lb.top.0 <= body_top
                && lb.bottom.0 >= body_bottom
                && lb.width().0 >= 5.0
                && lb.width().0 <= page.page_box.width().0 * 0.48
                && probe.contains_center_of(lb)
                && !tables.iter().any(|&t| t.contains_center_of(lb))
            {
                bbox = bbox.union(lb);
            }
        }
        if bbox == previous {
            break;
        }
    }
    bbox
}

fn equation_neighbor_span(span: &StyledSpan, host_fs: f32) -> bool {
    let text = span.text.trim();
    if text.ends_with(':') && !has_equation_relation(text) {
        return false;
    }
    if math_component(span, host_fs) {
        return true;
    }
    if has_equation_relation(text) && text.chars().count() <= 40 && !super::is_body_prose(text) {
        return true;
    }
    text.chars().count() <= 14
        && !text.chars().any(super::text_roles::is_cjk_character)
        && text
            .split_whitespace()
            .filter(|w| w.chars().count() >= 5 && w.chars().all(char::is_alphabetic))
            .count()
            == 0
}

fn has_nonlinear_or_corrupted_math(page: &FilteredPage, bbox: BBox, host_fs: f32) -> bool {
    let mut fffd_count = 0usize;
    let mut primary_baselines: Vec<(f32, bool)> = Vec::new();
    for span in &page.spans {
        if span.is_whitespace_only() || !bbox.contains_center_of(span.bbox) {
            continue;
        }
        if has_corrupted_math_run(&span.text) {
            return true;
        }
        fffd_count += span.text.chars().filter(|&c| c == '\u{FFFD}').count();
        if span.bbox.height().0 >= host_fs * 1.85
            || span
                .text
                .chars()
                .any(|c| is_tall_delimiter_piece(c) || matches!(c, '∑' | '∏' | '∫'))
        {
            return true;
        }
        if span.font_size.0 >= host_fs * 0.72 {
            let y = span.baseline.0;
            let has_eq = has_equation_relation(&span.text);
            if let Some(entry) = primary_baselines
                .iter_mut()
                .find(|(prev, _)| (*prev - y).abs() < host_fs * 0.55)
            {
                entry.1 |= has_eq;
            } else {
                primary_baselines.push((y, has_eq));
            }
        }
    }
    if fffd_count >= 2 {
        return true;
    }
    primary_baselines.len() >= 2 && !primary_baselines.iter().all(|&(_, has_eq)| has_eq)
}

fn has_corrupted_math_run(text: &str) -> bool {
    let mut prev: Option<char> = None;
    let mut run = 0usize;
    for ch in text.chars() {
        if matches!(ch as u32, 0x1D400..=0x1D7FF) && prev == Some(ch) {
            run += 1;
            if run >= 4 {
                return true;
            }
        } else {
            prev = Some(ch);
            run = 1;
        }
    }
    false
}

fn is_valid_equation_box(bbox: BBox, host_fs: f32, tables: &[BBox], barriers: &[BBox]) -> bool {
    bbox.height().0 >= host_fs * 1.35
        && bbox.height().0 <= host_fs * MAX_EQUATION_HEIGHT_FACTOR
        && !tables.iter().any(|&b| b.overlap_area(bbox) > 1.0)
        && !barriers
            .iter()
            .any(|&b| b.intersection_percent(bbox) > BARRIER_OVERLAP_LIMIT)
}

fn push_or_merge_region(regions: &mut Vec<BBox>, bbox: BBox) {
    if let Some(existing) = regions.iter_mut().find(|b| b.overlap_area(bbox) > 0.0) {
        *existing = existing.union(bbox);
    } else {
        regions.push(bbox);
    }
}

fn has_equation_relation(text: &str) -> bool {
    text.contains(['=', '<', '>', '≤', '≥', '≠', '∈', '≈', '≡', '≜'])
}

fn is_in_prose_or_barrier(bbox: BBox, lines: &[BaseLine], barriers: &[BBox]) -> bool {
    barriers.iter().any(|&b| {
        bbox.intersection_percent(b) > BARRIER_OVERLAP_LIMIT || b.contains_center_of(bbox)
    }) || lines.iter().any(|l| {
        l.bbox.contains_center_of(bbox)
            && (is_strong_prose_line(&l.text)
                || (!has_equation_relation(&l.text) && is_non_math_prose_line(&l.text)))
    })
}

fn is_strong_prose_line(text: &str) -> bool {
    if super::is_body_prose(text) {
        return true;
    }
    let long_words = text
        .split_whitespace()
        .filter(|word| {
            let trimmed = word.trim_matches(|c: char| !c.is_alphabetic());
            trimmed.chars().count() >= 3 && trimmed.chars().all(char::is_alphabetic)
        })
        .count();
    long_words >= 4
}

fn is_non_math_prose_line(text: &str) -> bool {
    if super::is_body_prose(text) {
        return true;
    }
    let cjk = text
        .chars()
        .filter(|&c| super::text_roles::is_cjk_character(c))
        .count();
    if cjk >= 2 {
        return true;
    }
    let long_words = text
        .split_whitespace()
        .filter(|word| {
            let trimmed = word.trim_matches(|c: char| !c.is_alphabetic());
            trimmed.chars().count() >= 3 && trimmed.chars().all(char::is_alphabetic)
        })
        .count();
    long_words >= 2
}

fn math_component(span: &StyledSpan, host_size: f32) -> bool {
    let text = span.text.trim();
    if text.is_empty() {
        return false;
    }
    is_math_font_name(&span.font_name)
        || text.chars().all(|ch| !ch.is_alphabetic())
        || (text.len() == 1 && text.bytes().all(|b| b.is_ascii_alphabetic()))
        || (span.font_size.0 < host_size * 0.85
            && text.chars().count() <= 8
            && !text.contains(' ')
            && !text.chars().any(super::text_roles::is_cjk_character))
}
