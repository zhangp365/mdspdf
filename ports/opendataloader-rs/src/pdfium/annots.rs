use super::{
    ffi,
    geom::PageGeometry,
    handles::{Annotation, FormFillEnv, Page},
};
use crate::{
    model::{BBox, FontFlags, FontSize, PaintOrder, Rgba, RotationDeg, TextRenderMode, TextSpan},
    scan::CharMetrics,
};
use std::ffi::{CStr, c_int, c_ulong, c_void};

const KEY_CONTENTS: &CStr = c"Contents";

#[derive(Debug, Default)]
pub(super) struct PageAnnotations {
    pub entries: Vec<AnnotTextEntry>,
    pub has_visible_non_link_annots: bool,
    pub should_flatten_for_ap: bool,
}

#[derive(Clone, Debug)]
pub(super) struct AnnotTextEntry {
    pub text: String,
    pub bbox: BBox,
    pub is_widget: bool,
}

pub(super) fn inspect_page_annotations(
    page: &Page<'_>,
    form_env: Option<&FormFillEnv<'_>>,
    geometry: &PageGeometry,
) -> PageAnnotations {
    let page_handle = page.handle.as_ptr();
    // SAFETY: page 在会话锁内有效。
    let count = unsafe { ffi::FPDFPage_GetAnnotCount(page_handle) };
    if count <= 0 {
        return PageAnnotations::default();
    }
    let mut result = PageAnnotations::default();
    let mut utf16_buf = Vec::new();
    for index in 0..count {
        let Some(annot) = Annotation::get(page, index) else {
            continue;
        };
        let annot_handle = annot.handle.as_ptr();
        // SAFETY: annot 有效。
        let flags = unsafe { ffi::FPDFAnnot_GetFlags(annot_handle) };
        if (flags & (ffi::FPDF_ANNOT_FLAG_HIDDEN | ffi::FPDF_ANNOT_FLAG_NOVIEW)) != 0 {
            continue;
        }
        // SAFETY: annot 有效。
        let subtype = unsafe { ffi::FPDFAnnot_GetSubtype(annot_handle) };
        if subtype == ffi::FPDF_ANNOT_LINK || subtype == ffi::FPDF_ANNOT_POPUP {
            continue;
        }
        let mut raw_rect = ffi::FsRectF::default();
        // SAFETY: annot 有效，raw_rect 指针合法。
        if unsafe { ffi::FPDFAnnot_GetRect(annot_handle, &mut raw_rect) } == 0 {
            continue;
        }
        let bbox = geometry.map_bbox(BBox::new(
            raw_rect.left,
            raw_rect.bottom,
            raw_rect.right,
            raw_rect.top,
        ));
        if bbox.is_empty() {
            continue;
        }
        if (flags & ffi::FPDF_ANNOT_FLAG_INVISIBLE) == 0 {
            result.has_visible_non_link_annots = true;
        }
        if matches!(subtype, ffi::FPDF_ANNOT_STAMP | ffi::FPDF_ANNOT_FREETEXT) {
            result.should_flatten_for_ap = true;
        }
        if subtype == ffi::FPDF_ANNOT_WIDGET {
            if let Some(env) = form_env
                && let Some(value) =
                    read_widget_value(env.handle.as_ptr(), annot_handle, &mut utf16_buf)
            {
                result.entries.push(AnnotTextEntry {
                    text: value,
                    bbox,
                    is_widget: true,
                });
            }
            continue;
        }
        if is_text_bearing_annot(subtype)
            && let Some(contents) = read_annot_string(annot_handle, KEY_CONTENTS, &mut utf16_buf)
        {
            result.entries.push(AnnotTextEntry {
                text: contents,
                bbox,
                is_widget: false,
            });
        }
    }
    result
}

pub(super) fn append_annotation_spans(
    entries: &[AnnotTextEntry],
    texts: &mut Vec<TextSpan>,
    counts: &mut CharMetrics,
) {
    if entries.is_empty() {
        return;
    }
    let next_order = texts
        .iter()
        .map(|s| s.paint_order.value())
        .max()
        .unwrap_or(0)
        .saturating_add(1);
    let mut order = next_order;
    for entry in entries {
        for (line_idx, raw_line) in entry.text.lines().enumerate() {
            let line = raw_line.trim();
            if line.is_empty() {
                continue;
            }
            if is_already_covered_by_texts(line, entry.bbox, texts) {
                continue;
            }
            let total_lines = entry
                .text
                .lines()
                .filter(|l| !l.trim().is_empty())
                .count()
                .max(1);
            let line_bbox = slice_line_bbox(entry.bbox, line_idx, total_lines);
            let font_size = estimate_annot_font_size(line_bbox, line, entry.is_widget);
            let span = build_annot_span(line, line_bbox, font_size, PaintOrder::new(order));
            order = order.saturating_add(1);
            record_annot_char_counts(counts, line);
            texts.push(span);
        }
    }
}

