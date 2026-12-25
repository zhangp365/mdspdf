use super::{Document, FormFillEnv, LibrarySession, Page, export, ffi};
use crate::model::{ExtractError, PageIndex, RenderCrop};
use std::path::Path;

const MAX_SIDE: f64 = 8192.0;
const MAX_PIXELS: u64 = 40_000_000;

pub enum RasterSource<'a> {
    File(&'a Path),
    Memory(&'a [u8]),
}

pub struct RasterPage {
    pub page: PageIndex,
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<u8>,
}

pub fn render_pages<E: From<ExtractError>>(
    source: RasterSource<'_>,
    pages: &[PageIndex],
    dpi: u16,
    consume: impl FnMut(RasterPage) -> Result<(), E>,
) -> Result<(), E> {
    render_pages_with_crop(source, pages, dpi, None, consume)
}

pub fn render_pages_with_crop<E: From<ExtractError>>(
    source: RasterSource<'_>,
    pages: &[PageIndex],
    dpi: u16,
    crop: Option<RenderCrop>,
    mut consume: impl FnMut(RasterPage) -> Result<(), E>,
) -> Result<(), E> {
    if !(72..=600).contains(&dpi) {
        return Err(ExtractError::Operation("render DPI is out of range").into());
    }
    let library = LibrarySession::acquire();
    let document = match source {
        RasterSource::File(path) => Document::load_file(&library, path)?,
        RasterSource::Memory(bytes) => {
            Document::load(&library, bytes).map_err(ExtractError::from)?
        }
    };
    let page_count = document.page_count().map_err(ExtractError::from)?;
    let form = FormFillEnv::init(&document);
    for &page in pages {
        if page.zero_based() >= page_count {
            return Err(ExtractError::InvalidPageSelection { page, page_count }.into());
        }
        consume(render_page(&document, form.as_ref(), page, dpi, crop)?)?;
    }
    Ok(())
}

fn render_page(
    document: &Document<'_>,
    form: Option<&FormFillEnv<'_>>,
    index: PageIndex,
    dpi: u16,
    crop: Option<RenderCrop>,
) -> Result<RasterPage, ExtractError> {
    let raw_index = i32::try_from(index.zero_based())
        .map_err(|_| ExtractError::Operation("page index overflow"))?;
    let page = Page::load(document, raw_index)?;
    let handle = page.handle.as_ptr();
    let scale = f64::from(dpi) / 72.0;
    let (page_w_pt, page_h_pt) = unsafe {
        (
            f64::from(ffi::FPDF_GetPageWidthF(handle)),
            f64::from(ffi::FPDF_GetPageHeightF(handle)),
        )
    };
    let full_w = (page_w_pt * scale).ceil();
    let full_h = (page_h_pt * scale).ceil();
    if !full_w.is_finite() || !full_h.is_finite() || full_w < 1.0 || full_h < 1.0 {
        return Err(ExtractError::Operation("invalid PDFium page dimensions"));
    }
    let (start_x, start_y, out_w, out_h) =
        resolve_render_viewport(index, page_w_pt, page_h_pt, full_w, full_h, scale, crop)?;
    let bitmap = export::white_bitmap(out_w, out_h)?;
    let raw = bitmap.handle.as_ptr();
    unsafe {
        ffi::FPDF_RenderPageBitmap(
            raw,
            handle,
            start_x,
            start_y,
            full_w as i32,
            full_h as i32,
            0,
            ffi::FPDF_ANNOT,
        );
        if let Some(form) = form {
            let form = form.handle.as_ptr();
            ffi::FORM_OnAfterLoadPage(handle, form);
            ffi::FPDF_FFLDraw(
                form,
                raw,
                handle,
                start_x,
                start_y,
                full_w as i32,
                full_h as i32,
                0,
                ffi::FPDF_ANNOT,
            );
            ffi::FORM_OnBeforeClosePage(handle, form);
        }
    }
    let pixels = export::decode_bitmap_pixels(&bitmap, MAX_PIXELS, true).ok_or(
        ExtractError::Operation("could not read rendered RGB bitmap"),
    )?;
    Ok(RasterPage {
        page: index,
        width: pixels.width,
        height: pixels.height,
        rgb: pixels.data,
    })
}

fn resolve_render_viewport(
    index: PageIndex,
    page_w_pt: f64,
    page_h_pt: f64,
    full_w: f64,
    full_h: f64,
    scale: f64,
    crop: Option<RenderCrop>,
) -> Result<(i32, i32, i32, i32), ExtractError> {
    let (crop_x, crop_y, out_w, out_h) = match crop {
        None => (0.0, 0.0, full_w, full_h),
        Some(RenderCrop::Normalized {
            x,
            y,
            width,
            height,
        }) => {
            let x0 = (f64::from(x) * full_w).floor().clamp(0.0, full_w);
            let y0 = (f64::from(y) * full_h).floor().clamp(0.0, full_h);
            let x1 = ((f64::from(x) + f64::from(width)) * full_w)
                .ceil()
                .clamp(0.0, full_w);
            let y1 = ((f64::from(y) + f64::from(height)) * full_h)
                .ceil()
                .clamp(0.0, full_h);
            (x0, y0, x1 - x0, y1 - y0)
        }
        Some(RenderCrop::Points {
            x,
            y,
            width,
            height,
        }) => {
            let x0 = (f64::from(x).clamp(0.0, page_w_pt) * scale).floor();
            let y0 = (f64::from(y).clamp(0.0, page_h_pt) * scale).floor();
            let x1 = ((f64::from(x) + f64::from(width)).clamp(0.0, page_w_pt) * scale).ceil();
            let y1 = ((f64::from(y) + f64::from(height)).clamp(0.0, page_h_pt) * scale).ceil();
            (x0, y0, x1 - x0, y1 - y0)
        }
    };
    if out_w < 1.0 || out_h < 1.0 {
        return Err(ExtractError::Operation(
            "crop region lies outside the page or is empty",
        ));
    }
    if out_w > MAX_SIDE || out_h > MAX_SIDE || out_w * out_h > MAX_PIXELS as f64 {
        return Err(ExtractError::RenderSize { page: index });
    }
    Ok((
        -(crop_x as i32),
        -(crop_y as i32),
        out_w as i32,
        out_h as i32,
    ))
}
