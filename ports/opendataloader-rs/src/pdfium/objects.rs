use super::{
    ffi,
    geom::{Affine2D, PageGeometry, bbox_from_points},
    handles::Page,
};
use crate::model::{BBox, FilledRect, ImageBox, LineOrientation, PaintOrder, Pt, Rgba, VectorLine};
use std::{
    collections::HashMap,
    ffi::{c_int, c_uint, c_ulong, c_void},
};

const MAX_FORM_DEPTH: usize = 16;
const MIN_LINE_LENGTH: f32 = 1.0;
const MAX_FILLED_LINE_THICKNESS: f32 = 5.0;
const MAX_BULLET_ART_PT: f32 = 12.0;
const AXIS_TOLERANCE: f32 = 0.5;
const AXIS_SLOPE_RATIO: f32 = 0.02;

pub(super) struct ExtractedObjects {
    pub lines: Vec<VectorLine>,
    pub rects: Vec<FilledRect>,
    pub line_arts: Vec<BBox>,
    pub images: Vec<ImageBox>,
    pub text_paint_orders: HashMap<usize, PaintOrder>,
    next_paint_order: u32,
}

impl ExtractedObjects {
    fn next_order(&mut self) -> PaintOrder {
        self.next_paint_order = self.next_paint_order.saturating_add(1);
        PaintOrder::new(self.next_paint_order)
    }
}

pub(super) fn extract_page_objects(page: &Page<'_>, geometry: &PageGeometry) -> ExtractedObjects {
    let mut out = ExtractedObjects {
        lines: Vec::new(),
        rects: Vec::new(),
        line_arts: Vec::new(),
        images: Vec::new(),
        text_paint_orders: HashMap::new(),
        next_paint_order: 0,
    };
    let page_handle = page.handle.as_ptr();
    // SAFETY: page 在会话锁内有效。
    let count = unsafe { ffi::FPDFPage_CountObjects(page_handle) };
    if count <= 0 {
        return out;
    }
    let page_area = geometry.effective_box().area();
    let mut subpath = Vec::with_capacity(8);
    for index in 0..count {
        // SAFETY: index 处于 0..count 有效范围内。
        let obj = unsafe { ffi::FPDFPage_GetObject(page_handle, index) };
        visit_object(
            obj,
            Affine2D::IDENTITY,
            0,
            geometry,
            page_area,
            &mut subpath,
            &mut out,
        );
    }
    out
}

fn visit_object(
    obj: *mut c_void,
    parent_ctm: Affine2D,
    depth: usize,
    geometry: &PageGeometry,
    page_area: f32,
    subpath: &mut Vec<(f32, f32)>,
    out: &mut ExtractedObjects,
) {
    if obj.is_null() || depth > MAX_FORM_DEPTH || !is_object_active(obj) {
        return;
    }
    // SAFETY: obj 非空且属于活动页面。
    match unsafe { ffi::FPDFPageObj_GetType(obj) } {
        ffi::FPDF_PAGEOBJ_TEXT => {
            let order = out.next_order();
            out.text_paint_orders.insert(obj as usize, order);
        }
        ffi::FPDF_PAGEOBJ_PATH => {
            let order = out.next_order();
            extract_path_object(obj, parent_ctm, geometry, order, subpath, out);
        }
        ffi::FPDF_PAGEOBJ_IMAGE => {
            let order = out.next_order();
            if let Some(image) = extract_image_object(obj, parent_ctm, geometry, page_area, order) {
                out.images.push(image);
            }
        }
        ffi::FPDF_PAGEOBJ_SHADING => {
            let order = out.next_order();
            if let Some(rect) = extract_shading_object(obj, parent_ctm, geometry, order) {
                out.rects.push(rect);
            }
        }
        ffi::FPDF_PAGEOBJ_FORM => {
            let form_ctm = parent_ctm.concat(read_object_matrix(obj));
            // SAFETY: obj 为有效的 FORM 对象。
            let count = unsafe { ffi::FPDFFormObj_CountObjects(obj) };
            for index in 0..count.max(0) {
                // SAFETY: index 处于表单对象有效范围内。
                let child = unsafe { ffi::FPDFFormObj_GetObject(obj, index as c_ulong) };
                visit_object(
                    child,
                    form_ctm,
                    depth + 1,
                    geometry,
                    page_area,
                    subpath,
                    out,
                );
            }
        }
        _ => {}
    }
}