fn is_text_bearing_annot(subtype: c_int) -> bool {
    matches!(
        subtype,
        ffi::FPDF_ANNOT_TEXT
            | ffi::FPDF_ANNOT_FREETEXT
            | ffi::FPDF_ANNOT_LINE
            | ffi::FPDF_ANNOT_SQUARE
            | ffi::FPDF_ANNOT_CIRCLE
            | ffi::FPDF_ANNOT_POLYGON
            | ffi::FPDF_ANNOT_POLYLINE
            | ffi::FPDF_ANNOT_STAMP
    )
}

fn read_widget_value(
    form_handle: *mut c_void,
    annot_handle: *mut c_void,
    buf: &mut Vec<u16>,
) -> Option<String> {
    // SAFETY: form_handle 与 annot_handle 均处于有效生命周期内。
    let field_type = unsafe { ffi::FPDFAnnot_GetFormFieldType(form_handle, annot_handle) };
    match field_type {
        ffi::FPDF_FORMFIELD_TEXTFIELD
        | ffi::FPDF_FORMFIELD_COMBOBOX
        | ffi::FPDF_FORMFIELD_LISTBOX => {
            // SAFETY: 首次查询所需字节长度（含结尾 UTF-16 NUL）。
            let bytes = unsafe {
                ffi::FPDFAnnot_GetFormFieldValue(form_handle, annot_handle, std::ptr::null_mut(), 0)
            } as usize;
            read_utf16_bytes(bytes, buf, |ptr, len| unsafe {
                ffi::FPDFAnnot_GetFormFieldValue(form_handle, annot_handle, ptr, len)
            })
        }
        ffi::FPDF_FORMFIELD_CHECKBOX | ffi::FPDF_FORMFIELD_RADIOBUTTON => {
            // SAFETY: form_handle 与 annot_handle 均处于有效生命周期内。
            let checked = unsafe { ffi::FPDFAnnot_IsChecked(form_handle, annot_handle) };
            (checked == 1).then(|| "☑".to_string())
        }
        _ => None,
    }
}

fn read_annot_string(annot_handle: *mut c_void, key: &CStr, buf: &mut Vec<u16>) -> Option<String> {
    // SAFETY: annot_handle 有效，key 为 NUL 结尾 C 字符串。
    let bytes = unsafe {
        ffi::FPDFAnnot_GetStringValue(annot_handle, key.as_ptr(), std::ptr::null_mut(), 0)
    } as usize;
    read_utf16_bytes(bytes, buf, |ptr, len| unsafe {
        ffi::FPDFAnnot_GetStringValue(annot_handle, key.as_ptr(), ptr, len)
    })
}

