use super::{
    line::is_math_font_name,
    text_utils::{
        are_close, are_close_eps, are_same_baseline, are_same_style, contrast_ratio,
        contrast_ratio_over,
    },
};
use crate::model::{
    BBox, FillGeometry, FillRule, FilledRect, HiddenTextAudit, ImageBox, LayoutConfig, LinkAnnot,
    PageIndex, PageStats, PolygonPath, Pt, RawPage, RawRasterCandidate, Rgba, StyledSpan,
    TextRenderMode, VectorLine, is_pdf_whitespace,
};

const MIN_TEXT_INTERSECTION_PERCENT: f32 = 0.5;
const MAX_TOP_DECORATION_IMAGE_EPSILON: f32 = 0.3;
const MAX_BOTTOM_DECORATION_IMAGE_EPSILON: f32 = 0.1;
const MAX_LEFT_DECORATION_IMAGE_EPSILON: f32 = 0.1;
const MAX_RIGHT_DECORATION_IMAGE_EPSILON: f32 = 1.5;
const NEIGHBORS_TEXT_CHUNKS_EPSILON: f32 = 0.1;
const TEXT_MIN_HEIGHT: f32 = 1.0;
const TEXT_MIN_FONT_SIZE: f32 = 5.0;
const TINY_FONT_SIZE_HARD_LIMIT: f32 = 1.0;
const SPLIT_THRESHOLD_FACTOR: f32 = 0.21;
const MIN_CONTRAST_RATIO: f32 = 1.2;
const FAUX_BOLD_MIN_OFFSET_PT: f32 = 0.05;
const FAUX_BOLD_MAX_OFFSET_RATIO: f32 = 0.15;
const POLYGON_BOUNDARY_EPS_SQ: f32 = 0.25;
const RECT_PARTIAL_OUTSIDE_RATIO: f32 = 0.1;
const OVERLAID_WHITE_MIN_Y_OVERLAP_RATIO: f32 = 0.45;
const OVERLAID_WHITE_MIN_X_COVERAGE_RATIO: f32 = 0.35;
const REPLACEMENT_CHAR: char = '\u{FFFD}';
const DENSE_MATH_MIN_CHARS_ABSOLUTE: u32 = 35;
const DENSE_MATH_MIN_CHARS_RATIO: u32 = 12;
const DENSE_MATH_MIN_PERCENT: u32 = 8;

