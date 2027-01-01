use super::{
    ffi,
    geom::PageGeometry,
    handles::{Bitmap, Document, Page, TextPage},
};
use crate::{
    model::{
        BBox, FontFlags, FontSize, PaintOrder, Pt, Rgba, RotationDeg, TextRenderMode, TextSpan,
    },
    scan::CharMetrics,
};
use std::{
    collections::{HashMap, HashSet},
    ffi::{c_char, c_int, c_uint, c_ulong, c_void},
};

#[derive(Clone)]
struct CachedObjStyle {
    object: *mut c_void,
    font_name: String,
    raw_font_size: FontSize,
    font_size: FontSize,
    font_flags: FontFlags,
    font_weight: Option<i32>,
    is_bold: bool,
    is_italic: bool,
    rotation: RotationDeg,
    fill_color: Rgba,
    stroke_color: Option<Rgba>,
    render_mode: TextRenderMode,
    paint_order: PaintOrder,
}

struct CharSample {
    ch: char,
    bbox: BBox,
    loose_bbox: BBox,
    origin: (Pt, Pt),
    is_generated: bool,
    is_hyphen: bool,
    has_unicode_map_error: bool,
}

struct OpenSpan {
    span: TextSpan,
    last_origin: (Pt, Pt),
    last_bbox: BBox,
    last_loose_bbox: BBox,
    max_intra_loose_gap: f32,
    pending_spaces: usize,
    last_object: TextObjectId,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct TextObjectId(usize);

struct SpanCollector {
    spans: Vec<TextSpan>,
    current: Option<OpenSpan>,
    counts: CharMetrics,
}

impl SpanCollector {
    fn new() -> Self {
        Self {
            spans: Vec::new(),
            current: None,
            counts: CharMetrics::default(),
        }
    }

    fn flush(&mut self) {
        if let Some(mut open) = self.current.take()
            && !open.span.text.is_empty()
        {
            open.span.followed_by_space = open.pending_spaces > 0;
            self.spans.push(open.span);
        }
    }

    fn push_char(&mut self, sample: CharSample, style: &CachedObjStyle) {
        if sample.is_generated && (sample.ch == '\r' || sample.ch == '\n') {
            self.flush();
            return;
        }
        if self.is_duplicate_overprint(&sample, style) {
            return;
        }
        record_char_counts(&mut self.counts, &sample, style);
        if sample.ch == '\r' || sample.ch == '\n' || sample.ch == '\t' {
            self.flush();
            return;
        }
        if sample.is_generated && is_space_like(sample.ch) {
            self.flush();
            return;
        }
        if is_space_like(sample.ch) {
            if let Some(open) = self.current.as_mut() {
                open.pending_spaces += 1;
            }
            return;
        }
        self.append_visible_char(sample, style);
    }

    fn is_duplicate_overprint(&self, sample: &CharSample, style: &CachedObjStyle) -> bool {
        let Some(open) = self.current.as_ref() else {
            return false;
        };
        if open.pending_spaces > 0
            || open.span.font_name != style.font_name
            || (open.span.font_size.0 - style.font_size.0).abs() > 0.1
            || !open.span.text.ends_with(sample.ch)
        {
            return false;
        }
        let em = open.span.font_size.0.max(4.0);
        let dx = (sample.origin.0.0 - open.last_origin.0.0).abs();
        let dy = (sample.origin.1.0 - open.last_origin.1.0).abs();
        // One PDF glyph may decode to multiple identical Unicode characters
        // sharing even their exact boxes (`ff`). A second paint operation,
        // rather than proximity alone, is evidence of an overprint.
        if open.last_object != TextObjectId(style.object as usize)
            && dx <= 0.05
            && dy <= 0.05
            && sample.bbox.is_close_to(open.last_bbox, 0.05)
        {
            return true;
        }
        // CambriaMath / Word SMP surrogate export often emits a zero-width phantom duplicate
        // or overlapping overprint right on top of the previous identical math glyph.
        if is_smp_math_alnum(sample.ch)
            && dy <= em * 0.18
            && ((dx <= em * 0.15 && sample.bbox.intersection_percent(open.last_bbox) > 0.5)
                || (sample.bbox.width().0 <= 0.05
                    && (sample.bbox.left.0 - open.last_bbox.right.0).abs() <= em * 0.15))
        {
            return true;
        }
        sample.bbox.width().0 <= 0.05
            && (sample.bbox.left.0 - open.last_bbox.right.0).abs() <= em * 0.15
            && dy <= em * 0.18
    }

    fn append_visible_char(&mut self, sample: CharSample, style: &CachedObjStyle) {
        let can_merge = self
            .current
            .as_ref()
            .is_some_and(|open| can_append_to_span(open, &sample, style));
        if !can_merge {
            self.flush();
            self.current = Some(start_span(sample, style));
            return;
        }
        let open = self.current.as_mut().unwrap();
        let is_horizontal_ltr = open.span.rotation.0.to_radians().cos() >= 0.7;
        if open.pending_spaces == 1 {
            open.span.text.push(' ');
            if is_horizontal_ltr && !open.span.symbol_ends.is_empty() {
                open.span.symbol_ends.push(sample.bbox.left.0);
            }
            open.span
                .glyph_boxes
                .push(gap_bbox_between(open.last_bbox, sample.bbox));
        }
        open.span.text.push(sample.ch);
        if is_horizontal_ltr && !open.span.symbol_ends.is_empty() {
            open.span.symbol_ends.push(sample.bbox.right.0);
        }
        open.span.glyph_boxes.push(sample.bbox);
        open.span.bbox = open.span.bbox.union(sample.bbox);
        open.span.loose_bbox = open.span.loose_bbox.union(sample.loose_bbox);
        open.span.char_count += 1;
        if open.pending_spaces == 0 {
            let angle = open.span.rotation.0.to_radians();
            let (sin_a, cos_a) = angle.sin_cos();
            let intra_loose =
                directional_gap(open.last_loose_bbox, sample.loose_bbox, cos_a, sin_a);
            if intra_loose > open.max_intra_loose_gap {
                open.max_intra_loose_gap = intra_loose;
            }
        }
        open.span.ends_with_pdf_hyphen = sample.is_hyphen;
        open.last_origin = sample.origin;
        open.last_bbox = sample.bbox;
        open.last_loose_bbox = sample.loose_bbox;
        open.last_object = TextObjectId(style.object as usize);
        open.pending_spaces = 0;
    }

