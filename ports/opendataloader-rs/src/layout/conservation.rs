use crate::model::{
    BBox, Bounded, FigureOrigin, Heading, HeadingLevel, LayoutNode, NodeId, PageIndex, Paragraph,
    Rgba, StyledSpan, TextLine,
};
use std::collections::HashSet;

const DISPLAY_HEADING_MIN_FONT_PT: f32 = 16.0;
const DISPLAY_HEADING_BODY_FONT_RATIO: f32 = 1.45;
const BODY_MARGIN_RATIO: f32 = 0.08;
const MIN_PROSE_CHARS_LATIN: usize = 36;
const MIN_PROSE_CHARS_CJK: usize = 16;
const MIN_MISSING_PROSE_LINES: usize = 2;
const MIN_MISSING_PROSE_CHARS: usize = 100;
const MIN_MISSING_PROSE_RATIO: f32 = 0.15;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum BaselineKind {
    DisplayHeading,
    BodyProse,
}

#[derive(Clone, Debug)]
struct BaselineLine {
    kind: BaselineKind,
    page: PageIndex,
    bbox: BBox,
    font_size: f32,
    normalized: String,
    is_figure_metadata: bool,
    spans: Vec<StyledSpan>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct PageTextBaseline {
    entries: Vec<BaselineLine>,
    total_prose_chars: usize,
    doc_body_fs: Option<f32>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct ConservationStats {
    pub restored_headings: usize,
    pub restored_prose_lines: usize,
    pub affected_pages: usize,
    pub affected_slots: Vec<usize>,
}

pub(crate) fn capture_document_baselines(
    filtered_pages: &[super::filter::FilteredPage],
) -> Vec<PageTextBaseline> {
    let doc_body_fs = compute_document_median_span_font(filtered_pages);
    let heading_threshold = doc_body_fs.map_or(18.0, |body| {
        (body * DISPLAY_HEADING_BODY_FONT_RATIO).max(DISPLAY_HEADING_MIN_FONT_PT)
    });
    filtered_pages
        .iter()
        .map(|page| capture_page_baseline(page, doc_body_fs, heading_threshold))
        .collect()
}

pub(crate) fn enforce_text_conservation(
    page_nodes: &mut [Vec<LayoutNode>],
    baselines: &[PageTextBaseline],
    include_header_footer: bool,
    next_id: &mut usize,
) -> ConservationStats {
    let mut stats = ConservationStats::default();
    for (slot, (nodes, baseline)) in page_nodes.iter_mut().zip(baselines.iter()).enumerate() {
        if baseline.entries.is_empty() {
            continue;
        }
        let page_stats = enforce_page_conservation(nodes, baseline, include_header_footer, next_id);
        if page_stats.restored_headings > 0 || page_stats.restored_prose_lines > 0 {
            stats.affected_pages += 1;
            stats.affected_slots.push(slot);
            stats.restored_headings += page_stats.restored_headings;
            stats.restored_prose_lines += page_stats.restored_prose_lines;
        }
    }
    stats
}

fn enforce_page_conservation(
    nodes: &mut Vec<LayoutNode>,
    baseline: &PageTextBaseline,
    include_header_footer: bool,
    next_id: &mut usize,
) -> ConservationStats {
    let mut body_norm = String::new();
    let mut hf_norm = String::new();
    for node in nodes.iter() {
        match node {
            LayoutNode::HeaderFooter(hf) => {
                let target = if include_header_footer {
                    &mut body_norm
                } else {
                    &mut hf_norm
                };
                for child in &hf.contents {
                    push_normalized(&child.text(), target);
                }
            }
            other => {
                push_normalized(&other.text(), &mut body_norm);
            }
        }
    }

    let mut missing_headings = Vec::new();
    let mut missing_prose = Vec::new();
    let mut missing_prose_chars = 0usize;

    for entry in &baseline.entries {
        if entry.normalized.is_empty() {
            continue;
        }
        match entry.kind {
            BaselineKind::DisplayHeading => {
                let inside_figure = nodes.iter().any(|n| {
                    matches!(n, LayoutNode::Figure(_)) && n.bbox().contains_center_of(entry.bbox)
                });
                let in_hf =
                    !hf_norm.is_empty() && is_text_conserved(&entry.normalized, &hf_norm, 0.70);
                if !inside_figure
                    && !in_hf
                    && !is_text_conserved(&entry.normalized, &body_norm, 0.75)
                {
                    missing_headings.push(entry);
                }
            }
            BaselineKind::BodyProse => {
                let inside_math_figure = nodes.iter().any(|n| {
                    matches!(n, LayoutNode::Figure(fig) if fig.origin == FigureOrigin::MathFormula)
                        && n.bbox().contains_center_of(entry.bbox)
                });
                if inside_math_figure && !is_strong_prose_entry(&entry.spans) {
                    continue;
                }
                let inside_figure = nodes.iter().any(|n| {
                    matches!(n, LayoutNode::Figure(_)) && n.bbox().contains_center_of(entry.bbox)
                });
                let is_small_figure_label = inside_figure
                    && (baseline
                        .doc_body_fs
                        .is_some_and(|body| entry.font_size < body * 0.85)
                        || entry.is_figure_metadata
                        || is_chart_axis_or_legend_text(&join_segment_text(&entry.spans)));
                if !is_small_figure_label
                    && !is_text_conserved(&entry.normalized, &body_norm, 0.55)
                    && (hf_norm.is_empty() || !is_text_conserved(&entry.normalized, &hf_norm, 0.70))
                {
                    missing_prose_chars += entry.normalized.chars().count();
                    missing_prose.push(entry);
                }
            }
        }
    }

    let trigger_prose_restore = !missing_prose.is_empty()
        && (missing_prose.len() >= MIN_MISSING_PROSE_LINES
            || missing_prose_chars >= MIN_MISSING_PROSE_CHARS
            || (baseline.total_prose_chars > 0
                && (missing_prose_chars as f32 / baseline.total_prose_chars as f32)
                    >= MIN_MISSING_PROSE_RATIO));

    let mut stats = ConservationStats::default();
    let mut to_restore: Vec<&BaselineLine> = Vec::new();
    for entry in missing_headings {
        to_restore.push(entry);
        stats.restored_headings += 1;
    }
    if trigger_prose_restore {
        for entry in missing_prose {
            to_restore.push(entry);
            stats.restored_prose_lines += 1;
        }
    }
    if to_restore.is_empty() {
        return stats;
    }

    // Remove exact duplicates in case a heading also qualified as a long line.
    let mut seen_norm: HashSet<String> = HashSet::new();
    to_restore.retain(|entry| seen_norm.insert(entry.normalized.clone()));
    to_restore.sort_by(|a, b| b.bbox.top.0.total_cmp(&a.bbox.top.0));

    for entry in to_restore {
        let Some(node) = build_restored_node(entry, next_id) else {
            continue;
        };
        let insert_at = nodes
            .iter()
            .position(|existing| {
                !matches!(existing, LayoutNode::HeaderFooter(_))
                    && existing.bbox().center().1.0 < entry.bbox.center().1.0
            })
            .unwrap_or(nodes.len());
        nodes.insert(insert_at, node);
    }
    stats
}

fn build_restored_node(entry: &BaselineLine, next_id: &mut usize) -> Option<LayoutNode> {
    let spaced = space_restored_spans(&entry.spans);
    let line = TextLine::from_spans(entry.page, spaced)?;
    let mut para = Paragraph::from_line(line);
    para.id = Some(NodeId(*next_id));
    *next_id += 1;
    if entry.kind == BaselineKind::DisplayHeading {
        Some(LayoutNode::Heading(Heading::from_paragraph(
            para,
            HeadingLevel::new(1).unwrap(),
        )))
    } else {
        Some(LayoutNode::Paragraph(para))
    }
}

fn space_restored_spans(spans: &[StyledSpan]) -> Vec<StyledSpan> {
    let mut spaced = Vec::with_capacity(spans.len() * 2);
    for (idx, span) in spans.iter().enumerate() {
        if idx > 0 {
            let prev = &spans[idx - 1];
            if span_pair_needs_space(prev, span) {
                spaced.push(StyledSpan::space(prev.bbox.right.0, span.bbox.left.0, span));
            }
        }
        spaced.push(span.clone());
    }
    spaced
}

fn span_pair_needs_space(prev: &StyledSpan, span: &StyledSpan) -> bool {
    let last_ws = prev.text.chars().last().is_some_and(char::is_whitespace);
    let next_ws = span.text.chars().next().is_some_and(char::is_whitespace);
    if last_ws || next_ws {
        return false;
    }
    let gap = span.bbox.left.0 - prev.bbox.right.0;
    let had_explicit_space = prev.followed_by_space || span.preceded_by_space;
    let ref_fs = prev.font_size.0.min(span.font_size.0).max(1.0);
    had_explicit_space
        || super::text_utils::should_insert_space_between_spans(
            prev,
            span,
            gap,
            ref_fs,
            0.17,
            had_explicit_space,
        )
}

fn is_strong_prose_entry(spans: &[StyledSpan]) -> bool {
    let text = join_segment_text(spans);
    let cjk = text.chars().filter(|&c| is_cjk_char(c)).count();
    if cjk >= 12 {
        return true;
    }
    let words = text
        .split_whitespace()
        .filter(|w| {
            let clean = w.trim_matches(|c: char| !c.is_alphabetic());
            clean.chars().count() >= 3 && clean.chars().all(char::is_alphabetic)
        })
        .count();
    words >= 6
}

fn is_chart_axis_or_legend_text(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return false;
    }
    if trimmed.contains("左轴") || trimmed.contains("右轴") {
        return true;
    }
    let tokens: Vec<&str> = trimmed.split_whitespace().collect();
    if tokens.len() >= 3
        && tokens.iter().all(|tok| {
            tok.chars()
                .all(|c| c.is_ascii_digit() || matches!(c, '/' | '-' | '.' | '%' | ',' | '+' | '−'))
        })
    {
        return true;
    }
    false
}

fn capture_page_baseline(
    page: &super::filter::FilteredPage,
    doc_body_fs: Option<f32>,
    heading_threshold: f32,
) -> PageTextBaseline {
    let page_h = page.page_box.height().0.max(1.0);
    let top_margin = page.page_box.top.0 - page_h * BODY_MARGIN_RATIO;
    let bottom_margin = page.page_box.bottom.0 + page_h * BODY_MARGIN_RATIO;

    let mut visible_spans: Vec<&StyledSpan> = page
        .spans
        .iter()
        .filter(|span| {
            !span.is_hidden
                && !span.is_whitespace_only()
                && span.font_size.0 >= 5.0
                && !is_near_white_or_transparent(span.fill_color)
                && span.rotation.0.abs() < 10.0
        })
        .collect();
    if visible_spans.is_empty() {
        return PageTextBaseline::default();
    }

    visible_spans.sort_by(|a, b| {
        b.baseline
            .0
            .total_cmp(&a.baseline.0)
            .then_with(|| a.bbox.left.0.total_cmp(&b.bbox.left.0))
    });

    let mut row_groups: Vec<Vec<&StyledSpan>> = Vec::new();
    for span in visible_spans {
        let matched = row_groups.iter_mut().rev().take(3).find(|group| {
            let ref_span = group[0];
            let y_tol = (ref_span.font_size.0.min(span.font_size.0) * 0.45).max(3.0);
            (ref_span.baseline.0 - span.baseline.0).abs() <= y_tol
                && (ref_span.font_size.0 - span.font_size.0).abs()
                    <= ref_span.font_size.0.max(span.font_size.0) * 0.45
        });
        if let Some(group) = matched {
            group.push(span);
        } else {
            row_groups.push(vec![span]);
        }
    }

    let mut entries = Vec::new();
    let mut total_prose_chars = 0usize;

    for mut group in row_groups {
        group.sort_by(|a, b| a.bbox.left.0.total_cmp(&b.bbox.left.0));
        // Split wide horizontal gaps (e.g. multi-column text on the same baseline).
        let mut segments: Vec<Vec<&StyledSpan>> = Vec::new();
        for span in group {
            if let Some(last_seg) = segments.last_mut()
                && let Some(prev) = last_seg.last()
            {
                let gap = span.bbox.left.0 - prev.bbox.right.0;
                let max_gap = prev.font_size.0.max(span.font_size.0) * 2.5;
                if gap <= max_gap {
                    last_seg.push(span);
                    continue;
                }
            }
            segments.push(vec![span]);
        }

        for seg in segments {
            let owned_spans: Vec<StyledSpan> = seg.iter().map(|&s| s.clone()).collect();
            let text = join_segment_text(&owned_spans);
            let trimmed = text.trim();
            if trimmed.is_empty() || is_dot_leader_or_rule(trimmed) {
                continue;
            }
            let normalized = normalize_text(trimmed);
            let norm_len = normalized.chars().count();
            if norm_len < 2 {
                continue;
            }
            let bbox = owned_spans
                .iter()
                .map(|s| s.bbox)
                .reduce(BBox::union)
                .unwrap_or(page.page_box);
            let heading_fs = effective_heading_font_size(&owned_spans);
            let max_fs = owned_spans
                .iter()
                .map(|s| s.font_size.0)
                .fold(0.0_f32, f32::max);
            let has_cjk = trimmed.chars().any(is_cjk_char);

            if heading_fs >= heading_threshold
                && is_valid_display_heading_candidate(trimmed, &owned_spans)
            {
                entries.push(BaselineLine {
                    kind: BaselineKind::DisplayHeading,
                    page: page.page,
                    bbox,
                    font_size: heading_fs,
                    normalized,
                    is_figure_metadata: is_figure_metadata_line(trimmed),
                    spans: owned_spans,
                });
                continue;
            }

            let in_body_band = bbox.bottom.0 >= bottom_margin && bbox.top.0 <= top_margin;
            let min_chars = if has_cjk {
                MIN_PROSE_CHARS_CJK
            } else {
                MIN_PROSE_CHARS_LATIN
            };
            if in_body_band && norm_len >= min_chars && !is_standalone_number(trimmed) {
                total_prose_chars += norm_len;
                entries.push(BaselineLine {
                    kind: BaselineKind::BodyProse,
                    page: page.page,
                    bbox,
                    font_size: max_fs,
                    normalized,
                    is_figure_metadata: is_figure_metadata_line(trimmed),
                    spans: owned_spans,
                });
            }
        }
    }

    PageTextBaseline {
        entries,
        total_prose_chars,
        doc_body_fs,
    }
}

fn compute_document_median_span_font(
    filtered_pages: &[super::filter::FilteredPage],
) -> Option<f32> {
    let mut sizes = Vec::new();
    for page in filtered_pages {
        for span in &page.spans {
            if !span.is_hidden && !span.is_whitespace_only() && span.font_size.0 > 0.0 {
                sizes.push(span.font_size.0);
            }
        }
    }
    if sizes.is_empty() {
        return None;
    }
    sizes.sort_by(f32::total_cmp);
    Some(sizes[sizes.len() / 2])
}

fn is_text_conserved(needle: &str, haystack: &str, threshold: f32) -> bool {
    if needle.is_empty() {
        return true;
    }
    if haystack.contains(needle) {
        return true;
    }
    let chars: Vec<char> = needle.chars().collect();
    if chars.len() < 6 {
        return false;
    }
    let win = if chars.len() >= 12 { 5 } else { 3 };
    let total = chars.len() - win + 1;
    let mut hit = 0usize;
    let mut buf = String::with_capacity(win * 4);
    for slice in chars.windows(win) {
        buf.clear();
        for &c in slice {
            buf.push(c);
        }
        if haystack.contains(&buf) {
            hit += 1;
        }
    }
    (hit as f32 / total as f32) >= threshold
}

fn effective_heading_font_size(spans: &[StyledSpan]) -> f32 {
    let mut weighted: Vec<(f32, usize)> = Vec::new();
    for span in spans {
        if super::line::is_math_font_name(&span.font_name) {
            continue;
        }
        let alnum = span
            .text
            .chars()
            .filter(|&c| c.is_alphanumeric() && !super::text_utils::is_tall_math_delimiter(c))
            .count();
        if alnum > 0 {
            weighted.push((span.font_size.0, alnum));
        }
    }
    if weighted.is_empty() {
        return 0.0;
    }
    weighted.sort_by(|a, b| a.0.total_cmp(&b.0));
    let half: usize = weighted.iter().map(|(_, w)| *w).sum::<usize>() / 2;
    let mut acc = 0usize;
    for (fs, w) in weighted {
        acc += w;
        if acc >= half {
            return fs;
        }
    }
    0.0
}

fn is_valid_display_heading_candidate(trimmed: &str, spans: &[StyledSpan]) -> bool {
    if is_standalone_number(trimmed)
        || trimmed.contains('\u{FFFD}')
        || trimmed.chars().any(char::is_control)
        || trimmed.contains(['=', '≤', '≥', '∑', '∫', '∏', '⊆', '∈'])
    {
        return false;
    }
    let alnum = trimmed.chars().filter(|c| c.is_alphanumeric()).count();
    let has_tall_delim = spans.iter().any(|s| {
        s.text
            .chars()
            .any(super::text_utils::is_tall_math_delimiter)
    });
    alnum >= 2 && !has_tall_delim
}

fn join_segment_text(spans: &[StyledSpan]) -> String {
    let mut out = String::new();
    for (idx, span) in spans.iter().enumerate() {
        if idx > 0 && span_pair_needs_space(&spans[idx - 1], span) {
            out.push(' ');
        }
        out.push_str(&span.text);
    }
    out
}

fn push_normalized(src: &str, dst: &mut String) {
    for ch in src.chars() {
        if ch.is_alphanumeric() {
            for lc in ch.to_lowercase() {
                dst.push(lc);
            }
        }
    }
}

fn normalize_text(src: &str) -> String {
    let mut dst = String::with_capacity(src.len());
    push_normalized(src, &mut dst);
    dst
}

fn is_cjk_char(ch: char) -> bool {
    matches!(
        ch as u32,
        0x4E00..=0x9FFF | 0x3400..=0x4DBF | 0x3040..=0x30FF | 0xAC00..=0xD7AF
    )
}

fn is_figure_metadata_line(s: &str) -> bool {
    let lower = s.trim_start().to_ascii_lowercase();
    lower.starts_with("data source:")
        || lower.starts_with("source:")
        || lower.starts_with("sources:")
        || s.trim_start().starts_with("数据来源")
        || s.trim_start().starts_with("资料来源")
        || s.trim_start().starts_with("来源：")
}

fn is_standalone_number(s: &str) -> bool {
    s.chars()
        .all(|c| c.is_ascii_digit() || matches!(c, '-' | '/' | '.' | ' '))
}

fn is_dot_leader_or_rule(s: &str) -> bool {
    s.chars()
        .all(|c| c.is_whitespace() || matches!(c, '.' | '_' | '-' | '·' | '…' | '—' | '–'))
}

fn is_near_white_or_transparent(color: Rgba) -> bool {
    color.a < 25 || (color.r >= 245 && color.g >= 245 && color.b >= 245)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        FigureNode, FigureOrigin, FontSize, HeaderFooter, HeaderFooterKind, LooseBBox, PaintOrder,
        Pt, RotationDeg, TextFormat, TextRenderMode,
    };

