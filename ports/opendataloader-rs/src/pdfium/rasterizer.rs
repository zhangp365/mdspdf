use super::{
    ffi,
    geom::PageGeometry,
    handles::{Bitmap, FormFillEnv, Page},
};
use crate::model::{AssetExportConfig, BBox, ExportedPixelFormat, ExtractError};
use std::ffi::c_int;

pub(super) struct RasterPixels {
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) format: ExportedPixelFormat,
    pub(super) data: Vec<u8>,
}

pub(super) struct ViewportRender {
    pub(super) start_x: c_int,
    pub(super) start_y: c_int,
    pub(super) full_w: c_int,
    pub(super) full_h: c_int,
    pub(super) out_w: c_int,
    pub(super) out_h: c_int,
    pub(super) max_pixels: u64,
}

pub(super) fn render_page_viewport(
    page: &Page<'_>,
    form: Option<&FormFillEnv<'_>>,
    viewport: ViewportRender,
) -> Result<RasterPixels, ExtractError> {
    let bitmap = white_bitmap(viewport.out_w, viewport.out_h)?;
    let raw = bitmap.handle.as_ptr();
    let handle = page.handle.as_ptr();
    unsafe {
        ffi::FPDF_RenderPageBitmap(
            raw,
            handle,
            viewport.start_x,
            viewport.start_y,
            viewport.full_w,
            viewport.full_h,
            0,
            ffi::FPDF_ANNOT,
        );
    }
    draw_form_overlay(
        raw,
        handle,
        form,
        viewport.start_x,
        viewport.start_y,
        viewport.full_w,
        viewport.full_h,
    );
    decode_bitmap_pixels(&bitmap, viewport.max_pixels, true).ok_or(ExtractError::Operation(
        "could not read rendered RGB bitmap",
    ))
}

pub(super) fn render_page_crop(
    pdf_page: &Page<'_>,
    form: Option<&FormFillEnv<'_>>,
    geometry: &PageGeometry,
    crop: BBox,
    config: &AssetExportConfig,
    max_pixels: u64,
) -> Result<Option<RasterPixels>, ExtractError> {
    let w_pt = crop.width().0;
    let h_pt = crop.height().0;
    if w_pt <= 0.0 || h_pt <= 0.0 {
        return Ok(None);
    }
    let (px_w, px_h, scale) = compute_render_dimensions(w_pt, h_pt, config, max_pixels);
    if px_w == 0 || px_h == 0 {
        return Ok(None);
    }
    let bitmap = white_bitmap(px_w as c_int, px_h as c_int)?;
    let raw = bitmap.handle.as_ptr();
    let handle = pdf_page.handle.as_ptr();
    let page_box = geometry.effective_box();
    let offset_x = -scale * (crop.left.0 - page_box.left.0);
    let offset_y = -scale * (page_box.top.0 - crop.top.0);
    let fs_matrix = ffi::FsMatrix {
        a: scale,
        b: 0.0,
        c: 0.0,
        d: scale,
        e: offset_x,
        f: offset_y,
    };
    let clip = ffi::FsRectF {
        left: 0.0,
        top: 0.0,
        right: px_w as f32,
        bottom: px_h as f32,
    };
    unsafe {
        ffi::FPDF_RenderPageBitmapWithMatrix(raw, handle, &fs_matrix, &clip, ffi::FPDF_ANNOT);
    }
    let full_w = (page_box.width().0 * scale).round().max(1.0) as c_int;
    let full_h = (page_box.height().0 * scale).round().max(1.0) as c_int;
    draw_form_overlay(
        raw,
        handle,
        form,
        offset_x.round() as c_int,
        offset_y.round() as c_int,
        full_w,
        full_h,
    );
    Ok(decode_bitmap_pixels(&bitmap, max_pixels, true))
}

fn draw_form_overlay(
    bitmap: *mut std::ffi::c_void,
    page_handle: *mut std::ffi::c_void,
    form: Option<&FormFillEnv<'_>>,
    start_x: c_int,
    start_y: c_int,
    size_x: c_int,
    size_y: c_int,
) {
    let Some(form) = form else {
        return;
    };
    let form_ptr = form.handle.as_ptr();
    unsafe {
        ffi::FORM_OnAfterLoadPage(page_handle, form_ptr);
        ffi::FPDF_FFLDraw(
            form_ptr,
            bitmap,
            page_handle,
            start_x,
            start_y,
            size_x,
            size_y,
            0,
            ffi::FPDF_ANNOT,
        );
        ffi::FORM_OnBeforeClosePage(page_handle, form_ptr);
    }
}

fn compute_render_dimensions(
    w_pt: f32,
    h_pt: f32,
    config: &AssetExportConfig,
    max_pixels: u64,
) -> (u32, u32, f32) {
    let mut scale = (config.figure_dpi.value().max(72.0)) / 72.0;
    let raw_pixels = f64::from(w_pt) * f64::from(h_pt) * f64::from(scale) * f64::from(scale);
    let limit = max_pixels.max(1) as f64;
    if raw_pixels > limit {
        scale *= (limit / raw_pixels).sqrt() as f32;
        let px_w = (w_pt * scale).floor().clamp(1.0, 16384.0) as u32;
        let px_h = (h_pt * scale).floor().clamp(1.0, 16384.0) as u32;
        return (px_w, px_h, scale);
    }
    let px_w = (w_pt * scale).round().clamp(1.0, 16384.0) as u32;
    let px_h = (h_pt * scale).round().clamp(1.0, 16384.0) as u32;
    (px_w, px_h, scale)
}

