use super::{PdfiumEngine, encoding::write_png, to_page_indices};
use mdspdf_core::{
    CropBox, ErrorCode, Failure, ImageFormat, MAX_OUTPUT_BYTES, MAX_OUTPUT_FILES, PageNumber,
    RenderDpi, RenderedPage, Rotation,
};
use opendataloader_rs::{
    model::{ExtractError, RenderCrop},
    pdfium::{RasterSource, render_pages_with_crop},
};
use std::{
    fs::{self, File},
    io::{BufWriter, Write},
    path::Path,
};

pub enum RenderDestination<'a> {
    File(&'a Path),
    Directory(&'a Path),
}

#[derive(Clone, Copy, Debug)]
pub struct RenderOptions {
    pub dpi: RenderDpi,
    pub format: ImageFormat,
    pub crop: Option<CropBox>,
    pub rotation: Option<Rotation>,
}

impl PdfiumEngine {
    pub fn render(
        &self,
        input: &Path,
        decrypted: Option<&[u8]>,
        pages: &[PageNumber],
        destination: RenderDestination<'_>,
        options: RenderOptions,
    ) -> Result<Vec<RenderedPage>, Failure> {
        let RenderOptions {
            dpi,
            format,
            crop,
            rotation,
        } = options;
        if matches!(destination, RenderDestination::File(_)) && pages.len() != 1 {
            return Err(Failure::from_code(
                ErrorCode::InvalidArguments,
                "rendering multiple pages requires an output directory, for example -o pages/ --format png",
            ));
        }
        if pages.len() > MAX_OUTPUT_FILES {
            return Err(Failure::from_code(
                ErrorCode::ResourceLimit,
                "too many output images",
            ));
        }
        let mut rendered = Vec::with_capacity(pages.len());
        let mut total_bytes = 0u64;
        let source = decrypted.map_or(RasterSource::File(input), RasterSource::Memory);
        let render_crop = crop.map(to_render_crop);
        render_pages_with_crop(
            source,
            &to_page_indices(pages),
            dpi.into(),
            render_crop,
            |raster| {
                let page = raster.page.one_based();
                let (path, file) = match destination {
                    RenderDestination::Directory(dir) => {
                        let name = format!("page-{page:04}.{}", format.extension());
                        (dir.join(&name), Some(name))
                    }
                    RenderDestination::File(path) => (path.to_owned(), None),
                };
                let (width, height, rotated_rgb) = match rotation {
                    Some(rot) => {
                        let (w, h, buf) = rotate_rgb(&raster.rgb, raster.width, raster.height, rot);
                        (w, h, Some(buf))
                    }
                    None => (raster.width, raster.height, None),
                };
                let rgb = rotated_rgb.as_deref().unwrap_or(&raster.rgb);
                write_image(&path, width, height, rgb, format).map_err(output_error)?;
                let bytes = fs::metadata(path).map_err(output_error)?.len();
                total_bytes = total_bytes.saturating_add(bytes);
                if total_bytes > MAX_OUTPUT_BYTES {
                    return Err(Failure::from_code(
                        ErrorCode::ResourceLimit,
                        "rendered images exceed output byte quota",
                    )
                    .into());
                }
                rendered.push(RenderedPage {
                    page: PageNumber::try_from(page).expect("1-based page number"),
                    file,
                    width,
                    height,
                    bytes,
                });
                Ok::<_, anyhow::Error>(())
            },
        )
        .map_err(|error| {
            error.downcast::<Failure>().unwrap_or_else(|error| {
                let code = match error.downcast_ref::<ExtractError>() {
                    Some(ExtractError::RenderSize { .. }) => ErrorCode::ResourceLimit,
                    Some(ExtractError::LoadFailed { .. }) => ErrorCode::InvalidInput,
                    _ => ErrorCode::EngineFailed,
                };
                Failure::from_code(code, format!("{error:#}"))
            })
        })?;
        Ok(rendered)
    }
}

fn to_render_crop(crop: CropBox) -> RenderCrop {
    match crop {
        CropBox::Normalized {
            x,
            y,
            width,
            height,
        } => RenderCrop::Normalized {
            x,
            y,
            width,
            height,
        },
        CropBox::Points {
            x,
            y,
            width,
            height,
        } => RenderCrop::Points {
            x,
            y,
            width,
            height,
        },
    }
}

fn output_error(error: impl std::fmt::Display) -> Failure {
    Failure::from_code(ErrorCode::OutputWriteFailed, error.to_string())
}

fn rotate_rgb(rgb: &[u8], width: u32, height: u32, rotation: Rotation) -> (u32, u32, Vec<u8>) {
    let w = width as usize;
    let h = height as usize;
    let mut out = vec![0u8; w * h * 3];
    match rotation.degrees() {
        90 => {
            let (nw, nh) = (h, w);
            for y in 0..h {
                let nx = h - 1 - y;
                for x in 0..w {
                    let ny = x;
                    let src = (y * w + x) * 3;
                    let dst = (ny * nw + nx) * 3;
                    out[dst..dst + 3].copy_from_slice(&rgb[src..src + 3]);
                }
            }
            (nw as u32, nh as u32, out)
        }
        180 => {
            for y in 0..h {
                let ny = h - 1 - y;
                for x in 0..w {
                    let nx = w - 1 - x;
                    let src = (y * w + x) * 3;
                    let dst = (ny * w + nx) * 3;
                    out[dst..dst + 3].copy_from_slice(&rgb[src..src + 3]);
                }
            }
            (width, height, out)
        }
        270 => {
            let (nw, nh) = (h, w);
            for y in 0..h {
                let nx = y;
                for x in 0..w {
                    let ny = w - 1 - x;
                    let src = (y * w + x) * 3;
                    let dst = (ny * nw + nx) * 3;
                    out[dst..dst + 3].copy_from_slice(&rgb[src..src + 3]);
                }
            }
            (nw as u32, nh as u32, out)
        }
        _ => (width, height, rgb.to_vec()),
    }
}

fn write_image(
    path: &Path,
    width: u32,
    height: u32,
    rgb: &[u8],
    format: ImageFormat,
) -> anyhow::Result<()> {
    if format == ImageFormat::Png {
        return Ok(write_png(path, width, height, png::ColorType::Rgb, rgb)?);
    }
    let mut writer = BufWriter::new(File::create(path)?);
    match format {
        ImageFormat::Png => unreachable!("PNG uses the shared asset encoder"),
        ImageFormat::Jpg => jpeg_encoder::Encoder::new(&mut writer, 90).encode(
            rgb,
            u16::try_from(width)?,
            u16::try_from(height)?,
            jpeg_encoder::ColorType::Rgb,
        )?,
        ImageFormat::Webp => image_webp::WebPEncoder::new(&mut writer).encode(
            rgb,
            width,
            height,
            image_webp::ColorType::Rgb8,
        )?,
    }
    writer.flush()?;
    Ok(())
}