fn read_utf16_bytes(
    bytes: usize,
    buf: &mut Vec<u16>,
    fill: impl FnOnce(*mut u16, c_ulong) -> c_ulong,
) -> Option<String> {
    if bytes <= 2 {
        return None;
    }
    let units = bytes.div_ceil(2);
    buf.resize(units, 0);
    let written = fill(buf.as_mut_ptr(), (units * 2) as c_ulong) as usize;
    if written <= 2 {
        return None;
    }
    let slice_len = (written / 2).min(buf.len()).saturating_sub(1);
    let decoded = String::from_utf16_lossy(&buf[..slice_len]);
    let trimmed = decoded.trim_matches('\0').trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

fn is_already_covered_by_texts(line: &str, bbox: BBox, texts: &[TextSpan]) -> bool {
    let norm = normalize_for_dedup(line);
    if norm.is_empty() {
        return true;
    }
    let expanded = BBox::new(
        bbox.left.0 - 4.0,
        bbox.bottom.0 - 4.0,
        bbox.right.0 + 4.0,
        bbox.top.0 + 4.0,
    );
    let mut nearby = String::new();
    for span in texts {
        if !span.bbox.overlaps(expanded) {
            continue;
        }
        let span_norm = normalize_for_dedup(&span.text);
        if span_norm.contains(&norm) {
            return true;
        }
        nearby.push_str(&span_norm);
    }
    nearby.contains(&norm)
}

fn normalize_for_dedup(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect()
}

fn slice_line_bbox(bbox: BBox, line_idx: usize, total_lines: usize) -> BBox {
    if total_lines <= 1 {
        return bbox;
    }
    let line_h = bbox.height().0 / (total_lines as f32);
    let top = bbox.top.0 - (line_idx as f32) * line_h;
    let bottom = (top - line_h).max(bbox.bottom.0);
    BBox::new(bbox.left.0, bottom, bbox.right.0, top)
}

fn estimate_annot_font_size(bbox: BBox, text: &str, is_widget: bool) -> f32 {
    let h = bbox.height().0;
    if is_widget {
        return (h * 0.72).clamp(7.0, 14.0);
    }
    let char_count = text.chars().count().max(1) as f32;
    let width_est = (bbox.width().0 / (char_count * 0.55)).clamp(6.0, 18.0);
    h.min(width_est * 1.4).clamp(7.0, 14.0)
}

fn build_annot_span(text: &str, bbox: BBox, font_size: f32, paint_order: PaintOrder) -> TextSpan {
    let char_count = text.chars().count();
    let estimated_width = (char_count as f32) * font_size * 0.56;
    let actual_width = if bbox.width().0 > 0.0 && estimated_width > 0.0 {
        estimated_width.min(bbox.width().0)
    } else {
        bbox.width().0
    };
    let span_bbox = BBox::new(
        bbox.left.0,
        bbox.bottom.0,
        bbox.left.0 + actual_width,
        bbox.top.0,
    );
    let mut glyph_boxes = Vec::with_capacity(char_count);
    let mut symbol_ends = Vec::with_capacity(char_count + 1);
    let step = if char_count > 0 {
        actual_width / (char_count as f32)
    } else {
        0.0
    };
    symbol_ends.push(span_bbox.left.0);
    for i in 0..char_count {
        let x0 = span_bbox.left.0 + (i as f32) * step;
        let x1 = span_bbox.left.0 + ((i + 1) as f32) * step;
        glyph_boxes.push(BBox::new(x0, span_bbox.bottom.0, x1, span_bbox.top.0));
        symbol_ends.push(x1);
    }
    TextSpan {
        text: text.to_string(),
        bbox: span_bbox,
        loose_bbox: span_bbox,
        origin: (span_bbox.left, span_bbox.bottom),
        font_name: "Annotation".to_string(),
        raw_font_size: FontSize::new(font_size),
        font_size: FontSize::new(font_size),
        font_weight: None,
        font_flags: FontFlags::default(),
        is_bold: false,
        is_italic: false,
        rotation: RotationDeg::normalized(0.0),
        fill_color: Rgba::BLACK,
        stroke_color: None,
        render_mode: TextRenderMode::Fill,
        paint_order,
        has_unicode_map_error: false,
        is_generated: false,
        char_count,
        symbol_ends,
        glyph_boxes,
        followed_by_space: false,
        ends_with_pdf_hyphen: false,
    }
}

fn record_annot_char_counts(counts: &mut CharMetrics, text: &str) {
    for ch in text.chars() {
        counts.total_chars += 1;
        if !ch.is_whitespace() {
            counts.non_whitespace_chars += 1;
            counts.visible_non_whitespace_chars += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dedup_skips_text_already_in_page_spans() {
        let existing = vec![build_annot_span(
            "Jeremy Fisher",
            BBox::new(10.0, 10.0, 100.0, 22.0),
            10.0,
            PaintOrder::new(1),
        )];
        assert!(is_already_covered_by_texts(
            "Jeremy Fisher",
            BBox::new(10.0, 10.0, 100.0, 22.0),
            &existing
        ));
        assert!(!is_already_covered_by_texts(
            "John Matthews",
            BBox::new(10.0, 10.0, 100.0, 22.0),
            &existing
        ));
    }

    #[test]
    fn append_annotation_spans_updates_char_metrics() {
        let entries = vec![AnnotTextEntry {
            text: "SUBMITTALS".to_string(),
            bbox: BBox::new(20.0, 30.0, 120.0, 44.0),
            is_widget: false,
        }];
        let mut texts = Vec::new();
        let mut counts = CharMetrics::default();
        append_annotation_spans(&entries, &mut texts, &mut counts);
        assert_eq!(texts.len(), 1);
        assert_eq!(texts[0].text, "SUBMITTALS");
        assert_eq!(counts.visible_non_whitespace_chars, 10);
    }

    #[test]
    fn build_annot_span_clamps_width_for_short_widget_in_wide_box() {
        let wide_box = BBox::new(112.9, 221.0, 557.3, 237.0);
        let span = build_annot_span("55 Maplewood", wide_box, 11.5, PaintOrder::new(1));
        assert!(span.bbox.right.0 < 220.0, "got right={}", span.bbox.right.0);
        assert_eq!(span.glyph_boxes.len(), 12);
        assert!(span.glyph_boxes.last().unwrap().right.0 <= span.bbox.right.0 + 0.01);
    }
}