    fn finish(mut self) -> (Vec<TextSpan>, CharMetrics) {
        self.flush();
        recover_caesar_shifted_spans(&mut self.spans, &mut self.counts);
        recover_latin_unmapped_chars(&mut self.spans, &mut self.counts);
        normalize_fullwidth_ascii_spans(&mut self.spans);
        reconcile_readable_unmapped_prose(&mut self.spans, &mut self.counts);
        self.counts.decorative_unmapped_chars = self
            .spans
            .iter()
            .filter(|s| s.is_unmapped_leader())
            .map(|s| s.char_count)
            .sum();
        (self.spans, self.counts)
    }
}

pub(super) fn extract_text_page(
    document: &Document<'_>,
    page: &Page<'_>,
    text_page: &TextPage<'_>,
    geometry: &PageGeometry,
    text_paint_orders: &HashMap<usize, PaintOrder>,
) -> (Vec<TextSpan>, CharMetrics) {
    let handle = text_page.handle.as_ptr();
    // SAFETY: text_page 在会话锁内有效。
    let count = unsafe { ffi::FPDFText_CountChars(handle) };
    if count <= 0 && text_paint_orders.is_empty() {
        return (Vec::new(), CharMetrics::default());
    }
    let mut collector = SpanCollector::new();
    let mut seen_objects: HashSet<usize> = HashSet::new();
    let mut font_buf = vec![0_u8; 128];
    let mut cached: Option<CachedObjStyle> = None;
    let mut fallback_style = None;
    let mut index = 0;
    while index < count {
        // SAFETY: handle 在会话锁内有效，index 处于 0..count。
        let raw_code = unsafe { ffi::FPDFText_GetUnicode(handle, index) };
        // SAFETY: handle 在会话锁内有效，index 处于 0..count。
        let is_generated = unsafe { ffi::FPDFText_IsGenerated(handle, index) } == 1;
        if is_generated && matches!(raw_code, 0x000A | 0x000D | 0x0009 | 0x0020 | 0x00A0) {
            if matches!(raw_code, 0x0020 | 0x00A0)
                && let Some(open) = collector.current.as_mut()
                && open
                    .span
                    .text
                    .chars()
                    .last()
                    .is_some_and(|ch| !is_cjk_script_char(ch))
            {
                open.pending_spaces += 1;
            }
            collector.flush();
            index += 1;
            continue;
        }
        if !is_generated && matches!(raw_code, 0x000A | 0x000D | 0x0009) {
            collector.counts.total_chars += 1;
            collector.flush();
            index += 1;
            continue;
        }
        if !is_generated && matches!(raw_code, 0x0020 | 0x00A0 | 0x200B | 0xFEFF) {
            collector.counts.total_chars += 1;
            if let Some(open) = collector.current.as_mut() {
                open.pending_spaces += 1;
            }
            index += 1;
            continue;
        }
        let (mut sample, consumed) =
            read_char_sample(handle, index, count, raw_code, is_generated, geometry);
        // SAFETY: index 在 0..count 范围内。
        let text_obj = unsafe { ffi::FPDFText_GetTextObject(handle, index) };
        if !text_obj.is_null() {
            seen_objects.insert(text_obj as usize);
        }
        let style = resolve_style(
            handle,
            index,
            text_obj,
            geometry,
            text_paint_orders,
            &mut cached,
            &mut fallback_style,
            &mut font_buf,
        );
        let font = normalized_font_tail(&style.font_name);
        if let Some(symbol) = map_tex_extension_symbol(&font, sample.ch) {
            sample.ch = symbol;
            sample.has_unicode_map_error = false;
        }
        if font.contains("tex_cm_roman")
            && (sample.ch == '\u{FFFD}' || matches!(raw_code, 0x0012..=0x0017))
        {
            index += consumed;
            continue;
        }
        // Founder Apabi (E-BZ/E-HZ/etc.) decorative horizontal border glyph.
        if font.starts_with("e-") && sample.ch == '\u{100A8B}' {
            index += consumed;
            continue;
        }
        if is_pua(sample.ch)
            || sample.ch == '\u{FFFD}'
            || (is_adobe_symbol_font(&font) && (0x00A1..=0x00FE).contains(&(sample.ch as u32)))
        {
            let recovered =
                map_legacy_symbol_with_error(&font, sample.ch, sample.has_unicode_map_error)
                    .or_else(|| {
                        is_dingbat_font(&font)
                            .then(|| recover_dingbat_checkbox(document, page, text_obj))
                            .flatten()
                    });
            if let Some(ch) = recovered {
                sample.ch = ch;
                sample.has_unicode_map_error = false;
            }
        }
        collector.push_char(sample, style);
        index += consumed;
    }
    let (mut spans, mut counts) = collector.finish();
    if seen_objects.len() < text_paint_orders.len() {
        recover_unseen_actual_text_spans(
            page,
            geometry,
            text_paint_orders,
            &seen_objects,
            &mut spans,
            &mut counts,
        );
    }
    (spans, counts)
}

struct ActualTextGroup {
    text: String,
    bbox: BBox,
    style: CachedObjStyle,
}

fn recover_unseen_actual_text_spans(
    page: &Page<'_>,
    geometry: &PageGeometry,
    text_paint_orders: &HashMap<usize, PaintOrder>,
    seen_objects: &HashSet<usize>,
    spans: &mut Vec<TextSpan>,
    counts: &mut CharMetrics,
) {
    let page_handle = page.handle.as_ptr();
    // SAFETY: page_handle 在会话锁内有效。
    let obj_count = unsafe { ffi::FPDFPage_CountObjects(page_handle) };
    if obj_count <= 0 {
        return;
    }
    let mut groups: Vec<ActualTextGroup> = Vec::new();
    let mut mark_to_group: HashMap<usize, usize> = HashMap::new();
    let mut seen_actual_text_marks: HashSet<usize> = HashSet::new();
    let mut blob_buf: Vec<u8> = Vec::new();
    let mut font_buf: Vec<u8> = Vec::new();

    for idx in 0..obj_count {
        // SAFETY: idx 处于 0..obj_count。
        let obj = unsafe { ffi::FPDFPage_GetObject(page_handle, idx) };
        if obj.is_null()
            || !seen_objects.contains(&(obj as usize))
            || unsafe { ffi::FPDFPageObj_GetType(obj) } != ffi::FPDF_PAGEOBJ_TEXT
        {
            continue;
        }
        if let Some((mark_ptr, _)) = extract_actual_text_mark(obj, &mut blob_buf) {
            seen_actual_text_marks.insert(mark_ptr);
        }
    }

    for idx in 0..obj_count {
        // SAFETY: idx 处于 0..obj_count。
        let obj = unsafe { ffi::FPDFPage_GetObject(page_handle, idx) };
        if obj.is_null()
            || seen_objects.contains(&(obj as usize))
            || unsafe { ffi::FPDFPageObj_GetType(obj) } != ffi::FPDF_PAGEOBJ_TEXT
        {
            continue;
        }
        let Some((mark_ptr, actual_text)) = extract_actual_text_mark(obj, &mut blob_buf) else {
            continue;
        };
        if seen_actual_text_marks.contains(&mark_ptr) {
            continue;
        }
        let Some(bbox) = read_page_obj_bbox(obj, geometry) else {
            continue;
        };
        if let Some(&group_idx) = mark_to_group.get(&mark_ptr) {
            groups[group_idx].bbox = groups[group_idx].bbox.union(bbox);
        } else {
            let fallback_order = PaintOrder(idx as u32);
            let style = build_style_from_text_obj(
                obj,
                geometry,
                text_paint_orders,
                fallback_order,
                &mut font_buf,
            );
            let group_idx = groups.len();
            mark_to_group.insert(mark_ptr, group_idx);
            groups.push(ActualTextGroup {
                text: actual_text,
                bbox,
                style,
            });
        }
    }

    for group in groups {
        let cleaned: String = group
            .text
            .chars()
            .filter(|&c| c != '\r' && c != '\n' && c != '\u{0000}')
            .collect();
        if cleaned.is_empty() {
            continue;
        }
        let char_count = cleaned.chars().count();
        let is_invisible = matches!(group.style.render_mode, TextRenderMode::Invisible)
            || (matches!(
                group.style.render_mode,
                TextRenderMode::Fill | TextRenderMode::FillClip
            ) && group.style.fill_color.is_transparent());
        for ch in cleaned.chars() {
            counts.total_chars += 1;
            if !is_space_like(ch) {
                counts.non_whitespace_chars += 1;
                if is_invisible {
                    counts.invisible_non_whitespace_chars += 1;
                } else {
                    counts.visible_non_whitespace_chars += 1;
                }
            }
        }
        let is_horizontal_ltr = group.style.rotation.0.to_radians().cos() >= 0.7;
        let (symbol_ends, glyph_boxes) =
            synthesize_actual_text_char_geometry(group.bbox, char_count, is_horizontal_ltr);
        spans.push(TextSpan {
            text: cleaned,
            bbox: group.bbox,
            loose_bbox: group.bbox,
            origin: (group.bbox.left, group.bbox.bottom),
            font_name: group.style.font_name,
            raw_font_size: group.style.raw_font_size,
            font_size: group.style.font_size,
            font_weight: group.style.font_weight,
            font_flags: group.style.font_flags,
            is_bold: group.style.is_bold,
            is_italic: group.style.is_italic,
            rotation: group.style.rotation,
            fill_color: group.style.fill_color,
            stroke_color: group.style.stroke_color,
            render_mode: group.style.render_mode,
            paint_order: group.style.paint_order,
            has_unicode_map_error: false,
            is_generated: false,
            char_count,
            symbol_ends,
            glyph_boxes,
            followed_by_space: false,
            ends_with_pdf_hyphen: false,
        });
    }
}

fn extract_actual_text_mark(obj: *mut c_void, blob_buf: &mut Vec<u8>) -> Option<(usize, String)> {
    const ACTUAL_TEXT_KEY: &[u8] = b"ActualText\0";
    // SAFETY: obj 为有效的 FPDF_PAGEOBJECT。
    let mark_count = unsafe { ffi::FPDFPageObj_CountMarks(obj) };
    if mark_count <= 0 {
        return None;
    }
    for m_idx in 0..mark_count {
        // SAFETY: m_idx 处于 0..mark_count。
        let mark = unsafe { ffi::FPDFPageObj_GetMark(obj, m_idx as c_ulong) };
        if mark.is_null() {
            continue;
        }
        let mut needed: c_ulong = 0;
        // SAFETY: 先查询所需字节长度。
        let ok = unsafe {
            ffi::FPDFPageObjMark_GetParamBlobValue(
                mark,
                ACTUAL_TEXT_KEY.as_ptr().cast::<c_char>(),
                std::ptr::null_mut(),
                0,
                &mut needed,
            )
        };
        if ok == 0 || needed == 0 {
            continue;
        }
        let len = needed as usize;
        if blob_buf.len() < len {
            blob_buf.resize(len, 0);
        }
        let mut written: c_ulong = 0;
        // SAFETY: blob_buf 容量不少于 len。
        let ok = unsafe {
            ffi::FPDFPageObjMark_GetParamBlobValue(
                mark,
                ACTUAL_TEXT_KEY.as_ptr().cast::<c_char>(),
                blob_buf.as_mut_ptr(),
                len as c_ulong,
                &mut written,
            )
        };
        if ok == 0 || written == 0 {
            continue;
        }
        let decoded = decode_pdf_actual_text_blob(&blob_buf[..(written as usize).min(len)]);
        if !decoded.is_empty() {
            return Some((mark as usize, decoded));
        }
    }
    None
}

fn decode_pdf_actual_text_blob(bytes: &[u8]) -> String {
    if bytes.len() >= 2 && bytes[0] == 0xFE && bytes[1] == 0xFF {
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&units)
            .chars()
            .filter(|ch| !('\u{E000}'..='\u{F8FF}').contains(ch))
            .collect();
    }
    if bytes.len() >= 2 && bytes[0] == 0xFF && bytes[1] == 0xFE {
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    if let Ok(utf8) = std::str::from_utf8(bytes) {
        return utf8.to_string();
    }
    bytes.iter().map(|&b| char::from(b)).collect()
}

fn read_page_obj_bbox(obj: *mut c_void, geometry: &PageGeometry) -> Option<BBox> {
    let (mut left, mut bottom, mut right, mut top) = (0.0_f32, 0.0_f32, 0.0_f32, 0.0_f32);
    // SAFETY: obj 为有效的 FPDF_PAGEOBJECT。
    let ok =
        unsafe { ffi::FPDFPageObj_GetBounds(obj, &mut left, &mut bottom, &mut right, &mut top) };
    if ok == 0
        || !left.is_finite()
        || !bottom.is_finite()
        || !right.is_finite()
        || !top.is_finite()
    {
        return None;
    }
    Some(geometry.map_bbox(BBox::new(left, bottom, right, top)))
}

fn build_style_from_text_obj(
    text_obj: *mut c_void,
    geometry: &PageGeometry,
    text_paint_orders: &HashMap<usize, PaintOrder>,
    fallback_order: PaintOrder,
    font_buf: &mut Vec<u8>,
) -> CachedObjStyle {
    let mut raw_size = 0.0_f32;
    // SAFETY: text_obj 为有效的 FPDF_PAGEOBJ_TEXT。
    let _ = unsafe { ffi::FPDFTextObj_GetFontSize(text_obj, &mut raw_size) };
    let mut matrix = ffi::FsMatrix::default();
    let has_matrix = unsafe { ffi::FPDFPageObj_GetMatrix(text_obj, &mut matrix) } != 0;
    let metrics = compute_matrix_metrics(raw_size, has_matrix.then_some(matrix));
    let base_deg = metrics.baseline_deg.unwrap_or(0.0);
    let adjusted_deg = if metrics.is_negative_font_size {
        base_deg + 180.0
    } else {
        base_deg
    };
    let rotation = geometry.map_angle_deg(adjusted_deg);

    // SAFETY: FPDFTextObj_GetFont 返回由 text_obj 持有的借用句柄，不可释放。
    let font = unsafe { ffi::FPDFTextObj_GetFont(text_obj) };
    let (font_name, font_flags, font_weight) = if font.is_null() {
        (String::new(), FontFlags::default(), None)
    } else {
        let needed = unsafe { ffi::FPDFFont_GetBaseFontName(font, std::ptr::null_mut(), 0) };
        let name = if needed > 1 {
            if font_buf.len() < needed {
                font_buf.resize(needed, 0);
            }
            let written = unsafe {
                ffi::FPDFFont_GetBaseFontName(font, font_buf.as_mut_ptr().cast::<c_char>(), needed)
            };
            let end = written.min(needed).saturating_sub(1);
            String::from_utf8_lossy(&font_buf[..end])
                .trim_end_matches('\0')
                .to_string()
        } else {
            String::new()
        };
        let raw_flags = unsafe { ffi::FPDFFont_GetFlags(font) };
        let raw_weight = unsafe { ffi::FPDFFont_GetWeight(font) };
        (
            name,
            FontFlags::from_raw(raw_flags.max(0) as u32),
            (raw_weight > 0).then_some(raw_weight),
        )
    };

    let (mut fr, mut fg, mut fb, mut fa) = (0_u32, 0_u32, 0_u32, 255_u32);
    let fill_ok =
        unsafe { ffi::FPDFPageObj_GetFillColor(text_obj, &mut fr, &mut fg, &mut fb, &mut fa) };
    let fill_color = if fill_ok != 0 {
        Rgba::from_u32_clamped(fr, fg, fb, fa)
    } else {
        Rgba::BLACK
    };
    let (mut sr, mut sg, mut sb, mut sa) = (0_u32, 0_u32, 0_u32, 0_u32);
    let stroke_ok =
        unsafe { ffi::FPDFPageObj_GetStrokeColor(text_obj, &mut sr, &mut sg, &mut sb, &mut sa) };
    let stroke_color = (stroke_ok != 0).then(|| Rgba::from_u32_clamped(sr, sg, sb, sa));
    let render_mode = read_render_mode(text_obj);
    let is_faux_stroke_bold = matches!(
        render_mode,
        TextRenderMode::FillStroke | TextRenderMode::FillStrokeClip
    ) && !fill_color.is_transparent()
        && stroke_color.is_some_and(|sc| !sc.is_transparent() && fill_color.is_near(sc, 32));
    let is_cjk_regular_subset = is_latex_cjk_regular_plane_font(&font_name);
    let is_bold = (!is_cjk_regular_subset
        && (font_weight.is_some_and(|w| w >= 600) || font_flags.is_force_bold()))
        || name_indicates_bold(&font_name)
        || is_faux_stroke_bold;
    let is_italic =
        font_flags.is_italic() || name_indicates_italic(&font_name) || metrics.is_faux_italic;
    let paint_order = text_paint_orders
        .get(&(text_obj as usize))
        .copied()
        .unwrap_or(fallback_order);

    CachedObjStyle {
        object: text_obj,
        font_name,
        raw_font_size: metrics.raw_font_size,
        font_size: metrics.effective_font_size,
        font_flags,
        font_weight,
        is_bold,
        is_italic,
        rotation,
        fill_color,
        stroke_color,
        render_mode,
        paint_order,
    }
}

fn synthesize_actual_text_char_geometry(
    bbox: BBox,
    char_count: usize,
    is_horizontal_ltr: bool,
) -> (Vec<f32>, Vec<BBox>) {
    if char_count == 0 {
        return (Vec::new(), Vec::new());
    }
    let width = bbox.width().0.max(0.0);
    let step = width / char_count as f32;
    let mut symbol_ends = if is_horizontal_ltr {
        let mut ends = Vec::with_capacity(char_count + 1);
        ends.push(bbox.left.0);
        ends
    } else {
        Vec::new()
    };
    let mut glyph_boxes = Vec::with_capacity(char_count);
    for idx in 0..char_count {
        let x0 = bbox.left.0 + step * idx as f32;
        let x1 = if idx + 1 == char_count {
            bbox.right.0
        } else {
            bbox.left.0 + step * (idx + 1) as f32
        };
        if is_horizontal_ltr {
            symbol_ends.push(x1);
        }
        glyph_boxes.push(BBox::new(x0, bbox.bottom.0, x1, bbox.top.0));
    }
    (symbol_ends, glyph_boxes)
}

fn read_char_sample(
    handle: *mut c_void,
    index: c_int,
    count: c_int,
    raw_code: u32,
    is_generated: bool,
    geometry: &PageGeometry,
) -> (CharSample, c_int) {
    // SAFETY: handle 在会话锁内有效，index 处于 0..count。
    let mut map_error = unsafe { ffi::FPDFText_HasUnicodeMapError(handle, index) } == 1;
    let is_hyphen_flag = unsafe { ffi::FPDFText_IsHyphen(handle, index) } == 1;
    let (ch, consumed) =
        decode_unicode(handle, index, count, raw_code, is_generated, &mut map_error);
    let (mut bbox, mut loose_bbox) = read_char_boxes(handle, index, geometry);
    if consumed == 2 {
        let (next_bbox, next_loose) = read_char_boxes(handle, index + 1, geometry);
        bbox = bbox.union(next_bbox);
        loose_bbox = loose_bbox.union(next_loose);
    }
    let origin = read_char_origin(handle, index, geometry, bbox);
    let sample = CharSample {
        ch,
        bbox,
        loose_bbox,
        origin,
        is_generated,
        is_hyphen: is_hyphen_flag || ch == '\u{00AD}',
        has_unicode_map_error: map_error,
    };
    (sample, consumed)
}

fn is_valid_mapped_char(ch: char) -> bool {
    ch != '\u{FFFD}' && !is_pua(ch) && !ch.is_control()
}

fn is_cjk_ideograph(ch: char) -> bool {
    matches!(ch as u32, 0x4E00..=0x9FFF | 0x3400..=0x4DBF)
}

fn fullwidth_alnum_to_ascii(ch: char) -> Option<char> {
    match ch {
        '\u{FF10}'..='\u{FF19}' | '\u{FF21}'..='\u{FF3A}' | '\u{FF41}'..='\u{FF5A}' => {
            char::from_u32(ch as u32 - 0xFEE0)
        }
        _ => None,
    }
}

fn fullwidth_punct_to_ascii(ch: char) -> Option<char> {
    match ch {
        '\u{FF01}'..='\u{FF0F}'
        | '\u{FF1A}'..='\u{FF20}'
        | '\u{FF3B}'..='\u{FF40}'
        | '\u{FF5B}'..='\u{FF5E}' => char::from_u32(ch as u32 - 0xFEE0),
        _ => None,
    }
}

fn is_cjk_script_char(ch: char) -> bool {
    matches!(
        ch as u32,
        0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xAC00..=0xD7AF
    )
}

/// Normalize fullwidth ASCII letters/digits (always) and fullwidth ASCII punctuation
/// strictly in Latin/numeric contexts while preserving authentic CJK prose punctuation.
fn normalize_fullwidth_ascii_spans(spans: &mut [TextSpan]) {
    let page_has_cjk = spans.iter().any(|s| s.text.chars().any(is_cjk_script_char));

    for span in spans.iter_mut() {
        if !span
            .text
            .chars()
            .any(|c| ('\u{FF01}'..='\u{FF5E}').contains(&c))
        {
            continue;
        }
        let mut chars: Vec<char> = span
            .text
            .chars()
            .map(|c| fullwidth_alnum_to_ascii(c).unwrap_or(c))
            .collect();

        let span_has_cjk = chars.iter().any(|&c| is_cjk_script_char(c));
        let span_has_ascii_alnum = chars.iter().any(|c| c.is_ascii_alphanumeric());

        if !page_has_cjk || (!span_has_cjk && span_has_ascii_alnum) {
            for ch in &mut chars {
                if let Some(ascii) = fullwidth_punct_to_ascii(*ch) {
                    *ch = ascii;
                }
            }
        } else {
            // Mixed CJK + numeric span: only normalize numeric/unit punctuation.
            let len = chars.len();
            for i in 0..len {
                let prev = i.checked_sub(1).map(|p| chars[p]);
                let next = (i + 1 < len).then(|| chars[i + 1]);
                match chars[i] {
                    '％' if prev.is_some_and(|c| c.is_ascii_digit()) => {
                        chars[i] = '%';
                    }
                    '．' if prev.is_some_and(|c| c.is_ascii_digit())
                        && next.is_some_and(|c| c.is_ascii_digit()) =>
                    {
                        chars[i] = '.';
                    }
                    '－' if prev.is_some_and(|c| c.is_ascii_digit())
                        && next.is_some_and(|c| c.is_ascii_digit()) =>
                    {
                        chars[i] = '-';
                    }
                    '／' if prev.is_some_and(|c| c.is_ascii_alphanumeric())
                        && next.is_some_and(|c| c.is_ascii_alphanumeric()) =>
                    {
                        chars[i] = '/';
                    }
                    _ => {}
                }
            }
        }
        span.text = chars.into_iter().collect();
    }
}

fn reconcile_readable_unmapped_prose(spans: &mut [TextSpan], counts: &mut CharMetrics) {
    if counts.unicode_map_error_chars == 0 {
        return;
    }
    const STOPWORDS: &[&str] = &[
        "the", "and", "of", "to", "in", "for", "with", "that", "from", "are", "was", "were", "is",
        "by", "as", "on", "or", "this", "be", "at", "not", "have", "which", "can", "will", "it",
    ];
    let mut valid_non_ws = 0usize;
    let mut alpha_total = 0usize;
    let mut lower_total = 0usize;
    let mut cjk_total = 0usize;
    let mut matched_stops: HashSet<&'static str> = HashSet::new();

    for span in spans.iter().filter(|s| s.has_unicode_map_error) {
        for ch in span.text.chars() {
            if ch.is_whitespace() {
                continue;
            }
            if is_valid_mapped_char(ch) {
                valid_non_ws += 1;
                if ch.is_ascii_alphabetic() {
                    alpha_total += 1;
                    if ch.is_ascii_lowercase() {
                        lower_total += 1;
                    }
                } else if is_cjk_ideograph(ch) {
                    cjk_total += 1;
                }
            }
        }
        for raw_word in span
            .text
            .split(|c: char| !c.is_ascii_alphabetic())
            .filter(|w| w.len() >= 2 && w.len() <= 6)
        {
            let lower = raw_word.to_ascii_lowercase();
            if let Some(&stop) = STOPWORDS.iter().find(|&&sw| sw == lower) {
                matched_stops.insert(stop);
            }
        }
    }

    let is_readable_latin = valid_non_ws >= 40
        && alpha_total >= 25
        && (lower_total as f32 / alpha_total as f32) >= 0.45
        && matched_stops.len() >= 3;
    let is_readable_cjk = cjk_total >= 20;

    if !is_readable_latin && !is_readable_cjk {
        return;
    }

    let mut cleared = 0usize;
    for span in spans.iter_mut().filter(|s| s.has_unicode_map_error) {
        if span
            .text
            .chars()
            .filter(|c| !c.is_whitespace())
            .all(is_valid_mapped_char)
        {
            let non_ws = span.text.chars().filter(|c| !c.is_whitespace()).count();
            span.has_unicode_map_error = false;
            cleared += non_ws;
        }
    }
    counts.unicode_map_error_chars = counts.unicode_map_error_chars.saturating_sub(cleared);
}

fn decode_unicode(
    handle: *mut c_void,
    index: c_int,
    count: c_int,
    raw_code: u32,
    is_generated: bool,
    map_error: &mut bool,
) -> (char, c_int) {
    if raw_code == 0 {
        if !is_generated {
            *map_error = true;
        }
        return ('\u{FFFD}', 1);
    }
    if raw_code == 0x0002 || raw_code == 0xFFFE {
        return ('-', 1);
    }
    if (0xD800..=0xDBFF).contains(&raw_code) && index + 1 < count {
        // SAFETY: index + 1 < count 处于有效区间。
        let low = unsafe { ffi::FPDFText_GetUnicode(handle, index + 1) };
        if (0xDC00..=0xDFFF).contains(&low) {
            let scalar = 0x10000 + ((raw_code - 0xD800) << 10) + (low - 0xDC00);
            if let Some(ch) = char::from_u32(scalar) {
                return (ch, 2);
            }
        }
        *map_error = true;
        return ('\u{FFFD}', 1);
    }
    match char::from_u32(raw_code) {
        Some(ch) => (ch, 1),
        None => {
            *map_error = true;
            ('\u{FFFD}', 1)
        }
    }
}

fn is_dingbat_font(normalized_font: &str) -> bool {
    normalized_font.contains("wingding")
        || normalized_font.contains("dingbat")
        || normalized_font.contains("webding")
}

fn map_tex_extension_symbol(font: &str, ch: char) -> Option<char> {
    if !(font.starts_with("cmex") || font.starts_with("lmmathex") || font == "tex_cm_ex") {
        return None;
    }
    // Standard TeX math-extension encoding. Some subset ToUnicode CMaps only
    // describe delimiter pieces; PDFium falls back to ASCII for the operators.
    match ch {
        '\u{10}' | '\u{12}' => Some('('),
        '\u{1}' | '\u{11}' | '\u{13}' => Some(')'),
        '\u{0c}' => Some('|'),
        'P' | 'X' => Some('∑'),
        'Q' | 'Y' => Some('∏'),
        'R' | 'Z' => Some('∫'),
        'S' => Some('∪'),
        '\\' => Some('∩'),
        '`' => Some('∐'),
        'n' => Some('{'),
        'o' => Some('}'),
        'p' | 'q' | 'r' | 's' => Some('√'),
        '\u{f8ee}' => Some('⎡'),
        '\u{f8ef}' => Some('⎢'),
        '\u{f8f0}' => Some('⎣'),
        '\u{f8f9}' => Some('⎤'),
        '\u{f8fa}' => Some('⎥'),
        '\u{f8fb}' => Some('⎦'),
        _ => None,
    }
}

fn is_smp_math_alnum(ch: char) -> bool {
    matches!(ch as u32, 0x1D400..=0x1D7FF)
}

fn is_adobe_symbol_font(normalized_font: &str) -> bool {
    matches!(
        normalized_font,
        "symbol" | "symbolmt" | "symbol-regular" | "symbolmt-regular" | "pssymbol"
    )
}

#[cfg(test)]
fn map_legacy_symbol(normalized_font: &str, ch: char) -> Option<char> {
    map_legacy_symbol_with_error(normalized_font, ch, false)
}

fn map_legacy_symbol_with_error(
    normalized_font: &str,
    ch: char,
    has_unicode_map_error: bool,
) -> Option<char> {
    if matches!(normalized_font, "wingdings" | "wingdings-regular") {
        return match ch {
            '\u{F06C}' => Some('●'),
            '\u{F06E}' => Some('■'),
            '\u{F06F}'..='\u{F072}' => Some('☐'),
            '\u{F076}' => Some('❖'),
            '\u{F0A7}' => Some('▪'),
            '\u{F0D8}' => Some('⮚'),
            '\u{F0FB}' => Some('✗'),
            '\u{F0FC}' => Some('✓'),
            '\u{F0FD}' => Some('☒'),
            '\u{F0FE}' => Some('☑'),
            _ => None,
        };
    }
    if normalized_font.starts_with("marlett") {
        return match ch {
            '\u{F067}' => Some('■'),
            '\u{F068}' => Some('•'),
            _ => None,
        };
    }
    if normalized_font.starts_with("e-") {
        return match ch {
            '\u{1001B0}' => Some('.'),
            '\u{1001B3}' => Some('\''),
            '\u{1001BA}' => Some('…'),
            _ => None,
        };
    }
    if is_adobe_symbol_font(normalized_font) {
        return map_adobe_symbol_char(ch, has_unicode_map_error);
    }
    None
}

fn map_adobe_symbol_char(ch: char, has_unicode_map_error: bool) -> Option<char> {
    match ch {
        '\u{F8E7}' => return Some('—'),
        '\u{F6DA}' | '\u{F8E8}' => return Some('®'),
        '\u{F6D9}' | '\u{F8E9}' => return Some('©'),
        '\u{F6DB}' | '\u{F8EA}' => return Some('™'),
        _ => {}
    }
    let u = ch as u32;
    let byte = if (0xF021..=0xF0FE).contains(&u) {
        (u - 0xF000) as u8
    } else if (0x00A1..=0x00FE).contains(&u) {
        let b = u as u8;
        if matches!(b, 0xB0 | 0xB1 | 0xB7) {
            return None;
        }
        if matches!(b, 0xD7 | 0xF7) && !has_unicode_map_error {
            return None;
        }
        b
    } else {
        return None;
    };
    map_adobe_symbol_byte(byte)
}

const ADOBE_SYMBOL_ASCII: [char; 94] = [
    '!', '∀', '#', '∃', '%', '&', '∋', '(', ')', '∗', '+', ',', '−', '.', '/', '0', '1', '2', '3',
    '4', '5', '6', '7', '8', '9', ':', ';', '<', '=', '>', '?', '≅', 'Α', 'Β', 'Χ', 'Δ', 'Ε', 'Φ',
    'Γ', 'Η', 'Ι', 'ϑ', 'Κ', 'Λ', 'Μ', 'Ν', 'Ο', 'Π', 'Θ', 'Ρ', 'Σ', 'Τ', 'Υ', 'ς', 'Ω', 'Ξ', 'Ψ',
    'Ζ', '[', '∴', ']', '⊥', '_', '‾', 'α', 'β', 'χ', 'δ', 'ε', 'φ', 'γ', 'η', 'ι', 'ϕ', 'κ', 'λ',
    'μ', 'ν', 'ο', 'π', 'θ', 'ρ', 'σ', 'τ', 'υ', 'ϖ', 'ω', 'ξ', 'ψ', 'ζ', '{', '|', '}', '∼',
];

const ADOBE_SYMBOL_HIGH: [char; 94] = [
    'ϒ', '′', '≤', '⁄', '∞', 'ƒ', '♣', '♦', '♥', '♠', '↔', '←', '↑', '→', '↓', '°', '±', '″', '≥',
    '×', '∝', '∂', '•', '÷', '≠', '≡', '≈', '…', '∣', '—', '↵', 'ℵ', 'ℑ', 'ℜ', '℘', '⊗', '⊕', '∅',
    '∩', '∪', '⊃', '⊇', '⊄', '⊂', '⊆', '∈', '∉', '∠', '∇', '®', '©', '™', '∏', '√', '⋅', '¬', '∧',
    '∨', '⇔', '⇐', '⇑', '⇒', '⇓', '◊', '⟨', '®', '©', '™', '∑', '⎛', '⎜', '⎝', '⎡', '⎢', '⎣', '⎧',
    '⎨', '⎩', '⎪', '\0', '⟩', '∫', '⌠', '⎮', '⌡', '⎞', '⎟', '⎠', '⎤', '⎥', '⎦', '⎫', '⎬', '⎭',
];

fn map_adobe_symbol_byte(byte: u8) -> Option<char> {
    if (0x21..=0x7E).contains(&byte) {
        return Some(ADOBE_SYMBOL_ASCII[(byte - 0x21) as usize]);
    }
    if (0xA1..=0xFE).contains(&byte) {
        let ch = ADOBE_SYMBOL_HIGH[(byte - 0xA1) as usize];
        return (ch != '\0').then_some(ch);
    }
    None
}

fn recover_dingbat_checkbox(
    document: &Document<'_>,
    page: &Page<'_>,
    text_obj: *mut c_void,
) -> Option<char> {
    if text_obj.is_null() {
        return None;
    }
    // SAFETY: document、page 与 text_obj 在会话锁内有效；返回位图由 Bitmap RAII 释放。
    let raw_bmp = unsafe {
        ffi::FPDFTextObj_GetRenderedBitmap(
            document.handle.as_ptr(),
            page.handle.as_ptr(),
            text_obj,
            3.0,
        )
    };
    let bitmap = Bitmap::from_raw(raw_bmp)?;
    let handle = bitmap.handle.as_ptr();
    // SAFETY: bitmap 有效。
    let (width, height, stride, format, buffer) = unsafe {
        (
            ffi::FPDFBitmap_GetWidth(handle),
            ffi::FPDFBitmap_GetHeight(handle),
            ffi::FPDFBitmap_GetStride(handle),
            ffi::FPDFBitmap_GetFormat(handle),
            ffi::FPDFBitmap_GetBuffer(handle),
        )
    };
    if width < 6 || height < 6 || stride <= 0 || buffer.is_null() {
        return None;
    }
    let bpp = match format {
        ffi::FPDF_BITMAP_GRAY => 1usize,
        ffi::FPDF_BITMAP_BGR => 3usize,
        ffi::FPDF_BITMAP_BGRX | ffi::FPDF_BITMAP_BGRA => 4usize,
        _ => return None,
    };
    let w = width as usize;
    let h = height as usize;
    let s = stride as usize;
    if s < w * bpp {
        return None;
    }
    // SAFETY: 位图持有 h 行、每行 s 字节。
    let bytes = unsafe { std::slice::from_raw_parts(buffer.cast::<u8>(), s * h) };
    let is_ink = |x: usize, y: usize| -> bool {
        let off = y * s + x * bpp;
        match format {
            ffi::FPDF_BITMAP_BGRA => bytes[off + 3] > 32,
            ffi::FPDF_BITMAP_GRAY => bytes[off] < 220,
            _ => bytes[off] < 220 || bytes[off + 1] < 220 || bytes[off + 2] < 220,
        }
    };
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (w, h, 0usize, 0usize);
    for y in 0..h {
        for x in 0..w {
            if is_ink(x, y) {
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }
    if min_x >= max_x || min_y >= max_y {
        return None;
    }
    let bw = max_x - min_x + 1;
    let bh = max_y - min_y + 1;
    if bw < 5 || bh < 5 {
        return None;
    }
    // Check ink density in the inner 40% x 40% core: empty box has 0% interior ink,
    // while a checked/crossed box has checkmark/X strokes crossing the center.
    let cx0 = min_x + (bw * 3) / 10;
    let cx1 = (min_x + (bw * 7) / 10).max(cx0 + 1).min(max_x + 1);
    let cy0 = min_y + (bh * 3) / 10;
    let cy1 = (min_y + (bh * 7) / 10).max(cy0 + 1).min(max_y + 1);
    let mut core_ink = 0usize;
    let mut core_total = 0usize;
    for y in cy0..cy1 {
        for x in cx0..cx1 {
            core_total += 1;
            if is_ink(x, y) {
                core_ink += 1;
            }
        }
    }
    if core_total == 0 {
        return None;
    }
    let core_ratio = core_ink as f32 / core_total as f32;
    Some(if core_ratio >= 0.04 { '☑' } else { '☐' })
}

fn recover_caesar_shifted_spans(spans: &mut [TextSpan], counts: &mut CharMetrics) {
    let mut shifted_fonts: HashSet<String> = HashSet::new();
    let mut total_recovered_ctrl = 0usize;
    for i in 0..spans.len() {
        if !spans[i].text.contains('\x03') {
            continue;
        }
        if spans[i].text.chars().all(|c| c == '\x03') {
            let font = &spans[i].font_name;
            let adj_shifted = [i.checked_sub(1), Some(i + 1)]
                .into_iter()
                .flatten()
                .filter_map(|j| spans.get(j))
                .any(|adj| adj.font_name == *font && is_caesar_plus29_candidate(&adj.text, false));
            if adj_shifted {
                shifted_fonts.insert(font.clone());
            }
        } else if let Some((decoded, ctrl)) = decode_caesar_plus29_segments(&spans[i].text) {
            shifted_fonts.insert(spans[i].font_name.clone());
            spans[i].text = decoded;
            spans[i].char_count = spans[i].text.chars().count();
            total_recovered_ctrl += ctrl;
        }
    }
    if !shifted_fonts.is_empty() {
        for span in spans.iter_mut() {
            if !shifted_fonts.contains(&span.font_name) {
                continue;
            }
            if span.text.chars().all(|c| c == '\x03') {
                let n = span.text.chars().count();
                span.text = " ".repeat(n);
                span.char_count = n;
                total_recovered_ctrl += n;
                continue;
            }
            if let Some((decoded, ctrl)) = decode_caesar_plus29_segments(&span.text) {
                span.text = decoded;
                span.char_count = span.text.chars().count();
                total_recovered_ctrl += ctrl;
                continue;
            }
            if !is_caesar_plus29_candidate(&span.text, false) {
                continue;
            }
            let mut ctrl = 0usize;
            let decoded: String = span
                .text
                .chars()
                .map(|c| {
                    if c.is_control() {
                        ctrl += 1;
                    }
                    char::from_u32((c as u32) + 29).unwrap_or(c)
                })
                .collect();
            span.text = decoded;
            span.char_count = span.text.chars().count();
            total_recovered_ctrl += ctrl;
        }
    }
    if total_recovered_ctrl > 0 {
        counts.control_chars = counts.control_chars.saturating_sub(total_recovered_ctrl);
    }
}

fn decode_caesar_plus29_segments(text: &str) -> Option<(String, usize)> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0usize;
    let mut any_changed = false;
    let mut recovered_ctrl = 0usize;
    while i < chars.len() {
        let code = chars[i] as u32;
        if !(0x03..=0x61).contains(&code) || chars[i] == ' ' {
            out.push(chars[i]);
            i += 1;
            continue;
        }
        let mut end = i;
        while end < chars.len() {
            let c = chars[end];
            let cc = c as u32;
            if !(0x03..=0x61).contains(&cc) || c == ' ' {
                break;
            }
            end += 1;
        }
        // If immediately preceded by a normal lowercase ASCII letter, keep leading punctuation
        // (e.g. '.' in "unit.6HH\x03WKH") as part of the preceding normal sentence.
        let mut seg_start = i;
        if i > 0 && chars[i - 1].is_ascii_lowercase() {
            while seg_start < end && matches!(chars[seg_start], '.' | ',' | ':' | ';' | ')') {
                out.push(chars[seg_start]);
                seg_start += 1;
            }
        }
        let segment: String = chars[seg_start..end].iter().collect();
        if is_caesar_plus29_candidate(&segment, true) {
            any_changed = true;
            for c in segment.chars() {
                if c.is_control() {
                    recovered_ctrl += 1;
                }
                out.push(char::from_u32((c as u32) + 29).unwrap_or(c));
            }
        } else {
            out.push_str(&segment);
        }
        i = end;
    }
    any_changed.then_some((out, recovered_ctrl))
}

fn is_caesar_plus29_candidate(text: &str, require_space_marker: bool) -> bool {
    if text.is_empty() {
        return false;
    }
    let has_etx = text.contains('\x03');
    if require_space_marker && !has_etx {
        return false;
    }
    let mut total = 0usize;
    let mut decoded_alpha = 0usize;
    let mut decoded_lower = 0usize;
    let mut decoded_non_space = 0usize;
    for ch in text.chars() {
        let code = ch as u32;
        if !(0x03..=0x61).contains(&code) {
            return false;
        }
        total += 1;
        let shifted = char::from_u32(code + 29).unwrap();
        if !shifted.is_whitespace() {
            decoded_non_space += 1;
            if shifted.is_ascii_alphabetic() {
                decoded_alpha += 1;
            }
            if shifted.is_ascii_lowercase() {
                decoded_lower += 1;
            }
        }
    }
    if total < 2 || decoded_non_space == 0 {
        return false;
    }
    let alpha_ratio = decoded_alpha as f32 / decoded_non_space as f32;
    if has_etx {
        alpha_ratio >= 0.50 && decoded_lower >= 1
    } else {
        alpha_ratio >= 0.75 && decoded_lower >= 2
    }
}

fn recover_latin_unmapped_chars(spans: &mut [TextSpan], counts: &mut CharMetrics) {
    let mut recovered_total = 0usize;
    let len = spans.len();
    for _pass in 0..2 {
        let mut pass_recovered = 0usize;
        for span_idx in 0..len {
            if !spans[span_idx].text.contains('\u{FFFD}')
                || is_dingbat_font(&spans[span_idx].font_name)
            {
                continue;
            }
            let lower_font = normalized_font_tail(&spans[span_idx].font_name);
            if lower_font.contains("math") {
                continue;
            }
            let prev_ctx = adjacent_prev_ascii_tail(spans, span_idx);
            let next_ctx = adjacent_next_ascii_head(spans, span_idx);
            if lower_font.contains("symbol") {
                if spans[span_idx].text == "\u{FFFD}" && is_camel_brand_token(&prev_ctx) {
                    spans[span_idx].text = "®".to_string();
                    spans[span_idx].char_count = 1;
                    spans[span_idx].has_unicode_map_error = false;
                    pass_recovered += 1;
                }
                continue;
            }
            let prev_font_size = span_idx
                .checked_sub(1)
                .map(|p| spans[p].font_size.0)
                .unwrap_or(spans[span_idx].font_size.0);

            let span = &mut spans[span_idx];
            let chars: Vec<char> = span.text.chars().collect();
            let mut out = String::with_capacity(span.text.len() + 4);
            let mut changed = false;
            let mut recovered_here = 0usize;
            for (i, &ch) in chars.iter().enumerate() {
                if ch != '\u{FFFD}' {
                    out.push(ch);
                    continue;
                }
                let (local_before, reaches_start) = collect_ascii_before(&chars, i);
                let (local_after, reaches_end) = collect_ascii_after(&chars, i);
                let before_joined;
                let before_raw = if reaches_start && !prev_ctx.is_empty() {
                    before_joined = format!("{prev_ctx}{local_before}");
                    before_joined.as_str()
                } else {
                    local_before.as_str()
                };
                let after_joined;
                let after_raw = if reaches_end && !next_ctx.is_empty() {
                    after_joined = format!("{local_after}{next_ctx}");
                    after_joined.as_str()
                } else {
                    local_after.as_str()
                };
                if let Some(replacement) =
                    infer_latin_unmapped(before_raw, after_raw, span, i, prev_font_size)
                {
                    out.push_str(replacement);
                    changed = true;
                    recovered_here += 1;
                } else {
                    out.push(ch);
                }
            }
            if changed {
                span.text = out;
                span.char_count = span.text.chars().count();
                if !span.text.contains('\u{FFFD}') {
                    span.has_unicode_map_error = false;
                }
                pass_recovered += recovered_here;
            }
        }
        recovered_total += pass_recovered;
        if pass_recovered == 0 {
            break;
        }
    }
    if recovered_total > 0 {
        let dec_repl = counts.replacement_chars.min(recovered_total);
        counts.replacement_chars -= dec_repl;
        let rem = recovered_total - dec_repl;
        if rem > 0 {
            counts.unicode_map_error_chars = counts.unicode_map_error_chars.saturating_sub(rem);
        }
    }
}

fn expand_latin_ligature_char(ch: char) -> Option<&'static str> {
    match ch {
        '\u{FB00}' => Some("ff"),
        '\u{FB01}' => Some("fi"),
        '\u{FB02}' => Some("fl"),
        '\u{FB03}' => Some("ffi"),
        '\u{FB04}' => Some("ffl"),
        '\u{FB05}' | '\u{FB06}' => Some("st"),
        _ => None,
    }
}

fn is_latin_context_char(ch: char) -> bool {
    ch.is_ascii_alphabetic() || expand_latin_ligature_char(ch).is_some()
}

fn push_latin_context_char(out: &mut String, ch: char) {
    if let Some(lig) = expand_latin_ligature_char(ch) {
        out.push_str(lig);
    } else {
        out.push(ch);
    }
}

fn adjacent_prev_ascii_tail(spans: &[TextSpan], idx: usize) -> String {
    let mut chunks: Vec<String> = Vec::new();
    let mut curr_idx = idx;
    for step in 1..=3 {
        let Some(prev_idx) = idx.checked_sub(step) else {
            break;
        };
        let prev = &spans[prev_idx];
        let curr = &spans[curr_idx];
        if prev.followed_by_space {
            break;
        }
        let em = prev.font_size.0.max(curr.font_size.0).max(4.0);
        let gap = curr.bbox.left.0 - prev.bbox.right.0;
        let dy = (curr.origin.1.0 - prev.origin.1.0).abs();
        let is_symbol_font = normalized_font_tail(&curr.font_name).contains("symbol");
        let max_dy = if curr.font_size.0 < prev.font_size.0 * 0.92 || is_symbol_font {
            em * 1.15
        } else {
            em * 0.65
        };
        // Allow negative gap up to -1.05*em so PDFium's decomposed ligature glyphs (e.g. 'f'+'i'
        // sharing the same bbox) stay linked across adjacent spans.
        if gap < -em * 1.05 || gap > em * 0.75 || dy > max_dy {
            break;
        }
        let chars: Vec<char> = prev.text.chars().collect();
        let mut start = chars.len();
        while start > 0 && is_latin_context_char(chars[start - 1]) {
            start -= 1;
        }
        let mut part = String::new();
        for &ch in &chars[start..] {
            push_latin_context_char(&mut part, ch);
        }
        if !part.is_empty() {
            chunks.push(part);
        }
        if start > 0 || chars.is_empty() {
            break;
        }
        curr_idx = prev_idx;
    }
    chunks.reverse();
    chunks.concat()
}

fn adjacent_next_ascii_head(spans: &[TextSpan], idx: usize) -> String {
    let mut out = String::new();
    let mut prev_idx = idx;
    for step in 1..=3 {
        let Some(next) = spans.get(idx + step) else {
            break;
        };
        let prev = &spans[prev_idx];
        if prev.followed_by_space {
            break;
        }
        let em = prev.font_size.0.max(next.font_size.0).max(4.0);
        let gap = next.bbox.left.0 - prev.bbox.right.0;
        let dy = (next.origin.1.0 - prev.origin.1.0).abs();
        if gap < -em * 1.05 || gap > em * 0.75 || dy > em * 0.65 {
            break;
        }
        let mut all_latin = !next.text.is_empty();
        for ch in next.text.chars() {
            if is_latin_context_char(ch) {
                push_latin_context_char(&mut out, ch);
            } else {
                all_latin = false;
                break;
            }
        }
        if !all_latin {
            break;
        }
        prev_idx = idx + step;
    }
    out
}

fn infer_latin_unmapped(
    before_raw: &str,
    after_raw: &str,
    span: &TextSpan,
    idx: usize,
    prev_font_size: f32,
) -> Option<&'static str> {
    if before_raw.is_empty() && after_raw.is_empty() {
        return None;
    }
    // Superscript ® immediately after a CamelCase brand/trademark token (e.g. FlowTriever®).
    if !before_raw.is_empty() && after_raw.is_empty() {
        let is_small_or_raised = span.font_size.0 < prev_font_size * 0.90
            || span
                .glyph_boxes
                .get(idx)
                .is_some_and(|gb| gb.height().0 <= prev_font_size * 0.72);
        if is_camel_brand_token(before_raw) && is_small_or_raised {
            return Some("®");
        }
    }
    let before = before_raw.to_ascii_lowercase();
    let after = after_raw.to_ascii_lowercase();
    if is_ft_ligature(&before, &after) {
        return Some("ft");
    }
    if is_tt_ligature(&before, &after) {
        return Some("tt");
    }
    if is_ti_ligature(&before, &after) {
        return Some("ti");
    }
    None
}