fn is_object_active(obj: *mut c_void) -> bool {
    let mut active: c_int = 1;
    // SAFETY: obj 非空且处于会话锁内。
    if unsafe { ffi::FPDFPageObj_GetIsActive(obj, &mut active) } == 0 {
        return true;
    }
    active != 0
}

fn read_object_matrix(obj: *mut c_void) -> Affine2D {
    let mut matrix = ffi::FsMatrix::default();
    // SAFETY: obj 非空且 matrix 指针合法。
    if unsafe { ffi::FPDFPageObj_GetMatrix(obj, &mut matrix) } != 0 {
        Affine2D::from_fs(matrix)
    } else {
        Affine2D::IDENTITY
    }
}

fn extract_image_object(
    obj: *mut c_void,
    parent_ctm: Affine2D,
    geometry: &PageGeometry,
    page_area: f32,
    paint_order: PaintOrder,
) -> Option<ImageBox> {
    let (mut left, mut bottom, mut right, mut top) = (0.0_f32, 0.0_f32, 0.0_f32, 0.0_f32);
    // SAFETY: obj 为图像对象，四个输出指针独立合法。
    if unsafe { ffi::FPDFPageObj_GetBounds(obj, &mut left, &mut bottom, &mut right, &mut top) } == 0
    {
        return None;
    }
    let local = BBox::new(left, bottom, right, top);
    let page_space = parent_ctm.transform_bbox(local);
    let bbox = geometry.map_bbox(page_space);
    if bbox.is_empty() {
        return None;
    }
    let (mut pixel_width, mut pixel_height) = (0_u32, 0_u32);
    // SAFETY: obj 为图像对象，输出指针独立合法。
    unsafe { ffi::FPDFImageObj_GetImagePixelSize(obj, &mut pixel_width, &mut pixel_height) };
    // SAFETY: obj 在会话锁内有效。
    let has_transparency = unsafe { ffi::FPDFPageObj_HasTransparency(obj) } != 0;
    let visible_area = bbox.overlap_area(geometry.effective_box());
    let area_ratio = if page_area > 0.0 {
        (visible_area / page_area).clamp(0.0, 1.0)
    } else {
        0.0
    };
    Some(ImageBox {
        bbox,
        pixel_width,
        pixel_height,
        area_ratio,
        has_transparency,
        paint_order,
    })
}

fn extract_shading_object(
    obj: *mut c_void,
    parent_ctm: Affine2D,
    geometry: &PageGeometry,
    paint_order: PaintOrder,
) -> Option<FilledRect> {
    let (mut left, mut bottom, mut right, mut top) = (0.0_f32, 0.0_f32, 0.0_f32, 0.0_f32);
    if unsafe { ffi::FPDFPageObj_GetBounds(obj, &mut left, &mut bottom, &mut right, &mut top) } == 0
    {
        return None;
    }
    let bbox = geometry.map_bbox(parent_ctm.transform_bbox(BBox::new(left, bottom, right, top)));
    if bbox.is_empty() {
        return None;
    }
    Some(FilledRect {
        bbox,
        fill_color: Rgba::TRANSPARENT,
        paint_order,
        is_exact_rect: false,
        color_uncertain: true,
    })
}