    fn make_span(text: &str, bbox: BBox, fs: f32) -> StyledSpan {
        StyledSpan {
            text: text.to_string(),
            bbox,
            loose_bbox: LooseBBox::new(bbox),
            origin_x: Pt(bbox.left.0),
            baseline: Pt(bbox.bottom.0 + 2.0),
            font_name: "Arial".to_string(),
            font_size: FontSize(fs),
            font_weight: 400.0,
            is_bold: false,
            is_italic: false,
            is_monospace: false,
            rotation: RotationDeg(0.0),
            fill_color: Rgba::BLACK,
            stroke_color: None,
            render_mode: TextRenderMode::Fill,
            paint_order: PaintOrder::new(1),
            format: TextFormat::Normal,
            is_strikethrough: false,
            is_underlined: false,
            is_hidden: false,
            uri: None,
            symbol_ends: Vec::new(),
            glyph_boxes: Vec::new(),
            preceded_by_space: false,
            followed_by_space: false,
            ends_with_pdf_hyphen: false,
        }
    }

    #[test]
    fn restores_dropped_display_heading_and_swallowed_prose() {
        let heading = make_span(
            "Strategic priority 1",
            BBox::new(42.0, 728.0, 390.0, 780.0),
            42.0,
        );
        let prose1 = make_span(
            "This document specifies the nominal dimensions and tolerances for abrasive sheets.",
            BBox::new(42.0, 520.0, 480.0, 532.0),
            10.5,
        );
        let prose2 = make_span(
            "All requirements listed in clauses two through four apply to finished sheets.",
            BBox::new(42.0, 500.0, 480.0, 512.0),
            10.5,
        );
        let baseline = PageTextBaseline {
            entries: vec![
                BaselineLine {
                    kind: BaselineKind::DisplayHeading,
                    page: PageIndex::from_zero_based(0),
                    bbox: heading.bbox,
                    font_size: heading.font_size.0,
                    is_figure_metadata: false,
                    normalized: normalize_text(&heading.text),
                    spans: vec![heading],
                },
                BaselineLine {
                    kind: BaselineKind::BodyProse,
                    page: PageIndex::from_zero_based(0),
                    bbox: prose1.bbox,
                    font_size: prose1.font_size.0,
                    is_figure_metadata: false,
                    normalized: normalize_text(&prose1.text),
                    spans: vec![prose1],
                },
                BaselineLine {
                    kind: BaselineKind::BodyProse,
                    page: PageIndex::from_zero_based(0),
                    bbox: prose2.bbox,
                    font_size: prose2.font_size.0,
                    is_figure_metadata: false,
                    normalized: normalize_text(&prose2.text),
                    spans: vec![prose2],
                },
            ],
            total_prose_chars: 140,
            doc_body_fs: Some(10.5),
        };
        let mut nodes = vec![LayoutNode::Figure(FigureNode::new_cropped(
            PageIndex::from_zero_based(0),
            BBox::new(40.0, 100.0, 550.0, 700.0),
            FigureOrigin::TechnicalDiagram,
        ))];
        let mut next_id = 10;
        let stats = enforce_page_conservation(&mut nodes, &baseline, false, &mut next_id);
        assert_eq!(stats.restored_headings, 1);
        assert_eq!(stats.restored_prose_lines, 2);
        assert!(nodes.iter().any(|n| matches!(n, LayoutNode::Heading(_))));
        let combined: String = nodes.iter().map(LayoutNode::text).collect();
        assert!(combined.contains("Strategic priority 1"));
        assert!(combined.contains("nominal dimensions"));
        assert!(combined.contains("requirements listed"));
    }

