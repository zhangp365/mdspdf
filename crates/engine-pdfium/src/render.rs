use super::{PdfiumEngine, encoding::write_png, to_page_indices};
use mdspdf_core::{
    CropBox, ErrorCode, Failure, ImageFormat, MAX_OUTPUT_BYTES, MAX_OUTPUT_FILES, PageNumber,
    RenderDpi, RenderedPage,
};
use opendataloader_rs::{
    model::{ExtractError, RenderCrop},
    pdfium::{RasterPage, RasterSource, render_pages_with_crop},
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
        let RenderOptions { dpi, format, crop } = options;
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
                write_image(&path, &raster, format).map_err(output_error)?;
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
                    width: raster.width,
                    height: raster.height,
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

fn write_image(path: &Path, page: &RasterPage, format: ImageFormat) -> anyhow::Result<()> {
    let RasterPage {
        width, height, rgb, ..
    } = page;
    if format == ImageFormat::Png {
        return Ok(write_png(path, *width, *height, png::ColorType::Rgb, rgb)?);
    }
    let mut writer = BufWriter::new(File::create(path)?);
    match format {
        ImageFormat::Png => unreachable!("PNG uses the shared asset encoder"),
        ImageFormat::Jpg => jpeg_encoder::Encoder::new(&mut writer, 90).encode(
            rgb,
            u16::try_from(*width)?,
            u16::try_from(*height)?,
            jpeg_encoder::ColorType::Rgb,
        )?,
        ImageFormat::Webp => image_webp::WebPEncoder::new(&mut writer).encode(
            rgb,
            *width,
            *height,
            image_webp::ColorType::Rgb8,
        )?,
    }
    writer.flush()?;
    Ok(())
}