fn is_camel_brand_token(token: &str) -> bool {
    token.len() >= 4
        && token.chars().next().is_some_and(|c| c.is_ascii_uppercase())
        && token.chars().skip(1).any(|c| c.is_ascii_uppercase())
}

fn collect_ascii_before(chars: &[char], idx: usize) -> (String, bool) {
    let mut start = idx;
    while start > 0 && is_latin_context_char(chars[start - 1]) {
        start -= 1;
    }
    let mut out = String::new();
    for &ch in &chars[start..idx] {
        push_latin_context_char(&mut out, ch);
    }
    (out, start == 0)
}

fn collect_ascii_after(chars: &[char], idx: usize) -> (String, bool) {
    let mut end = idx + 1;
    while end < chars.len() && is_latin_context_char(chars[end]) {
        end += 1;
    }
    let mut out = String::new();
    for &ch in &chars[idx + 1..end] {
        push_latin_context_char(&mut out, ch);
    }
    (out, end == chars.len())
}

fn is_ft_ligature(before: &str, after: &str) -> bool {
    if after.is_empty() {
        return matches!(
            before,
            "aircra"
                | "spacecra"
                | "watercra"
                | "cra"
                | "dra"
                | "sha"
                | "le"
                | "so"
                | "shi"
                | "li"
                | "gi"
                | "dri"
                | "swi"
                | "lo"
                | "ra"
                | "the"
                | "upli"
                | "fifteen"
                | "microso"
        ) || before.ends_with("cra")
            || before.ends_with("dra")
            || before.ends_with("shi")
            || before.ends_with("microso");
    }
    (before == "a" && (after.starts_with("er") || after == "ward"))
        || (before == "o" && after == "en")
        || (before == "so" && (after.starts_with("ware") || after.starts_with("bank")))
        || ((before.ends_with("fi") || before.is_empty()) && (after == "h" || after == "hs"))
        || (before == "fi" && (after == "y" || after == "een" || after == "ies"))
        || (before == "pla" && after.starts_with("orm"))
        || (before == "though" && after.starts_with("ul"))
        || (before.ends_with("shi") && (after == "s" || after == "ed" || after == "ing"))
        || (before.ends_with("dra") && (after == "s" || after == "ed" || after == "ing"))
        || (before.ends_with("gi") && (after == "s" || after == "ed"))
        || (before.ends_with("li") && (after == "s" || after == "ed" || after == "ing"))
}

