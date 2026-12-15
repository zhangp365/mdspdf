use super::{ffi, geom::PageGeometry, handles::TextPage};
use crate::{
    model::{
        BBox, FontFlags, FontSize, PaintOrder, Pt, Rgba, RotationDeg, TextRenderMode, TextSpan,
    },
    scan::CharMetrics,
};
use std::{
    collections::HashMap,
    ffi::{c_int, c_uint, c_ulong, c_void},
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
    pending_spaces: usize,
}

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
        open.span.ends_with_pdf_hyphen = sample.is_hyphen;
        open.last_origin = sample.origin;
        open.last_bbox = sample.bbox;
        open.pending_spaces = 0;
    }

    fn finish(mut self) -> (Vec<TextSpan>, CharMetrics) {
        self.flush();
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
    text_page: &TextPage<'_>,
    geometry: &PageGeometry,
    text_paint_orders: &HashMap<usize, PaintOrder>,
) -> (Vec<TextSpan>, CharMetrics) {
    let handle = text_page.handle.as_ptr();
    // SAFETY: text_page 在会话锁内有效。
    let count = unsafe { ffi::FPDFText_CountChars(handle) };
    if count <= 0 {
        return (Vec::new(), CharMetrics::default());
    }
    let mut collector = SpanCollector::new();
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
        let (sample, consumed) =
            read_char_sample(handle, index, count, raw_code, is_generated, geometry);
        // SAFETY: index 在 0..count 范围内。
        let text_obj = unsafe { ffi::FPDFText_GetTextObject(handle, index) };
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
        collector.push_char(sample, style);
        index += consumed;
    }
    collector.finish()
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
    let is_bold = font_weight.is_some_and(|w| w >= 600)
        || font_flags.is_force_bold()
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
        pending_spaces: 0,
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
    let gap = directional_gap(open.last_bbox, sample.bbox, cos_a, sin_a);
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
}