fn extract_path_object(
    obj: *mut c_void,
    parent_ctm: Affine2D,
    geometry: &PageGeometry,
    paint_order: PaintOrder,
    subpath: &mut Vec<(f32, f32)>,
    out: &mut ExtractedObjects,
) {
    let (mut fill_mode, mut stroke_flag) = (0_i32, 0_i32);
    // SAFETY: obj 为路径对象，输出指针独立合法。
    if unsafe { ffi::FPDFPath_GetDrawMode(obj, &mut fill_mode, &mut stroke_flag) } == 0 {
        return;
    }
    let filled = fill_mode != ffi::FPDF_FILLMODE_NONE;
    let stroked = stroke_flag != 0;
    if !filled && !stroked {
        return;
    }
    // SAFETY: obj 为路径对象。
    let seg_count = unsafe { ffi::FPDFPath_CountSegments(obj) };
    if seg_count <= 0 {
        return;
    }
    let full_ctm = parent_ctm.concat(read_object_matrix(obj));
    let fill_color = if filled {
        read_obj_rgba(obj, ffi::FPDFPageObj_GetFillColor).unwrap_or(Rgba::BLACK)
    } else {
        Rgba::TRANSPARENT
    };
    let (stroke_color, stroke_width, is_dashed) = if stroked {
        let color = read_obj_rgba(obj, ffi::FPDFPageObj_GetStrokeColor).unwrap_or(Rgba::BLACK);
        let width = read_stroke_width(obj);
        // SAFETY: obj 为路径对象。
        let dashed = unsafe { ffi::FPDFPageObj_GetDashCount(obj) } > 0;
        (color, width, dashed)
    } else {
        (Rgba::TRANSPARENT, 0.0, false)
    };
    let style = PathDrawStyle {
        filled: filled && !fill_color.is_transparent(),
        stroked: stroked && !stroke_color.is_transparent(),
        fill_color,
        stroke_color,
        stroke_width,
        is_dashed,
        paint_order,
    };
    if !style.filled && !style.stroked {
        return;
    }
    walk_path_segments(obj, seg_count, full_ctm, geometry, style, subpath, out);
}

#[derive(Clone, Copy)]
struct PathDrawStyle {
    filled: bool,
    stroked: bool,
    fill_color: Rgba,
    stroke_color: Rgba,
    stroke_width: f32,
    is_dashed: bool,
    paint_order: PaintOrder,
}

struct PathSegmentSample {
    kind: c_int,
    point: (f32, f32),
    closes: bool,
}

fn read_path_segment(obj: *mut c_void, index: c_int, ctm: Affine2D) -> Option<PathSegmentSample> {
    // SAFETY: index 处于 0..seg_count。
    let seg = unsafe { ffi::FPDFPath_GetPathSegment(obj, index) };
    if seg.is_null() {
        return None;
    }
    // SAFETY: seg 非空且属于有效路径。
    let kind = unsafe { ffi::FPDFPathSegment_GetType(seg) };
    let (mut raw_x, mut raw_y) = (0.0_f32, 0.0_f32);
    // SAFETY: seg 非空且输出指针独立合法。
    if unsafe { ffi::FPDFPathSegment_GetPoint(seg, &mut raw_x, &mut raw_y) } == 0 {
        return None;
    }
    // SAFETY: seg 非空。
    let closes = unsafe { ffi::FPDFPathSegment_GetClose(seg) } != 0;
    Some(PathSegmentSample {
        kind,
        point: ctm.transform_point(raw_x, raw_y),
        closes,
    })
}

fn walk_path_segments(
    obj: *mut c_void,
    seg_count: c_int,
    ctm: Affine2D,
    geometry: &PageGeometry,
    style: PathDrawStyle,
    subpath: &mut Vec<(f32, f32)>,
    out: &mut ExtractedObjects,
) {
    subpath.clear();
    let mut subpath_has_curve = false;
    let mut subpath_closed = false;
    for index in 0..seg_count {
        let Some(seg) = read_path_segment(obj, index, ctm) else {
            continue;
        };
        if seg.kind == ffi::FPDF_SEGMENT_MOVETO {
            flush_subpath(
                subpath,
                subpath_closed,
                subpath_has_curve,
                geometry,
                style,
                out,
            );
            subpath.clear();
            subpath_has_curve = false;
            subpath_closed = false;
            subpath.push(seg.point);
        } else if seg.kind == ffi::FPDF_SEGMENT_LINETO {
            if let Some(&prev) = subpath.last()
                && style.stroked
            {
                push_stroked_segment(prev, seg.point, ctm, geometry, style, out);
            }
            subpath.push(seg.point);
        } else if seg.kind == ffi::FPDF_SEGMENT_BEZIERTO {
            subpath_has_curve = true;
            subpath.push(seg.point);
        }
        if seg.closes {
            if style.stroked
                && subpath.len() >= 2
                && let (Some(&last), Some(&first)) = (subpath.last(), subpath.first())
            {
                push_stroked_segment(last, first, ctm, geometry, style, out);
            }
            subpath_closed = true;
        }
    }
    flush_subpath(
        subpath,
        subpath_closed,
        subpath_has_curve,
        geometry,
        style,
        out,
    );
}