fn is_tt_ligature(before: &str, after: &str) -> bool {
    if after.starts_with("ee") {
        return before.ends_with("commi") || before.ends_with("subcommi") || before.ends_with("a");
    }
    if matches!(
        after,
        "end"
            | "ends"
            | "ended"
            | "ending"
            | "endance"
            | "endee"
            | "endees"
            | "ention"
            | "orney"
            | "orneys"
            | "ach"
            | "ached"
            | "achment"
            | "ain"
            | "ained"
            | "ainment"
            | "empt"
            | "empted"
            | "empting"
            | "empts"
            | "ribute"
            | "ributes"
            | "ributed"
            | "ributable"
            | "itude"
            | "ract"
            | "ractive"
            | "raction"
    ) && before.ends_with('a')
    {
        return true;
    }
    if matches!(
        after,
        "er" | "ers"
            | "ered"
            | "ering"
            | "ern"
            | "erns"
            | "le"
            | "les"
            | "led"
            | "ling"
            | "lement"
            | "lements"
            | "en"
            | "ens"
            | "om"
            | "oms"
    ) && matches!(
        before,
        "ma" | "le"
            | "be"
            | "pa"
            | "la"
            | "ba"
            | "ca"
            | "se"
            | "li"
            | "bo"
            | "bu"
            | "co"
            | "wri"
            | "rewri"
            | "unwri"
            | "go"
            | "forgo"
            | "bi"
            | "ki"
            | "mi"
            | "cu"
            | "pu"
            | "si"
            | "hi"
            | "ge"
            | "ne"
            | "pe"
            | "pre"
            | "wi"
            | "u"
            | "clu"
            | "flu"
            | "shu"
            | "sca"
            | "cha"
            | "fla"
            | "pla"
            | "spo"
            | "plo"
            | "res"
            | "unse"
            | "rese"
            | "newsle"
    ) {
        return true;
    }
    if matches!(after, "ed" | "ing" | "er" | "ers")
        && (before.ends_with("submi")
            || before.ends_with("commi")
            || before.ends_with("permi")
            || before.ends_with("admi")
            || before.ends_with("omi")
            || before.ends_with("transmi")
            || before.ends_with("remi")
            || before.ends_with("se")
            || before.ends_with("ge")
            || before.ends_with("cu")
            || before.ends_with("pu")
            || before.ends_with("si")
            || before.ends_with("wri")
            || before.ends_with("forma")
            || before.ends_with("ve"))
    {
        return true;
    }
    (before == "a" && after == "aining")
        || (matches!(after, "on" | "ons") && matches!(before, "bu" | "co" | "mu" | "glu"))
        || (matches!(before, "parre" | "hewle") && after.is_empty())
        || (before == "pane" && after == "a")
        || (before == "jenre" && after == "e")
        || (before == "lu" && after == "in")
}

