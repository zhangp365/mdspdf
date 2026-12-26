use super::{
    geom::PageGeometry,
    handles::Page,
    rasterizer::{RasterPixels, render_page_crop},
};
use crate::model::{AssetExportConfig, ExportedPixelFormat, ExtractError};

const THUMBNAIL_MAX_PIXELS: u64 = 400_000;
const MIN_TEXT_BANDS: usize = 5;

pub(super) fn contains_text_bands(page: &Page<'_>) -> Result<bool, ExtractError> {
    let geometry = PageGeometry::read(page);
    let thumbnail = render_page_crop(
        page,
        None,
        &geometry,
        geometry.effective_box(),
        &AssetExportConfig::default(),
        THUMBNAIL_MAX_PIXELS,
    )?;
    let Some(RasterPixels {
        width,
        height,
        format: ExportedPixelFormat::Rgb8,
        data: pixels,
    }) = thumbnail
    else {
        return Ok(false);
    };
    let (width, height) = (width as usize, height as usize);
    let pixel = |x, y| {
        let offset = (y * width + x) * 3;
        let rgb = &pixels[offset..offset + 3];
        (u16::from(rgb[0]) * 3 + u16::from(rgb[1]) * 6 + u16::from(rgb[2])) / 10
    };
    Ok(has_text_bands(width, height, pixel) || has_text_bands(height, width, |x, y| pixel(y, x)))
}

fn has_text_bands(width: usize, height: usize, luminance: impl Fn(usize, usize) -> u16) -> bool {
    let left = width / 20;
    let right = width - left;
    let top = height / 20;
    let bottom = height - top;
    let mut run_height = 0;
    let mut bands = 0;
    for y in top..bottom {
        let mut transitions = 0;
        let mut light_pixels = 0;
        let mut was_dark = false;
        for x in left..right {
            let gray = luminance(x, y);
            let dark = gray < 145;
            transitions += usize::from(x > left && dark != was_dark);
            light_pixels += usize::from(gray >= 190);
            was_dark = dark;
        }
        // Text tends to form short bands of alternating ink and light background.
        if transitions >= 10 && light_pixels * 5 >= (right - left) * 3 {
            run_height += 1;
        } else {
            bands += usize::from((2..=24).contains(&run_height));
            if bands >= MIN_TEXT_BANDS {
                return true;
            }
            run_height = 0;
        }
    }
    bands + usize::from((2..=24).contains(&run_height)) >= MIN_TEXT_BANDS
}
