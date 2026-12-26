use crate::model::{
    BBox, DocumentReadabilityKind, FilledRect, ImageBox, PageStats, PageTextStatus, RawDocument,
    RawPage, ValidCharCount, VisualPageKind,
};

const MAX_EXACT_RECTS: usize = 256;
const GRID_RESOLUTION: usize = 64;
const MIN_SIGNIFICANT_IMAGE_PT: f32 = 4.0;
const SCAN_IMAGE_ONLY_MIN_COVERAGE: f32 = 0.05;
const DOMINANT_IMAGE_UNION_THRESHOLD: f32 = 0.70;
const DOMINANT_IMAGE_SINGLE_THRESHOLD: f32 = 0.65;
const PSEUDO_TEXT_MAX_VALID_CHARS: usize = 20;
const SEVERE_ENCODING_RATIO_THRESHOLD: f32 = 0.35;
const SEVERE_ENCODING_MIN_BODY_CHARS: usize = 10;
const SEVERE_ENCODING_MIN_VALID_CHARS: usize = 15;
const SEVERE_ENCODING_MIN_CORRUPTED: usize = 10;
const ENCODING_WARNING_RATIO_THRESHOLD: f32 = 0.05;
const MIN_ENCODING_ERROR_CHARS: usize = 3;
const MIN_PUA_WARNING_CHARS: usize = 8;

// 宽尺寸窗下的粗量：保留旧口径，仅用于 VisualOnly(VectorGraphic) 弱信号门槛。
const MIN_VECTOR_GLYPH_COUNT: usize = 150;
const MIN_VECTOR_GLYPH_SIDE_PT: f32 = 1.5;
const MAX_VECTOR_GLYPH_SIDE_PT: f32 = 220.0;
const MAX_SINGLE_VECTOR_GLYPH_PAGE_RATIO: f32 = 0.04;
const MIN_VECTOR_GLYPH_SPREAD_RATIO: f32 = 0.10;

// 真实字形尺寸窗 + 三级排字特征验证，消除矢量图表/地图误杀。
const GLYPH_MIN_W_PT: f32 = 2.0;
const GLYPH_MAX_W_PT: f32 = 42.0;
const GLYPH_MIN_H_PT: f32 = 2.0;
const GLYPH_MAX_H_PT: f32 = 36.0;
const GLYPH_MIN_ASPECT: f32 = 0.08;
const GLYPH_MAX_ASPECT: f32 = 12.0;
const GLYPH_HEIGHT_CONCENTRATED_SHARE: f32 = 0.60;
const GLYPH_HEIGHT_CONCENTRATED_LOW: f32 = 0.45;
const GLYPH_HEIGHT_CONCENTRATED_HIGH: f32 = 2.2;
const GLYPH_ROW_TOLERANCE_FACTOR: f32 = 0.6;
const GLYPH_RUN_GAP_FACTOR: f32 = 3.0;
const MIN_PSEUDO_TEXT_LINE_GLYPHS: usize = 8;
const MIN_PSEUDO_TEXT_LINES: usize = 4;
const MIN_PSEUDO_TEXT_LINE_GLYPH_TOTAL: usize = 120;
const MIN_PSEUDO_TEXT_SPREAD_RATIO: f32 = 0.10;

const MIN_OCR_LAYER_INVISIBLE_CHARS: usize = 20;
const MAX_OCR_LAYER_VISIBLE_CHARS: usize = 10;
const MIN_WATERMARKED_OCR_INVISIBLE_CHARS: usize = 80;
const MIN_WATERMARKED_OCR_RATIO: usize = 4;

// 文档级 BornDigital 门槛：至少一半非空页含可见原生正文。
const BORN_DIGITAL_MIN_NATIVE_PAGES: usize = 3;
const BORN_DIGITAL_MIN_NATIVE_CHARS: usize = 500;
const BORN_DIGITAL_MIN_TEXT_PAGE_RATIO: f32 = 0.50;

pub fn has_dominant_scan_image(image_coverage_ratio: f32, max_image_coverage_ratio: f32) -> bool {
    image_coverage_ratio >= DOMINANT_IMAGE_UNION_THRESHOLD
        || max_image_coverage_ratio >= DOMINANT_IMAGE_SINGLE_THRESHOLD
}

pub fn is_ocr_layered_text(visible: usize, invisible: usize, dominant_image: bool) -> bool {
    if invisible < MIN_OCR_LAYER_INVISIBLE_CHARS {
        return false;
    }
    visible < MAX_OCR_LAYER_VISIBLE_CHARS
        || (dominant_image
            && invisible >= MIN_WATERMARKED_OCR_INVISIBLE_CHARS
            && invisible >= visible.saturating_mul(MIN_WATERMARKED_OCR_RATIO))
}

#[derive(Clone, Copy, Debug, Default)]
pub struct CharMetrics {
    pub decorative_unmapped_chars: usize,
    pub total_chars: usize,
    pub non_whitespace_chars: usize,
    pub visible_non_whitespace_chars: usize,
    pub invisible_non_whitespace_chars: usize,
    pub unicode_map_error_chars: usize,
    pub replacement_chars: usize,
    pub pua_chars: usize,
    pub control_chars: usize,
}