fn is_ti_ligature(before: &str, after: &str) -> bool {
    if after.is_empty() {
        return matches!(before, "an" | "mul" | "equini");
    }
    let after_ti_suffix = after.starts_with("on")
        || after.starts_with("ve")
        || after.starts_with("ng")
        || after.starts_with("al")
        || after.starts_with("es")
        || after.starts_with("ce")
        || after.starts_with("cs")
        || after.starts_with("me")
        || after.starts_with("le")
        || after.starts_with("fy")
        || after.starts_with("fi")
        || after.starts_with("ty")
        || after.starts_with("sm")
        || after.starts_with("st")
        || after.starts_with("ze")
        || after.starts_with("zi")
        || after.starts_with("za")
        || after.starts_with("re")
        || after.starts_with("ed")
        || after.starts_with("er")
        || after.starts_with("ly")
        || after.starts_with("an")
        || after.starts_with("ar")
        || after.starts_with("at")
        || after.starts_with("de")
        || after.starts_with("ge")
        || after.starts_with("ke")
        || after.starts_with("la")
        || after.starts_with("ma")
        || after.starts_with("mi")
        || after.starts_with("mo")
        || after.starts_with("na")
        || after.starts_with("ne")
        || after.starts_with("no")
        || after.starts_with("nu")
        || after.starts_with("pa")
        || after.starts_with("pe")
        || after.starts_with("pl")
        || after.starts_with("po")
        || after.starts_with("ra")
        || after.starts_with("ri")
        || after.starts_with("ro")
        || after.starts_with("sa")
        || after.starts_with("se")
        || after.starts_with("si")
        || after.starts_with("so")
        || after.starts_with("ta")
        || after.starts_with("te")
        || after.starts_with("ti")
        || after.starts_with("tl")
        || after.starts_with("cu")
        || after.starts_with("ci")
        || after.starts_with("ca")
        || after.starts_with("bl")
        || after.starts_with("sf")
        || after.starts_with("o")
        || after.starts_with("to")
        || after.starts_with("tu")
        || after.starts_with("va")
        || after.starts_with("vi")
        || after.starts_with("vo")
        || after.starts_with("ga")
        || after.starts_with("ck")
        || after.starts_with("nc")
        || after.starts_with("sh")
        || after.starts_with("bi")
        || after.starts_with("li")
        || after.starts_with("fa")
        || after.starts_with("cl")
        || after.starts_with("ew")
        || after == "c"
        || after == "e"
        || after == "l"
        || after == "ll"
        || after == "m"
        || after == "n"
        || after == "p"
        || after == "r"
        || after == "s";
    after_ti_suffix && (before.is_empty() || !before.is_empty())
}

