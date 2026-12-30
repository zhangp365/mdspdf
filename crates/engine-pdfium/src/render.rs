use super::{
    PdfiumEngine,
    encoding::{RenderEncodeTask, RenderEncodingQueue, write_rendered_image},
    to_page_indices,
};
use mdspdf_core::{
    CropBox, ErrorCode, Failure, ImageFormat, MAX_OUTPUT_BYTES, MAX_OUTPUT_FILES, PageNumber,
    RenderDpi, RenderedPage, Rotation,
};
use opendataloader_rs::{
    model::{ExtractError, RenderCrop},
    pdfium::{RasterSource, render_pages_with_crop},
};
use std::{fs, path::Path};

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
        let mut slots: Vec<Option<RenderedPage>> =
            std::iter::repeat_with(|| None).take(pages.len()).collect();
        let mut total_bytes = 0u64;
        let mut next_slot = 0usize;
        let mut queue = if pages.len() > 1 {
            Some(RenderEncodingQueue::new().map_err(output_error)?)
        } else {
            None
        };
        let source = decrypted.map_or(RasterSource::File(input), RasterSource::Memory);
        let (render_crop, post_rotate_points_crop) = match (crop, rotation) {
            (Some(c @ CropBox::Normalized { .. }), Some(rot)) => (
                Some(to_render_crop(inverse_rotate_normalized_crop(c, rot))),
                None,
            ),
            (Some(c @ CropBox::Points { .. }), Some(_)) => (None, Some(c)),
            (Some(c), None) => (Some(to_render_crop(c)), None),
            (None, _) => (None, None),
        };
        let account = |slot_index: usize,
                       page_result: Result<RenderedPage, ExtractError>,
                       slots: &mut [Option<RenderedPage>],
                       total_bytes: &mut u64|
         -> Result<(), anyhow::Error> {
            let entry = page_result.map_err(output_error)?;
            *total_bytes = total_bytes.saturating_add(entry.bytes);
            if *total_bytes > MAX_OUTPUT_BYTES {
                return Err(Failure::from_code(
                    ErrorCode::ResourceLimit,
                    "rendered images exceed output byte quota",
                )
                .into());
            }
            slots[slot_index] = Some(entry);
            Ok(())
        };
        let render_result = render_pages_with_crop(
            source,
            &to_page_indices(pages),
            dpi.into(),
            render_crop,
            |raster| {
                let slot_index = next_slot;
                next_slot += 1;
                let page_num = raster.page.one_based();
                let page = PageNumber::try_from(page_num).expect("1-based page number");
                let (path, file) = match destination {
                    RenderDestination::Directory(dir) => {
                        let name = format!("page-{page_num:04}.{}", format.extension());
                        (dir.join(&name), Some(name))
                    }
                    RenderDestination::File(path) => (path.to_owned(), None),
                };
                let (mut width, mut height, mut owned_rgb) = match rotation {
                    Some(rot) => {
                        let (w, h, buf) = rotate_rgb(&raster.rgb, raster.width, raster.height, rot);
                        (w, h, Some(buf))
                    }
                    None => (raster.width, raster.height, None),
                };
                if let Some(CropBox::Points {
                    x,
                    y,
                    width: cw,
                    height: ch,
                }) = post_rotate_points_crop
                {
                    let src = owned_rgb.as_deref().unwrap_or(&raster.rgb);
                    let crop = PointCrop {
                        x: f64::from(x),
                        y: f64::from(y),
                        width: f64::from(cw),
                        height: f64::from(ch),
                    };
                    let (nw, nh, cropped) = crop_rgb_points(src, width, height, dpi.into(), crop)?;
                    width = nw;
                    height = nh;
                    owned_rgb = Some(cropped);
                }
                if let Some(q) = queue.as_mut() {
                    while let Some(done) = q.poll() {
                        account(done.slot_index, done.result, &mut slots, &mut total_bytes)?;
                    }
                    let rgb = owned_rgb.unwrap_or(raster.rgb);
                    let task = RenderEncodeTask {
                        slot_index,
                        page,
                        path,
                        file,
                        width,
                        height,
                        rgb,
                        format,
                    };
                    if RenderEncodingQueue::oversized(&task) {
                        while q.pending() {
                            let done = q.wait().map_err(output_error)?;
                            account(done.slot_index, done.result, &mut slots, &mut total_bytes)?;
                        }
                        write_rendered_image(
                            &task.path,
                            task.width,
                            task.height,
                            &task.rgb,
                            task.format,
                        )
                        .map_err(output_error)?;
                        let bytes = fs::metadata(&task.path).map_err(output_error)?.len();
                        account(
                            task.slot_index,
                            Ok(RenderedPage {
                                page: task.page,
                                file: task.file,
                                width: task.width,
                                height: task.height,
                                bytes,
                            }),
                            &mut slots,
                            &mut total_bytes,
                        )?;
                    } else {
                        while !q.fits(&task) {
                            let done = q.wait().map_err(output_error)?;
                            account(done.slot_index, done.result, &mut slots, &mut total_bytes)?;
                        }
                        q.submit(task).map_err(output_error)?;
                    }
                } else {
                    let rgb = owned_rgb.as_deref().unwrap_or(&raster.rgb);
                    write_rendered_image(&path, width, height, rgb, format)
                        .map_err(output_error)?;
                    let bytes = fs::metadata(&path).map_err(output_error)?.len();
                    account(
                        slot_index,
                        Ok(RenderedPage {
                            page,
                            file,
                            width,
                            height,
                            bytes,
                        }),
                        &mut slots,
                        &mut total_bytes,
                    )?;
                }
                Ok::<_, anyhow::Error>(())
            },
        );
        let mut first_err: Option<anyhow::Error> = render_result.err();
        if let Some(mut q) = queue.take() {
            while q.pending() {
                match q.wait() {
                    Ok(done) => {
                        if let Err(err) =
                            account(done.slot_index, done.result, &mut slots, &mut total_bytes)
                        {
                            first_err.get_or_insert(err);
                        }
                    }
                    Err(err) => {
                        first_err.get_or_insert(output_error(err).into());
                        break;
                    }
                }
            }
        }
        if let Some(error) = first_err {
            return Err(error.downcast::<Failure>().unwrap_or_else(|error| {
                let code = match error.downcast_ref::<ExtractError>() {
                    Some(ExtractError::RenderSize { .. }) => ErrorCode::ResourceLimit,
                    Some(ExtractError::LoadFailed { .. }) => ErrorCode::InvalidInput,
                    _ => ErrorCode::EngineFailed,
                };
                Failure::from_code(code, format!("{error:#}"))
            }));
        }
        Ok(slots.into_iter().flatten().collect())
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