pub fn evaluate_page_stats(page_box: BBox, metrics: CharMetrics, images: &[ImageBox]) -> PageStats {
    evaluate_page_stats_with_vectors(page_box, metrics, images, &[])
}

pub fn evaluate_page_stats_with_vectors(
    page_box: BBox,
    metrics: CharMetrics,
    images: &[ImageBox],
    line_arts: &[BBox],
) -> PageStats {
    evaluate_page_content(page_box, metrics, images, line_arts, &[])
}

pub(crate) fn evaluate_page_content(
    page_box: BBox,
    metrics: CharMetrics,
    images: &[ImageBox],
    line_arts: &[BBox],
    rects: &[FilledRect],
) -> PageStats {
    evaluate_page_content_with_annotations(page_box, metrics, images, line_arts, rects, false)
}

pub(crate) fn evaluate_page_content_with_annotations(
    page_box: BBox,
    metrics: CharMetrics,
    images: &[ImageBox],
    line_arts: &[BBox],
    rects: &[FilledRect],
    has_visible_annotations: bool,
) -> PageStats {
    let corrupted = metrics.unicode_map_error_chars
        + metrics.replacement_chars
        + metrics.pua_chars
        + metrics.control_chars;
    let valid_chars = metrics.non_whitespace_chars.saturating_sub(corrupted);
    let invalid_char_ratio = if metrics.non_whitespace_chars > 0 {
        (corrupted as f32 / metrics.non_whitespace_chars as f32).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let image_coverage_ratio = compute_image_coverage_ratio(page_box, images);
    let max_image_coverage_ratio = images
        .iter()
        .map(|image| image.area_ratio)
        .fold(0.0_f32, f32::max);
    let dominant_image = has_dominant_scan_image(image_coverage_ratio, max_image_coverage_ratio);
    let has_ocr_text_layer = dominant_image
        && is_ocr_layered_text(
            metrics.visible_non_whitespace_chars,
            metrics.invisible_non_whitespace_chars,
            dominant_image,
        );
    let has_encoding_issues = detect_encoding_issues(metrics, corrupted, invalid_char_ratio);
    let body_chars = metrics
        .non_whitespace_chars
        .saturating_sub(metrics.decorative_unmapped_chars);
    let body_corrupted = corrupted.saturating_sub(metrics.decorative_unmapped_chars);
    let body_invalid_ratio = body_corrupted as f32 / body_chars.max(1) as f32;
    let (vector_glyph_candidates, vector_spread_ratio) =
        compute_coarse_vector_metrics(page_box, line_arts);
    let vector_gate_met = valid_chars < PSEUDO_TEXT_MAX_VALID_CHARS
        && vector_glyph_candidates >= MIN_VECTOR_GLYPH_COUNT
        && vector_spread_ratio >= MIN_VECTOR_GLYPH_SPREAD_RATIO;
    let has_vector_outlined_text =
        vector_gate_met && verifies_vector_text_layout(page_box, line_arts);
    let signals = PageSignals {
        valid_chars,
        body_chars,
        body_corrupted,
        body_invalid_ratio,
        image_coverage_ratio,
        dominant_image,
        has_ocr_text_layer,
        significant_vector_graphic: vector_gate_met
            || (valid_chars == 0
                && (has_visible_annotations || has_large_vector_shape(page_box, line_arts, rects))),
        has_vector_outlined_text,
    };
    let text_status = classify_page_text_status(&signals);
    let is_visual_only = text_status.is_visual_only();
    let needs_ocr = is_visual_only || text_status.is_hard_unreadable();
    PageStats {
        total_chars: metrics.total_chars,
        non_whitespace_chars: metrics.non_whitespace_chars,
        visible_non_whitespace_chars: metrics.visible_non_whitespace_chars,
        invisible_non_whitespace_chars: metrics.invisible_non_whitespace_chars,
        unicode_map_error_chars: metrics.unicode_map_error_chars,
        replacement_chars: metrics.replacement_chars,
        pua_chars: metrics.pua_chars,
        control_chars: metrics.control_chars,
        invalid_char_ratio,
        image_coverage_ratio,
        max_image_coverage_ratio,
        vector_glyph_candidates,
        has_vector_outlined_text,
        has_ocr_text_layer,
        has_encoding_issues,
        needs_ocr,
        valid_chars: ValidCharCount(valid_chars),
        text_status,
        is_visual_only,
    }
}

struct PageSignals {
    valid_chars: usize,
    body_chars: usize,
    body_corrupted: usize,
    body_invalid_ratio: f32,
    image_coverage_ratio: f32,
    dominant_image: bool,
    has_ocr_text_layer: bool,
    significant_vector_graphic: bool,
    has_vector_outlined_text: bool,
}

fn classify_page_text_status(signals: &PageSignals) -> PageTextStatus {
    if is_encoding_corrupted(signals) {
        return PageTextStatus::EncodingCorrupted;
    }
    if signals.has_vector_outlined_text {
        return PageTextStatus::VectorOutlinedText;
    }
    if signals.has_ocr_text_layer {
        return PageTextStatus::OcrLayered;
    }
    if let Some(kind) = classify_visual_page_kind(signals) {
        return PageTextStatus::VisualOnly(kind);
    }
    if signals.valid_chars == 0 {
        PageTextStatus::Blank
    } else {
        PageTextStatus::ReadableText
    }
}

fn is_encoding_corrupted(signals: &PageSignals) -> bool {
    (signals.body_chars >= SEVERE_ENCODING_MIN_BODY_CHARS
        && signals.body_invalid_ratio >= SEVERE_ENCODING_RATIO_THRESHOLD)
        || (signals.valid_chars < SEVERE_ENCODING_MIN_VALID_CHARS
            && signals.body_corrupted >= SEVERE_ENCODING_MIN_CORRUPTED)
}

fn classify_visual_page_kind(signals: &PageSignals) -> Option<VisualPageKind> {
    if signals.dominant_image && signals.valid_chars < PSEUDO_TEXT_MAX_VALID_CHARS {
        return Some(VisualPageKind::FullPageRaster);
    }
    if signals.valid_chars == 0 && signals.image_coverage_ratio >= SCAN_IMAGE_ONLY_MIN_COVERAGE {
        return Some(VisualPageKind::PartialRaster);
    }
    if signals.valid_chars < PSEUDO_TEXT_MAX_VALID_CHARS && signals.significant_vector_graphic {
        return Some(VisualPageKind::VectorGraphic);
    }
    None
}

fn has_large_vector_shape(page_box: BBox, line_arts: &[BBox], rects: &[FilledRect]) -> bool {
    let min_area = page_box.area() * MIN_VECTOR_GLYPH_SPREAD_RATIO;
    let colored_fills = rects.iter().filter_map(|rect| {
        let color = rect.fill_color;
        (color.a >= 16 && color.r.min(color.g).min(color.b) < 248).then_some(rect.bbox)
    });
    line_arts.iter().copied().chain(colored_fills).any(|bbox| {
        bbox.intersect(page_box).is_some_and(|crop| {
            crop.area() >= min_area && crop.width().0 >= 20.0 && crop.height().0 >= 20.0
        })
    })
}

/// 旧宽口径矢量路径统计：数量与散布范围，用于弱信号门槛与兼容字段。
fn compute_coarse_vector_metrics(page_box: BBox, line_arts: &[BBox]) -> (usize, f32) {
    let page_area = page_box.area();
    if page_area <= 0.0 || line_arts.is_empty() {
        return (0, 0.0);
    }
    let max_single_area = page_area * MAX_SINGLE_VECTOR_GLYPH_PAGE_RATIO;
    let mut count = 0usize;
    let mut spread: Option<BBox> = None;
    for &raw_box in line_arts {
        let Some(rect) = raw_box.intersect(page_box) else {
            continue;
        };
        let w = rect.width().value();
        let h = rect.height().value();
        if (MIN_VECTOR_GLYPH_SIDE_PT..=MAX_VECTOR_GLYPH_SIDE_PT).contains(&w)
            && (MIN_VECTOR_GLYPH_SIDE_PT..=MAX_VECTOR_GLYPH_SIDE_PT).contains(&h)
            && w * h <= max_single_area
        {
            count += 1;
            spread = Some(match spread {
                Some(acc) => acc.union(rect),
                None => rect,
            });
        }
    }
    let spread_ratio = spread.map_or(0.0, |acc| (acc.area() / page_area).clamp(0.0, 1.0));
    (count, spread_ratio)
}

/// 三级排字特征验证：真实字形尺寸窗 → 字号高度集中 → 水平伪文本行聚类。
fn verifies_vector_text_layout(page_box: BBox, line_arts: &[BBox]) -> bool {
    let page_area = page_box.area();
    if page_area <= 0.0 || line_arts.len() < MIN_PSEUDO_TEXT_LINE_GLYPH_TOTAL {
        return false;
    }
    let mut candidates: Vec<BBox> = Vec::with_capacity(line_arts.len());
    collect_glyph_candidates(page_box, line_arts, &mut candidates);
    if candidates.len() < MIN_PSEUDO_TEXT_LINE_GLYPH_TOTAL {
        return false;
    }
    let Some(median_h) = sort_and_median_glyph_height(&mut candidates) else {
        return false;
    };
    if median_h <= 0.0
        || !glyph_heights_concentrated(&candidates, median_h)
        || !glyph_widths_vary(&candidates, median_h)
    {
        return false;
    }
    let (valid_lines, glyph_total, spread) = cluster_pseudo_text_lines(&mut candidates, median_h);
    valid_lines >= MIN_PSEUDO_TEXT_LINES
        && glyph_total >= MIN_PSEUDO_TEXT_LINE_GLYPH_TOTAL
        && spread.is_some_and(|box2d| box2d.area() / page_area >= MIN_PSEUDO_TEXT_SPREAD_RATIO)
}

fn glyph_widths_vary(candidates: &[BBox], median_h: f32) -> bool {
    let (min, max) = candidates
        .iter()
        .fold((f32::INFINITY, 0.0_f32), |(min, max), bbox| {
            let width = bbox.width().0;
            (min.min(width), max.max(width))
        });
    // A uniform array of markers can satisfy the row and spacing tests by itself.
    max - min >= 0.2 * median_h
}

fn collect_glyph_candidates(page_box: BBox, line_arts: &[BBox], out: &mut Vec<BBox>) {
    let max_single_area = page_box.area() * MAX_SINGLE_VECTOR_GLYPH_PAGE_RATIO;
    for &raw_box in line_arts {
        let Some(rect) = raw_box.intersect(page_box) else {
            continue;
        };
        let w = rect.width().value();
        let h = rect.height().value();
        let aspect = w / h.max(f32::MIN_POSITIVE);
        if (GLYPH_MIN_W_PT..=GLYPH_MAX_W_PT).contains(&w)
            && (GLYPH_MIN_H_PT..=GLYPH_MAX_H_PT).contains(&h)
            && w * h <= max_single_area
            && (GLYPH_MIN_ASPECT..=GLYPH_MAX_ASPECT).contains(&aspect)
        {
            out.push(rect);
        }
    }
}

fn sort_and_median_glyph_height(candidates: &mut [BBox]) -> Option<f32> {
    if candidates.is_empty() {
        return None;
    }
    candidates.sort_by(|a, b| a.height().value().total_cmp(&b.height().value()));
    Some(candidates[candidates.len() / 2].height().value())
}

fn glyph_heights_concentrated(candidates: &[BBox], median_h: f32) -> bool {
    let low = median_h * GLYPH_HEIGHT_CONCENTRATED_LOW;
    let high = median_h * GLYPH_HEIGHT_CONCENTRATED_HIGH;
    let concentrated = candidates
        .iter()
        .filter(|b| {
            let h = b.height().value();
            (low..=high).contains(&h)
        })
        .count();
    concentrated as f32 >= candidates.len() as f32 * GLYPH_HEIGHT_CONCENTRATED_SHARE
}

type PseudoTextLayout = (usize, usize, Option<BBox>);

fn cluster_pseudo_text_lines(candidates: &mut [BBox], median_h: f32) -> PseudoTextLayout {
    let row_tol = median_h * GLYPH_ROW_TOLERANCE_FACTOR;
    let run_gap = median_h * GLYPH_RUN_GAP_FACTOR;
    candidates.sort_by(|a, b| {
        a.center()
            .1
            .0
            .total_cmp(&b.center().1.0)
            .then(a.left.0.total_cmp(&b.left.0))
    });
    let mut stats = (0usize, 0usize, None::<BBox>);
    for_each_glyph_row(candidates, row_tol, |row| {
        count_row_pseudo_lines(row, run_gap, &mut stats);
    });
    stats
}

fn for_each_glyph_row(candidates: &mut [BBox], row_tol: f32, mut visit: impl FnMut(&mut [BBox])) {
    let mut start = 0;
    for idx in 1..=candidates.len() {
        let row_break = idx == candidates.len()
            || candidates[idx].center().1.0 - candidates[idx - 1].center().1.0 > row_tol;
        if row_break {
            visit(&mut candidates[start..idx]);
            start = idx;
        }
    }
}

fn count_row_pseudo_lines(row: &mut [BBox], run_gap: f32, stats: &mut PseudoTextLayout) {
    if row.is_empty() {
        return;
    }
    row.sort_by(|a, b| a.left.0.total_cmp(&b.left.0));
    let mut run_len = 1usize;
    let mut run_box = row[0];
    for pair in row.windows(2) {
        if pair[1].left.0 - pair[0].right.0 <= run_gap {
            run_len += 1;
            run_box = run_box.union(pair[1]);
        } else {
            flush_pseudo_line(run_len, run_box, stats);
            run_len = 1;
            run_box = pair[1];
        }
    }
    flush_pseudo_line(run_len, run_box, stats);
}

fn flush_pseudo_line(run_len: usize, run_box: BBox, stats: &mut PseudoTextLayout) {
    if run_len < MIN_PSEUDO_TEXT_LINE_GLYPHS {
        return;
    }
    stats.0 += 1;
    stats.1 += run_len;
    stats.2 = Some(match stats.2 {
        Some(acc) => acc.union(run_box),
        None => run_box,
    });
}

pub fn compute_image_coverage_ratio(page_box: BBox, images: &[ImageBox]) -> f32 {
    let page_area = page_box.area();
    if page_area <= 0.0 || images.is_empty() {
        return 0.0;
    }
    let mut clipped = Vec::with_capacity(images.len());
    for image in images {
        if let Some(rect) = image.bbox.intersect(page_box)
            && rect.width().value() >= MIN_SIGNIFICANT_IMAGE_PT
            && rect.height().value() >= MIN_SIGNIFICANT_IMAGE_PT
        {
            clipped.push(rect);
        }
    }
    if clipped.is_empty() {
        return 0.0;
    }
    let covered = if clipped.len() <= MAX_EXACT_RECTS {
        exact_union_area(&clipped)
    } else {
        grid_union_area(page_box, &clipped)
    };
    (covered / page_area).clamp(0.0, 1.0)
}

fn detect_encoding_issues(metrics: CharMetrics, corrupted: usize, invalid_char_ratio: f32) -> bool {
    if metrics.non_whitespace_chars == 0 || corrupted == 0 {
        return false;
    }
    if metrics.unicode_map_error_chars >= MIN_ENCODING_ERROR_CHARS
        || metrics.replacement_chars >= MIN_ENCODING_ERROR_CHARS
    {
        return true;
    }
    if metrics.pua_chars >= MIN_PUA_WARNING_CHARS
        && (metrics.pua_chars as f32 / metrics.non_whitespace_chars as f32)
            >= ENCODING_WARNING_RATIO_THRESHOLD
    {
        return true;
    }
    corrupted >= MIN_ENCODING_ERROR_CHARS && invalid_char_ratio >= ENCODING_WARNING_RATIO_THRESHOLD
}

#[derive(Clone, Copy, Default)]
struct DocumentReadabilityCounts {
    non_blank: usize,
    native: usize,
    ocr_layered: usize,
    native_valid_chars: usize,
}

impl DocumentReadabilityCounts {
    fn observe(&mut self, stats: &PageStats) {
        if stats.text_status == PageTextStatus::Blank {
            return;
        }
        self.non_blank += 1;
        match stats.text_status {
            PageTextStatus::ReadableText => {
                let visible_valid = stats.visible_non_whitespace_chars.saturating_sub(
                    stats
                        .non_whitespace_chars
                        .saturating_sub(stats.valid_chars.value()),
                );
                if visible_valid > 0 {
                    self.native += 1;
                    self.native_valid_chars += visible_valid;
                }
            }
            PageTextStatus::OcrLayered => self.ocr_layered += 1,
            _ => {}
        }
    }

    fn classify(&self) -> DocumentReadabilityKind {
        if self.non_blank == 0 {
            return DocumentReadabilityKind::Empty;
        }
        let text_pages = self.native + self.ocr_layered;
        let native_ratio = self.native as f32 / self.non_blank as f32;
        if self.native >= BORN_DIGITAL_MIN_NATIVE_PAGES
            && self.native_valid_chars >= BORN_DIGITAL_MIN_NATIVE_CHARS
            && native_ratio >= BORN_DIGITAL_MIN_TEXT_PAGE_RATIO
        {
            return DocumentReadabilityKind::BornDigital;
        }
        if text_pages > 0 {
            DocumentReadabilityKind::MixedWithScans
        } else {
            DocumentReadabilityKind::ScanDominant
        }
    }
}

/// 按页统计切片判定文档级可读性，便于单元测试与文档入口复用。
pub fn classify_stats_readability(stats: &[PageStats]) -> DocumentReadabilityKind {
    let mut counts = DocumentReadabilityCounts::default();
    for page_stats in stats {
        counts.observe(page_stats);
    }
    counts.classify()
}

/// 文档级上下文重判：依据 BornDigital 定性回写每页 needs_ocr / is_visual_only。
/// 硬不可读页（编码损坏、高置信转曲正文）在任何文档中均保持 needs_ocr。
pub fn reconcile_document_readability(doc: &mut RawDocument) -> DocumentReadabilityKind {
    reconcile_pages_with_baseline(&mut doc.pages, 0, 0, 0)
}

pub fn reconcile_pages_with_baseline(
    pages: &mut [RawPage],
    extra_non_blank: usize,
    extra_native: usize,
    extra_native_valid_chars: usize,
) -> DocumentReadabilityKind {
    let mut counts = DocumentReadabilityCounts {
        non_blank: extra_non_blank,
        native: extra_native,
        ocr_layered: 0,
        native_valid_chars: extra_native_valid_chars,
    };
    for page in pages.iter() {
        counts.observe(&page.stats);
    }
    let kind = counts.classify();
    for page in pages.iter_mut() {
        apply_page_readability(&mut page.stats, kind);
    }
    kind
}

fn apply_page_readability(stats: &mut PageStats, kind: DocumentReadabilityKind) {
    match stats.text_status {
        PageTextStatus::VisualOnly(_) => {
            stats.needs_ocr = !kind.is_born_digital();
            stats.is_visual_only = kind.is_born_digital();
        }
        status if status.is_hard_unreadable() => {
            stats.needs_ocr = true;
            stats.is_visual_only = false;
        }
        _ => {
            stats.needs_ocr = false;
            stats.is_visual_only = false;
        }
    }
}

fn exact_union_area(rects: &[BBox]) -> f32 {
    let mut xs = Vec::with_capacity(rects.len() * 2);
    for rect in rects {
        xs.push(rect.left.value());
        xs.push(rect.right.value());
    }
    xs.sort_by(f32::total_cmp);
    xs.dedup_by(|a, b| (*a - *b).abs() < 1e-4);

    let mut intervals = Vec::with_capacity(rects.len());
    let mut total_area = 0.0_f32;
    for pair in xs.windows(2) {
        let (x0, x1) = (pair[0], pair[1]);
        let width = x1 - x0;
        if width <= 1e-4 {
            continue;
        }
        intervals.clear();
        for rect in rects {
            if rect.left.value() <= x0 + 1e-4 && rect.right.value() >= x1 - 1e-4 {
                intervals.push((rect.bottom.value(), rect.top.value()));
            }
        }
        total_area += width * merged_span_length(&mut intervals);
    }
    total_area
}

fn merged_span_length(intervals: &mut [(f32, f32)]) -> f32 {
    if intervals.is_empty() {
        return 0.0;
    }
    intervals.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut length = 0.0_f32;
    let mut cur_start = intervals[0].0;
    let mut cur_end = intervals[0].1;
    for &(start, end) in &intervals[1..] {
        if start <= cur_end {
            cur_end = cur_end.max(end);
        } else {
            length += (cur_end - cur_start).max(0.0);
            cur_start = start;
            cur_end = end;
        }
    }
    length + (cur_end - cur_start).max(0.0)
}

fn grid_union_area(page_box: BBox, rects: &[BBox]) -> f32 {
    let page_w = page_box.width().value();
    let page_h = page_box.height().value();
    if page_w <= 0.0 || page_h <= 0.0 {
        return 0.0;
    }
    let mut cells = [false; GRID_RESOLUTION * GRID_RESOLUTION];
    for rect in rects {
        let x0 = cell_index(rect.left.value(), page_box.left.value(), page_w);
        let x1 = cell_index_end(rect.right.value(), page_box.left.value(), page_w);
        let y0 = cell_index(rect.bottom.value(), page_box.bottom.value(), page_h);
        let y1 = cell_index_end(rect.top.value(), page_box.bottom.value(), page_h);
        for y in y0..y1 {
            for x in x0..x1 {
                cells[y * GRID_RESOLUTION + x] = true;
            }
        }
    }
    let covered = cells.iter().filter(|&&occupied| occupied).count() as f32;
    page_box.area() * (covered / (GRID_RESOLUTION * GRID_RESOLUTION) as f32)
}

fn cell_index(coord: f32, origin: f32, span: f32) -> usize {
    let ratio = ((coord - origin) / span).clamp(0.0, 1.0);
    ((ratio * GRID_RESOLUTION as f32).floor() as usize).min(GRID_RESOLUTION)
}

fn cell_index_end(coord: f32, origin: f32, span: f32) -> usize {
    let ratio = ((coord - origin) / span).clamp(0.0, 1.0);
    ((ratio * GRID_RESOLUTION as f32).ceil() as usize).min(GRID_RESOLUTION)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::PageIndex;

    fn page_a4() -> BBox {
        BBox::new(0.0, 0.0, 600.0, 800.0)
    }

    fn make_image(bbox: BBox, page: BBox) -> ImageBox {
        ImageBox {
            bbox,
            pixel_width: 1000,
            pixel_height: 1000,
            area_ratio: (bbox.overlap_area(page) / page.area()).clamp(0.0, 1.0),
            has_transparency: false,
            paint_order: crate::model::PaintOrder::default(),
            object_slot: None,
            fingerprint: None,
            origin: crate::model::ImageOrigin::Embedded,
        }
    }

    #[test]
    fn deduplicates_overlapping_images_and_sums_scan_strips() {
        let page = page_a4();
        let half = BBox::new(0.0, 0.0, 600.0, 400.0);
        let dup = vec![make_image(half, page), make_image(half, page)];
        assert!((compute_image_coverage_ratio(page, &dup) - 0.5).abs() < 1e-4);

        let strips = vec![
            make_image(BBox::new(0.0, 0.0, 600.0, 400.0), page),
            make_image(BBox::new(0.0, 400.0, 600.0, 800.0), page),
        ];
        assert!((compute_image_coverage_ratio(page, &strips) - 1.0).abs() < 1e-4);
    }

    #[test]
    fn flags_pure_scan_and_pseudo_text_scan_for_ocr() {
        let page = page_a4();
        let full = vec![make_image(page, page)];
        let pure_scan = evaluate_page_stats(page, CharMetrics::default(), &full);
        assert!(pure_scan.needs_ocr);
        assert!(!pure_scan.has_encoding_issues);
        assert_eq!(
            pure_scan.text_status,
            PageTextStatus::VisualOnly(VisualPageKind::FullPageRaster)
        );

        let watermark_only = evaluate_page_stats(
            page,
            CharMetrics {
                total_chars: 10,
                non_whitespace_chars: 8,
                visible_non_whitespace_chars: 8,
                ..CharMetrics::default()
            },
            &full,
        );
        assert!(watermark_only.needs_ocr);
    }

    #[test]
    fn preserves_ocr_layered_scan_and_mixed_graphics_pages() {
        let page = page_a4();
        let full = vec![make_image(page, page)];
        let ocr_layered = evaluate_page_stats(
            page,
            CharMetrics {
                total_chars: 600,
                non_whitespace_chars: 500,
                invisible_non_whitespace_chars: 500,
                ..CharMetrics::default()
            },
            &full,
        );
        assert!(!ocr_layered.needs_ocr);
        assert!(!ocr_layered.has_encoding_issues);
        assert_eq!(ocr_layered.text_status, PageTextStatus::OcrLayered);

        let mixed = evaluate_page_stats(
            page,
            CharMetrics {
                total_chars: 320,
                non_whitespace_chars: 280,
                visible_non_whitespace_chars: 280,
                ..CharMetrics::default()
            },
            &[make_image(BBox::new(50.0, 100.0, 550.0, 450.0), page)],
        );
        assert!(!mixed.needs_ocr);
        assert_eq!(mixed.text_status, PageTextStatus::ReadableText);
    }

    #[test]
    fn distinguishes_minor_encoding_warning_from_unreadable_page() {
        let page = page_a4();
        let minor = evaluate_page_stats(
            page,
            CharMetrics {
                total_chars: 1000,
                non_whitespace_chars: 950,
                visible_non_whitespace_chars: 950,
                replacement_chars: 20,
                ..CharMetrics::default()
            },
            &[],
        );
        assert!(minor.has_encoding_issues);
        assert!(!minor.needs_ocr);

        let severe = evaluate_page_stats(
            page,
            CharMetrics {
                total_chars: 100,
                non_whitespace_chars: 90,
                visible_non_whitespace_chars: 90,
                unicode_map_error_chars: 50,
                ..CharMetrics::default()
            },
            &[],
        );
        assert!(severe.has_encoding_issues);
        assert!(severe.needs_ocr);
        assert_eq!(severe.text_status, PageTextStatus::EncodingCorrupted);
    }

    #[test]
    fn blank_page_without_images_does_not_require_ocr() {
        let blank = evaluate_page_stats(page_a4(), CharMetrics::default(), &[]);
        assert!(!blank.needs_ocr);
        assert!(!blank.has_encoding_issues);
        assert_eq!(blank.text_status, PageTextStatus::Blank);
    }

    #[test]
    fn classifies_partial_raster_and_vector_graphic_weak_signals() {
        let page = page_a4();
        let partial = evaluate_page_stats(
            page,
            CharMetrics::default(),
            &[make_image(BBox::new(100.0, 500.0, 500.0, 750.0), page)],
        );
        assert_eq!(
            partial.text_status,
            PageTextStatus::VisualOnly(VisualPageKind::PartialRaster)
        );
        assert!(partial.needs_ocr);

        // 200 条双峰尺寸矢量图元（一半 2.6pt 地图小圆点 + 一半 30pt 大色块）：
        // 字号高度离散，无法通过转曲正文的高度集中度验证，只能算视觉图表页。
        let mut paths = Vec::new();
        for i in 0..200 {
            let (w, h) = if i % 2 == 0 { (3.0, 2.6) } else { (33.0, 30.0) };
            let x = 30.0 + ((i * 53) % 500) as f32;
            let y = 30.0 + ((i * 97) % 660) as f32;
            paths.push(BBox::new(x, y, x + w, y + h));
        }
        let chart = evaluate_page_stats_with_vectors(page, CharMetrics::default(), &[], &paths);
        assert_eq!(
            chart.text_status,
            PageTextStatus::VisualOnly(VisualPageKind::VectorGraphic)
        );
        assert!(!chart.has_vector_outlined_text);
        assert!(chart.needs_ocr);
    }

    #[test]
    fn verifies_outlined_text_rows_before_flagging_vector_ocr() {
        let page = BBox::new(0.0, 0.0, 612.0, 792.0);
        let glyph_paths: Vec<BBox> = (0..220)
            .map(|i| {
                let col = (i % 22) as f32;
                let row = (i / 22) as f32;
                let x = 60.0 + col * 20.0;
                let y = 200.0 + row * 40.0;
                let width = 5.0 + (i % 5) as f32;
                BBox::new(x, y, x + width, y + 10.0)
            })
            .collect();
        let outlined =
            evaluate_page_stats_with_vectors(page, CharMetrics::default(), &[], &glyph_paths);
        assert_eq!(outlined.text_status, PageTextStatus::VectorOutlinedText);
        assert!(outlined.needs_ocr);
        assert!(outlined.has_vector_outlined_text);
    }

    #[test]
    fn reconciles_visual_pages_by_document_readability() {
        let readable = |chars: usize| PageStats {
            non_whitespace_chars: chars,
            visible_non_whitespace_chars: chars,
            valid_chars: ValidCharCount(chars),
            text_status: PageTextStatus::ReadableText,
            ..PageStats::default()
        };
        let visual = |kind: VisualPageKind| PageStats {
            text_status: PageTextStatus::VisualOnly(kind),
            needs_ocr: true,
            is_visual_only: true,
            ..PageStats::default()
        };
        let corrupted = PageStats {
            text_status: PageTextStatus::EncodingCorrupted,
            needs_ocr: true,
            ..PageStats::default()
        };

        // 10 页图文报告：5 页正文 + 5 页视觉页 → BornDigital，视觉页放行。
        let born_digital = classify_stats_readability(&[
            readable(600),
            readable(500),
            readable(500),
            readable(500),
            readable(500),
            visual(VisualPageKind::FullPageRaster),
            visual(VisualPageKind::PartialRaster),
            visual(VisualPageKind::VectorGraphic),
            visual(VisualPageKind::FullPageRaster),
            visual(VisualPageKind::VectorGraphic),
        ]);
        assert_eq!(born_digital, DocumentReadabilityKind::BornDigital);

        let hidden_text = PageStats {
            visible_non_whitespace_chars: 0,
            invisible_non_whitespace_chars: 500,
            ..readable(500)
        };
        let raster = visual(VisualPageKind::FullPageRaster);
        assert_ne!(
            classify_stats_readability(&[hidden_text, hidden_text, hidden_text, raster]),
            DocumentReadabilityKind::BornDigital
        );

        let ocr = PageStats {
            text_status: PageTextStatus::OcrLayered,
            ..hidden_text
        };
        let native = readable(500);
        assert_eq!(
            classify_stats_readability(&[
                native, native, native, ocr, ocr, ocr, raster, raster, raster, raster, raster,
                raster
            ]),
            DocumentReadabilityKind::MixedWithScans
        );

        // 2 页 mixed（1 正文 + 1 扫描）：正文基线不足 → 混排，扫描页保持拦截。
        let mixed =
            classify_stats_readability(&[readable(17), visual(VisualPageKind::FullPageRaster)]);
        assert_eq!(mixed, DocumentReadabilityKind::MixedWithScans);

        // 10 页扫描主导（4 页字 + 6 页扫描）：文字页占比 40% → 混排拦截。
        let scan_dominant = classify_stats_readability(&[
            readable(500),
            readable(500),
            readable(500),
            readable(500),
            visual(VisualPageKind::FullPageRaster),
            visual(VisualPageKind::FullPageRaster),
            visual(VisualPageKind::FullPageRaster),
            visual(VisualPageKind::FullPageRaster),
            visual(VisualPageKind::FullPageRaster),
            visual(VisualPageKind::FullPageRaster),
        ]);
        assert_eq!(scan_dominant, DocumentReadabilityKind::MixedWithScans);

        assert_eq!(
            classify_stats_readability(&[visual(VisualPageKind::FullPageRaster)]),
            DocumentReadabilityKind::ScanDominant
        );
        let blank = PageStats {
            text_status: PageTextStatus::Blank,
            ..PageStats::default()
        };
        assert_eq!(
            classify_stats_readability(&[blank]),
            DocumentReadabilityKind::Empty
        );

        let mut doc = crate::model::RawDocument {
            page_count: 5,
            pages: vec![
                make_page(0, readable(600)),
                make_page(1, visual(VisualPageKind::FullPageRaster)),
                make_page(2, readable(700)),
                make_page(3, corrupted),
                make_page(4, readable(650)),
            ],
            has_encoding_issues: true,
        };
        assert_eq!(
            reconcile_document_readability(&mut doc),
            DocumentReadabilityKind::BornDigital
        );
        assert!(!doc.pages[1].stats.needs_ocr);
        assert!(doc.pages[1].stats.is_visual_only);
        assert!(doc.pages[3].stats.needs_ocr);
        assert!(!doc.pages[3].stats.is_visual_only);

        let mut scan_doc = crate::model::RawDocument {
            page_count: 2,
            pages: vec![
                make_page(0, readable(17)),
                make_page(1, visual(VisualPageKind::FullPageRaster)),
            ],
            has_encoding_issues: false,
        };
        assert_eq!(
            reconcile_document_readability(&mut scan_doc),
            DocumentReadabilityKind::MixedWithScans
        );
        assert!(scan_doc.pages[1].stats.needs_ocr);
        assert!(!scan_doc.pages[1].stats.is_visual_only);
    }

    fn make_page(index: u32, stats: PageStats) -> crate::model::RawPage {
        crate::model::RawPage {
            index: PageIndex::from_zero_based(index),
            media_box: page_a4(),
            crop_box: None,
            rotation: crate::model::RotationDeg::ZERO,
            texts: Vec::new(),
            lines: Vec::new(),
            rects: Vec::new(),
            line_arts: Vec::new(),
            images: Vec::new(),
            raster_candidates: Vec::new(),
            links: Vec::new(),
            stats,
        }
    }
}