fn read_char_boxes(handle: *mut c_void, index: c_int, geometry: &PageGeometry) -> (BBox, BBox) {
    let (mut left, mut right, mut bottom, mut top) = (0.0_f64, 0.0_f64, 0.0_f64, 0.0_f64);
    // SAFETY: handle 在会话锁内有效，四个输出指针均独立合法。
    let has_tight = unsafe {
        ffi::FPDFText_GetCharBox(handle, index, &mut left, &mut right, &mut bottom, &mut top)
    } != 0;
    let mut loose_raw = ffi::FsRectF::default();
    // SAFETY: handle 在会话锁内有效，loose_raw 指针合法。
    let has_loose = unsafe { ffi::FPDFText_GetLooseCharBox(handle, index, &mut loose_raw) } != 0;
    let tight = if has_tight {
        Some(geometry.map_bbox(BBox::new(
            left as f32,
            bottom as f32,
            right as f32,
            top as f32,
        )))
    } else {
        None
    };
    let loose = if has_loose {
        Some(geometry.map_bbox(BBox::new(
            loose_raw.left,
            loose_raw.bottom,
            loose_raw.right,
            loose_raw.top,
        )))
    } else {
        None
    };
    match (tight, loose) {
        (Some(t), Some(l)) if !t.is_empty() => (t, l),
        (Some(_), Some(l)) => (l, l),
        (Some(t), None) => (t, t),
        (None, Some(l)) => (l, l),
        (None, None) => (BBox::default(), BBox::default()),
    }
}

fn read_char_origin(
    handle: *mut c_void,
    index: c_int,
    geometry: &PageGeometry,
    fallback: BBox,
) -> (Pt, Pt) {
    let (mut x, mut y) = (0.0_f64, 0.0_f64);
    // SAFETY: handle 在会话锁内有效，输出指针独立合法。
    if unsafe { ffi::FPDFText_GetCharOrigin(handle, index, &mut x, &mut y) } != 0 {
        geometry.map_point(x as f32, y as f32)
    } else {
        (fallback.left, fallback.bottom)
    }
}

#[allow(clippy::too_many_arguments)]
fn resolve_style<'a>(
    handle: *mut c_void,
    index: c_int,
    text_obj: *mut c_void,
    geometry: &PageGeometry,
    text_paint_orders: &HashMap<usize, PaintOrder>,
    cached: &'a mut Option<CachedObjStyle>,
    fallback: &'a mut Option<CachedObjStyle>,
    font_buf: &mut Vec<u8>,
) -> &'a CachedObjStyle {
    let last_order = cached
        .as_ref()
        .map_or(PaintOrder::default(), |style| style.paint_order);
    if !text_obj.is_null() {
        let hit = cached
            .as_ref()
            .is_some_and(|style| style.object == text_obj);
        if !hit {
            *cached = Some(query_char_style(
                handle,
                index,
                text_obj,
                geometry,
                text_paint_orders,
                last_order,
                font_buf,
            ));
        }
        return cached.as_ref().unwrap();
    }
    *fallback = Some(query_char_style(
        handle,
        index,
        text_obj,
        geometry,
        text_paint_orders,
        last_order,
        font_buf,
    ));
    fallback.as_ref().unwrap()
}

fn query_char_style(
    handle: *mut c_void,
    index: c_int,
    text_obj: *mut c_void,
    geometry: &PageGeometry,
    text_paint_orders: &HashMap<usize, PaintOrder>,
    fallback_order: PaintOrder,
    font_buf: &mut Vec<u8>,
) -> CachedObjStyle {
    let (font_name, font_flags) = read_font_info(handle, index, font_buf);
    let metrics = read_char_matrix_metrics(handle, index);
    let base_deg = metrics.baseline_deg.unwrap_or_else(|| {
        // SAFETY: handle 在会话锁内有效。
        let angle_rad = unsafe { ffi::FPDFText_GetCharAngle(handle, index) };
        if angle_rad.is_finite() && angle_rad >= 0.0 {
            -angle_rad.to_degrees()
        } else {
            0.0
        }
    });
    let adjusted_deg = if metrics.is_negative_font_size {
        base_deg + 180.0
    } else {
        base_deg
    };
    let rotation = geometry.map_angle_deg(adjusted_deg);
    // SAFETY: handle 在会话锁内有效。
    let raw_weight = unsafe { ffi::FPDFText_GetFontWeight(handle, index) };
    let font_weight = (raw_weight > 0).then_some(raw_weight);
    let fill_color = read_rgba(handle, index, ffi::FPDFText_GetFillColor).unwrap_or(Rgba::BLACK);
    let stroke_color = read_rgba(handle, index, ffi::FPDFText_GetStrokeColor);
    let render_mode = read_render_mode(text_obj);
    let is_faux_stroke_bold = matches!(
        render_mode,
        TextRenderMode::FillStroke | TextRenderMode::FillStrokeClip
    ) && !fill_color.is_transparent()
        && stroke_color.is_some_and(|sc| !sc.is_transparent() && fill_color.is_near(sc, 32));
    let is_cjk_regular_subset = is_latex_cjk_regular_plane_font(&font_name);
    let is_bold = (!is_cjk_regular_subset
        && (font_weight.is_some_and(|w| w >= 600) || font_flags.is_force_bold()))
        || name_indicates_bold(&font_name)
        || is_faux_stroke_bold;
    let is_italic =
        font_flags.is_italic() || name_indicates_italic(&font_name) || metrics.is_faux_italic;
    let paint_order = if text_obj.is_null() {
        fallback_order
    } else {
        text_paint_orders
            .get(&(text_obj as usize))
            .copied()
            .unwrap_or(fallback_order)
    };
    CachedObjStyle {
        object: text_obj,
        font_name,
        raw_font_size: metrics.raw_font_size,
        font_size: metrics.effective_font_size,
        font_flags,
        font_weight,
        is_bold,
        is_italic,
        rotation,
        fill_color,
        stroke_color,
        render_mode,
        paint_order,
    }
}

struct CharMatrixMetrics {
    raw_font_size: FontSize,
    effective_font_size: FontSize,
    is_negative_font_size: bool,
    baseline_deg: Option<f32>,
    is_faux_italic: bool,
}

fn normalize_font_size(size: f32) -> f32 {
    if size.is_finite() {
        let abs = size.abs();
        if abs > 0.0 { abs } else { 0.0 }
    } else {
        0.0
    }
}

fn read_char_matrix_metrics(handle: *mut c_void, index: c_int) -> CharMatrixMetrics {
    // SAFETY: handle 在会话锁内有效。
    let size = unsafe { ffi::FPDFText_GetFontSize(handle, index) } as f32;
    let mut matrix = ffi::FsMatrix::default();
    let has_matrix = unsafe { ffi::FPDFText_GetMatrix(handle, index, &mut matrix) } != 0;
    compute_matrix_metrics(size, has_matrix.then_some(matrix))
}

fn compute_matrix_metrics(raw_signed: f32, matrix: Option<ffi::FsMatrix>) -> CharMatrixMetrics {
    let is_negative_font_size = raw_signed.is_finite() && raw_signed < 0.0;
    let raw = normalize_font_size(raw_signed);
    let Some(m) = matrix else {
        return CharMatrixMetrics {
            raw_font_size: FontSize::new(raw),
            effective_font_size: FontSize::new(raw),
            is_negative_font_size,
            baseline_deg: None,
            is_faux_italic: false,
        };
    };
    let sx = m.a.hypot(m.b);
    let sy = m.c.hypot(m.d);
    let baseline_deg = (sx.is_finite() && sx > 1e-4).then(|| m.b.atan2(m.a).to_degrees());
    let det = (m.a * m.d - m.b * m.c).abs();
    let scale = if det.is_finite() && det > 1e-6 && sx > 1e-4 {
        det / sx
    } else if sy.is_finite() && sy > 1e-4 {
        sy
    } else if sx.is_finite() && sx > 1e-4 {
        sx
    } else {
        1.0
    };
    let effective = if raw > 0.0 && (raw * scale).is_finite() && raw * scale > 0.0 {
        raw * scale
    } else {
        raw
    };
    let shear_cos = if sx > 1e-4 && sy > 1e-4 {
        (m.a * m.c + m.b * m.d).abs() / (sx * sy)
    } else {
        0.0
    };
    CharMatrixMetrics {
        raw_font_size: FontSize::new(raw),
        effective_font_size: FontSize::new(effective),
        is_negative_font_size,
        baseline_deg,
        is_faux_italic: shear_cos >= 0.12,
    }
}

fn read_font_info(handle: *mut c_void, index: c_int, buf: &mut Vec<u8>) -> (String, FontFlags) {
    let mut flags: c_int = 0;
    // SAFETY: 首次传入容量，FPDFText_GetFontInfo 返回包含 NUL 的字节数。
    let needed = unsafe {
        ffi::FPDFText_GetFontInfo(
            handle,
            index,
            buf.as_mut_ptr().cast(),
            buf.len() as c_ulong,
            &mut flags,
        )
    } as usize;
    if needed == 0 {
        return (String::new(), FontFlags::default());
    }
    if needed > buf.len() {
        buf.resize(needed, 0);
        // SAFETY: 扩容后缓冲区足以容纳字体名与结尾 NUL。
        let retry = unsafe {
            ffi::FPDFText_GetFontInfo(
                handle,
                index,
                buf.as_mut_ptr().cast(),
                buf.len() as c_ulong,
                &mut flags,
            )
        } as usize;
        if retry == 0 || retry > buf.len() {
            return (String::new(), FontFlags::default());
        }
    }
    let slice = &buf[..needed.saturating_sub(1)];
    let name = String::from_utf8_lossy(slice)
        .trim_end_matches('\0')
        .to_string();
    (name, FontFlags::from_raw(flags.max(0) as u32))
}

fn read_rgba(
    handle: *mut c_void,
    index: c_int,
    getter: unsafe extern "C" fn(
        *mut c_void,
        c_int,
        *mut c_uint,
        *mut c_uint,
        *mut c_uint,
        *mut c_uint,
    ) -> c_int,
) -> Option<Rgba> {
    let (mut r, mut g, mut b, mut a) = (0_u32, 0_u32, 0_u32, 0_u32);
    let ok = unsafe { getter(handle, index, &mut r, &mut g, &mut b, &mut a) };
    (ok != 0).then(|| Rgba::from_u32_clamped(r, g, b, a))
}

fn read_render_mode(text_obj: *mut c_void) -> TextRenderMode {
    if text_obj.is_null() {
        return TextRenderMode::Fill;
    }
    // SAFETY: text_obj 非空且属于当前活动页面。
    match unsafe { ffi::FPDFTextObj_GetTextRenderMode(text_obj) } {
        0 => TextRenderMode::Fill,
        1 => TextRenderMode::Stroke,
        2 => TextRenderMode::FillStroke,
        3 => TextRenderMode::Invisible,
        4 => TextRenderMode::FillClip,
        5 => TextRenderMode::StrokeClip,
        6 => TextRenderMode::FillStrokeClip,
        7 => TextRenderMode::Clip,
        _ => TextRenderMode::Unknown,
    }
}

fn start_span(sample: CharSample, style: &CachedObjStyle) -> OpenSpan {
    let mut text = String::with_capacity(16);
    text.push(sample.ch);
    let is_horizontal_ltr = style.rotation.0.to_radians().cos() >= 0.7;
    let mut symbol_ends = if is_horizontal_ltr {
        Vec::with_capacity(17)
    } else {
        Vec::new()
    };
    if is_horizontal_ltr {
        symbol_ends.push(sample.bbox.left.0);
        symbol_ends.push(sample.bbox.right.0);
    }
    let mut glyph_boxes = Vec::with_capacity(16);
    glyph_boxes.push(sample.bbox);
    let span = TextSpan {
        text,
        bbox: sample.bbox,
        loose_bbox: sample.loose_bbox,
        origin: sample.origin,
        font_name: style.font_name.clone(),
        raw_font_size: style.raw_font_size,
        font_size: style.font_size,
        font_weight: style.font_weight,
        font_flags: style.font_flags,
        is_bold: style.is_bold,
        is_italic: style.is_italic,
        rotation: style.rotation,
        fill_color: style.fill_color,
        stroke_color: style.stroke_color,
        render_mode: style.render_mode,
        paint_order: style.paint_order,
        has_unicode_map_error: sample.has_unicode_map_error,
        is_generated: sample.is_generated,
        char_count: 1,
        symbol_ends,
        glyph_boxes,
        followed_by_space: false,
        ends_with_pdf_hyphen: sample.is_hyphen,
    };
    OpenSpan {
        span,
        last_origin: sample.origin,
        last_bbox: sample.bbox,
        last_loose_bbox: sample.loose_bbox,
        max_intra_loose_gap: 0.0,
        pending_spaces: 0,
        last_object: TextObjectId(style.object as usize),
    }
}