fn flush_subpath(
    subpath: &[(f32, f32)],
    closed: bool,
    has_curve: bool,
    geometry: &PageGeometry,
    style: PathDrawStyle,
    out: &mut ExtractedObjects,
) {
    if subpath.len() < 3 {
        return;
    }
    let raw_bbox = bbox_from_points(subpath);
    let bbox = geometry.map_bbox(raw_bbox);
    if bbox.is_empty() {
        return;
    }
    let width = bbox.width().0;
    let height = bbox.height().0;
    let is_small_bullet_art = width >= MIN_LINE_LENGTH
        && height >= MIN_LINE_LENGTH
        && width <= MAX_BULLET_ART_PT
        && height <= MAX_BULLET_ART_PT;
    if !style.filled {
        if style.stroked
            && (is_small_bullet_art
                || (has_curve && (width > MAX_BULLET_ART_PT || height > MAX_BULLET_ART_PT)))
        {
            out.line_arts.push(bbox);
        }
        return;
    }
    push_filled_subpath(
        subpath,
        closed,
        has_curve,
        bbox,
        is_small_bullet_art,
        style,
        out,
    );
}

fn push_filled_subpath(
    subpath: &[(f32, f32)],
    closed: bool,
    has_curve: bool,
    bbox: BBox,
    is_small_bullet_art: bool,
    style: PathDrawStyle,
    out: &mut ExtractedObjects,
) {
    let width = bbox.width().0;
    let height = bbox.height().0;
    if !has_curve
        && height <= MAX_FILLED_LINE_THICKNESS
        && width >= MIN_LINE_LENGTH
        && width >= height * 2.0
    {
        let mid_y = (bbox.bottom.0 + bbox.top.0) * 0.5;
        out.lines.push(VectorLine {
            start: (bbox.left, Pt(mid_y)),
            end: (bbox.right, Pt(mid_y)),
            thickness: Pt(height.max(0.1)),
            orientation: LineOrientation::Horizontal,
            color: style.fill_color,
            is_dashed: false,
            is_stroked: false,
        });
    } else if !has_curve
        && width <= MAX_FILLED_LINE_THICKNESS
        && height >= MIN_LINE_LENGTH
        && height >= width * 2.0
    {
        let mid_x = (bbox.left.0 + bbox.right.0) * 0.5;
        out.lines.push(VectorLine {
            start: (Pt(mid_x), bbox.bottom),
            end: (Pt(mid_x), bbox.top),
            thickness: Pt(width.max(0.1)),
            orientation: LineOrientation::Vertical,
            color: style.fill_color,
            is_dashed: false,
            is_stroked: false,
        });
    } else if width > MAX_FILLED_LINE_THICKNESS && height > MAX_FILLED_LINE_THICKNESS {
        out.rects.push(FilledRect {
            bbox,
            fill_color: style.fill_color,
            paint_order: style.paint_order,
            is_exact_rect: is_axis_aligned_rect(subpath, closed, has_curve),
            color_uncertain: style.fill_color.a < 255,
        });
        if is_small_bullet_art {
            out.line_arts.push(bbox);
        }
    } else if is_small_bullet_art {
        out.line_arts.push(bbox);
    }
}

