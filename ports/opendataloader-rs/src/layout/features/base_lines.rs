use crate::model::{BBox, StyledSpan, is_pdf_whitespace};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct SpanIdx(pub usize);

#[derive(Clone, Debug)]
pub(crate) struct BaseLine {
    pub bbox: BBox,
    pub baseline: f32,
    pub font_size: f32,
    pub is_bold: bool,
    pub text: String,
    pub segments: Vec<String>,
    pub span_indices: Vec<SpanIdx>,
}

pub(crate) fn group_spans_into_column_lines(region: BBox, spans: &[StyledSpan]) -> Vec<BaseLine> {
    let rows = group_spans_into_rows(region, spans);
    let mut out = Vec::with_capacity(rows.len());
    for mut row in rows {
        row.sort_by(|a, b| a.1.bbox.left.0.total_cmp(&b.1.bbox.left.0));
        let mut chunk: Vec<(SpanIdx, &StyledSpan)> = vec![row[0]];
        let mut prev_right = row[0].1.bbox.right.0;
        for (idx, span) in row.into_iter().skip(1) {
            let split_gap = (span.font_size.0.max(8.0) * 2.0).max(20.0);
            if span.bbox.left.0 - prev_right > split_gap {
                out.push(build_base_line(std::mem::take(&mut chunk)));
            }
            prev_right = prev_right.max(span.bbox.right.0);
            chunk.push((idx, span));
        }
        if !chunk.is_empty() {
            out.push(build_base_line(chunk));
        }
    }
    out
}

pub(crate) fn group_spans_into_lines(region: BBox, spans: &[StyledSpan]) -> Vec<BaseLine> {
    group_spans_into_rows(region, spans)
        .into_iter()
        .map(build_base_line)
        .collect()
}

fn group_spans_into_rows(region: BBox, spans: &[StyledSpan]) -> Vec<Vec<(SpanIdx, &StyledSpan)>> {
    let expanded = BBox::new(
        region.left.0 - 2.0,
        region.bottom.0 - 2.0,
        region.right.0 + 2.0,
        region.top.0 + 2.0,
    );
    let mut inside: Vec<(SpanIdx, &StyledSpan)> = spans
        .iter()
        .enumerate()
        .filter(|(_, s)| !s.is_whitespace_only() && expanded.contains_center_of(s.bbox))
        .map(|(i, s)| (SpanIdx(i), s))
        .collect();
    if inside.is_empty() {
        return Vec::new();
    }
    inside.sort_by(|a, b| {
        b.1.baseline
            .0
            .total_cmp(&a.1.baseline.0)
            .then_with(|| a.1.bbox.left.0.total_cmp(&b.1.bbox.left.0))
    });
    let mut rows: Vec<Vec<(SpanIdx, &StyledSpan)>> = Vec::new();
    for entry in inside {
        if let Some(last) = rows.last_mut() {
            let ref_span = last[0].1;
            let tol = ref_span.font_size.0.min(entry.1.font_size.0).max(5.0) * 0.55;
            if ref_span.rotation.0.to_radians().sin().abs() < 0.1
                && entry.1.rotation.0.to_radians().sin().abs() < 0.1
                && (ref_span.baseline.0 - entry.1.baseline.0).abs() <= tol
            {
                last.push(entry);
                continue;
            }
        }
        rows.push(vec![entry]);
    }
    rows
}

fn build_base_line(mut row: Vec<(SpanIdx, &StyledSpan)>) -> BaseLine {
    row.sort_by(|a, b| a.1.bbox.left.0.total_cmp(&b.1.bbox.left.0));
    let mut bbox = row[0].1.bbox;
    let mut text = String::new();
    let mut segments: Vec<String> = Vec::new();
    let mut current_seg = String::new();
    let mut prev_right: Option<f32> = None;
    let mut bold_chars = 0usize;
    let mut total_chars = 0usize;
    let mut max_size = 0.0_f32;
    let mut span_indices = Vec::with_capacity(row.len());
    for (idx, span) in &row {
        span_indices.push(*idx);
        bbox = bbox.union(span.bbox);
        max_size = max_size.max(span.font_size.0);
        let chars = span.text.chars().filter(|&c| !is_pdf_whitespace(c)).count();
        total_chars += chars;
        if span.is_bold {
            bold_chars += chars;
        }
        if let Some(pr) = prev_right {
            let gap = span.bbox.left.0 - pr;
            if gap > span.font_size.0.max(8.0) * 2.5 && !current_seg.trim().is_empty() {
                segments.push(current_seg.trim().to_string());
                current_seg.clear();
            } else if gap > span.font_size.0 * 0.18
                && !current_seg.ends_with(' ')
                && !span.text.starts_with(' ')
            {
                current_seg.push(' ');
            }
            if gap > span.font_size.0 * 0.18 && !text.ends_with(' ') && !span.text.starts_with(' ')
            {
                text.push(' ');
            }
        }
        text.push_str(&span.text);
        current_seg.push_str(&span.text);
        prev_right = Some(span.bbox.right.0);
    }
    if !current_seg.trim().is_empty() {
        segments.push(current_seg.trim().to_string());
    }
    BaseLine {
        bbox,
        baseline: row[0].1.baseline.0,
        font_size: max_size,
        is_bold: total_chars > 0 && bold_chars * 2 >= total_chars,
        text,
        segments,
        span_indices,
    }
}
