use super::{ffi, handles::Page};
use crate::model::{BBox, Pt, RotationDeg};

#[derive(Clone, Copy, Debug)]
pub(super) struct Affine2D {
    pub a: f32,
    pub b: f32,
    pub c: f32,
    pub d: f32,
    pub e: f32,
    pub f: f32,
}

impl Affine2D {
    pub const IDENTITY: Self = Self {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: 1.0,
        e: 0.0,
        f: 0.0,
    };

    pub fn from_fs(matrix: ffi::FsMatrix) -> Self {
        Self {
            a: sanitize(matrix.a),
            b: sanitize(matrix.b),
            c: sanitize(matrix.c),
            d: sanitize(matrix.d),
            e: sanitize(matrix.e),
            f: sanitize(matrix.f),
        }
    }

    pub fn concat(self, inner: Self) -> Self {
        Self {
            a: self.a * inner.a + self.c * inner.b,
            b: self.b * inner.a + self.d * inner.b,
            c: self.a * inner.c + self.c * inner.d,
            d: self.b * inner.c + self.d * inner.d,
            e: self.a * inner.e + self.c * inner.f + self.e,
            f: self.b * inner.e + self.d * inner.f + self.f,
        }
    }

    pub fn transform_point(self, x: f32, y: f32) -> (f32, f32) {
        let x = sanitize(x);
        let y = sanitize(y);
        (
            self.a * x + self.c * y + self.e,
            self.b * x + self.d * y + self.f,
        )
    }

    pub fn transform_bbox(self, rect: BBox) -> BBox {
        let corners = [
            self.transform_point(rect.left.0, rect.bottom.0),
            self.transform_point(rect.right.0, rect.bottom.0),
            self.transform_point(rect.right.0, rect.top.0),
            self.transform_point(rect.left.0, rect.top.0),
        ];
        bbox_from_points(&corners)
    }

    pub fn scale_for_horizontal(self) -> f32 {
        self.c.hypot(self.d).max(0.0)
    }

    pub fn scale_for_vertical(self) -> f32 {
        self.a.hypot(self.b).max(0.0)
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct PageGeometry {
    pub raw_box: BBox,
    pub media_box: BBox,
    pub crop_box: Option<BBox>,
    pub rotation_steps: i32,
    pub rotation: RotationDeg,
}

impl PageGeometry {
    pub fn read(page: &Page<'_>) -> Self {
        let handle = page.handle.as_ptr();
        let raw_media = read_page_box(handle, ffi::FPDFPage_GetMediaBox).unwrap_or_else(|| {
            read_bounding_box(handle).unwrap_or_else(|| read_fallback_size(handle))
        });
        let raw_crop = read_page_box(handle, ffi::FPDFPage_GetCropBox);
        // SAFETY: page 在会话锁内有效。
        let rotation_steps = unsafe { ffi::FPDFPage_GetRotation(handle) }.rem_euclid(4);
        let raw_box = raw_crop
            .and_then(|crop| raw_media.intersect(crop))
            .unwrap_or(raw_media);
        let geometry = Self {
            raw_box,
            media_box: raw_media,
            crop_box: raw_crop,
            rotation_steps,
            rotation: RotationDeg::normalized((rotation_steps as f32) * 90.0),
        };
        Self {
            raw_box,
            media_box: geometry.map_bbox(raw_media),
            crop_box: raw_crop.map(|crop| geometry.map_bbox(crop)),
            rotation_steps,
            rotation: geometry.rotation,
        }
    }

    pub fn effective_box(&self) -> BBox {
        match self.crop_box {
            Some(crop) if !self.media_box.is_empty() => {
                self.media_box.intersect(crop).unwrap_or(crop)
            }
            Some(crop) => crop,
            None => self.media_box,
        }
    }

    pub fn map_point(&self, x: f32, y: f32) -> (Pt, Pt) {
        let x = sanitize(x);
        let y = sanitize(y);
        let b = self.raw_box;
        let (mx, my) = match self.rotation_steps {
            1 => (y - b.bottom.0, b.right.0 - x),
            2 => (b.right.0 - x, b.top.0 - y),
            3 => (b.top.0 - y, x - b.left.0),
            _ => (x, y),
        };
        (Pt(mx), Pt(my))
    }

    pub fn map_bbox(&self, rect: BBox) -> BBox {
        if self.rotation_steps == 0 {
            return rect;
        }
        let corners = [
            self.map_point(rect.left.0, rect.bottom.0),
            self.map_point(rect.right.0, rect.bottom.0),
            self.map_point(rect.right.0, rect.top.0),
            self.map_point(rect.left.0, rect.top.0),
        ];
        let mut left = f32::INFINITY;
        let mut bottom = f32::INFINITY;
        let mut right = f32::NEG_INFINITY;
        let mut top = f32::NEG_INFINITY;
        for (px, py) in corners {
            left = left.min(px.0);
            bottom = bottom.min(py.0);
            right = right.max(px.0);
            top = top.max(py.0);
        }
        BBox::new(left, bottom, right, top)
    }

    pub fn map_angle_deg(&self, degrees: f32) -> RotationDeg {
        RotationDeg::normalized(degrees - (self.rotation_steps as f32) * 90.0)
    }
}

pub(super) fn bbox_from_points(points: &[(f32, f32)]) -> BBox {
    let mut left = f32::INFINITY;
    let mut bottom = f32::INFINITY;
    let mut right = f32::NEG_INFINITY;
    let mut top = f32::NEG_INFINITY;
    for &(x, y) in points {
        let x = sanitize(x);
        let y = sanitize(y);
        left = left.min(x);
        bottom = bottom.min(y);
        right = right.max(x);
        top = top.max(y);
    }
    if !left.is_finite() {
        return BBox::default();
    }
    BBox::new(left, bottom, right, top)
}

fn read_page_box(
    page: *mut std::ffi::c_void,
    getter: unsafe extern "C" fn(
        *mut std::ffi::c_void,
        *mut f32,
        *mut f32,
        *mut f32,
        *mut f32,
    ) -> i32,
) -> Option<BBox> {
    let (mut left, mut bottom, mut right, mut top) = (0.0_f32, 0.0_f32, 0.0_f32, 0.0_f32);
    // SAFETY: page 在会话锁内有效，四个输出指针均独立合法。
    let ok = unsafe { getter(page, &mut left, &mut bottom, &mut right, &mut top) };
    if ok == 0 {
        return None;
    }
    let rect = BBox::new(left, bottom, right, top);
    (!rect.is_empty()).then_some(rect)
}

fn read_bounding_box(page: *mut std::ffi::c_void) -> Option<BBox> {
    let mut rect = ffi::FsRectF::default();
    // SAFETY: page 在会话锁内有效，rect 指针合法。
    if unsafe { ffi::FPDF_GetPageBoundingBox(page, &mut rect) } == 0 {
        return None;
    }
    let bbox = BBox::new(rect.left, rect.bottom, rect.right, rect.top);
    (!bbox.is_empty()).then_some(bbox)
}

fn read_fallback_size(page: *mut std::ffi::c_void) -> BBox {
    // SAFETY: page 在会话锁内有效。
    let (width, height) = unsafe {
        (
            ffi::FPDF_GetPageWidthF(page),
            ffi::FPDF_GetPageHeightF(page),
        )
    };
    BBox::new(0.0, 0.0, width.max(0.0), height.max(0.0))
}

fn sanitize(value: f32) -> f32 {
    if value.is_finite() { value } else { 0.0 }
}