    #[test]
    fn skips_display_heading_already_in_header_footer() {
        let page = PageIndex::from_zero_based(0);
        let hdr = make_span(
            "Monthly Strategy Report",
            BBox::new(80.0, 790.0, 320.0, 812.0),
            18.0,
        );
        let baseline = PageTextBaseline {
            entries: vec![BaselineLine {
                kind: BaselineKind::DisplayHeading,
                page,
                bbox: hdr.bbox,
                font_size: hdr.font_size.0,
                is_figure_metadata: false,
                normalized: normalize_text(&hdr.text),
                spans: vec![hdr.clone()],
            }],
            total_prose_chars: 0,
            doc_body_fs: Some(10.0),
        };
        let hf_line = TextLine::from_spans(page, vec![hdr]).unwrap();
        let mut nodes = vec![LayoutNode::HeaderFooter(HeaderFooter {
            id: None,
            page,
            bbox: hf_line.bbox,
            kind: HeaderFooterKind::Header,
            contents: vec![LayoutNode::TextLine(hf_line)],
        })];
        let mut next_id = 10;
        let stats = enforce_page_conservation(&mut nodes, &baseline, false, &mut next_id);
        assert_eq!(stats.restored_headings, 0);
        assert_eq!(nodes.len(), 1);
    }
}