fn gap_bbox_between(prev: BBox, curr: BBox) -> BBox {
    let min_x = prev.left.0.min(curr.left.0);
    let max_x = prev.right.0.max(curr.right.0);
    let min_y = prev.bottom.0.min(curr.bottom.0);
    let max_y = prev.top.0.max(curr.top.0);
    if prev.right.0 <= curr.left.0 {
        BBox::new(prev.right.0, min_y, curr.left.0, max_y)
    } else if curr.right.0 <= prev.left.0 {
        BBox::new(curr.right.0, min_y, prev.left.0, max_y)
    } else if prev.top.0 <= curr.bottom.0 {
        BBox::new(min_x, prev.top.0, max_x, curr.bottom.0)
    } else if curr.top.0 <= prev.bottom.0 {
        BBox::new(min_x, curr.top.0, max_x, prev.bottom.0)
    } else {
        let (x0, y0) = prev.center();
        let (x1, y1) = curr.center();
        BBox::new(x0.0, y0.0, x1.0, y1.0)
    }
}

fn can_append_to_span(open: &OpenSpan, sample: &CharSample, style: &CachedObjStyle) -> bool {
    if open.pending_spaces > 1 {
        return false;
    }
    let s = &open.span;
    if s.font_name != style.font_name
        || (s.font_size.0 - style.font_size.0).abs() > 0.05
        || s.font_weight != style.font_weight
        || s.font_flags != style.font_flags
        || s.is_bold != style.is_bold
        || s.is_italic != style.is_italic
        || s.fill_color != style.fill_color
        || s.stroke_color != style.stroke_color
        || s.render_mode != style.render_mode
        || s.paint_order != style.paint_order
        || s.has_unicode_map_error != sample.has_unicode_map_error
        || s.is_generated != sample.is_generated
        || angle_diff(s.rotation.0, style.rotation.0) > 1.0
    {
        return false;
    }
    let em = s.font_size.0.max(4.0);
    let rad = s.rotation.0.to_radians();
    let (cos_a, sin_a) = (rad.cos(), rad.sin());
    let dx = sample.origin.0.0 - open.last_origin.0.0;
    let dy = sample.origin.1.0 - open.last_origin.1.0;
    let perp = (-dx * sin_a + dy * cos_a).abs();
    if perp > em * 0.2 {
        return false;
    }
    let along = dx * cos_a + dy * sin_a;
    if along < -em * 0.35 {
        return false;
    }
    if cos_a.abs().min(sin_a.abs()) > 0.15 {
        let max_along = if open.pending_spaces == 1 {
            em * 1.9
        } else {
            em * 1.45
        };
        return along <= max_along;
    }
    let gap = directional_gap(open.last_bbox, sample.bbox, cos_a, sin_a);
    if open.pending_spaces == 0 && !style.render_mode.is_invisible() {
        let has_distinct_loose =
            open.last_loose_bbox != open.last_bbox || sample.loose_bbox != sample.bbox;
        if has_distinct_loose {
            let loose_gap = directional_gap(open.last_loose_bbox, sample.loose_bbox, cos_a, sin_a);
            let min_word_loose_gap = (open.max_intra_loose_gap * 1.5).max(em * 0.095);
            if loose_gap >= min_word_loose_gap && gap >= em * 0.07 {
                return false;
            }
        }
    }
    let max_gap = if open.pending_spaces == 1 {
        em * 0.65
    } else {
        em * 0.35
    };
    gap >= -em * 0.35 && gap <= max_gap
}

fn directional_gap(prev: BBox, curr: BBox, cos_a: f32, sin_a: f32) -> f32 {
    if cos_a.abs() >= sin_a.abs() {
        if cos_a >= 0.0 {
            curr.left.0 - prev.right.0
        } else {
            prev.left.0 - curr.right.0
        }
    } else if sin_a >= 0.0 {
        curr.bottom.0 - prev.top.0
    } else {
        prev.bottom.0 - curr.top.0
    }
}

fn record_char_counts(counts: &mut CharMetrics, sample: &CharSample, style: &CachedObjStyle) {
    if sample.is_generated {
        return;
    }
    counts.total_chars += 1;
    let invisible = style.render_mode.is_invisible()
        || match style.render_mode {
            TextRenderMode::Fill | TextRenderMode::FillClip => style.fill_color.is_transparent(),
            TextRenderMode::Stroke | TextRenderMode::StrokeClip => {
                style.stroke_color.is_none_or(Rgba::is_transparent)
            }
            TextRenderMode::FillStroke | TextRenderMode::FillStrokeClip => {
                style.fill_color.is_transparent()
                    && style.stroke_color.is_none_or(Rgba::is_transparent)
            }
            _ => false,
        };
    if sample.has_unicode_map_error {
        counts.unicode_map_error_chars += 1;
        counts.non_whitespace_chars += 1;
        if invisible {
            counts.invisible_non_whitespace_chars += 1;
        } else {
            counts.visible_non_whitespace_chars += 1;
        }
        return;
    }
    if is_space_like(sample.ch) || sample.ch == '\r' || sample.ch == '\n' || sample.ch == '\t' {
        return;
    }
    counts.non_whitespace_chars += 1;
    if invisible {
        counts.invisible_non_whitespace_chars += 1;
    } else {
        counts.visible_non_whitespace_chars += 1;
    }
    if sample.ch == '\u{FFFD}' {
        counts.replacement_chars += 1;
    } else if is_pua(sample.ch) {
        counts.pua_chars += 1;
    } else if sample.ch.is_control() {
        counts.control_chars += 1;
    }
}

fn is_space_like(ch: char) -> bool {
    ch.is_whitespace() || matches!(ch, '\u{200B}' | '\u{FEFF}')
}

fn is_pua(ch: char) -> bool {
    let code = ch as u32;
    (0xE000..=0xF8FF).contains(&code)
        || (0xF0000..=0xFFFFD).contains(&code)
        || (0x100000..=0x10FFFD).contains(&code)
}

fn angle_diff(a: f32, b: f32) -> f32 {
    let diff = (a - b).abs() % 360.0;
    diff.min(360.0 - diff)
}

fn normalized_font_tail(name: &str) -> String {
    let tail = name.split_once('+').map_or(name, |(_, rhs)| rhs);
    tail.to_ascii_lowercase()
}

fn is_latex_cjk_regular_plane_font(name: &str) -> bool {
    if name_indicates_bold(name) {
        return false;
    }
    let tail = name
        .rsplit_once('+')
        .map_or(name, |(_, right)| right)
        .to_ascii_lowercase();
    for prefix in ["gbsnu", "gkaiu", "bsmiu", "bkaiu", "gbsn", "gkai", "cyberb"] {
        if let Some(rest) = tail.strip_prefix(prefix)
            && (rest.len() == 2 || rest.len() == 3)
            && rest.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return true;
        }
    }
    false
}

fn name_indicates_bold(name: &str) -> bool {
    let lower = normalized_font_tail(name);
    ["bold", "black", "heavy", "semibold", "demibold", "demi"]
        .iter()
        .any(|token| lower.contains(token))
        || lower.ends_with("-bd")
        || lower.ends_with("_bd")
        || lower.ends_with("-b")
}

