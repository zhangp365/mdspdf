use super::text_utils::{
    are_close, are_close_eps, are_same_baseline, are_same_style, contrast_ratio,
};
use crate::model::{
    BBox, FilledRect, ImageBox, LayoutConfig, LinkAnnot, PageIndex, PageStats, RawPage, Rgba,
    StyledSpan, TextRenderMode, VectorLine, is_pdf_whitespace,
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
const REPLACEMENT_CHAR: char = '\u{FFFD}';

#[derive(Clone, Debug)]
pub struct FilteredPage {
    pub page: PageIndex,
    pub page_box: BBox,
    pub spans: Vec<StyledSpan>,
    pub lines: Vec<VectorLine>,
    pub rects: Vec<FilledRect>,
    pub line_arts: Vec<BBox>,
    pub images: Vec<ImageBox>,
    pub links: Vec<LinkAnnot>,
    pub replacement_char_ratio: f32,
}

pub fn filter_page(raw: &RawPage, config: &LayoutConfig) -> FilteredPage {
    let page_box = raw.effective_box();
    let mut spans = build_initial_spans(raw);
    let mut images = raw.images.clone();
    let mut line_arts = raw.line_arts.clone();

    remove_same_spans(&mut spans);
    remove_text_decoration_images(&spans, &mut images);
    if config.filter_tiny_text {
        filter_tiny_text(&mut spans);
    }
    if config.filter_out_of_page {
        filter_out_of_page(page_box, &mut spans, &mut images, &mut line_arts);
    }
    merge_close_spans(&mut spans);
    trim_and_compress_spans(&mut spans);
    spans = split_spans_by_wide_whitespace(spans);
    filter_hidden_text(
        &mut spans,
        &raw.rects,
        &images,
        &raw.stats,
        config.filter_hidden_text,
    );
    let replacement_char_ratio = measure_replacement_char_ratio(&spans);
    replace_undefined_characters(&mut spans, &config.replacement_char);
    if config.filter_backgrounds {
        filter_backgrounds(page_box, &mut line_arts);
    }
    FilteredPage {
        page: raw.index,
        page_box,
        spans,
        lines: raw.lines.clone(),
        rects: raw.rects.clone(),
        line_arts,
        images,
        links: raw.links.clone(),
        replacement_char_ratio,
    }
}

fn build_initial_spans(raw: &RawPage) -> Vec<StyledSpan> {
    let ocr_only_page = is_ocr_layered_scan(&raw.stats);
    let mut spans = Vec::with_capacity(raw.texts.len());
    for raw_span in &raw.texts {
        let mut span = StyledSpan::from_raw(raw_span);
        if !ocr_only_page && is_intrinsically_invisible(raw_span.render_mode, raw_span.fill_color) {
            span.is_hidden = true;
        }
        spans.push(span);
    }
    spans
}

fn is_ocr_layered_scan(stats: &PageStats) -> bool {
    stats.visible_non_whitespace_chars < 10 && stats.invisible_non_whitespace_chars >= 20
}

fn is_intrinsically_invisible(render_mode: TextRenderMode, fill_color: Rgba) -> bool {
    render_mode.is_invisible()
        || (render_mode == TextRenderMode::Fill && fill_color.is_transparent())
}

pub fn remove_same_spans(spans: &mut Vec<StyledSpan>) {
    if spans.len() < 2 {
        return;
    }
    let mut order: Vec<usize> = (0..spans.len()).collect();
    order.sort_by(|&a, &b| spans[a].text.cmp(&spans[b].text).then_with(|| a.cmp(&b)));
    let mut drop_flags = vec![false; spans.len()];
    let mut promote_bold = vec![false; spans.len()];
    let mut prev_idx: Option<usize> = None;
    for idx in order {
        if let Some(prev) = prev_idx
            && let Some(is_faux_bold) = classify_duplicate_span(&spans[prev], &spans[idx])
        {
            drop_flags[prev] = true;
            if is_faux_bold {
                promote_bold[idx] = true;
            }
        }
        prev_idx = Some(idx);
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
    are_close_eps(image_box.top.0, text_box.top.0, MAX_TOP_DECORATION_IMAGE_EPSILON * h)
        && are_close_eps(
            image_box.bottom.0,
            text_box.bottom.0,
            MAX_BOTTOM_DECORATION_IMAGE_EPSILON * h,
        )
        && (are_close_eps(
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
    spans.retain(|span| {
        let tiny_by_size = span.font_size.0 < TINY_FONT_SIZE_HARD_LIMIT;
        let tiny_by_box =
            span.bbox.height().0 <= TEXT_MIN_HEIGHT && span.font_size.0 <= TEXT_MIN_FONT_SIZE;
        !tiny_by_size && !tiny_by_box
    });
}

pub fn filter_out_of_page(
    page_box: BBox,
    spans: &mut Vec<StyledSpan>,
    images: &mut Vec<ImageBox>,
    line_arts: &mut Vec<BBox>,
) {
    if page_box.is_empty() {
        return;
    }
    spans.retain(|span| page_box.overlaps(span.bbox));
    images.retain(|image| page_box.overlaps(image.bbox));
    line_arts.retain(|art| page_box.overlaps(*art));
}

pub fn merge_close_spans(spans: &mut Vec<StyledSpan>) {
    if spans.len() < 2 {
        return;
    }
    let mut merged: Vec<StyledSpan> = Vec::with_capacity(spans.len());
    for span in spans.drain(..) {
        let should_merge = merged.last().is_some_and(|prev| can_merge_close(prev, &span));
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
        first.symbol_ends.extend_from_slice(&second.symbol_ends[1..]);
    } else {
        first.symbol_ends.clear();
    }
    first.text.push_str(&second.text);
    first.bbox = first.bbox.union(second.bbox);
    first.followed_by_space = second.followed_by_space;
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
    let mut new_text = String::with_capacity(span.text.len());
    let mut new_ends = if has_ends {
        vec![span.symbol_ends[0]]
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
                last_was_space = true;
            } else if has_ends {
                *new_ends.last_mut().unwrap() = span.symbol_ends[idx + 1];
            }
        } else {
            new_text.push(ch);
            if has_ends {
                new_ends.push(span.symbol_ends[idx + 1]);
            }
            last_was_space = false;
        }
    }
    span.text = new_text;
    span.symbol_ends = new_ends;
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
    if count < 3 || span.symbol_ends.len() != count + 1 {
        out.push(span);
        return;
    }
    let threshold = span.font_size.0 * SPLIT_THRESHOLD_FACTOR;
    let mut cuts: Vec<usize> = Vec::new();
    for (idx, ch) in span.text.chars().enumerate() {
        if idx > 0
            && is_pdf_whitespace(ch)
            && span.symbol_width(idx).is_some_and(|w| w > threshold)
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
    let ocr_only_page = is_ocr_layered_scan(stats);
    for span in spans.iter_mut() {
        if span.is_hidden || ocr_only_page || span.is_whitespace_only() {
            continue;
        }
        if is_low_contrast_against_background(span, rects, images) {
            span.is_hidden = true;
        }
    }
    if remove_hidden {
        spans.retain(|span| !span.is_hidden);
    }
}

fn is_low_contrast_against_background(
    span: &StyledSpan,
    rects: &[FilledRect],
    images: &[ImageBox],
) -> bool {
    let covering_rect = rects
        .iter()
        .rev()
        .find(|rect| rect.bbox.contains_center_of(span.bbox) && !rect.fill_color.is_transparent());
    if let Some(rect) = covering_rect {
        return contrast_ratio(span.fill_color, rect.fill_color) < MIN_CONTRAST_RATIO;
    }
    if images
        .iter()
        .any(|image| image.bbox.contains_center_of(span.bbox))
    {
        return false;
    }
    contrast_ratio(span.fill_color, Rgba::WHITE) < MIN_CONTRAST_RATIO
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
