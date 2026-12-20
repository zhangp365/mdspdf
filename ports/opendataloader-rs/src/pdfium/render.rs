use super::{Document, FormFillEnv, LibrarySession, Page, export, ffi};
use crate::model::{ExtractError, PageIndex};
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
        consume(render_page(&document, form.as_ref(), page, dpi)?)?;
    }
    Ok(())
}

fn render_page(
    document: &Document<'_>,
    form: Option<&FormFillEnv<'_>>,
    index: PageIndex,
    dpi: u16,
) -> Result<RasterPage, ExtractError> {
    let raw_index = i32::try_from(index.zero_based())
        .map_err(|_| ExtractError::Operation("page index overflow"))?;
    let page = Page::load(document, raw_index)?;
    let handle = page.handle.as_ptr();
    let scale = f64::from(dpi) / 72.0;
    // PDFium returns displayed dimensions, including the crop box and page rotation.
    let (width, height) = unsafe {
        (
            ffi::FPDF_GetPageWidthF(handle),
            ffi::FPDF_GetPageHeightF(handle),
        )
    };
    let width = (f64::from(width) * scale).ceil();
    let height = (f64::from(height) * scale).ceil();
    if !width.is_finite() || !height.is_finite() || width < 1.0 || height < 1.0 {
        return Err(ExtractError::Operation("invalid PDFium page dimensions"));
    }
    if width > MAX_SIDE || height > MAX_SIDE || width * height > MAX_PIXELS as f64 {
        return Err(ExtractError::RenderSize { page: index });
    }
    let (width, height) = (width as i32, height as i32);
    let bitmap = export::white_bitmap(width, height)?;
    let raw = bitmap.handle.as_ptr();
    // The page, bitmap and form environment belong to the same locked session.
    unsafe {
        ffi::FPDF_RenderPageBitmap(raw, handle, 0, 0, width, height, 0, ffi::FPDF_ANNOT);
        if let Some(form) = form {
            let form = form.handle.as_ptr();
            ffi::FORM_OnAfterLoadPage(handle, form);
            ffi::FPDF_FFLDraw(form, raw, handle, 0, 0, width, height, 0, ffi::FPDF_ANNOT);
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
