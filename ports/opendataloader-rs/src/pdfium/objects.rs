use super::{
    ffi,
    geom::{Affine2D, PageGeometry, bbox_from_points},
    handles::Page,
};
use crate::model::{
    BBox, FillGeometry, FillRule, FilledRect, ImageBox, ImageFingerprint, ImageOrigin, ImageSlot,
    LineOrientation, PaintOrder, PolygonPath, Pt, Rgba, VectorLine,
};
use std::{
    collections::HashMap,
    ffi::{c_int, c_uint, c_ulong, c_void},
};

mod filled_rules;
pub(super) mod raster_rules;
pub(super) mod vector_marks;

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
    pub vector_marks: Vec<vector_marks::VectorMark>,
    pub raster_rules: Vec<raster_rules::RasterRules>,
    next_paint_order: u32,
    next_image_slot: u32,
}

impl ExtractedObjects {
    fn next_order(&mut self) -> PaintOrder {
        self.next_paint_order = self.next_paint_order.saturating_add(1);
        PaintOrder::new(self.next_paint_order)
    }

    fn next_slot(&mut self) -> ImageSlot {
        let slot = ImageSlot::new(self.next_image_slot);
        self.next_image_slot = self.next_image_slot.saturating_add(1);
        slot
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct ClipRegion {
    rect: Option<BBox>,
    non_rect: bool,
    is_empty: bool,
}

impl ClipRegion {
    fn intersect_rect(&mut self, bbox: BBox) {
        if self.is_empty {
            return;
        }
        match self.rect {
            Some(cur) => match cur.intersect(bbox) {
                Some(inter) => self.rect = Some(inter),
                None => self.is_empty = true,
            },
            None => self.rect = Some(bbox),
        }
    }

    fn apply_bbox(self, bbox: BBox) -> Option<BBox> {
        if self.is_empty {
            return None;
        }
        match self.rect {
            Some(clip) => bbox.intersect(clip),
            None => Some(bbox),
        }
    }
}

#[derive(Clone, Copy)]
struct PathDrawStyle {
    filled: bool,
    stroked: bool,
    fill_rule: FillRule,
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

struct SubpathRecord {
    points: Vec<(f32, f32)>,
    bbox: BBox,
    closed: bool,
    has_curve: bool,
}

pub(super) fn extract_page_objects(page: &Page<'_>, geometry: &PageGeometry) -> ExtractedObjects {
    let mut out = ExtractedObjects {
        lines: Vec::new(),
        rects: Vec::new(),
        line_arts: Vec::new(),
        images: Vec::new(),
        text_paint_orders: HashMap::new(),
        vector_marks: Vec::new(),
        raster_rules: Vec::new(),
        next_paint_order: 0,
        next_image_slot: 0,
    };
    let page_handle = page.handle.as_ptr();
    let count = unsafe { ffi::FPDFPage_CountObjects(page_handle) };
    if count <= 0 {
        return out;
    }
    let page_area = geometry.effective_box().area();
    for index in 0..count {
        let obj = unsafe { ffi::FPDFPage_GetObject(page_handle, index) };
        visit_object(
            obj,
            Affine2D::IDENTITY,
            ClipRegion::default(),
            0,
            geometry,
            page_area,
            &mut out,
        );
    }
    out
}

fn visit_object(
    obj: *mut c_void,
    parent_ctm: Affine2D,
    inherited_clip: ClipRegion,
    depth: usize,
    geometry: &PageGeometry,
    page_area: f32,
    out: &mut ExtractedObjects,
) {
    if obj.is_null() || depth > MAX_FORM_DEPTH || !is_object_active(obj) {
        return;
    }
    match unsafe { ffi::FPDFPageObj_GetType(obj) } {
        ffi::FPDF_PAGEOBJ_TEXT => {
            let order = out.next_order();
            out.text_paint_orders.insert(obj as usize, order);
        }
        ffi::FPDF_PAGEOBJ_PATH => {
            let order = out.next_order();
            let clip = resolve_object_clip(obj, parent_ctm, inherited_clip, geometry);
            if !clip.is_empty {
                extract_path_object(obj, parent_ctm, clip, geometry, order, out);
            }
        }
        ffi::FPDF_PAGEOBJ_IMAGE => {
            let order = out.next_order();
            let slot = out.next_slot();
            let clip = resolve_object_clip(obj, parent_ctm, inherited_clip, geometry);
            if !clip.is_empty
                && let Some(image) =
                    extract_image_object(obj, parent_ctm, clip, geometry, page_area, order, slot)
            {
                if let Some(rules) = raster_rules::extract(obj, parent_ctm, geometry, &image) {
                    out.raster_rules.push(rules);
                }
                out.images.push(image);
            }
        }
        ffi::FPDF_PAGEOBJ_SHADING => {
            let order = out.next_order();
            let clip = resolve_object_clip(obj, parent_ctm, inherited_clip, geometry);
            if !clip.is_empty
                && let Some(rect) = extract_shading_object(obj, parent_ctm, clip, geometry, order)
            {
                out.rects.push(rect);
            }
        }
        ffi::FPDF_PAGEOBJ_FORM => {
            let form_clip = resolve_object_clip(obj, parent_ctm, inherited_clip, geometry);
            let form_ctm = parent_ctm.concat(read_object_matrix(obj));
            let count = unsafe { ffi::FPDFFormObj_CountObjects(obj) };
            for index in 0..count.max(0) {
                let child = unsafe { ffi::FPDFFormObj_GetObject(obj, index as c_ulong) };
                visit_object(
                    child,
                    form_ctm,
                    form_clip,
                    depth + 1,
                    geometry,
                    page_area,
                    out,
                );
            }
        }
        _ => {}
    }
}

fn is_object_active(obj: *mut c_void) -> bool {
    let mut active: c_int = 1;
    if unsafe { ffi::FPDFPageObj_GetIsActive(obj, &mut active) } == 0 {
        return true;
    }
    active != 0
}

fn read_object_matrix(obj: *mut c_void) -> Affine2D {
    let mut matrix = ffi::FsMatrix::default();
    if unsafe { ffi::FPDFPageObj_GetMatrix(obj, &mut matrix) } != 0 {
        Affine2D::from_fs(matrix)
    } else {
        Affine2D::IDENTITY
    }
}

fn resolve_object_clip(
    obj: *mut c_void,
    parent_ctm: Affine2D,
    mut region: ClipRegion,
    geometry: &PageGeometry,
) -> ClipRegion {
    if region.is_empty {
        return region;
    }
    let clip_path = unsafe { ffi::FPDFPageObj_GetClipPath(obj) };
    if clip_path.is_null() {
        return region;
    }
    let path_count = unsafe { ffi::FPDFClipPath_CountPaths(clip_path) };
    if path_count <= 0 {
        return region;
    }
    for path_idx in 0..path_count {
        let subpaths = collect_clip_path_subpaths(clip_path, path_idx, parent_ctm, geometry);
        if subpaths.is_empty() {
            continue;
        }
        let Some(path_bbox) = union_subpath_bboxes(&subpaths) else {
            region.is_empty = true;
            return region;
        };
        region.intersect_rect(path_bbox);
        if region.is_empty {
            return region;
        }
        let exact_rect = subpaths.len() == 1
            && is_axis_aligned_rect(
                &subpaths[0].points,
                subpaths[0].closed,
                subpaths[0].has_curve,
            );
        if !exact_rect {
            region.non_rect = true;
        }
    }
    region
}

fn collect_clip_path_subpaths(
    clip_path: *mut c_void,
    path_idx: c_int,
    ctm: Affine2D,
    geometry: &PageGeometry,
) -> Vec<SubpathRecord> {
    let seg_count = unsafe { ffi::FPDFClipPath_CountPathSegments(clip_path, path_idx) };
    if seg_count <= 0 {
        return Vec::new();
    }
    let mut subpaths = Vec::new();
    let mut points = Vec::with_capacity(8);
    let mut has_curve = false;
    let mut closed = false;
    for seg_idx in 0..seg_count {
        let seg = unsafe { ffi::FPDFClipPath_GetPathSegment(clip_path, path_idx, seg_idx) };
        let Some(sample) = decode_segment(seg, ctm) else {
            continue;
        };
        if sample.kind == ffi::FPDF_SEGMENT_MOVETO {
            push_subpath_record(&mut points, closed, has_curve, geometry, &mut subpaths);
            has_curve = false;
            closed = false;
            points.push(sample.point);
        } else {
            if sample.kind == ffi::FPDF_SEGMENT_BEZIERTO {
                has_curve = true;
            }
            points.push(sample.point);
        }
        if sample.closes {
            closed = true;
        }
    }
    push_subpath_record(&mut points, closed, has_curve, geometry, &mut subpaths);
    subpaths
}

fn extract_image_object(
    obj: *mut c_void,
    parent_ctm: Affine2D,
    clip: ClipRegion,
    geometry: &PageGeometry,
    page_area: f32,
    paint_order: PaintOrder,
    object_slot: ImageSlot,
) -> Option<ImageBox> {
    let (mut left, mut bottom, mut right, mut top) = (0.0_f32, 0.0_f32, 0.0_f32, 0.0_f32);
    if unsafe { ffi::FPDFPageObj_GetBounds(obj, &mut left, &mut bottom, &mut right, &mut top) } == 0
    {
        return None;
    }
    let page_space = parent_ctm.transform_bbox(BBox::new(left, bottom, right, top));
    let mapped = geometry.map_bbox(page_space);
    let bbox = clip.apply_bbox(mapped)?;
    if bbox.is_empty() {
        return None;
    }
    let (mut pixel_width, mut pixel_height) = (0_u32, 0_u32);
    unsafe { ffi::FPDFImageObj_GetImagePixelSize(obj, &mut pixel_width, &mut pixel_height) };
    let has_transparency = unsafe { ffi::FPDFPageObj_HasTransparency(obj) } != 0;
    let visible_area = bbox.overlap_area(geometry.effective_box());
    let area_ratio = if page_area > 0.0 {
        (visible_area / page_area).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let fingerprint = compute_image_fingerprint(obj, pixel_width, pixel_height);
    Some(ImageBox {
        bbox,
        pixel_width,
        pixel_height,
        area_ratio,
        has_transparency,
        paint_order,
        object_slot: Some(object_slot),
        fingerprint,
        origin: ImageOrigin::Embedded,
    })
}

pub(super) struct PageImageHandle {
    pub obj: *mut c_void,
    pub ctm: Affine2D,
    pub is_clipped: bool,
    pub in_form: bool,
}

pub(super) fn collect_page_image_handles(
    page: &Page<'_>,
    geometry: &PageGeometry,
) -> Vec<PageImageHandle> {
    let mut handles = Vec::new();
    let page_handle = page.handle.as_ptr();
    let count = unsafe { ffi::FPDFPage_CountObjects(page_handle) };
    for index in 0..count.max(0) {
        let obj = unsafe { ffi::FPDFPage_GetObject(page_handle, index) };
        visit_image_handles(
            obj,
            Affine2D::IDENTITY,
            ClipRegion::default(),
            0,
            geometry,
            &mut handles,
        );
    }
    handles
}

fn visit_image_handles(
    obj: *mut c_void,
    parent_ctm: Affine2D,
    inherited_clip: ClipRegion,
    depth: usize,
    geometry: &PageGeometry,
    out: &mut Vec<PageImageHandle>,
) {
    if obj.is_null() || depth > MAX_FORM_DEPTH || !is_object_active(obj) {
        return;
    }
    match unsafe { ffi::FPDFPageObj_GetType(obj) } {
        ffi::FPDF_PAGEOBJ_IMAGE => {
            let clip = resolve_object_clip(obj, parent_ctm, inherited_clip, geometry);
            out.push(PageImageHandle {
                obj,
                ctm: parent_ctm.concat(read_object_matrix(obj)),
                is_clipped: is_image_clipped(obj, parent_ctm, clip, geometry),
                in_form: depth > 0,
            });
        }
        ffi::FPDF_PAGEOBJ_FORM => {
            let form_clip = resolve_object_clip(obj, parent_ctm, inherited_clip, geometry);
            let form_ctm = parent_ctm.concat(read_object_matrix(obj));
            let count = unsafe { ffi::FPDFFormObj_CountObjects(obj) };
            for index in 0..count.max(0) {
                let child = unsafe { ffi::FPDFFormObj_GetObject(obj, index as c_ulong) };
                visit_image_handles(child, form_ctm, form_clip, depth + 1, geometry, out);
            }
        }
        _ => {}
    }
}

fn is_image_clipped(
    obj: *mut c_void,
    parent_ctm: Affine2D,
    clip: ClipRegion,
    geometry: &PageGeometry,
) -> bool {
    if clip.is_empty || clip.non_rect {
        return true;
    }
    let Some(clip_rect) = clip.rect else {
        return false;
    };
    let (mut left, mut bottom, mut right, mut top) = (0.0_f32, 0.0_f32, 0.0_f32, 0.0_f32);
    if unsafe { ffi::FPDFPageObj_GetBounds(obj, &mut left, &mut bottom, &mut right, &mut top) } == 0
    {
        return true;
    }
    let mapped = geometry.map_bbox(parent_ctm.transform_bbox(BBox::new(left, bottom, right, top)));
    let area = mapped.area();
    area <= 0.0 || clip_rect.overlap_area(mapped) < area * 0.96
}

fn compute_image_fingerprint(
    obj: *mut c_void,
    pixel_width: u32,
    pixel_height: u32,
) -> Option<ImageFingerprint> {
    const MAX_RAW_HASH_BYTES: usize = 512 * 1024;
    let raw_len = unsafe { ffi::FPDFImageObj_GetImageDataRaw(obj, std::ptr::null_mut(), 0) };
    let Ok(len) = usize::try_from(raw_len) else {
        return None;
    };
    if len == 0 || len > MAX_RAW_HASH_BYTES {
        return None;
    }
    let mut buf = vec![0_u8; len];
    let written =
        unsafe { ffi::FPDFImageObj_GetImageDataRaw(obj, buf.as_mut_ptr().cast(), raw_len) };
    if written == 0 {
        return None;
    }
    let mut hash = fnv1a_bytes(&buf[..len.min(written as usize)]);
    hash = fnv1a_u32(hash, pixel_width);
    hash = fnv1a_u32(hash, pixel_height);
    Some(ImageFingerprint::new(hash))
}

pub(super) fn fnv1a_bytes(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

pub(super) fn fnv1a_u32(mut hash: u64, value: u32) -> u64 {
    for byte in value.to_le_bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn extract_shading_object(
    obj: *mut c_void,
    parent_ctm: Affine2D,
    clip: ClipRegion,
    geometry: &PageGeometry,
    paint_order: PaintOrder,
) -> Option<FilledRect> {
    let (mut left, mut bottom, mut right, mut top) = (0.0_f32, 0.0_f32, 0.0_f32, 0.0_f32);
    if unsafe { ffi::FPDFPageObj_GetBounds(obj, &mut left, &mut bottom, &mut right, &mut top) } == 0
    {
        return None;
    }
    let mapped = geometry.map_bbox(parent_ctm.transform_bbox(BBox::new(left, bottom, right, top)));
    let bbox = clip.apply_bbox(mapped)?;
    if bbox.is_empty() {
        return None;
    }
    Some(FilledRect {
        bbox,
        fill_color: Rgba::TRANSPARENT,
        paint_order,
        is_exact_rect: false,
        color_uncertain: true,
        geometry: FillGeometry::OpaqueApprox,
        is_clipped_non_rect: clip.non_rect,
    })
}

fn extract_path_object(
    obj: *mut c_void,
    parent_ctm: Affine2D,
    clip: ClipRegion,
    geometry: &PageGeometry,
    paint_order: PaintOrder,
    out: &mut ExtractedObjects,
) {
    let (mut fill_mode, mut stroke_flag) = (0_i32, 0_i32);
    if unsafe { ffi::FPDFPath_GetDrawMode(obj, &mut fill_mode, &mut stroke_flag) } == 0 {
        return;
    }
    let filled = fill_mode != ffi::FPDF_FILLMODE_NONE;
    let stroked = stroke_flag != 0;
    if !filled && !stroked {
        return;
    }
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
        let dashed = unsafe { ffi::FPDFPageObj_GetDashCount(obj) } > 0;
        (color, width, dashed)
    } else {
        (Rgba::TRANSPARENT, 0.0, false)
    };
    let fill_rule = match fill_mode {
        ffi::FPDF_FILLMODE_ALTERNATE => FillRule::EvenOdd,
        ffi::FPDF_FILLMODE_WINDING => FillRule::Winding,
        _ => FillRule::Winding,
    };
    let style = PathDrawStyle {
        filled: filled && !fill_color.is_transparent(),
        stroked: stroked && !stroke_color.is_transparent(),
        fill_rule,
        fill_color,
        stroke_color,
        stroke_width,
        is_dashed,
        paint_order,
    };
    if !style.filled && !style.stroked {
        return;
    }
    if let Some(mark) = vector_marks::extract(obj, seg_count, full_ctm, clip, geometry, style) {
        out.vector_marks.push(mark);
    }
    let subpaths = collect_path_subpaths(obj, seg_count, full_ctm, clip, geometry, style, out);
    vector_marks::collect_filled(&subpaths, clip, geometry, style, &mut out.vector_marks);
    emit_path_subpaths(&subpaths, clip, geometry, style, out);
}

fn decode_segment(seg: *const c_void, ctm: Affine2D) -> Option<PathSegmentSample> {
    if seg.is_null() {
        return None;
    }
    let kind = unsafe { ffi::FPDFPathSegment_GetType(seg) };
    let (mut raw_x, mut raw_y) = (0.0_f32, 0.0_f32);
    if unsafe { ffi::FPDFPathSegment_GetPoint(seg, &mut raw_x, &mut raw_y) } == 0 {
        return None;
    }
    let closes = unsafe { ffi::FPDFPathSegment_GetClose(seg) } != 0;
    Some(PathSegmentSample {
        kind,
        point: ctm.transform_point(raw_x, raw_y),
        closes,
    })
}

fn collect_path_subpaths(
    obj: *mut c_void,
    seg_count: c_int,
    ctm: Affine2D,
    clip: ClipRegion,
    geometry: &PageGeometry,
    style: PathDrawStyle,
    out: &mut ExtractedObjects,
) -> Vec<SubpathRecord> {
    let mut subpaths = Vec::new();
    let mut points = Vec::with_capacity(8);
    let mut has_curve = false;
    let mut closed = false;
    for index in 0..seg_count {
        let seg = unsafe { ffi::FPDFPath_GetPathSegment(obj, index) };
        let Some(sample) = decode_segment(seg, ctm) else {
            continue;
        };
        if sample.kind == ffi::FPDF_SEGMENT_MOVETO {
            push_subpath_record(&mut points, closed, has_curve, geometry, &mut subpaths);
            has_curve = false;
            closed = false;
            points.push(sample.point);
        } else if sample.kind == ffi::FPDF_SEGMENT_LINETO {
            if let Some(&prev) = points.last()
                && style.stroked
            {
                push_stroked_segment(prev, sample.point, ctm, clip, geometry, style, out);
            }
            points.push(sample.point);
        } else if sample.kind == ffi::FPDF_SEGMENT_BEZIERTO {
            has_curve = true;
            points.push(sample.point);
        }
        if sample.closes {
            if style.stroked
                && points.len() >= 2
                && let (Some(&last), Some(&first)) = (points.last(), points.first())
            {
                push_stroked_segment(last, first, ctm, clip, geometry, style, out);
            }
            closed = true;
        }
    }
    push_subpath_record(&mut points, closed, has_curve, geometry, &mut subpaths);
    subpaths
}

fn push_subpath_record(
    points: &mut Vec<(f32, f32)>,
    closed: bool,
    has_curve: bool,
    geometry: &PageGeometry,
    out: &mut Vec<SubpathRecord>,
) {
    if points.len() < 3 {
        points.clear();
        return;
    }
    let bbox = geometry.map_bbox(bbox_from_points(points));
    if bbox.is_empty() {
        points.clear();
        return;
    }
    out.push(SubpathRecord {
        points: std::mem::take(points),
        bbox,
        closed,
        has_curve,
    });
}

fn union_subpath_bboxes(subpaths: &[SubpathRecord]) -> Option<BBox> {
    let mut iter = subpaths.iter().map(|s| s.bbox);
    let first = iter.next()?;
    let merged = iter.fold(first, BBox::union);
    (!merged.is_empty()).then_some(merged)
}

fn emit_path_subpaths(
    subpaths: &[SubpathRecord],
    clip: ClipRegion,
    geometry: &PageGeometry,
    style: PathDrawStyle,
    out: &mut ExtractedObjects,
) {
    if subpaths.is_empty() {
        return;
    }
    if !style.filled {
        for sp in subpaths {
            let Some(bbox) = clip.apply_bbox(sp.bbox) else {
                continue;
            };
            let is_bullet = is_small_bullet_bbox(bbox);
            let is_large_curve = sp.has_curve
                && (bbox.width().0 > MAX_BULLET_ART_PT || bbox.height().0 > MAX_BULLET_ART_PT);
            let is_polyline = !sp.closed
                && sp.points.len() >= 3
                && bbox.width().0 > MAX_BULLET_ART_PT
                && bbox.height().0 > 2.0
                && !is_axis_aligned_rect(&sp.points, sp.closed, sp.has_curve);
            if style.stroked && (is_bullet || is_large_curve || is_polyline) {
                out.line_arts.push(bbox);
                if is_bullet {
                    record_small_art_paint(bbox, style.stroke_color, style.paint_order, out);
                }
            }
        }
        return;
    }
    filled_rules::recover(subpaths, clip, geometry, style, &mut out.lines);
    for group in group_overlapping_subpaths(subpaths) {
        if group.len() == 1 {
            push_single_filled_subpath(&subpaths[group[0]], clip, geometry, style, out);
        } else {
            push_compound_filled_subpaths(subpaths, &group, clip, geometry, style, out);
        }
    }
}

fn group_overlapping_subpaths(subpaths: &[SubpathRecord]) -> Vec<Vec<usize>> {
    let mut visited = vec![false; subpaths.len()];
    let mut groups = Vec::new();
    for start in 0..subpaths.len() {
        if visited[start] {
            continue;
        }
        visited[start] = true;
        let mut queue = vec![start];
        let mut cursor = 0;
        while cursor < queue.len() {
            let cur = queue[cursor];
            cursor += 1;
            for (other, rec) in subpaths.iter().enumerate() {
                if !visited[other] && subpaths[cur].bbox.overlaps(rec.bbox) {
                    visited[other] = true;
                    queue.push(other);
                }
            }
        }
        groups.push(queue);
    }
    groups
}

fn is_small_bullet_bbox(bbox: BBox) -> bool {
    let width = bbox.width().0;
    let height = bbox.height().0;
    width >= MIN_LINE_LENGTH
        && height >= MIN_LINE_LENGTH
        && width <= MAX_BULLET_ART_PT
        && height <= MAX_BULLET_ART_PT
}

fn push_single_filled_subpath(
    sp: &SubpathRecord,
    clip: ClipRegion,
    geometry: &PageGeometry,
    style: PathDrawStyle,
    out: &mut ExtractedObjects,
) {
    let Some(bbox) = clip.apply_bbox(sp.bbox) else {
        return;
    };
    if !sp.has_curve && try_push_filled_line(bbox, style.fill_color, &mut out.lines) {
        return;
    }
    let width = bbox.width().0;
    let height = bbox.height().0;
    let is_bullet = is_small_bullet_bbox(bbox);
    if width > MAX_FILLED_LINE_THICKNESS && height > MAX_FILLED_LINE_THICKNESS {
        let exact = is_axis_aligned_rect(&sp.points, sp.closed, sp.has_curve);
        let fill_geom = if exact {
            FillGeometry::ExactRect
        } else if sp.has_curve {
            FillGeometry::OpaqueApprox
        } else {
            FillGeometry::Polygon(PolygonPath {
                subpaths: vec![map_subpath_points(&sp.points, geometry)],
                fill_rule: style.fill_rule,
            })
        };
        out.rects.push(FilledRect {
            bbox,
            fill_color: style.fill_color,
            paint_order: style.paint_order,
            is_exact_rect: exact && !clip.non_rect,
            color_uncertain: style.fill_color.a < 255,
            geometry: fill_geom,
            is_clipped_non_rect: clip.non_rect,
        });
        if is_bullet {
            out.line_arts.push(bbox);
        }
    } else if is_bullet {
        out.line_arts.push(bbox);
        record_small_art_paint(bbox, style.fill_color, style.paint_order, out);
    }
}

fn try_push_filled_line(bbox: BBox, color: Rgba, lines: &mut Vec<VectorLine>) -> bool {
    let width = bbox.width().0;
    let height = bbox.height().0;
    if height <= MAX_FILLED_LINE_THICKNESS && width >= MIN_LINE_LENGTH && width >= height * 2.0 {
        let mid_y = (bbox.bottom.0 + bbox.top.0) * 0.5;
        lines.push(VectorLine {
            start: (bbox.left, Pt(mid_y)),
            end: (bbox.right, Pt(mid_y)),
            thickness: Pt(height.max(0.1)),
            orientation: LineOrientation::Horizontal,
            color,
            is_dashed: false,
            is_stroked: false,
        });
        return true;
    }
    if width <= MAX_FILLED_LINE_THICKNESS && height >= MIN_LINE_LENGTH && height >= width * 2.0 {
        let mid_x = (bbox.left.0 + bbox.right.0) * 0.5;
        lines.push(VectorLine {
            start: (Pt(mid_x), bbox.bottom),
            end: (Pt(mid_x), bbox.top),
            thickness: Pt(width.max(0.1)),
            orientation: LineOrientation::Vertical,
            color,
            is_dashed: false,
            is_stroked: false,
        });
        return true;
    }
    false
}

fn push_compound_filled_subpaths(
    subpaths: &[SubpathRecord],
    group: &[usize],
    clip: ClipRegion,
    geometry: &PageGeometry,
    style: PathDrawStyle,
    out: &mut ExtractedObjects,
) {
    let mut merged = subpaths[group[0]].bbox;
    let mut any_curve = false;
    for &idx in group {
        merged = merged.union(subpaths[idx].bbox);
        any_curve |= subpaths[idx].has_curve;
    }
    let Some(bbox) = clip.apply_bbox(merged) else {
        return;
    };
    let is_bullet = is_small_bullet_bbox(bbox);
    if bbox.width().0 <= MAX_FILLED_LINE_THICKNESS || bbox.height().0 <= MAX_FILLED_LINE_THICKNESS {
        if !any_curve && try_push_filled_line(bbox, style.fill_color, &mut out.lines) {
            return;
        }
        if is_bullet {
            out.line_arts.push(bbox);
            record_small_art_paint(bbox, style.fill_color, style.paint_order, out);
        }
        return;
    }
    let all_rects = !any_curve
        && group
            .iter()
            .all(|&idx| is_axis_aligned_rect(&subpaths[idx].points, subpaths[idx].closed, false));
    let rect_area_sum: f32 = group.iter().map(|&idx| subpaths[idx].bbox.area()).sum();
    let merged_area = merged.area();
    let fills_bbox =
        all_rects && merged_area > 0.0 && (rect_area_sum / merged_area - 1.0).abs() <= 0.02;
    let fill_geom = if fills_bbox {
        FillGeometry::ExactRect
    } else if any_curve {
        FillGeometry::OpaqueApprox
    } else {
        let mapped = group
            .iter()
            .map(|&idx| map_subpath_points(&subpaths[idx].points, geometry))
            .collect();
        FillGeometry::Polygon(PolygonPath {
            subpaths: mapped,
            fill_rule: style.fill_rule,
        })
    };
    out.rects.push(FilledRect {
        bbox,
        fill_color: style.fill_color,
        paint_order: style.paint_order,
        is_exact_rect: fills_bbox && !clip.non_rect,
        color_uncertain: style.fill_color.a < 255,
        geometry: fill_geom,
        is_clipped_non_rect: clip.non_rect,
    });
    if is_bullet {
        out.line_arts.push(bbox);
    }
}

// Preserve paint evidence for small vector marks, including shapes too small
// to be background rectangles. Their bounding boxes are not solid occluders.
fn record_small_art_paint(bbox: BBox, color: Rgba, order: PaintOrder, out: &mut ExtractedObjects) {
    out.rects.push(FilledRect {
        bbox,
        fill_color: color,
        paint_order: order,
        is_exact_rect: false,
        color_uncertain: color.a < 255,
        geometry: FillGeometry::OpaqueApprox,
        is_clipped_non_rect: false,
    });
}

fn map_subpath_points(points: &[(f32, f32)], geometry: &PageGeometry) -> Vec<(Pt, Pt)> {
    points
        .iter()
        .map(|&(x, y)| geometry.map_point(x, y))
        .collect()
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
    clip: ClipRegion,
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
        let line = VectorLine {
            start: (x0, mid_y),
            end: (x1, mid_y),
            thickness: Pt((style.stroke_width * scale).max(0.1)),
            orientation: LineOrientation::Horizontal,
            color: style.stroke_color,
            is_dashed: style.is_dashed,
            is_stroked: true,
        };
        if clip.apply_bbox(line.bbox()).is_some() {
            record_stroke_backdrop(&line, clip, style.paint_order, out);
            out.lines.push(line);
        }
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
        let line = VectorLine {
            start: (mid_x, y0),
            end: (mid_x, y1),
            thickness: Pt((style.stroke_width * scale).max(0.1)),
            orientation: LineOrientation::Vertical,
            color: style.stroke_color,
            is_dashed: style.is_dashed,
            is_stroked: true,
        };
        if clip.apply_bbox(line.bbox()).is_some() {
            record_stroke_backdrop(&line, clip, style.paint_order, out);
            out.lines.push(line);
        }
    }
}

// A thick solid stroke paints a rectangular interior too. Retain its paint
// order for visibility tests; a VectorLine alone cannot establish a backdrop.
fn record_stroke_backdrop(
    line: &VectorLine,
    clip: ClipRegion,
    order: PaintOrder,
    out: &mut ExtractedObjects,
) {
    if line.is_dashed || line.thickness.0 < 3.0 {
        return;
    }
    let Some(bbox) = clip.apply_bbox(line.bbox()) else {
        return;
    };
    out.rects.push(FilledRect {
        bbox,
        fill_color: line.color,
        paint_order: order,
        is_exact_rect: !clip.non_rect,
        color_uncertain: line.color.a < 255,
        geometry: FillGeometry::ExactRect,
        is_clipped_non_rect: clip.non_rect,
    });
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
    let ok = unsafe { getter(obj, &mut r, &mut g, &mut b, &mut a) };
    (ok != 0).then(|| Rgba::from_u32_clamped(r, g, b, a))
}

fn read_stroke_width(obj: *mut c_void) -> f32 {
    let mut width = 1.0_f32;
    if unsafe { ffi::FPDFPageObj_GetStrokeWidth(obj, &mut width) } != 0
        && width.is_finite()
        && width > 0.0
    {
        width
    } else {
        1.0
    }
}