/// Maps a normalized crop box specified in post-rotation visual coordinates back into
/// pre-rotation PDF page coordinates so pdfium can rasterize only the needed region.
fn inverse_rotate_normalized_crop(crop: CropBox, rotation: Rotation) -> CropBox {
    let CropBox::Normalized {
        x,
        y,
        width,
        height,
    } = crop
    else {
        return crop;
    };
    let (ox, oy, ow, oh) = match rotation.degrees() {
        90 => (y, (1.0 - (x + width)).clamp(0.0, 1.0), height, width),
        180 => (
            (1.0 - (x + width)).clamp(0.0, 1.0),
            (1.0 - (y + height)).clamp(0.0, 1.0),
            width,
            height,
        ),
        270 => ((1.0 - (y + height)).clamp(0.0, 1.0), x, height, width),
        _ => (x, y, width, height),
    };
    CropBox::Normalized {
        x: ox,
        y: oy,
        width: ow,
        height: oh,
    }
}

struct PointCrop {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

fn crop_rgb_points(
    rgb: &[u8],
    width: u32,
    height: u32,
    dpi: u16,
    crop: PointCrop,
) -> Result<(u32, u32, Vec<u8>), Failure> {
    let scale = f64::from(dpi) / 72.0;
    let x0 = (crop.x * scale).floor().clamp(0.0, f64::from(width)) as u32;
    let y0 = (crop.y * scale).floor().clamp(0.0, f64::from(height)) as u32;
    let x1 = ((crop.x + crop.width) * scale)
        .ceil()
        .clamp(f64::from(x0), f64::from(width)) as u32;
    let y1 = ((crop.y + crop.height) * scale)
        .ceil()
        .clamp(f64::from(y0), f64::from(height)) as u32;
    let cw = x1.saturating_sub(x0);
    let ch = y1.saturating_sub(y0);
    if cw == 0 || ch == 0 {
        return Err(Failure::from_code(
            ErrorCode::InvalidArguments,
            "crop region is empty after applying rotation",
        ));
    }
    let mut out = vec![0u8; (cw as usize) * (ch as usize) * 3];
    let src_stride = (width as usize) * 3;
    let dst_stride = (cw as usize) * 3;
    for row in 0..(ch as usize) {
        let src_start = ((y0 as usize) + row) * src_stride + (x0 as usize) * 3;
        let dst_start = row * dst_stride;
        out[dst_start..dst_start + dst_stride]
            .copy_from_slice(&rgb[src_start..src_start + dst_stride]);
    }
    Ok((cw, ch, out))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inverse_rotate_normalized_crop_maps_post_rotation_quadrants() {
        // Post-rotation top-right quadrant: x=0.5..1.0, y=0.0..0.5
        let tr = CropBox::Normalized {
            x: 0.5,
            y: 0.0,
            width: 0.5,
            height: 0.5,
        };
        // 90 CW: original top-left becomes top-right
        assert_eq!(
            inverse_rotate_normalized_crop(tr, Rotation::try_from(90).unwrap()),
            CropBox::Normalized {
                x: 0.0,
                y: 0.0,
                width: 0.5,
                height: 0.5,
            }
        );
        // 180: original bottom-left becomes top-right
        assert_eq!(
            inverse_rotate_normalized_crop(tr, Rotation::try_from(180).unwrap()),
            CropBox::Normalized {
                x: 0.0,
                y: 0.5,
                width: 0.5,
                height: 0.5,
            }
        );
        // 270 CW: original bottom-right becomes top-right
        assert_eq!(
            inverse_rotate_normalized_crop(tr, Rotation::try_from(270).unwrap()),
            CropBox::Normalized {
                x: 0.5,
                y: 0.5,
                width: 0.5,
                height: 0.5,
            }
        );
    }

    #[test]
    fn rotate_then_crop_matches_inverse_crop_then_rotate() {
        // 4x2 synthetic RGB image where every pixel encodes (x, y)
        let (w, h) = (4u32, 2u32);
        let mut img = Vec::with_capacity((w * h * 3) as usize);
        for y in 0..h {
            for x in 0..w {
                img.extend_from_slice(&[x as u8, y as u8, (y * 10 + x) as u8]);
            }
        }
        // Rotate 90 CW -> 2x4 image; take bottom half (x=0..1.0, y=0.5..1.0) => 2x2
        let (rw, rh, rot) = rotate_rgb(&img, w, h, Rotation::try_from(90).unwrap());
        assert_eq!((rw, rh), (2, 4));
        let (_, _, expected) = crop_rgb_points(
            &rot,
            rw,
            rh,
            72,
            PointCrop {
                x: 0.0,
                y: 2.0,
                width: 2.0,
                height: 2.0,
            },
        )
        .unwrap();

        // Inverse-mapped normalized crop in original 4x2: x=0.5..1.0 (cols 2..4), y=0..1.0 (rows 0..2)
        let inv = inverse_rotate_normalized_crop(
            CropBox::Normalized {
                x: 0.0,
                y: 0.5,
                width: 1.0,
                height: 0.5,
            },
            Rotation::try_from(90).unwrap(),
        );
        let CropBox::Normalized {
            x,
            y,
            width,
            height,
        } = inv
        else {
            unreachable!()
        };
        let (cw, ch, pre_cropped) = crop_rgb_points(
            &img,
            w,
            h,
            72,
            PointCrop {
                x: f64::from(x) * f64::from(w),
                y: f64::from(y) * f64::from(h),
                width: f64::from(width) * f64::from(w),
                height: f64::from(height) * f64::from(h),
            },
        )
        .unwrap();
        let (fw, fh, actual) = rotate_rgb(&pre_cropped, cw, ch, Rotation::try_from(90).unwrap());
        assert_eq!((fw, fh), (2, 2));
        assert_eq!(actual, expected);
    }
}
