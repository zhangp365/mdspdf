use super::{ffi, handles::Page};
use crate::{layout::text_utils::contrast_ratio_over, model::Rgba};
use std::ffi::{c_int, c_void};

const DIAGONAL_MIN_DEG: f32 = 10.0;
const LOW_ALPHA_LIMIT: u8 = 100;
const LOW_CONTRAST_LIMIT: f32 = 1.65;
const MIN_WATERMARK_EXTENT_PT: f32 = 60.0;
const MAX_FORM_DEPTH: usize = 8;

pub(super) fn disable_visual_watermarks(page: &Page<'_>) -> Vec<i32> {
    let count = unsafe { ffi::FPDFPage_CountObjects(page.handle.as_ptr()) };
    if count <= 0 {
        return Vec::new();
    }
    let identity = ffi::FsMatrix {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: 1.0,
        e: 0.0,
        f: 0.0,
    };
    let mut disabled = Vec::new();
    for idx in 0..count {
        let obj = unsafe { ffi::FPDFPage_GetObject(page.handle.as_ptr(), idx) };
        if obj.is_null() || !is_active(obj) {
            continue;
        }
        let kind = unsafe { ffi::FPDFPageObj_GetType(obj) };
        let disable = match kind {
            ffi::FPDF_PAGEOBJ_FORM => is_watermark_form(obj, identity),
            ffi::FPDF_PAGEOBJ_TEXT => is_watermark_text(obj, identity),
            _ => false,
        };
        if disable {
            unsafe {
                ffi::FPDFPageObj_SetIsActive(obj, 0);
            }
            disabled.push(idx);
        }
    }
    disabled
}

pub(super) fn disable_object_indices(page: &Page<'_>, indices: &[i32]) {
    for &idx in indices {
        let obj = unsafe { ffi::FPDFPage_GetObject(page.handle.as_ptr(), idx) };
        if !obj.is_null() {
            unsafe {
                ffi::FPDFPageObj_SetIsActive(obj, 0);
            }
        }
    }
}

fn is_active(obj: *mut c_void) -> bool {
    let mut active: c_int = 1;
    unsafe { ffi::FPDFPageObj_GetIsActive(obj, &mut active) == 0 || active != 0 }
}

fn object_matrix(obj: *mut c_void) -> Option<ffi::FsMatrix> {
    let mut matrix = ffi::FsMatrix::default();
    let ok = unsafe { ffi::FPDFPageObj_GetMatrix(obj, &mut matrix) };
    (ok != 0).then_some(matrix)
}

fn concat_matrix(outer: ffi::FsMatrix, inner: ffi::FsMatrix) -> ffi::FsMatrix {
    ffi::FsMatrix {
        a: inner.a * outer.a + inner.b * outer.c,
        b: inner.a * outer.b + inner.b * outer.d,
        c: inner.c * outer.a + inner.d * outer.c,
        d: inner.c * outer.b + inner.d * outer.d,
        e: inner.e * outer.a + inner.f * outer.c + outer.e,
        f: inner.e * outer.b + inner.f * outer.d + outer.f,
    }
}

fn is_diagonal_matrix(m: ffi::FsMatrix) -> bool {
    let angle = m.b.atan2(m.a).to_degrees().rem_euclid(90.0);
    (DIAGONAL_MIN_DEG..=90.0 - DIAGONAL_MIN_DEG).contains(&angle)
}

fn object_max_extent(obj: *mut c_void) -> f32 {
    let (mut l, mut b, mut r, mut t) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    if unsafe { ffi::FPDFPageObj_GetBounds(obj, &mut l, &mut b, &mut r, &mut t) } == 0 {
        return 0.0;
    }
    (r - l).abs().max((t - b).abs())
}

fn text_fill_rgba(obj: *mut c_void) -> Option<Rgba> {
    let (mut r, mut g, mut b, mut a) = (0u32, 0u32, 0u32, 0u32);
    if unsafe { ffi::FPDFPageObj_GetFillColor(obj, &mut r, &mut g, &mut b, &mut a) } == 0 {
        return None;
    }
    Some(Rgba {
        r: r.min(255) as u8,
        g: g.min(255) as u8,
        b: b.min(255) as u8,
        a: a.min(255) as u8,
    })
}

fn is_faint_color(color: Rgba) -> bool {
    color.a <= LOW_ALPHA_LIMIT || contrast_ratio_over(color, Rgba::WHITE) < LOW_CONTRAST_LIMIT
}

fn is_watermark_text(obj: *mut c_void, parent: ffi::FsMatrix) -> bool {
    let Some(local) = object_matrix(obj) else {
        return false;
    };
    let combined = concat_matrix(parent, local);
    if !is_diagonal_matrix(combined) {
        return false;
    }
    let Some(color) = text_fill_rgba(obj) else {
        return false;
    };
    if color.a <= LOW_ALPHA_LIMIT {
        return true;
    }
    is_faint_color(color) && object_max_extent(obj) >= MIN_WATERMARK_EXTENT_PT
}

fn is_watermark_form(obj: *mut c_void, parent: ffi::FsMatrix) -> bool {
    let Some(local) = object_matrix(obj) else {
        return false;
    };
    let combined = concat_matrix(parent, local);
    let mut text_count = 0usize;
    let mut faint_diagonal = 0usize;
    let mut has_other_visible = false;
    inspect_form_children(
        obj,
        combined,
        0,
        &mut text_count,
        &mut faint_diagonal,
        &mut has_other_visible,
    );
    !has_other_visible && text_count > 0 && faint_diagonal == text_count
}

fn inspect_form_children(
    form: *mut c_void,
    matrix: ffi::FsMatrix,
    depth: usize,
    text_count: &mut usize,
    faint_diagonal: &mut usize,
    has_other_visible: &mut bool,
) {
    if depth >= MAX_FORM_DEPTH || *has_other_visible {
        *has_other_visible = true;
        return;
    }
    let count = unsafe { ffi::FPDFFormObj_CountObjects(form) };
    for idx in 0..count.max(0) {
        let child = unsafe { ffi::FPDFFormObj_GetObject(form, idx as std::ffi::c_ulong) };
        if child.is_null() || !is_active(child) {
            continue;
        }
        match unsafe { ffi::FPDFPageObj_GetType(child) } {
            ffi::FPDF_PAGEOBJ_TEXT => {
                *text_count += 1;
                if is_watermark_text(child, matrix) {
                    *faint_diagonal += 1;
                }
            }
            ffi::FPDF_PAGEOBJ_FORM => {
                let next = object_matrix(child).map_or(matrix, |m| concat_matrix(matrix, m));
                inspect_form_children(
                    child,
                    next,
                    depth + 1,
                    text_count,
                    faint_diagonal,
                    has_other_visible,
                );
            }
            _ => {
                *has_other_visible = true;
                return;
            }
        }
    }
}
