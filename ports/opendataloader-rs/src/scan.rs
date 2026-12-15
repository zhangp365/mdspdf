use crate::model::{BBox, ImageBox, PageStats};

const MAX_EXACT_RECTS: usize = 256;
const GRID_RESOLUTION: usize = 64;
const MIN_SIGNIFICANT_IMAGE_PT: f32 = 4.0;
const SCAN_IMAGE_ONLY_MIN_COVERAGE: f32 = 0.05;
const DOMINANT_IMAGE_UNION_THRESHOLD: f32 = 0.70;
const DOMINANT_IMAGE_SINGLE_THRESHOLD: f32 = 0.65;
const PSEUDO_TEXT_MAX_VALID_CHARS: usize = 20;
const SEVERE_ENCODING_RATIO_THRESHOLD: f32 = 0.35;
const ENCODING_WARNING_RATIO_THRESHOLD: f32 = 0.05;
const MIN_ENCODING_ERROR_CHARS: usize = 3;
const MIN_PUA_WARNING_CHARS: usize = 8;

const MIN_VECTOR_GLYPH_COUNT: usize = 150;
const MIN_VECTOR_GLYPH_SIDE_PT: f32 = 1.5;
const MAX_VECTOR_GLYPH_SIDE_PT: f32 = 220.0;
const MAX_SINGLE_VECTOR_GLYPH_PAGE_RATIO: f32 = 0.04;
const MIN_VECTOR_GLYPH_SPREAD_RATIO: f32 = 0.10;
const MIN_OCR_LAYER_INVISIBLE_CHARS: usize = 20;
const MAX_OCR_LAYER_VISIBLE_CHARS: usize = 10;
const MIN_WATERMARKED_OCR_INVISIBLE_CHARS: usize = 80;
const MIN_WATERMARKED_OCR_RATIO: usize = 4;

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
    let (vector_glyph_candidates, vector_glyph_spread_ratio) =
        compute_vector_glyph_metrics(page_box, line_arts);
    let has_vector_outlined_text = valid_chars < PSEUDO_TEXT_MAX_VALID_CHARS
        && vector_glyph_candidates >= MIN_VECTOR_GLYPH_COUNT
        && vector_glyph_spread_ratio >= MIN_VECTOR_GLYPH_SPREAD_RATIO;
    let has_ocr_text_layer = dominant_image
        && is_ocr_layered_text(
            metrics.visible_non_whitespace_chars,
            metrics.invisible_non_whitespace_chars,
            dominant_image,
        );

    let has_encoding_issues = detect_encoding_issues(metrics, corrupted, invalid_char_ratio);
    let body_corrupted = corrupted.saturating_sub(metrics.decorative_unmapped_chars);
    let body_chars = metrics
        .non_whitespace_chars
        .saturating_sub(metrics.decorative_unmapped_chars);
    let body_invalid_ratio = body_corrupted as f32 / body_chars.max(1) as f32;
    let needs_ocr = has_vector_outlined_text
        || detect_needs_ocr(
            body_chars,
            valid_chars,
            body_corrupted,
            body_invalid_ratio,
            image_coverage_ratio,
            max_image_coverage_ratio,
        );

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
    }
}

fn compute_vector_glyph_metrics(page_box: BBox, line_arts: &[BBox]) -> (usize, f32) {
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

fn detect_needs_ocr(
    non_whitespace_chars: usize,
    valid_chars: usize,
    corrupted: usize,
    invalid_char_ratio: f32,
    image_coverage_ratio: f32,
    max_image_coverage_ratio: f32,
) -> bool {
    if valid_chars == 0 && image_coverage_ratio >= SCAN_IMAGE_ONLY_MIN_COVERAGE {
        return true;
    }
    let dominant_image = image_coverage_ratio >= DOMINANT_IMAGE_UNION_THRESHOLD
        || max_image_coverage_ratio >= DOMINANT_IMAGE_SINGLE_THRESHOLD;
    if dominant_image && valid_chars < PSEUDO_TEXT_MAX_VALID_CHARS {
        return true;
    }
    if non_whitespace_chars >= 10 && invalid_char_ratio >= SEVERE_ENCODING_RATIO_THRESHOLD {
        return true;
    }
    valid_chars < 15 && corrupted >= 10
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
    }

    #[test]
    fn blank_page_without_images_does_not_require_ocr() {
        let blank = evaluate_page_stats(page_a4(), CharMetrics::default(), &[]);
        assert!(!blank.needs_ocr);
        assert!(!blank.has_encoding_issues);
    }
}