pub(super) fn white_bitmap(width: c_int, height: c_int) -> Result<Bitmap, ExtractError> {
    let bitmap = Bitmap::opaque(width, height)?;
    if unsafe { ffi::FPDFBitmap_FillRect(bitmap.handle.as_ptr(), 0, 0, width, height, 0xffff_ffff) }
        == 0
    {
        return Err(ExtractError::Operation("FPDFBitmap_FillRect"));
    }
    Ok(bitmap)
}

pub(super) fn decode_bitmap_pixels(
    bitmap: &Bitmap,
    max_pixels: u64,
    force_rgb: bool,
) -> Option<RasterPixels> {
    let raw = bitmap.handle.as_ptr();
    let (w, h, stride, format, buffer) = unsafe {
        (
            ffi::FPDFBitmap_GetWidth(raw),
            ffi::FPDFBitmap_GetHeight(raw),
            ffi::FPDFBitmap_GetStride(raw),
            ffi::FPDFBitmap_GetFormat(raw),
            ffi::FPDFBitmap_GetBuffer(raw),
        )
    };
    if w <= 0 || h <= 0 || stride <= 0 || buffer.is_null() {
        return None;
    }
    let (width, height) = (w as u32, h as u32);
    if u64::from(width) * u64::from(height) > max_pixels {
        return None;
    }
    let channels: usize = match format {
        ffi::FPDF_BITMAP_GRAY => 1,
        ffi::FPDF_BITMAP_BGR => 3,
        ffi::FPDF_BITMAP_BGRX | ffi::FPDF_BITMAP_BGRA => 4,
        _ => return None,
    };
    let stride = stride as usize;
    if stride < width as usize * channels {
        return None;
    }
    let total_len = stride.checked_mul(height as usize)?;
    let src = unsafe { std::slice::from_raw_parts(buffer.cast::<u8>(), total_len) };
    let keep_alpha = !force_rgb
        && format == ffi::FPDF_BITMAP_BGRA
        && has_non_opaque_alpha(src, width as usize, height as usize, stride);
    let out_fmt = if keep_alpha {
        ExportedPixelFormat::Rgba8
    } else {
        ExportedPixelFormat::Rgb8
    };
    let out_channels = if keep_alpha { 4 } else { 3 };
    let row_bytes = width as usize * out_channels;
    let mut dst = vec![0; row_bytes.checked_mul(height as usize)?];
    convert_bitmap_rows(src, &mut dst, width as usize, stride, format, keep_alpha);
    Some(RasterPixels {
        width,
        height,
        format: out_fmt,
        data: dst,
    })
}

fn convert_bitmap_rows(
    src: &[u8],
    dst: &mut [u8],
    width: usize,
    stride: usize,
    format: c_int,
    keep_alpha: bool,
) {
    let out_channels = if keep_alpha { 4 } else { 3 };
    for (source, target) in src
        .chunks_exact(stride)
        .zip(dst.chunks_exact_mut(width * out_channels))
    {
        match format {
            ffi::FPDF_BITMAP_GRAY => {
                for (&gray, rgb) in source[..width].iter().zip(target.chunks_exact_mut(3)) {
                    rgb.copy_from_slice(&[gray, gray, gray]);
                }
            }
            ffi::FPDF_BITMAP_BGR => {
                for (bgr, rgb) in source[..width * 3]
                    .chunks_exact(3)
                    .zip(target.chunks_exact_mut(3))
                {
                    rgb.copy_from_slice(&[bgr[2], bgr[1], bgr[0]]);
                }
            }
            _ if keep_alpha => {
                for (bgra, rgba) in source[..width * 4]
                    .chunks_exact(4)
                    .zip(target.chunks_exact_mut(4))
                {
                    rgba.copy_from_slice(&[bgra[2], bgra[1], bgra[0], bgra[3]]);
                }
            }
            _ => {
                for (bgra, rgb) in source[..width * 4]
                    .chunks_exact(4)
                    .zip(target.chunks_exact_mut(3))
                {
                    rgb.copy_from_slice(&[bgra[2], bgra[1], bgra[0]]);
                }
            }
        }
    }
}

fn has_non_opaque_alpha(src: &[u8], width: usize, height: usize, stride: usize) -> bool {
    for y in 0..height {
        let row = &src[y * stride..y * stride + width * 4];
        if row.chunks_exact(4).any(|px| px[3] < 255) {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pixel_conversion_ignores_stride_padding_and_preserves_alpha() {
        let src = [3, 2, 1, 0, 6, 5, 4, 200, 77, 88, 99, 100];
        let mut rgba = [0; 8];
        convert_bitmap_rows(&src, &mut rgba, 2, 12, ffi::FPDF_BITMAP_BGRA, true);
        assert_eq!(rgba, [1, 2, 3, 0, 4, 5, 6, 200]);
        let mut rgb = [0; 6];
        convert_bitmap_rows(&src, &mut rgb, 2, 12, ffi::FPDF_BITMAP_BGRX, false);
        assert_eq!(rgb, [1, 2, 3, 4, 5, 6]);
        convert_bitmap_rows(
            &[12, 34, 77, 88],
            &mut rgb,
            2,
            4,
            ffi::FPDF_BITMAP_GRAY,
            false,
        );
        assert_eq!(rgb, [12, 12, 12, 34, 34, 34]);
    }
}