fn name_indicates_italic(name: &str) -> bool {
    let lower = normalized_font_tail(name);
    ["italic", "oblique", "slanted"]
        .iter()
        .any(|token| lower.contains(token))
        || lower.ends_with("-it")
        || lower.ends_with("_it")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dummy_span(text: &str, font: &str) -> TextSpan {
        TextSpan {
            text: text.to_string(),
            bbox: BBox::new(0.0, 0.0, 50.0, 12.0),
            loose_bbox: BBox::new(0.0, 0.0, 50.0, 12.0),
            origin: (Pt(0.0), Pt(0.0)),
            font_name: font.to_string(),
            raw_font_size: FontSize::new(12.0),
            font_size: FontSize::new(12.0),
            font_weight: None,
            font_flags: FontFlags::default(),
            is_bold: false,
            is_italic: false,
            rotation: RotationDeg::normalized(0.0),
            fill_color: Rgba::BLACK,
            stroke_color: None,
            render_mode: TextRenderMode::Fill,
            paint_order: PaintOrder::default(),
            has_unicode_map_error: false,
            is_generated: false,
            char_count: text.chars().count(),
            symbol_ends: Vec::new(),
            glyph_boxes: Vec::new(),
            followed_by_space: false,
            ends_with_pdf_hyphen: false,
        }
    }

    #[test]
    fn faux_italic_shear_keeps_zero_rotation_and_true_height() {
        let m = ffi::FsMatrix {
            a: 10.499,
            b: 0.0,
            c: 3.591,
            d: 10.504,
            e: 0.0,
            f: 0.0,
        };
        let metrics = compute_matrix_metrics(1.0, Some(m));
        assert!((metrics.baseline_deg.unwrap()).abs() < 1e-3);
        assert!((metrics.effective_font_size.0 - 10.504).abs() < 1e-2);
        assert!(metrics.is_faux_italic);

        let rot90 = ffi::FsMatrix {
            a: 0.0,
            b: 10.0,
            c: -10.0,
            d: 0.0,
            e: 0.0,
            f: 0.0,
        };
        let r_metrics = compute_matrix_metrics(1.0, Some(rot90));
        assert!((r_metrics.baseline_deg.unwrap() - 90.0).abs() < 1e-3);
        assert!(!r_metrics.is_faux_italic);
    }

    #[test]
    fn recovers_caesar_plus29_shifted_spans() {
        let mut spans = vec![
            dummy_span("6HH\x03WKH\x035HVLGHQWLDO", "BrokenTT"),
            dummy_span("IRU", "BrokenTT"),
        ];
        let mut counts = CharMetrics {
            control_chars: 2,
            ..Default::default()
        };
        recover_caesar_shifted_spans(&mut spans, &mut counts);
        assert_eq!(spans[0].text, "See the Residential");
        assert_eq!(spans[1].text, "for");
        assert_eq!(counts.control_chars, 0);
    }

    #[test]
    fn recovers_calibri_ligatures_from_replacement_chars() {
        let mut spans = vec![dummy_span(
            "a\u{FFFD}end Mee\u{FFFD}ng Commi\u{FFFD}ee aircra\u{FFFD} Corpora\u{FFFD}on",
            "MBLQNK+Calibri",
        )];
        let mut counts = CharMetrics {
            replacement_chars: 5,
            ..Default::default()
        };
        recover_latin_unmapped_chars(&mut spans, &mut counts);
        assert_eq!(
            spans[0].text,
            "attend Meeting Committee aircraft Corporation"
        );
        assert_eq!(counts.replacement_chars, 0);
    }

    #[test]
    fn recovers_symbol_plus_minus_and_pssymbol_trademark() {
        assert_eq!(map_legacy_symbol("symbol", '\u{F0B1}'), Some('±'));
        assert_eq!(map_legacy_symbol("pssymbol", '\u{00D2}'), Some('®'));

        let mut prev = dummy_span("(FlowTriever", "GuardianTextEgyp-Regular");
        prev.bbox = BBox::new(10.0, 10.0, 60.0, 18.0);
        prev.origin = (Pt(10.0), Pt(10.0));
        let mut sym = dummy_span("\u{FFFD}", "PSSymbol");
        sym.bbox = BBox::new(60.5, 10.0, 65.0, 18.0);
        sym.origin = (Pt(60.5), Pt(10.0));
        let mut spans = vec![prev, sym];
        let mut counts = CharMetrics {
            replacement_chars: 1,
            ..Default::default()
        };
        recover_latin_unmapped_chars(&mut spans, &mut counts);
        assert_eq!(spans[1].text, "®");
        assert_eq!(counts.replacement_chars, 0);
    }

    #[test]
    fn recovers_extended_ligature_patterns() {
        let mut spans = vec![dummy_span(
            "compe\u{FFFD}tive fi\u{FFFD}h li\u{FFFD}gation dis\u{FFFD}nct Microso\u{FFFD} Hewle\u{FFFD} So\u{FFFD}Bank",
            "MBLQNK+Calibri",
        )];
        let mut counts = CharMetrics {
            replacement_chars: 7,
            ..Default::default()
        };
        recover_latin_unmapped_chars(&mut spans, &mut counts);
        assert_eq!(
            spans[0].text,
            "competitive fifth litigation distinct Microsoft Hewlett SoftBank"
        );
        assert_eq!(counts.replacement_chars, 0);
    }

    #[test]
    fn recovers_consecutive_and_unicode_ligature_context() {
        let mut spans = vec![dummy_span(
            "compe\u{FFFD}\u{FFFD}ve en\u{FFFD}\u{FFFD}es ini\u{FFFD}a\u{FFFD}ves a\u{FFFD}en\u{FFFD}on ra\u{FFFD}\u{FB01}cation \u{FB01}\u{FFFD}h ar\u{FFFD}cles",
            "MBLQNK+Calibri",
        )];
        let mut counts = CharMetrics {
            replacement_chars: 11,
            ..Default::default()
        };
        recover_latin_unmapped_chars(&mut spans, &mut counts);
        assert_eq!(
            spans[0].text,
            "competitive entities initiatives attention rati\u{FB01}cation \u{FB01}fth articles"
        );
        assert_eq!(counts.replacement_chars, 0);

        // Multi-span split case: "a" + U+FFFD + "en" + U+FFFD + "on" -> "attention"
        let mut split_spans = vec![
            dummy_span("a", "MBLQNK+Calibri"),
            dummy_span("\u{FFFD}", "MBLQNK+Calibri"),
            dummy_span("en", "MBLQNK+Calibri"),
            dummy_span("\u{FFFD}", "MBLQNK+Calibri"),
            dummy_span("on", "MBLQNK+Calibri"),
        ];
        let mut x = 10.0_f32;
        for s in &mut split_spans {
            let w = (s.text.chars().count() as f32) * 5.0;
            s.bbox = BBox::new(x, 10.0, x + w, 20.0);
            s.origin = (Pt(x), Pt(10.0));
            x += w;
        }
        let mut split_counts = CharMetrics {
            replacement_chars: 2,
            ..Default::default()
        };
        recover_latin_unmapped_chars(&mut split_spans, &mut split_counts);
        let joined: String = split_spans.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(joined, "attention");
        assert_eq!(split_counts.replacement_chars, 0);

        // Overlapping decomposed 'f'+'i' ligature spans before U+FFFD + "h" -> "fifth"
        let mut fifth_spans = vec![
            dummy_span("f", "MBLQNK+Calibri"),
            dummy_span("i", "MBLQNK+Calibri"),
            dummy_span("\u{FFFD}", "MBLQNK+Calibri"),
            dummy_span("h", "MBLQNK+Calibri"),
        ];
        fifth_spans[0].bbox = BBox::new(10.0, 10.0, 16.0, 20.0);
        fifth_spans[0].origin = (Pt(10.0), Pt(10.0));
        fifth_spans[1].bbox = BBox::new(10.0, 10.0, 16.0, 20.0);
        fifth_spans[1].origin = (Pt(10.0), Pt(10.0));
        fifth_spans[2].bbox = BBox::new(16.0, 10.0, 21.0, 20.0);
        fifth_spans[2].origin = (Pt(16.0), Pt(10.0));
        fifth_spans[3].bbox = BBox::new(21.0, 10.0, 26.0, 20.0);
        fifth_spans[3].origin = (Pt(21.0), Pt(10.0));
        let mut fifth_counts = CharMetrics {
            replacement_chars: 1,
            ..Default::default()
        };
        recover_latin_unmapped_chars(&mut fifth_spans, &mut fifth_counts);
        let joined_fifth: String = fifth_spans.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(joined_fifth, "fifth");
        assert_eq!(fifth_counts.replacement_chars, 0);

        // Partial-span context concat: "ar" + "\u{FFFD}f" + "i" + "cial" -> "artificial"
        let mut art_spans = vec![
            dummy_span("ar", "AWHBVQ+Calibri"),
            dummy_span("\u{FFFD}f", "MBLQNK+Calibri"),
            dummy_span("i", "MBLQNK+Calibri"),
            dummy_span("cial", "AWHBVQ+Calibri"),
        ];
        art_spans[0].bbox = BBox::new(10.0, 10.0, 20.0, 20.0);
        art_spans[0].origin = (Pt(10.0), Pt(10.0));
        art_spans[1].bbox = BBox::new(20.0, 10.0, 29.0, 20.0);
        art_spans[1].origin = (Pt(20.0), Pt(10.0));
        art_spans[2].bbox = BBox::new(24.0, 10.0, 29.0, 20.0);
        art_spans[2].origin = (Pt(24.0), Pt(10.0));
        art_spans[3].bbox = BBox::new(29.0, 10.0, 45.0, 20.0);
        art_spans[3].origin = (Pt(29.0), Pt(10.0));
        let mut art_counts = CharMetrics {
            replacement_chars: 1,
            ..Default::default()
        };
        recover_latin_unmapped_chars(&mut art_spans, &mut art_counts);
        let joined_art: String = art_spans.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(joined_art, "artificial");
        assert_eq!(art_counts.replacement_chars, 0);
    }

    #[test]
    fn close_repeated_letters_are_not_duplicate_overprints() {
        let style = CachedObjStyle {
            object: std::ptr::null_mut(),
            font_name: "CMR10".to_string(),
            raw_font_size: FontSize::new(12.0),
            font_size: FontSize::new(12.0),
            font_flags: FontFlags::default(),
            font_weight: None,
            is_bold: false,
            is_italic: false,
            rotation: RotationDeg::normalized(0.0),
            fill_color: Rgba::BLACK,
            stroke_color: None,
            render_mode: TextRenderMode::Fill,
            paint_order: PaintOrder::default(),
        };
        let mut collector = SpanCollector::new();
        for x in [100.0, 101.5] {
            collector.push_char(
                CharSample {
                    ch: 'f',
                    bbox: BBox::new(x, 10.0, x + 3.0, 22.0),
                    loose_bbox: BBox::new(x, 10.0, x + 3.0, 22.0),
                    origin: (Pt(x), Pt(12.0)),
                    is_generated: false,
                    is_hyphen: false,
                    has_unicode_map_error: false,
                },
                &style,
            );
        }
        // An actual second painting of the last glyph is still removed.
        let overprint_style = CachedObjStyle {
            object: std::ptr::dangling_mut(),
            ..style.clone()
        };
        collector.push_char(
            CharSample {
                ch: 'f',
                bbox: BBox::new(101.5, 10.0, 104.5, 22.0),
                loose_bbox: BBox::new(101.5, 10.0, 104.5, 22.0),
                origin: (Pt(101.5), Pt(12.0)),
                is_generated: false,
                is_hyphen: false,
                has_unicode_map_error: false,
            },
            &overprint_style,
        );
        let (spans, counts) = collector.finish();
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].text, "ff");
        assert_eq!(counts.total_chars, 2);
    }

    #[test]
    fn deduplicates_zero_width_math_phantom_chars() {
        let mut collector = SpanCollector::new();
        let style = CachedObjStyle {
            object: std::ptr::null_mut(),
            font_name: "CambriaMath".to_string(),
            raw_font_size: FontSize::new(12.0),
            font_size: FontSize::new(12.0),
            font_flags: FontFlags::default(),
            font_weight: None,
            is_bold: false,
            is_italic: false,
            rotation: RotationDeg::normalized(0.0),
            fill_color: Rgba::BLACK,
            stroke_color: None,
            render_mode: TextRenderMode::Fill,
            paint_order: PaintOrder::default(),
        };
        collector.push_char(
            CharSample {
                ch: '𝑏',
                bbox: BBox::new(100.0, 10.0, 106.5, 22.0),
                loose_bbox: BBox::new(100.0, 10.0, 106.5, 22.0),
                origin: (Pt(100.0), Pt(12.0)),
                is_generated: false,
                is_hyphen: false,
                has_unicode_map_error: false,
            },
            &style,
        );
        collector.push_char(
            CharSample {
                ch: '𝑏',
                bbox: BBox::new(106.5, 10.0, 106.5, 22.0),
                loose_bbox: BBox::new(106.5, 10.0, 106.5, 22.0),
                origin: (Pt(106.5), Pt(12.0)),
                is_generated: false,
                is_hyphen: false,
                has_unicode_map_error: false,
            },
            &style,
        );
        let (spans, _) = collector.finish();
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].text, "𝑏");
    }

    #[test]
    fn tex_extension_fonts_recover_operators_without_rewriting_latin_text() {
        for font in ["cmex10", "lmmathextension10-regular", "tex_cm_ex"] {
            assert_eq!(map_tex_extension_symbol(font, 'X'), Some('∑'));
            assert_eq!(map_tex_extension_symbol(font, 'Y'), Some('∏'));
            assert_eq!(map_tex_extension_symbol(font, 'Z'), Some('∫'));
            assert_eq!(map_tex_extension_symbol(font, '\u{10}'), Some('('));
            assert_eq!(map_tex_extension_symbol(font, 'p'), Some('√'));
        }
        assert_eq!(map_tex_extension_symbol("arial", 'X'), None);
        assert_eq!(map_tex_extension_symbol("cmr10", 'P'), None);
        assert_eq!(map_tex_extension_symbol("cmex10", '\u{fffd}'), None);
    }

    #[test]
    fn maps_adobe_symbol_math_operators_and_founder_pua() {
        assert_eq!(map_legacy_symbol("symbol", '\u{F03D}'), Some('='));
        assert_eq!(map_legacy_symbol("symbol", '\u{F02B}'), Some('+'));
        assert_eq!(map_legacy_symbol("symbol", '\u{F05C}'), Some('∴'));
        assert_eq!(map_legacy_symbol("symbol", '\u{F05E}'), Some('⊥'));
        assert_eq!(map_legacy_symbol("symbol", '\u{F0D0}'), Some('∠'));
        assert_eq!(map_legacy_symbol("symbolmt", '\u{F0A2}'), Some('′'));
        assert_eq!(map_legacy_symbol("symbol", '\u{F070}'), Some('π'));
        assert_eq!(map_legacy_symbol("e-bz", '\u{1001B0}'), Some('.'));
        assert_eq!(map_legacy_symbol("e-hz", '\u{1001B3}'), Some('\''));
        assert_eq!(map_legacy_symbol("e-bz", '\u{1001BA}'), Some('…'));
        assert_eq!(map_legacy_symbol("symbol", '³'), Some('≥'));
        assert_eq!(map_legacy_symbol("symbol", '´'), Some('×'));
        assert_eq!(map_legacy_symbol("symbol", 'æ'), Some('⎛'));
        assert_eq!(map_legacy_symbol("symbol", 'ö'), Some('⎞'));
        assert_eq!(map_legacy_symbol("symbol", 'ç'), Some('⎜'));
        assert_eq!(map_legacy_symbol("symbol", 'è'), Some('⎝'));
        assert_eq!(map_legacy_symbol("symbol", 'ø'), Some('⎠'));
        assert_eq!(map_legacy_symbol_with_error("symbol", '÷', false), None);
        assert_eq!(map_legacy_symbol_with_error("symbol", '÷', true), Some('⎟'));
    }

    #[test]
    fn normalizes_fullwidth_ascii_while_preserving_cjk_punctuation() {
        // Pure Latin page encoded in fullwidth ASCII
        let mut latin_spans = vec![
            dummy_span("Ｔａｂｌｅ １０．８ Ｃｈｉｎａ'ｓ ＦＤＩ", "E-HZ"),
            dummy_span("（", "E-FZ"),
            dummy_span("Ｒｅｇｉｏｎｓ", "E-HZ"),
            dummy_span("），", "E-FZ"),
        ];
        normalize_fullwidth_ascii_spans(&mut latin_spans);
        assert_eq!(latin_spans[0].text, "Table 10.8 China's FDI");
        assert_eq!(latin_spans[1].text, "(");
        assert_eq!(latin_spans[2].text, "Regions");
        assert_eq!(latin_spans[3].text, "),");

        // Mixed Chinese prose: normalize numbers/units, keep Chinese punctuation
        let mut cjk_spans = vec![dummy_span(
            "占比５４．３％；表６－３－２（单位：ｋｍ／ｋｍ２），结束。",
            "E-BZ",
        )];
        normalize_fullwidth_ascii_spans(&mut cjk_spans);
        assert_eq!(
            cjk_spans[0].text,
            "占比54.3%；表6-3-2（单位：km/km2），结束。"
        );
    }
}