#[derive(Clone, Copy, PartialEq, Eq)]
enum CoverageEvidence {
    Outside,
    Uncertain,
    ConfirmedSolid,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PointContainment {
    Outside,
    Boundary,
    Inside,
}

#[derive(Clone, Debug)]
pub struct FilteredPage {
    pub page: PageIndex,
    pub page_box: BBox,
    pub spans: Vec<StyledSpan>,
    pub lines: Vec<VectorLine>,
    pub rects: Vec<FilledRect>,
    pub line_arts: Vec<BBox>,
    pub chart_line_arts: Vec<BBox>,
    pub images: Vec<ImageBox>,
    pub raster_candidates: Vec<RawRasterCandidate>,
    pub links: Vec<LinkAnnot>,
    pub replacement_char_ratio: f32,
    pub hidden_text: HiddenTextAudit,
    pub has_dense_math: bool,
}

pub fn filter_page(raw: &RawPage, config: &LayoutConfig) -> FilteredPage {
    let upright = super::rotation::upright_page(raw);
    let raw = upright.as_ref();
    let page_box = raw.effective_box();
    let ocr_only_page = is_ocr_layered_scan(&raw.stats);
    let mut hidden_text = HiddenTextAudit::default();
    let mut spans = build_initial_spans(raw);
    let mut images = raw.images.clone();
    let mut line_arts = raw.line_arts.clone();
    line_arts.retain(|&art| !is_decorative_vector_mark(art, &raw.rects));

    remove_same_spans(&mut spans);
    remove_text_decoration_images(&spans, &mut images);
    if config.filter_tiny_text {
        filter_tiny_text_audited(&mut spans, !ocr_only_page, &mut hidden_text);
    }
    if config.filter_out_of_page {
        filter_out_of_page_audited(
            page_box,
            &mut spans,
            &mut images,
            &mut line_arts,
            !ocr_only_page,
            &mut hidden_text,
        );
    }
    filter_hidden_text_audited(
        Some(page_box),
        &mut spans,
        &raw.rects,
        &images,
        &raw.stats,
        config.filter_hidden_text,
        &mut hidden_text,
    );
    merge_close_spans(&mut spans);
    trim_and_compress_spans(&mut spans);
    spans = split_spans_by_wide_whitespace(spans);
    if config.filter_watermarks {
        filter_watermark_spans(page_box, &mut spans);
    }
    filter_margin_line_numbers(page_box, &raw.lines, &raw.rects, &images, &mut spans);
    let has_dense_math = detect_dense_math_spans(&spans);
    let replacement_char_ratio = measure_replacement_char_ratio(&spans);
    replace_undefined_characters(&mut spans, &config.replacement_char);
    let chart_line_arts = line_arts.clone();
    if config.filter_backgrounds {
        filter_backgrounds(page_box, &mut line_arts);
    }
    let mut lines = raw.lines.clone();
    for cand in &raw.raster_candidates {
        lines.extend_from_slice(&cand.grid_lines);
    }
    filter_invisible_lines(&mut lines, &raw.rects);
    FilteredPage {
        page: raw.index,
        page_box,
        spans,
        lines,
        rects: raw.rects.clone(),
        line_arts,
        chart_line_arts,
        images,
        raster_candidates: raw.raster_candidates.clone(),
        links: raw.links.clone(),
        replacement_char_ratio,
        hidden_text,
        has_dense_math,
    }
}

fn is_decorative_vector_mark(art: BBox, rects: &[FilledRect]) -> bool {
    if art.width().0 > 12.0 || art.height().0 > 12.0 {
        return false;
    }
    let Some(mark) = rects
        .iter()
        .find(|r| r.bbox.is_close_to(art, 0.1) && !r.color_uncertain)
    else {
        return false;
    };
    let background = rects
        .iter()
        .filter(|r| {
            r.paint_order < mark.paint_order
                && r.is_exact_rect
                && !r.color_uncertain
                && r.fill_color.a == 255
                && r.bbox.contains_box(art)
        })
        .max_by_key(|r| r.paint_order);
    background.is_some_and(|bg| contrast_ratio_over(mark.fill_color, bg.fill_color) < 1.8)
}

fn count_non_whitespace_chars(text: &str) -> u32 {
    text.chars()
        .filter(|&c| !is_pdf_whitespace(c))
        .count()
        .min(u32::MAX as usize) as u32
}

pub(crate) fn is_math_symbol(ch: char) -> bool {
    matches!(
        ch as u32,
        0x0391..=0x03C9
            | 0x2190..=0x21FF
            | 0x2200..=0x22FF
            | 0x27C0..=0x27EF
            | 0x2980..=0x2AFF
            | 0x1D400..=0x1D7FF
    )
}

pub(crate) fn is_dense_math_counts(math_chars: u32, total_chars: u32) -> bool {
    math_chars >= DENSE_MATH_MIN_CHARS_ABSOLUTE
        || (math_chars >= DENSE_MATH_MIN_CHARS_RATIO
            && total_chars > 0
            && math_chars.saturating_mul(100) / total_chars >= DENSE_MATH_MIN_PERCENT)
}

fn detect_dense_math_spans(spans: &[StyledSpan]) -> bool {
    let mut total_chars = 0u32;
    let mut math_chars = 0u32;
    for span in spans {
        let is_math_font = is_math_font_name(&span.font_name);
        for ch in span.text.chars() {
            if is_pdf_whitespace(ch) {
                continue;
            }
            total_chars = total_chars.saturating_add(1);
            if is_math_font || is_math_symbol(ch) {
                math_chars = math_chars.saturating_add(1);
            }
        }
    }
    is_dense_math_counts(math_chars, total_chars)
}

fn build_initial_spans(raw: &RawPage) -> Vec<StyledSpan> {
    let ocr_only_page = is_ocr_layered_scan(&raw.stats);
    let mut spans = Vec::with_capacity(raw.texts.len());
    for raw_span in &raw.texts {
        if raw_span.is_unmapped_leader() {
            continue;
        }
        let mut span = StyledSpan::from_raw(raw_span);
        if !ocr_only_page
            && is_intrinsically_invisible(
                raw_span.render_mode,
                raw_span.fill_color,
                raw_span.stroke_color,
            )
        {
            span.is_hidden = true;
        }
        spans.push(span);
    }
    spans
}

fn is_ocr_layered_scan(stats: &PageStats) -> bool {
    let dominant_image = crate::scan::has_dominant_scan_image(
        stats.image_coverage_ratio,
        stats.max_image_coverage_ratio,
    );
    stats.has_ocr_text_layer
        || crate::scan::is_ocr_layered_text(
            stats.visible_non_whitespace_chars,
            stats.invisible_non_whitespace_chars,
            dominant_image,
        )
}

fn is_intrinsically_invisible(
    render_mode: TextRenderMode,
    fill_color: Rgba,
    stroke_color: Option<Rgba>,
) -> bool {
    if render_mode.is_invisible() {
        return true;
    }
    match render_mode {
        TextRenderMode::Fill | TextRenderMode::FillClip => fill_color.is_transparent(),
        TextRenderMode::Stroke | TextRenderMode::StrokeClip => {
            stroke_color.is_none_or(Rgba::is_transparent)
        }
        TextRenderMode::FillStroke | TextRenderMode::FillStrokeClip => {
            fill_color.is_transparent() && stroke_color.is_none_or(Rgba::is_transparent)
        }
        _ => false,
    }
}

pub fn remove_same_spans(spans: &mut Vec<StyledSpan>) {
    if spans.len() < 2 {
        return;
    }
    let mut order: Vec<usize> = (0..spans.len()).collect();
    order.sort_by(|&a, &b| spans[a].text.cmp(&spans[b].text).then_with(|| a.cmp(&b)));
    let mut drop_flags = vec![false; spans.len()];
    let mut promote_bold = vec![false; spans.len()];
    let mut group_start = 0;
    while group_start < order.len() {
        let text = &spans[order[group_start]].text;
        let mut group_end = group_start + 1;
        while group_end < order.len() && spans[order[group_end]].text == *text {
            group_end += 1;
        }
        dedup_same_text_group(
            spans,
            &order[group_start..group_end],
            &mut drop_flags,
            &mut promote_bold,
        );
        group_start = group_end;
    }
    for (idx, span) in spans.iter_mut().enumerate() {
        if promote_bold[idx] {
            span.is_bold = true;
            span.font_weight = span.font_weight.max(700.0);
        }
    }
    let mut kept_idx = 0;
    spans.retain(|_| {
        let keep = !drop_flags[kept_idx];
        kept_idx += 1;
        keep
    });
}

fn dedup_same_text_group(
    spans: &[StyledSpan],
    group: &[usize],
    drop_flags: &mut [bool],
    promote_bold: &mut [bool],
) {
    if group.len() < 2 {
        return;
    }
    let mut active: Vec<usize> = Vec::with_capacity(group.len());
    for &idx in group {
        let mut matched_slot = None;
        let mut keep_prev = false;
        for (slot, &prev) in active.iter().enumerate() {
            if let Some(is_faux_bold) = classify_duplicate_span(&spans[prev], &spans[idx]) {
                if !spans[prev].is_hidden && spans[idx].is_hidden {
                    drop_flags[idx] = true;
                    matched_slot = Some(slot);
                    keep_prev = true;
                    break;
                }
                drop_flags[prev] = true;
                if is_faux_bold || promote_bold[prev] {
                    promote_bold[idx] = true;
                }
                matched_slot = Some(slot);
                break;
            }
        }
        match matched_slot {
            Some(slot) if !keep_prev => active[slot] = idx,
            Some(_) => {}
            None => active.push(idx),
        }
    }
}

fn classify_duplicate_span(first: &StyledSpan, second: &StyledSpan) -> Option<bool> {
    if first.text != second.text {
        return None;
    }
    let max_size = first.font_size.0.max(second.font_size.0).max(1.0);
    let size_tol = (max_size * FAUX_BOLD_MAX_OFFSET_RATIO).max(1e-4);
    if !are_close_eps(first.bbox.width().0, second.bbox.width().0, size_tol)
        || !are_close_eps(first.bbox.height().0, second.bbox.height().0, size_tol)
    {
        return None;
    }
    if first.bbox.overlap_ratio(second.bbox) <= MIN_TEXT_INTERSECTION_PERCENT {
        return None;
    }
    let dx = (first.bbox.left.0 - second.bbox.left.0).abs();
    let dy = (first.bbox.bottom.0 - second.bbox.bottom.0).abs();
    let offset = dx.hypot(dy);
    if offset <= FAUX_BOLD_MIN_OFFSET_PT {
        if are_close(first.bbox.width().0, second.bbox.width().0)
            && are_close(first.bbox.height().0, second.bbox.height().0)
        {
            return Some(false);
        }
        return Some(false);
    }
    if offset <= max_size * FAUX_BOLD_MAX_OFFSET_RATIO && first.fill_color == second.fill_color {
        return Some(true);
    }
    None
}

pub fn remove_text_decoration_images(spans: &[StyledSpan], images: &mut Vec<ImageBox>) {
    if spans.is_empty() || images.is_empty() {
        return;
    }
    images.retain(|img| {
        !spans
            .iter()
            .any(|span| is_text_decoration_image(img.bbox, span.bbox))
    });
}

pub fn is_text_decoration_image(image_box: BBox, text_box: BBox) -> bool {
    let h = text_box.height().0;
    are_close_eps(
        image_box.top.0,
        text_box.top.0,
        MAX_TOP_DECORATION_IMAGE_EPSILON * h,
    ) && are_close_eps(
        image_box.bottom.0,
        text_box.bottom.0,
        MAX_BOTTOM_DECORATION_IMAGE_EPSILON * h,
    ) && (are_close_eps(
        image_box.left.0,
        text_box.left.0,
        MAX_LEFT_DECORATION_IMAGE_EPSILON * h,
    ) || image_box.left.0 > text_box.left.0)
        && (are_close_eps(
            image_box.right.0,
            text_box.right.0,
            MAX_RIGHT_DECORATION_IMAGE_EPSILON * h,
        ) || image_box.right.0 < text_box.right.0)
}

pub fn filter_tiny_text(spans: &mut Vec<StyledSpan>) {
    let mut ignored = HiddenTextAudit::default();
    filter_tiny_text_audited(spans, false, &mut ignored);
}

fn filter_tiny_text_audited(
    spans: &mut Vec<StyledSpan>,
    record_audit: bool,
    audit: &mut HiddenTextAudit,
) {
    spans.retain(|span| {
        let tiny_by_size = span.font_size.0 < TINY_FONT_SIZE_HARD_LIMIT;
        let tiny_by_box =
            span.bbox.height().0 <= TEXT_MIN_HEIGHT && span.font_size.0 <= TEXT_MIN_FONT_SIZE;
        let keep = !tiny_by_size && !tiny_by_box;
        if !keep && record_audit {
            let chars = count_non_whitespace_chars(&span.text);
            if chars > 0 {
                audit.tiny_chars = audit.tiny_chars.saturating_add(chars);
                audit.dropped_spans = audit.dropped_spans.saturating_add(1);
            }
        }
        keep
    });
}

pub fn filter_out_of_page(
    page_box: BBox,
    spans: &mut Vec<StyledSpan>,
    images: &mut Vec<ImageBox>,
    line_arts: &mut Vec<BBox>,
) {
    let mut ignored = HiddenTextAudit::default();
    filter_out_of_page_audited(page_box, spans, images, line_arts, false, &mut ignored);
}

fn filter_out_of_page_audited(
    page_box: BBox,
    spans: &mut Vec<StyledSpan>,
    images: &mut Vec<ImageBox>,
    line_arts: &mut Vec<BBox>,
    record_audit: bool,
    audit: &mut HiddenTextAudit,
) {
    if page_box.is_empty() {
        return;
    }
    let mut cropped = Vec::with_capacity(spans.len());
    for span in spans.drain(..) {
        let before_chars = if record_audit {
            count_non_whitespace_chars(&span.text)
        } else {
            0
        };
        let start_len = cropped.len();
        crop_span_to_page(page_box, span, &mut cropped);
        if record_audit && before_chars > 0 {
            let kept_chars: u32 = cropped[start_len..]
                .iter()
                .map(|s| count_non_whitespace_chars(&s.text))
                .sum();
            let dropped = before_chars.saturating_sub(kept_chars);
            if dropped > 0 {
                audit.out_of_page_chars = audit.out_of_page_chars.saturating_add(dropped);
                audit.dropped_spans = audit.dropped_spans.saturating_add(1);
            }
        }
    }
    *spans = cropped;
    images.retain(|image| page_box.intersect(image.bbox).is_some());
    line_arts.retain(|art| box_has_visible_overlap(page_box, *art));
}

fn box_has_visible_overlap(page_box: BBox, rect: BBox) -> bool {
    if page_box.intersect(rect).is_some() {
        return true;
    }
    let zero_h = rect.height().0 <= 1e-4;
    let zero_w = rect.width().0 <= 1e-4;
    if zero_h && !zero_w {
        let y = rect.bottom.0;
        let x_overlap = rect.right.0.min(page_box.right.0) - rect.left.0.max(page_box.left.0);
        return x_overlap > 0.0 && y > page_box.bottom.0 && y < page_box.top.0;
    }
    if zero_w && !zero_h {
        let x = rect.left.0;
        let y_overlap = rect.top.0.min(page_box.top.0) - rect.bottom.0.max(page_box.bottom.0);
        return y_overlap > 0.0 && x > page_box.left.0 && x < page_box.right.0;
    }
    false
}

fn crop_span_to_page(page_box: BBox, span: StyledSpan, out: &mut Vec<StyledSpan>) {
    if page_box.intersect(span.bbox).is_none() {
        return;
    }
    if page_box.contains_box(span.bbox) {
        out.push(span);
        return;
    }
    let count = span.char_len();
    if count <= 1 {
        if char_box_visible_in_page(span.bbox, page_box) {
            out.push(span);
        }
        return;
    }
    let mut run_start: Option<usize> = None;
    for idx in 0..count {
        let visible = span
            .char_bbox(idx)
            .is_none_or(|box2d| char_box_visible_in_page(box2d, page_box));
        match (run_start, visible) {
            (None, true) => run_start = Some(idx),
            (Some(start), false) => {
                if let Some(part) = span.slice_chars(start, idx) {
                    out.push(part);
                }
                run_start = None;
            }
            _ => {}
        }
    }
    if let Some(start) = run_start
        && let Some(part) = span.slice_chars(start, count)
    {
        out.push(part);
    }
}

fn char_box_visible_in_page(char_box: BBox, page_box: BBox) -> bool {
    let w = char_box.width().0;
    let h = char_box.height().0;
    if w <= 1e-4 && h <= 1e-4 {
        return page_box.contains_point(char_box.left, char_box.bottom);
    }
    if w <= 1e-4 {
        let y_overlap =
            char_box.top.0.min(page_box.top.0) - char_box.bottom.0.max(page_box.bottom.0);
        return char_box.left.0 >= page_box.left.0
            && char_box.left.0 <= page_box.right.0
            && y_overlap > 0.0
            && y_overlap >= h * 0.5;
    }
    if h <= 1e-4 {
        let x_overlap =
            char_box.right.0.min(page_box.right.0) - char_box.left.0.max(page_box.left.0);
        return char_box.bottom.0 >= page_box.bottom.0
            && char_box.bottom.0 <= page_box.top.0
            && x_overlap > 0.0
            && x_overlap >= w * 0.5;
    }
    char_box.overlap_ratio(page_box) >= 0.5
}

pub fn merge_close_spans(spans: &mut Vec<StyledSpan>) {
    if spans.len() < 2 {
        return;
    }
    let mut merged: Vec<StyledSpan> = Vec::with_capacity(spans.len());
    for span in spans.drain(..) {
        let should_merge = merged
            .last()
            .is_some_and(|prev| can_merge_close(prev, &span));
        if should_merge {
            let prev = merged.last_mut().unwrap();
            union_styled_spans(prev, &span);
        } else {
            merged.push(span);
        }
    }
    *spans = merged;
}

fn can_merge_close(first: &StyledSpan, second: &StyledSpan) -> bool {
    if first.is_hidden != second.is_hidden || first.followed_by_space || second.preceded_by_space {
        return false;
    }
    let fs = first.font_size.0.max(0.0);
    let has_distinct_loose =
        first.loose_bbox.inner() != first.bbox || second.loose_bbox.inner() != second.bbox;
    if fs > 0.0
        && has_distinct_loose
        && !(first.render_mode.is_invisible() && second.render_mode.is_invisible())
    {
        let tight_gap = second.bbox.left.0 - first.bbox.right.0;
        let loose_gap = first.loose_bbox.horizontal_gap_to(second.loose_bbox);
        let left_is_f = first
            .text
            .chars()
            .rev()
            .find(|c| !c.is_whitespace())
            .is_some_and(|c| c == 'f');
        let right_alpha = second
            .text
            .chars()
            .find(|c| !c.is_whitespace())
            .is_some_and(char::is_alphabetic);
        if left_is_f && right_alpha && loose_gap >= fs * 0.030 && tight_gap >= fs * 0.030 {
            return false;
        }
    }
    are_same_style(first, second)
        && are_same_baseline(first, second)
        && are_close_eps(
            first.bbox.right.0,
            second.bbox.left.0,
            NEIGHBORS_TEXT_CHUNKS_EPSILON * first.bbox.height().0,
        )
}

fn union_styled_spans(first: &mut StyledSpan, second: &StyledSpan) {
    let first_chars = first.char_len();
    let second_chars = second.char_len();
    let have_ends =
        first.symbol_ends.len() == first_chars + 1 && second.symbol_ends.len() == second_chars + 1;
    if have_ends {
        first
            .symbol_ends
            .extend_from_slice(&second.symbol_ends[1..]);
    } else {
        first.symbol_ends.clear();
    }
    let have_glyphs =
        first.glyph_boxes.len() == first_chars && second.glyph_boxes.len() == second_chars;
    if have_glyphs {
        first.glyph_boxes.extend_from_slice(&second.glyph_boxes);
    } else {
        first.glyph_boxes.clear();
    }
    first.text.push_str(&second.text);
    first.bbox = first.bbox.union(second.bbox);
    first.loose_bbox = first.loose_bbox.union(second.loose_bbox);
    first.followed_by_space = second.followed_by_space;
    first.ends_with_pdf_hyphen = second.ends_with_pdf_hyphen;
}

pub fn trim_and_compress_spans(spans: &mut [StyledSpan]) {
    let mut prev_trailing_space = false;
    for span in spans.iter_mut() {
        if prev_trailing_space {
            span.preceded_by_space = true;
            prev_trailing_space = false;
        }
        if span.is_empty() || span.is_whitespace_only() {
            continue;
        }
        let chars: Vec<char> = span.text.chars().collect();
        let leading = chars.iter().take_while(|&&c| is_pdf_whitespace(c)).count();
        let trailing = chars
            .iter()
            .rev()
            .take_while(|&&c| is_pdf_whitespace(c))
            .count();
        if leading > 0 {
            span.preceded_by_space = true;
        }
        if trailing > 0 {
            span.followed_by_space = true;
            prev_trailing_space = true;
        }
        if leading > 0 || trailing > 0 {
            let end = chars.len().saturating_sub(trailing);
            if let Some(trimmed) = span.slice_chars(leading, end) {
                *span = trimmed;
            }
        }
        compress_consecutive_spaces(span);
    }
}

fn compress_consecutive_spaces(span: &mut StyledSpan) {
    if !span.text.contains("  ") && !span.text.chars().any(|c| c != ' ' && is_pdf_whitespace(c)) {
        return;
    }
    let count = span.char_len();
    let has_ends = span.symbol_ends.len() == count + 1;
    let has_glyphs = span.glyph_boxes.len() == count;
    let mut new_text = String::with_capacity(span.text.len());
    let mut new_ends = if has_ends {
        vec![span.symbol_ends[0]]
    } else {
        Vec::new()
    };
    let mut new_glyphs = if has_glyphs {
        Vec::with_capacity(count)
    } else {
        Vec::new()
    };
    let mut last_was_space = false;
    for (idx, ch) in span.text.chars().enumerate() {
        if is_pdf_whitespace(ch) {
            if !last_was_space {
                new_text.push(' ');
                if has_ends {
                    new_ends.push(span.symbol_ends[idx + 1]);
                }
                if has_glyphs {
                    new_glyphs.push(span.glyph_boxes[idx]);
                }
                last_was_space = true;
            } else {
                if has_ends {
                    *new_ends.last_mut().unwrap() = span.symbol_ends[idx + 1];
                }
                if has_glyphs {
                    let last = new_glyphs.last_mut().unwrap();
                    *last = last.union(span.glyph_boxes[idx]);
                }
            }
        } else {
            new_text.push(ch);
            if has_ends {
                new_ends.push(span.symbol_ends[idx + 1]);
            }
            if has_glyphs {
                new_glyphs.push(span.glyph_boxes[idx]);
            }
            last_was_space = false;
        }
    }
    span.text = new_text;
    span.symbol_ends = new_ends;
    span.glyph_boxes = new_glyphs;
}

pub fn split_spans_by_wide_whitespace(spans: Vec<StyledSpan>) -> Vec<StyledSpan> {
    let mut result = Vec::with_capacity(spans.len());
    for span in spans {
        split_single_span_by_wide_whitespace(span, &mut result);
    }
    result
}

fn split_single_span_by_wide_whitespace(span: StyledSpan, out: &mut Vec<StyledSpan>) {
    let count = span.char_len();
    if count < 3 || span.symbol_ends.len() != count + 1 || super::numbers::is_atomic_number(&span) {
        out.push(span);
        return;
    }
    let threshold = span.font_size.0 * SPLIT_THRESHOLD_FACTOR;
    let mut cuts: Vec<usize> = Vec::new();
    for (idx, ch) in span.text.chars().enumerate() {
        if idx > 0 && is_pdf_whitespace(ch) && span.symbol_width(idx).is_some_and(|w| w > threshold)
        {
            cuts.push(idx);
        }
    }
    if cuts.is_empty() {
        out.push(span);
        return;
    }
    let mut start = 0;
    for &cut in &cuts {
        push_trimmed_slice(&span, start, cut, start > 0, true, out);
        start = cut + 1;
    }
    push_trimmed_slice(&span, start, count, true, span.followed_by_space, out);
}

fn push_trimmed_slice(
    span: &StyledSpan,
    start: usize,
    end: usize,
    preceded_by_space: bool,
    followed_by_space: bool,
    out: &mut Vec<StyledSpan>,
) {
    let Some(mut part) = span.slice_chars(start, end) else {
        return;
    };
    if part.is_whitespace_only() {
        return;
    }
    part.preceded_by_space |= preceded_by_space;
    part.followed_by_space |= followed_by_space;
    out.push(part);
}

pub fn filter_hidden_text(
    spans: &mut Vec<StyledSpan>,
    rects: &[FilledRect],
    images: &[ImageBox],
    stats: &PageStats,
    remove_hidden: bool,
) {
    let mut ignored = HiddenTextAudit::default();
    filter_hidden_text_audited(
        None,
        spans,
        rects,
        images,
        stats,
        remove_hidden,
        &mut ignored,
    );
}

fn is_page_wide_white_overprint_overlay(
    rect: &FilledRect,
    page_box: BBox,
    spans: &[StyledSpan],
) -> bool {
    if !super::color::is_near_white(rect.fill_color) {
        return false;
    }
    let pw = page_box.width().0;
    let ph = page_box.height().0;
    if pw <= 0.0 || ph <= 0.0 || rect.bbox.width().0 < pw * 0.85 || rect.bbox.height().0 < ph * 0.85
    {
        return false;
    }
    let mut visible_total = 0usize;
    let mut covered_after = 0usize;
    for span in spans {
        if span.is_hidden || span.is_whitespace_only() {
            continue;
        }
        visible_total += 1;
        if rect.paint_order > span.paint_order && rect.bbox.overlaps(span.bbox) {
            covered_after += 1;
        }
    }
    visible_total >= 3 && covered_after * 10 >= visible_total * 7
}

fn filter_hidden_text_audited(
    page_box: Option<BBox>,
    spans: &mut Vec<StyledSpan>,
    rects: &[FilledRect],
    images: &[ImageBox],
    stats: &PageStats,
    remove_hidden: bool,
    audit: &mut HiddenTextAudit,
) {
    let ocr_only_page = is_ocr_layered_scan(stats);
    let skip_fg_overlay: Vec<bool> = match page_box {
        Some(pb) => rects
            .iter()
            .map(|r| is_page_wide_white_overprint_overlay(r, pb, spans))
            .collect(),
        None => vec![false; rects.len()],
    };
    let mut kept = Vec::with_capacity(spans.len());
    for span in spans.drain(..) {
        if span.is_hidden || ocr_only_page || span.is_whitespace_only() {
            if remove_hidden && span.is_hidden && !ocr_only_page {
                let chars = count_non_whitespace_chars(&span.text);
                if chars > 0 {
                    audit.invisible_mode_chars = audit.invisible_mode_chars.saturating_add(chars);
                    audit.dropped_spans = audit.dropped_spans.saturating_add(1);
                }
            }
            if !remove_hidden || !span.is_hidden {
                kept.push(span);
            }
            continue;
        }
        let before_chars = if remove_hidden {
            count_non_whitespace_chars(&span.text)
        } else {
            0
        };
        let start_len = kept.len();
        filter_single_span_visibility(
            span,
            rects,
            &skip_fg_overlay,
            images,
            remove_hidden,
            &mut kept,
        );
        if remove_hidden && before_chars > 0 {
            let kept_chars: u32 = kept[start_len..]
                .iter()
                .map(|s| count_non_whitespace_chars(&s.text))
                .sum();
            let dropped = before_chars.saturating_sub(kept_chars);
            if dropped > 0 {
                audit.low_contrast_chars = audit.low_contrast_chars.saturating_add(dropped);
                audit.dropped_spans = audit.dropped_spans.saturating_add(1);
            }
        }
    }
    if !ocr_only_page {
        let before_chars: u32 = if remove_hidden {
            kept.iter()
                .map(|s| count_non_whitespace_chars(&s.text))
                .sum()
        } else {
            0
        };
        let before_len = kept.len();
        filter_overlaid_white_spans(&mut kept, rects, images, remove_hidden);
        if remove_hidden && kept.len() < before_len {
            let after_chars: u32 = kept
                .iter()
                .map(|s| count_non_whitespace_chars(&s.text))
                .sum();
            let dropped = before_chars.saturating_sub(after_chars);
            if dropped > 0 {
                audit.low_contrast_chars = audit.low_contrast_chars.saturating_add(dropped);
                audit.dropped_spans = audit
                    .dropped_spans
                    .saturating_add((before_len - kept.len()) as u32);
            }
        }
    }
    *spans = kept;
}

fn filter_overlaid_white_spans(
    spans: &mut Vec<StyledSpan>,
    rects: &[FilledRect],
    images: &[ImageBox],
    remove_hidden: bool,
) {
    let has_white_candidate = spans.iter().any(|span| {
        !span.is_hidden && !span.is_whitespace_only() && !has_visible_contrast(span, Rgba::WHITE)
    });
    if !has_white_candidate {
        return;
    }
    let visible_indices: Vec<usize> = spans
        .iter()
        .enumerate()
        .filter_map(|(idx, span)| {
            (!span.is_hidden
                && !span.is_whitespace_only()
                && has_visible_contrast(span, Rgba::WHITE))
            .then_some(idx)
        })
        .collect();
    if visible_indices.is_empty() {
        return;
    }
    let mut hidden_indices = Vec::new();
    for (idx, span) in spans.iter().enumerate() {
        if span.is_hidden
            || span.is_whitespace_only()
            || has_visible_contrast(span, Rgba::WHITE)
            || has_supporting_backdrop(span, rects, images)
        {
            continue;
        }
        if is_overlaid_by_visible_text(span, spans, &visible_indices) {
            hidden_indices.push(idx);
        }
    }
    if hidden_indices.is_empty() {
        return;
    }
    for idx in hidden_indices {
        spans[idx].is_hidden = true;
    }
    if remove_hidden {
        spans.retain(|span| !span.is_hidden);
    }
}

fn has_supporting_backdrop(span: &StyledSpan, rects: &[FilledRect], images: &[ImageBox]) -> bool {
    let under_image = images.iter().any(|image| {
        image.paint_order <= span.paint_order && image.bbox.contains_center_of(span.bbox)
    });
    if under_image {
        return true;
    }
    rects.iter().any(|rect| {
        rect.paint_order <= span.paint_order
            && rect.bbox.overlaps(span.bbox)
            && !rect.fill_color.is_transparent()
            && (rect.color_uncertain || has_visible_contrast(span, rect.fill_color))
    })
}

fn is_overlaid_by_visible_text(
    candidate: &StyledSpan,
    spans: &[StyledSpan],
    visible_indices: &[usize],
) -> bool {
    let cand_w = candidate.bbox.width().0;
    let cand_h = candidate.bbox.height().0;
    if cand_w <= 1e-3 || cand_h <= 1e-3 {
        return false;
    }
    let cand_trimmed = candidate.text.trim();
    let mut x_intervals: Vec<(f32, f32)> = Vec::new();
    for &other_idx in visible_indices {
        let other = &spans[other_idx];
        if other.text.trim() == cand_trimmed {
            continue;
        }
        let y_ov = candidate.bbox.top.0.min(other.bbox.top.0)
            - candidate.bbox.bottom.0.max(other.bbox.bottom.0);
        let min_h = cand_h.min(other.bbox.height().0).max(1e-3);
        if y_ov < min_h * OVERLAID_WHITE_MIN_Y_OVERLAP_RATIO {
            continue;
        }
        let x0 = candidate.bbox.left.0.max(other.bbox.left.0);
        let x1 = candidate.bbox.right.0.min(other.bbox.right.0);
        if x1 > x0 {
            x_intervals.push((x0, x1));
        }
    }
    covered_interval_length(&mut x_intervals) >= cand_w * OVERLAID_WHITE_MIN_X_COVERAGE_RATIO
}

fn covered_interval_length(intervals: &mut [(f32, f32)]) -> f32 {
    if intervals.is_empty() {
        return 0.0;
    }
    intervals.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut total = 0.0;
    let (mut cur_start, mut cur_end) = intervals[0];
    for &(start, end) in intervals.iter().skip(1) {
        if start <= cur_end {
            cur_end = cur_end.max(end);
        } else {
            total += cur_end - cur_start;
            cur_start = start;
            cur_end = end;
        }
    }
    total + (cur_end - cur_start)
}

fn filter_single_span_visibility(
    mut span: StyledSpan,
    rects: &[FilledRect],
    skip_fg_overlay: &[bool],
    images: &[ImageBox],
    remove_hidden: bool,
    out: &mut Vec<StyledSpan>,
) {
    let fg_rects: Vec<&FilledRect> = rects
        .iter()
        .enumerate()
        .filter(|&(idx, rect)| {
            !skip_fg_overlay.get(idx).copied().unwrap_or(false)
                && rect.paint_order > span.paint_order
                && rect.bbox.overlaps(span.bbox)
        })
        .map(|(_, rect)| rect)
        .collect();
    if !fg_rects.is_empty()
        && split_span_by_foreground(&span, &fg_rects, rects, images, remove_hidden, out)
    {
        return;
    }
    if is_occluded_by_foreground(&span.bbox, &fg_rects)
        || is_low_contrast_against_background(&span, rects, images)
    {
        span.is_hidden = true;
    }
    if !remove_hidden || !span.is_hidden {
        out.push(span);
    }
}

fn split_span_by_foreground(
    span: &StyledSpan,
    fg_rects: &[&FilledRect],
    all_rects: &[FilledRect],
    images: &[ImageBox],
    remove_hidden: bool,
    out: &mut Vec<StyledSpan>,
) -> bool {
    let count = span.char_len();
    if count <= 1 || !span.has_char_positions() {
        return false;
    }
    let mut occluded = vec![false; count];
    let mut any_occluded = false;
    let mut all_occluded = true;
    for (idx, slot) in occluded.iter_mut().enumerate() {
        let covered = span
            .char_bbox(idx)
            .is_some_and(|char_box| is_occluded_by_foreground(&char_box, fg_rects));
        *slot = covered;
        any_occluded |= covered;
        all_occluded &= covered;
    }
    if !any_occluded || all_occluded {
        return false;
    }
    let mut start = 0;
    while start < count {
        let state = occluded[start];
        let mut end = start + 1;
        while end < count && occluded[end] == state {
            end += 1;
        }
        if let Some(mut part) = span.slice_chars(start, end) {
            if state
                || (!part.is_whitespace_only()
                    && is_low_contrast_against_background(&part, all_rects, images))
            {
                part.is_hidden = true;
            }
            if !remove_hidden || !part.is_hidden {
                out.push(part);
            }
        }
        start = end;
    }
    true
}

fn is_occluded_by_foreground(target_bbox: &BBox, fg_rects: &[&FilledRect]) -> bool {
    fg_rects
        .iter()
        .any(|rect| evaluate_rect_coverage(rect, *target_bbox) == CoverageEvidence::ConfirmedSolid)
}

fn is_low_contrast_against_background(
    span: &StyledSpan,
    rects: &[FilledRect],
    images: &[ImageBox],
) -> bool {
    let mut top_rect: Option<(&FilledRect, CoverageEvidence)> = None;
    for rect in rects {
        if rect.paint_order > span.paint_order
            || (!rect.color_uncertain && rect.fill_color.is_transparent())
        {
            continue;
        }
        let evidence = evaluate_rect_coverage(rect, span.bbox);
        if evidence == CoverageEvidence::Outside {
            continue;
        }
        let replace = match top_rect {
            None => true,
            Some((prev, prev_ev)) => {
                rect.paint_order > prev.paint_order
                    || (rect.paint_order == prev.paint_order
                        && evidence == CoverageEvidence::Uncertain
                        && prev_ev != CoverageEvidence::Uncertain)
            }
        };
        if replace {
            top_rect = Some((rect, evidence));
        }
    }
    let top_image = images
        .iter()
        .filter(|image| {
            image.paint_order <= span.paint_order && image.bbox.contains_center_of(span.bbox)
        })
        .max_by_key(|image| image.paint_order);
    match (top_rect, top_image) {
        (Some((rect, _)), Some(image)) if image.paint_order >= rect.paint_order => false,
        (None, _) => false,
        (Some((rect, CoverageEvidence::ConfirmedSolid)), _) => {
            !has_visible_contrast(span, rect.fill_color)
        }
        (Some((_, CoverageEvidence::Uncertain | CoverageEvidence::Outside)), _) => false,
    }
}

fn evaluate_rect_coverage(rect: &FilledRect, span_bbox: BBox) -> CoverageEvidence {
    match &rect.geometry {
        FillGeometry::OpaqueApprox => {
            if rect.bbox.contains_center_of(span_bbox) {
                CoverageEvidence::Uncertain
            } else {
                CoverageEvidence::Outside
            }
        }
        FillGeometry::ExactRect => evaluate_exact_rect_coverage(rect, span_bbox),
        FillGeometry::Polygon(poly) => evaluate_polygon_coverage(rect, poly, span_bbox),
    }
}

fn evaluate_exact_rect_coverage(rect: &FilledRect, span_bbox: BBox) -> CoverageEvidence {
    if !rect.is_exact_rect {
        return if rect.bbox.contains_center_of(span_bbox) {
            CoverageEvidence::Uncertain
        } else {
            CoverageEvidence::Outside
        };
    }
    if !rect.bbox.overlaps(span_bbox) {
        return CoverageEvidence::Outside;
    }
    let samples = span_sample_points(span_bbox);
    let inside_count = samples
        .iter()
        .filter(|&&(x, y)| rect.bbox.contains_point(x, y))
        .count();
    let center_inside = rect.bbox.contains_center_of(span_bbox);
    if inside_count == 0 && span_bbox.overlap_ratio(rect.bbox) < RECT_PARTIAL_OUTSIDE_RATIO {
        return CoverageEvidence::Outside;
    }
    if inside_count == samples.len() {
        if rect.color_uncertain || rect.fill_color.a < 255 || rect.is_clipped_non_rect {
            CoverageEvidence::Uncertain
        } else {
            CoverageEvidence::ConfirmedSolid
        }
    } else if center_inside {
        CoverageEvidence::Uncertain
    } else {
        CoverageEvidence::Outside
    }
}

fn evaluate_polygon_coverage(
    rect: &FilledRect,
    poly: &PolygonPath,
    span_bbox: BBox,
) -> CoverageEvidence {
    if !rect.bbox.overlaps(span_bbox) {
        return CoverageEvidence::Outside;
    }
    let samples = span_sample_points(span_bbox);
    let mut all_outside = true;
    let mut all_inside = true;
    for pt in samples {
        match classify_point_in_polygon(pt, rect.bbox, poly) {
            PointContainment::Outside => all_inside = false,
            PointContainment::Boundary => {
                all_outside = false;
                all_inside = false;
            }
            PointContainment::Inside => all_outside = false,
        }
    }
    if all_outside {
        CoverageEvidence::Outside
    } else if all_inside
        && !rect.color_uncertain
        && rect.fill_color.a == 255
        && !rect.is_clipped_non_rect
    {
        CoverageEvidence::ConfirmedSolid
    } else {
        CoverageEvidence::Uncertain
    }
}

fn span_sample_points(bbox: BBox) -> [(Pt, Pt); 5] {
    let inset_x = (bbox.width().0 * 0.1).min(0.5);
    let inset_y = (bbox.height().0 * 0.1).min(0.5);
    let left = Pt(bbox.left.0 + inset_x);
    let right = Pt(bbox.right.0 - inset_x);
    let bottom = Pt(bbox.bottom.0 + inset_y);
    let top = Pt(bbox.top.0 - inset_y);
    [
        bbox.center(),
        (left, bottom),
        (right, bottom),
        (left, top),
        (right, top),
    ]
}

fn classify_point_in_polygon(
    pt: (Pt, Pt),
    clip_bbox: BBox,
    poly: &PolygonPath,
) -> PointContainment {
    if !clip_bbox.contains_point(pt.0, pt.1) {
        return PointContainment::Outside;
    }
    let mut even_odd_inside = false;
    let mut winding = 0_i32;
    for subpath in &poly.subpaths {
        let len = subpath.len();
        if len < 3 {
            continue;
        }
        for i in 0..len {
            let a = subpath[i];
            let b = subpath[(i + 1) % len];
            if point_segment_dist_sq(pt, a, b) <= POLYGON_BOUNDARY_EPS_SQ {
                return PointContainment::Boundary;
            }
            match poly.fill_rule {
                FillRule::EvenOdd => {
                    if ray_crosses_edge(pt, a, b) {
                        even_odd_inside = !even_odd_inside;
                    }
                }
                FillRule::Winding => {
                    winding += winding_delta(pt, a, b);
                }
            }
        }
    }
    let inside = match poly.fill_rule {
        FillRule::EvenOdd => even_odd_inside,
        FillRule::Winding => winding != 0,
    };
    if inside {
        PointContainment::Inside
    } else {
        PointContainment::Outside
    }
}

fn point_segment_dist_sq(pt: (Pt, Pt), a: (Pt, Pt), b: (Pt, Pt)) -> f32 {
    let dx = b.0.0 - a.0.0;
    let dy = b.1.0 - a.1.0;
    let len_sq = dx * dx + dy * dy;
    let t = if len_sq > 1e-12 {
        (((pt.0.0 - a.0.0) * dx + (pt.1.0 - a.1.0) * dy) / len_sq).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let proj_x = a.0.0 + t * dx;
    let proj_y = a.1.0 + t * dy;
    let ex = pt.0.0 - proj_x;
    let ey = pt.1.0 - proj_y;
    ex * ex + ey * ey
}

fn ray_crosses_edge(pt: (Pt, Pt), a: (Pt, Pt), b: (Pt, Pt)) -> bool {
    let py = pt.1.0;
    let (ay, by) = (a.1.0, b.1.0);
    if (ay > py) == (by > py) {
        return false;
    }
    let x_intersect = a.0.0 + (py - ay) * (b.0.0 - a.0.0) / (by - ay);
    pt.0.0 < x_intersect
}

fn winding_delta(pt: (Pt, Pt), a: (Pt, Pt), b: (Pt, Pt)) -> i32 {
    let (px, py) = (pt.0.0, pt.1.0);
    let (ax, ay) = (a.0.0, a.1.0);
    let (bx, by) = (b.0.0, b.1.0);
    let cross = (bx - ax) * (py - ay) - (px - ax) * (by - ay);
    if ay <= py {
        if by > py && cross > 0.0 { 1 } else { 0 }
    } else if by <= py && cross < 0.0 {
        -1
    } else {
        0
    }
}

fn has_visible_contrast(span: &StyledSpan, bg: Rgba) -> bool {
    match span.render_mode {
        TextRenderMode::Stroke | TextRenderMode::StrokeClip => span.stroke_color.is_some_and(|c| {
            !c.is_transparent() && contrast_ratio_over(c, bg) >= MIN_CONTRAST_RATIO
        }),
        TextRenderMode::FillStroke | TextRenderMode::FillStrokeClip => {
            let fill_ok = !span.fill_color.is_transparent()
                && contrast_ratio_over(span.fill_color, bg) >= MIN_CONTRAST_RATIO;
            let stroke_ok = span.stroke_color.is_some_and(|c| {
                !c.is_transparent() && contrast_ratio_over(c, bg) >= MIN_CONTRAST_RATIO
            });
            fill_ok || stroke_ok
        }
        _ => {
            !span.fill_color.is_transparent()
                && contrast_ratio_over(span.fill_color, bg) >= MIN_CONTRAST_RATIO
        }
    }
}

fn filter_watermark_spans(page_box: BBox, spans: &mut Vec<StyledSpan>) {
    if spans.is_empty() {
        return;
    }
    let horizontal_boxes: Vec<BBox> = spans
        .iter()
        .filter(|span| {
            !span.is_hidden
                && !span.text.trim().is_empty()
                && angle_from_axis(span.rotation.0) < 10.0
                && effective_span_color(span).a > 120
        })
        .map(|span| span.bbox)
        .collect();
    spans.retain(|span| !is_watermark_span(page_box, span, &horizontal_boxes));
}

fn is_watermark_span(page_box: BBox, span: &StyledSpan, horizontal_boxes: &[BBox]) -> bool {
    let trimmed = span.text.trim();
    if trimmed.is_empty() {
        return false;
    }
    let color = effective_span_color(span);
    let contrast = contrast_ratio_over(color, Rgba::WHITE);
    if is_vertical_margin_stamp(page_box, span, trimmed, color, contrast) {
        return true;
    }
    let diagonal = angle_from_axis(span.rotation.0) >= 10.0;
    if diagonal {
        if color.a <= 100 {
            return true;
        }
        let max_extent = span.bbox.width().0.max(span.bbox.height().0);
        if contrast < 1.65 && (span.font_size.0 >= 18.0 || max_extent >= 60.0) {
            return true;
        }
        if span.font_size.0 >= 30.0 && overlaps_multiple_lines(span.bbox, horizontal_boxes) {
            return true;
        }
        return false;
    }
    color.a > 0
        && color.a <= 65
        && span.font_size.0 >= 24.0
        && horizontal_boxes
            .iter()
            .any(|other| span.bbox.overlaps(*other))
}

fn is_vertical_margin_stamp(
    page_box: BBox,
    span: &StyledSpan,
    trimmed: &str,
    color: Rgba,
    contrast: f32,
) -> bool {
    let page_w = page_box.width().0;
    if page_w <= 1.0 {
        return false;
    }
    let rot_mod = span.rotation.0.rem_euclid(180.0);
    if (rot_mod - 90.0).abs() > 8.0 {
        return false;
    }
    let in_left_margin = span.bbox.right.0 <= page_box.left.0 + page_w * 0.11;
    let in_right_margin = span.bbox.left.0 >= page_box.right.0 - page_w * 0.11;
    if !in_left_margin && !in_right_margin {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    let keyword_stamp = lower.starts_with("arxiv:")
        || lower.contains("arxiv:")
        || is_arxiv_category_tag(trimmed)
        || lower.starts_with("preprint")
        || lower.starts_with("confidential")
        || lower.starts_with("draft")
        || lower.contains("initial public draft");
    if keyword_stamp {
        return true;
    }
    span.font_size.0 >= 14.0 && (color.a <= 180 || contrast < 4.5) && span.bbox.height().0 >= 80.0
}

fn is_arxiv_category_tag(trimmed: &str) -> bool {
    let Some(inner) = trimmed.strip_prefix('[').and_then(|s| s.strip_suffix(']')) else {
        return false;
    };
    let Some((archive, sub)) = inner.split_once('.') else {
        return false;
    };
    (2..=10).contains(&archive.len())
        && (2..=6).contains(&sub.len())
        && archive.bytes().all(|b| b.is_ascii_lowercase() || b == b'-')
        && sub.bytes().all(|b| b.is_ascii_uppercase())
}

struct MarginLineNumCandidate {
    span_indices: Vec<usize>,
    value: i32,
    left: f32,
    right: f32,
    center_x: f32,
    center_y: f32,
    top: f32,
    bottom: f32,
}

struct MarginPageContext<'a> {
    page_box: BBox,
    spans: &'a [StyledSpan],
    images: &'a [ImageBox],
    lines: &'a [VectorLine],
    rects: &'a [FilledRect],
}

fn filter_margin_line_numbers(
    page_box: BBox,
    lines: &[VectorLine],
    rects: &[FilledRect],
    images: &[ImageBox],
    spans: &mut Vec<StyledSpan>,
) {
    let page_w = page_box.width().0;
    if page_w <= 1.0 || spans.len() < 8 {
        return;
    }
    let left_limit = page_box.left.0 + page_w * 0.115;
    let right_limit = page_box.right.0 - page_w * 0.115;
    let mut left_cands = collect_margin_number_candidates(spans, page_box.left.0, left_limit);
    let mut right_cands = collect_margin_number_candidates(spans, right_limit, page_box.right.0);
    let mut drop_flags = vec![false; spans.len()];
    let ctx = MarginPageContext {
        page_box,
        spans,
        images,
        lines,
        rects,
    };
    mark_margin_line_number_column(&mut left_cands, &ctx, true, &mut drop_flags);
    mark_margin_line_number_column(&mut right_cands, &ctx, false, &mut drop_flags);
    if drop_flags.iter().any(|&d| d) {
        let mut idx = 0;
        spans.retain(|_| {
            let keep = !drop_flags[idx];
            idx += 1;
            keep
        });
    }
}

fn collect_margin_number_candidates(
    spans: &[StyledSpan],
    band_left: f32,
    band_right: f32,
) -> Vec<MarginLineNumCandidate> {
    let mut raw: Vec<(usize, &StyledSpan)> = spans
        .iter()
        .enumerate()
        .filter(|(_, span)| is_margin_digit_span(span, band_left, band_right))
        .collect();
    raw.sort_by(|a, b| {
        b.1.bbox
            .center()
            .1
            .0
            .total_cmp(&a.1.bbox.center().1.0)
            .then_with(|| a.1.bbox.left.0.total_cmp(&b.1.bbox.left.0))
    });
    merge_adjacent_margin_digit_spans(&raw)
}

fn is_margin_digit_span(span: &StyledSpan, band_left: f32, band_right: f32) -> bool {
    if span.is_hidden || span.is_bold || angle_from_axis(span.rotation.0) >= 10.0 {
        return false;
    }
    let trimmed = span.text.trim();
    !trimmed.is_empty()
        && trimmed.len() <= 4
        && trimmed.bytes().all(|b| b.is_ascii_digit())
        && span.bbox.width().0 <= 36.0
        && span.bbox.left.0 >= band_left - 2.0
        && span.bbox.right.0 <= band_right + 2.0
}

fn merge_adjacent_margin_digit_spans(raw: &[(usize, &StyledSpan)]) -> Vec<MarginLineNumCandidate> {
    let mut merged = Vec::new();
    let mut i = 0;
    while i < raw.len() {
        let (idx0, s0) = raw[i];
        let mut text = s0.text.trim().to_string();
        let mut bbox = s0.bbox;
        let mut indices = vec![idx0];
        let mut j = i + 1;
        while j < raw.len() {
            let (idx_next, sn) = raw[j];
            let same_row = (sn.bbox.center().1.0 - bbox.center().1.0).abs() <= 3.0;
            let gap_x = sn.bbox.left.0 - bbox.right.0;
            if same_row && (-1.0..=3.5).contains(&gap_x) && text.len() + sn.text.trim().len() <= 4 {
                text.push_str(sn.text.trim());
                bbox = bbox.union(sn.bbox);
                indices.push(idx_next);
                j += 1;
            } else {
                break;
            }
        }
        if let Ok(value) = text.parse::<i32>()
            && bbox.width().0 <= 38.0
        {
            merged.push(MarginLineNumCandidate {
                span_indices: indices,
                value,
                left: bbox.left.0,
                right: bbox.right.0,
                center_x: bbox.center().0.0,
                center_y: bbox.center().1.0,
                top: bbox.top.0,
                bottom: bbox.bottom.0,
            });
        }
        i = j;
    }
    merged
}

fn mark_margin_line_number_column(
    cands: &mut [MarginLineNumCandidate],
    ctx: &MarginPageContext<'_>,
    is_left: bool,
    drop_flags: &mut [bool],
) {
    if cands.len() < 5 {
        return;
    }
    cands.sort_by(|a, b| b.center_y.total_cmp(&a.center_y));
    let aligned = largest_aligned_margin_column(cands);
    for run in split_monotonic_margin_runs(cands, &aligned) {
        let min_count = if run.first().is_some_and(|&idx| cands[idx].value == 1) {
            12
        } else {
            5
        };
        if run.len() < min_count
            || !has_sequential_line_number_steps(cands, &run)
            || margin_run_belongs_to_table(cands, &run, ctx.spans, ctx.lines, ctx.rects, is_left)
            || !margin_column_aligns_with_body(cands, &run, ctx, is_left)
        {
            continue;
        }
        for idx in run {
            for &span_idx in &cands[idx].span_indices {
                drop_flags[span_idx] = true;
            }
        }
    }
}

fn split_monotonic_margin_runs(
    cands: &[MarginLineNumCandidate],
    group: &[usize],
) -> Vec<Vec<usize>> {
    let mut runs: Vec<Vec<usize>> = Vec::new();
    let mut cur: Vec<usize> = Vec::new();
    for &idx in group {
        if let Some(&prev_idx) = cur.last() {
            let prev = &cands[prev_idx];
            let cand = &cands[idx];
            let dy = prev.center_y - cand.center_y;
            let dv = cand.value - prev.value;
            if (dy > 52.0 || dv <= 0 || dv > 3) && !cur.is_empty() {
                runs.push(std::mem::take(&mut cur));
            }
        }
        cur.push(idx);
    }
    if !cur.is_empty() {
        runs.push(cur);
    }
    runs
}

fn margin_run_belongs_to_table(
    cands: &[MarginLineNumCandidate],
    run: &[usize],
    spans: &[StyledSpan],
    lines: &[VectorLine],
    rects: &[FilledRect],
    is_left: bool,
) -> bool {
    let bounds = margin_run_bounds(cands, run);
    margin_bounds_inside_table_grid(bounds, lines, rects)
        || margin_run_has_column_header(&cands[run[0]], bounds, spans, is_left)
}

fn margin_run_bounds(cands: &[MarginLineNumCandidate], run: &[usize]) -> (f32, f32, f32, f32) {
    let min_x = run
        .iter()
        .map(|&i| cands[i].left)
        .fold(f32::INFINITY, f32::min);
    let max_x = run
        .iter()
        .map(|&i| cands[i].right)
        .fold(f32::NEG_INFINITY, f32::max);
    let min_y = run
        .iter()
        .map(|&i| cands[i].bottom)
        .fold(f32::INFINITY, f32::min);
    let max_y = run
        .iter()
        .map(|&i| cands[i].top)
        .fold(f32::NEG_INFINITY, f32::max);
    (min_x, max_x, min_y, max_y)
}

fn margin_bounds_inside_table_grid(
    (min_x, max_x, min_y, max_y): (f32, f32, f32, f32),
    lines: &[VectorLine],
    rects: &[FilledRect],
) -> bool {
    let rule_hits = lines
        .iter()
        .filter(|line| {
            let lb = line.bbox();
            lb.width().0 >= 80.0
                && lb.height().0 <= 4.0
                && lb.bottom.0 >= min_y - 16.0
                && lb.top.0 <= max_y + 24.0
                && lb.left.0 <= min_x + 8.0
                && lb.right.0 >= max_x + 60.0
        })
        .count();
    if rule_hits >= 2 {
        return true;
    }
    let rect_hits = rects
        .iter()
        .filter(|rect| {
            !rect.fill_color.is_transparent()
                && rect.bbox.width().0 >= 80.0
                && rect.bbox.height().0 <= 40.0
                && rect.bbox.bottom.0 >= min_y - 12.0
                && rect.bbox.top.0 <= max_y + 24.0
                && rect.bbox.left.0 <= min_x + 8.0
                && rect.bbox.right.0 >= max_x + 60.0
        })
        .count();
    rect_hits >= 2
}

fn margin_run_has_column_header(
    first: &MarginLineNumCandidate,
    (min_x, max_x, _, _): (f32, f32, f32, f32),
    spans: &[StyledSpan],
    is_left: bool,
) -> bool {
    spans.iter().any(|s| {
        let trimmed = s.text.trim();
        !s.is_hidden
            && !trimmed.is_empty()
            && !trimmed.bytes().all(|b| b.is_ascii_digit())
            && trimmed.chars().count() <= 16
            && s.bbox.bottom.0 >= first.top - 1.0
            && s.bbox.bottom.0 <= first.top + 32.0
            && s.bbox.right.0 >= min_x - 8.0
            && s.bbox.left.0 <= max_x + 16.0
            && ((is_left && s.bbox.left.0 <= max_x + 16.0)
                || (!is_left && s.bbox.right.0 >= min_x - 16.0))
    })
}

fn largest_aligned_margin_column(cands: &[MarginLineNumCandidate]) -> Vec<usize> {
    let mut best_group: Vec<usize> = Vec::new();
    for cand in cands {
        let group: Vec<usize> = cands
            .iter()
            .enumerate()
            .filter(|(_, other)| {
                (other.center_x - cand.center_x).abs() <= 12.0
                    || (other.right - cand.right).abs() <= 6.0
                    || (other.left - cand.left).abs() <= 6.0
            })
            .map(|(idx, _)| idx)
            .collect();
        if group.len() > best_group.len() {
            best_group = group;
        }
    }
    best_group
}

fn has_sequential_line_number_steps(cands: &[MarginLineNumCandidate], group: &[usize]) -> bool {
    let mut step_one_pairs = 0usize;
    let mut total_pairs = 0usize;
    for win in group.windows(2) {
        let a = &cands[win[0]];
        let b = &cands[win[1]];
        let dy = a.center_y - b.center_y;
        if dy <= 1.0 {
            continue;
        }
        total_pairs += 1;
        let dv = b.value - a.value;
        if dv == 1 || (dv == 2 && dy <= 48.0) {
            step_one_pairs += 1;
        }
    }
    total_pairs >= 4 && step_one_pairs * 10 >= total_pairs * 8
}

fn margin_column_aligns_with_body(
    cands: &[MarginLineNumCandidate],
    group: &[usize],
    ctx: &MarginPageContext<'_>,
    is_left: bool,
) -> bool {
    let page_area = ctx.page_box.area().max(1.0);
    let group_edge = if is_left {
        group
            .iter()
            .map(|&i| cands[i].right)
            .fold(f32::NEG_INFINITY, f32::max)
            + 6.0
    } else {
        group
            .iter()
            .map(|&i| cands[i].left)
            .fold(f32::INFINITY, f32::min)
            - 6.0
    };
    let body_aligned = group
        .iter()
        .filter(|&&i| {
            let cand = &cands[i];
            let has_span = ctx.spans.iter().any(|s| {
                !s.is_hidden
                    && !s.text.trim().is_empty()
                    && ((is_left && s.bbox.left.0 > group_edge)
                        || (!is_left && s.bbox.right.0 < group_edge))
                    && s.bbox.top.0 >= cand.bottom - 2.0
                    && s.bbox.bottom.0 <= cand.top + 2.0
            });
            has_span
                || ctx.images.iter().any(|img| {
                    img.bbox.width().0 >= 80.0
                        && img.bbox.area() < page_area * 0.85
                        && ((is_left && img.bbox.left.0 > group_edge)
                            || (!is_left && img.bbox.right.0 < group_edge))
                        && img.bbox.top.0 >= cand.bottom - 4.0
                        && img.bbox.bottom.0 <= cand.top + 4.0
                })
        })
        .count();
    body_aligned * 2 >= group.len()
}

fn effective_span_color(span: &StyledSpan) -> Rgba {
    match span.render_mode {
        TextRenderMode::Stroke | TextRenderMode::StrokeClip => {
            span.stroke_color.unwrap_or(span.fill_color)
        }
        _ => span.fill_color,
    }
}

fn angle_from_axis(deg: f32) -> f32 {
    let rem = deg.rem_euclid(90.0);
    rem.min(90.0 - rem)
}

fn overlaps_multiple_lines(bbox: BBox, horizontal_boxes: &[BBox]) -> bool {
    let mut hits = 0usize;
    let mut last_y: Option<f32> = None;
    for other in horizontal_boxes {
        if !bbox.overlaps(*other) {
            continue;
        }
        let cy = other.center().1.0;
        if last_y.is_none_or(|prev| (prev - cy).abs() > 4.0) {
            hits += 1;
            last_y = Some(cy);
            if hits >= 2 {
                return true;
            }
        }
    }
    false
}

pub fn measure_replacement_char_ratio(spans: &[StyledSpan]) -> f32 {
    let mut total = 0usize;
    let mut replaced = 0usize;
    for span in spans {
        for ch in span.text.chars() {
            total += 1;
            if ch == REPLACEMENT_CHAR {
                replaced += 1;
            }
        }
    }
    if total == 0 {
        0.0
    } else {
        replaced as f32 / total as f32
    }
}

pub fn replace_undefined_characters(spans: &mut [StyledSpan], replacement: &str) {
    if replacement == "\u{FFFD}" {
        return;
    }
    for span in spans.iter_mut() {
        if span.text.contains(REPLACEMENT_CHAR) {
            span.text = span.text.replace(REPLACEMENT_CHAR, replacement);
            span.symbol_ends.clear();
            span.glyph_boxes.clear();
        }
    }
}

pub fn filter_backgrounds(page_box: BBox, line_arts: &mut Vec<BBox>) {
    let pw = page_box.width().0;
    let ph = page_box.height().0;
    if pw <= 0.0 || ph <= 0.0 {
        return;
    }
    line_arts.retain(|bbox| {
        let w = bbox.width().0;
        let h = bbox.height().0;
        !((w > 0.5 * pw && h > 0.1 * ph) || (w > 0.1 * pw && h > 0.5 * ph))
    });
}

fn filter_invisible_lines(lines: &mut Vec<VectorLine>, rects: &[FilledRect]) {
    if lines.is_empty() {
        return;
    }
    lines.retain(|line| {
        if line.color.is_transparent() {
            return false;
        }
        if contrast_ratio(line.color, Rgba::WHITE) >= MIN_CONTRAST_RATIO {
            return true;
        }
        let lb = line.bbox();
        let probe = BBox::new(
            lb.left.0 - 1.0,
            lb.bottom.0 - 1.0,
            lb.right.0 + 1.0,
            lb.top.0 + 1.0,
        );
        rects.iter().any(|rect| {
            !rect.fill_color.is_transparent()
                && contrast_ratio(rect.fill_color, line.color) >= MIN_CONTRAST_RATIO
                && rect.bbox.overlaps(probe)
        })
    });
}

#[cfg(test)]
mod tests {
    use super::is_dense_math_counts;

    #[test]
    fn dense_math_counts_rejects_sparse_minus_signs_in_large_tables() {
        assert!(!is_dense_math_counts(31, 2937));
        assert!(!is_dense_math_counts(18, 1000));
        assert!(!is_dense_math_counts(11, 20));
    }

    #[test]
    fn dense_math_counts_accepts_absolute_or_ratio_thresholds() {
        assert!(is_dense_math_counts(35, 3000));
        assert!(is_dense_math_counts(12, 150));
        assert!(!is_dense_math_counts(12, 160));
    }
}