fn is_axis_aligned_rect(subpath: &[(f32, f32)], closed: bool, has_curve: bool) -> bool {
    if has_curve {
        return false;
    }
    let mut pts = subpath;
    if pts.len() >= 2 {
        let first = pts[0];
        let last = pts[pts.len() - 1];
        if (first.0 - last.0).abs() <= AXIS_TOLERANCE && (first.1 - last.1).abs() <= AXIS_TOLERANCE
        {
            pts = &pts[..pts.len() - 1];
        } else if !closed {
            return false;
        }
    }
    if pts.len() != 4 {
        return false;
    }
    let mut prev_horizontal: Option<bool> = None;
    for i in 0..4 {
        let a = pts[i];
        let b = pts[(i + 1) % 4];
        let dx = (a.0 - b.0).abs();
        let dy = (a.1 - b.1).abs();
        let is_horiz = dy <= AXIS_TOLERANCE && dx > AXIS_TOLERANCE;
        let is_vert = dx <= AXIS_TOLERANCE && dy > AXIS_TOLERANCE;
        if !is_horiz && !is_vert {
            return false;
        }
        if prev_horizontal == Some(is_horiz) {
            return false;
        }
        prev_horizontal = Some(is_horiz);
    }
    true
}

fn push_stroked_segment(
    p0: (f32, f32),
    p1: (f32, f32),
    ctm: Affine2D,
    geometry: &PageGeometry,
    style: PathDrawStyle,
    out: &mut ExtractedObjects,
) {
    let a = geometry.map_point(p0.0, p0.1);
    let b = geometry.map_point(p1.0, p1.1);
    let dx = (b.0.0 - a.0.0).abs();
    let dy = (b.1.0 - a.1.0).abs();
    if dx >= MIN_LINE_LENGTH && dy <= AXIS_TOLERANCE && dy <= dx * AXIS_SLOPE_RATIO {
        let (x0, x1) = if a.0.0 <= b.0.0 {
            (a.0, b.0)
        } else {
            (b.0, a.0)
        };
        let mid_y = Pt((a.1.0 + b.1.0) * 0.5);
        let scale = if geometry.rotation_steps % 2 == 1 {
            ctm.scale_for_vertical()
        } else {
            ctm.scale_for_horizontal()
        };
        out.lines.push(VectorLine {
            start: (x0, mid_y),
            end: (x1, mid_y),
            thickness: Pt((style.stroke_width * scale).max(0.1)),
            orientation: LineOrientation::Horizontal,
            color: style.stroke_color,
            is_dashed: style.is_dashed,
            is_stroked: true,
        });
    } else if dy >= MIN_LINE_LENGTH && dx <= AXIS_TOLERANCE && dx <= dy * AXIS_SLOPE_RATIO {
        let (y0, y1) = if a.1.0 <= b.1.0 {
            (a.1, b.1)
        } else {
            (b.1, a.1)
        };
        let mid_x = Pt((a.0.0 + b.0.0) * 0.5);
        let scale = if geometry.rotation_steps % 2 == 1 {
            ctm.scale_for_horizontal()
        } else {
            ctm.scale_for_vertical()
        };
        out.lines.push(VectorLine {
            start: (mid_x, y0),
            end: (mid_x, y1),
            thickness: Pt((style.stroke_width * scale).max(0.1)),
            orientation: LineOrientation::Vertical,
            color: style.stroke_color,
            is_dashed: style.is_dashed,
            is_stroked: true,
        });
    }
}

fn read_obj_rgba(
    obj: *mut c_void,
    getter: unsafe extern "C" fn(
        *mut c_void,
        *mut c_uint,
        *mut c_uint,
        *mut c_uint,
        *mut c_uint,
    ) -> c_int,
) -> Option<Rgba> {
    let (mut r, mut g, mut b, mut a) = (0_u32, 0_u32, 0_u32, 0_u32);
    // SAFETY: obj 非空，输出指针独立合法。
    let ok = unsafe { getter(obj, &mut r, &mut g, &mut b, &mut a) };
    (ok != 0).then(|| Rgba::from_u32_clamped(r, g, b, a))
}

fn read_stroke_width(obj: *mut c_void) -> f32 {
    let mut width = 1.0_f32;
    // SAFETY: obj 为路径对象，width 指针合法。
    if unsafe { ffi::FPDFPageObj_GetStrokeWidth(obj, &mut width) } != 0
        && width.is_finite()
        && width > 0.0
    {
        width
    } else {
        1.0
    }
}
