use super::{Affine2D, ImageBox, PageGeometry, ffi, read_object_matrix};
use crate::{
    model::{BBox, LineOrientation, Pt, Rgba, TextSpan, VectorLine},
    pdfium::handles::Bitmap,
};
use std::{ffi::c_void, ptr::NonNull};

pub(crate) struct RasterRules {
    bbox: BBox,
    lines: Vec<VectorLine>,
}

struct Pixels<'a> {
    data: &'a [u8],
    width: usize,
    height: usize,
    stride: usize,
    channels: usize,
    alpha: bool,
    ignore_black: bool,
}

impl Pixels<'_> {
    fn dark(&self, x: usize, y: usize) -> bool {
        let i = y * self.stride + x * self.channels;
        let pixel = &self.data[i..i + self.channels];
        (!self.alpha || pixel[3] >= 128)
            && (!self.ignore_black
                || pixel[..self.channels.min(3)]
                    .iter()
                    .copied()
                    .max()
                    .unwrap_or(0)
                    > 32)
            && pixel[..self.channels.min(3)]
                .iter()
                .copied()
                .min()
                .unwrap_or(255)
                < 210
    }
}

/// Recover ruling from small background images. Rules are retained only when
/// independent, extractable quantitative records align over the same image.
pub(super) fn extract(
    object: *mut c_void,
    parent: Affine2D,
    geometry: &PageGeometry,
    image: &ImageBox,
) -> Option<RasterRules> {
    let pixels = image.pixel_width.checked_mul(image.pixel_height)?;
    if image.has_transparency
        || pixels > 1_000_000
        || image.pixel_width < 80
        || image.pixel_height < 60
        || image.bbox.width().0 < 100.0
        || image.bbox.height().0 < 50.0
    {
        return None;
    }
    let ctm = parent.concat(read_object_matrix(object));
    let origin = geometry.map_point(ctm.e, ctm.f);
    let x_end = ctm.transform_point(1.0, 0.0);
    let x_end = geometry.map_point(x_end.0, x_end.1);
    let y_end = ctm.transform_point(0.0, 1.0);
    let y_end = geometry.map_point(y_end.0, y_end.1);
    if (x_end.1.0 - origin.1.0).abs() > 0.5
        || (y_end.0.0 - origin.0.0).abs() > 0.5
        || (x_end.0.0 - origin.0.0).abs() < 0.5
        || (y_end.1.0 - origin.1.0).abs() < 0.5
    {
        return None;
    }
    // SAFETY: PDFium returns a caller-owned bitmap, destroyed by Bitmap's Drop.
    let handle = NonNull::new(unsafe { ffi::FPDFImageObj_GetBitmap(object) })?;
    let bitmap = Bitmap { handle };
    let raw = bitmap.handle.as_ptr();
    // SAFETY: the bitmap is live and the PDFium session lock is held.
    let (width, height, stride, format, buffer) = unsafe {
        (
            ffi::FPDFBitmap_GetWidth(raw),
            ffi::FPDFBitmap_GetHeight(raw),
            ffi::FPDFBitmap_GetStride(raw),
            ffi::FPDFBitmap_GetFormat(raw),
            ffi::FPDFBitmap_GetBuffer(raw),
        )
    };
    let channels = match format {
        1 => 1,
        2 => 3,
        3 | 4 => 4,
        _ => return None,
    };
    if width <= 0 || height <= 0 || stride < width.checked_mul(channels)? || buffer.is_null() {
        return None;
    }
    let length = (stride as usize).checked_mul(height as usize)?;
    if length > 8_000_000 {
        return None;
    }
    // SAFETY: stride*height is the checked allocation size of this live bitmap.
    let data = unsafe { std::slice::from_raw_parts(buffer as *const u8, length) };
    let mut pixels = Pixels {
        data,
        width: width as usize,
        height: height as usize,
        stride: stride as usize,
        channels: channels as usize,
        alpha: format == 4,
        ignore_black: false,
    };
    // GetBitmap omits a PDF soft mask. Its transparent surround can therefore
    // be represented by a dominant black color instead of an alpha channel.
    let black_samples = (0..256)
        .filter(|i| {
            let x = (i * 37 + 13) % pixels.width;
            let y = (i * 29 + 11) % pixels.height;
            let offset = y * pixels.stride + x * pixels.channels;
            pixels.data[offset..offset + pixels.channels.min(3)]
                .iter()
                .all(|&c| c < 32)
        })
        .count();
    pixels.ignore_black = black_samples * 5 >= 256 * 3;
    let mut lines = Vec::new();
    for orientation in [LineOrientation::Horizontal, LineOrientation::Vertical] {
        let (axes, along) = match orientation {
            LineOrientation::Horizontal => (pixels.height, pixels.width),
            LineOrientation::Vertical => (pixels.width, pixels.height),
        };
        let mut runs: Vec<(usize, usize, usize, usize)> = Vec::new();
        for axis in 0..axes {
            let mut start = 0;
            while start < along {
                let dark = |i| match orientation {
                    LineOrientation::Horizontal => pixels.dark(i, axis),
                    LineOrientation::Vertical => pixels.dark(axis, i),
                };
                while start < along && !dark(start) {
                    start += 1;
                }
                let mut end = start;
                while end < along && dark(end) {
                    end += 1;
                }
                if end - start >= 40 {
                    if let Some(previous) = runs.iter_mut().rev().find(|r| {
                        r.1 + 1 == axis && r.2.abs_diff(start) <= 2 && r.3.abs_diff(end) <= 2
                    }) {
                        previous.1 = axis;
                    } else {
                        runs.push((axis, axis, start, end));
                    }
                }
                start = end + 1;
            }
        }
        for (first, last, lo, hi) in runs {
            if last - first > 3 {
                continue;
            }
            let sx = (x_end.0.0 - origin.0.0) / width as f32;
            let sy = (y_end.1.0 - origin.1.0) / height as f32;
            let (start, end, thickness) = match orientation {
                LineOrientation::Horizontal => {
                    let y = y_end.1.0 - (first + last + 1) as f32 * 0.5 * sy;
                    (
                        (Pt(origin.0.0 + lo as f32 * sx), Pt(y)),
                        (Pt(origin.0.0 + hi as f32 * sx), Pt(y)),
                        (last - first + 1) as f32 * sy.abs(),
                    )
                }
                LineOrientation::Vertical => {
                    let x = origin.0.0 + (first + last + 1) as f32 * 0.5 * sx;
                    (
                        (Pt(x), Pt(y_end.1.0 - hi as f32 * sy)),
                        (Pt(x), Pt(y_end.1.0 - lo as f32 * sy)),
                        (last - first + 1) as f32 * sx.abs(),
                    )
                }
            };
            let line = VectorLine {
                start,
                end,
                thickness: Pt(thickness),
                orientation,
                color: Rgba::BLACK,
                is_dashed: false,
                is_stroked: false,
            };
            if image.bbox.contains_center_of(line.bbox()) {
                lines.push(line);
            }
        }
    }
    (lines.len() >= 6 && lines.len() <= 300).then_some(RasterRules {
        bbox: image.bbox,
        lines,
    })
}

pub(in crate::pdfium) fn append_with_text(
    candidates: &[RasterRules],
    texts: &[TextSpan],
    lines: &mut Vec<VectorLine>,
) {
    for candidate in candidates {
        let records: Vec<_> = texts
            .iter()
            .filter(|s| {
                candidate.bbox.contains_center_of(s.bbox)
                    && s.text.chars().count() <= 12
                    && s.text.chars().any(|c| c.is_ascii_digit())
                    && s.text.chars().filter(|c| c.is_alphabetic()).count() <= 3
                    && s.font_size.0 >= 5.0
                    && s.bbox.width().0 < 100.0
            })
            .collect();
        if records.len() < 6 {
            continue;
        }
        let mut rows: Vec<Vec<&TextSpan>> = Vec::new();
        for span in &records {
            let y = span.bbox.center().1.0;
            if let Some(row) = rows
                .iter_mut()
                .find(|r| (r[0].bbox.center().1.0 - y).abs() < span.font_size.0 * 0.4)
            {
                row.push(span);
            } else {
                rows.push(vec![span]);
            }
        }
        for row in &mut rows {
            row.sort_by(|a, b| a.bbox.left.0.total_cmp(&b.bbox.left.0));
        }
        let aligned = rows.iter().enumerate().any(|(i, a)| {
            rows[i + 1..].iter().any(|b| {
                let size = a[0].font_size.0.max(b[0].font_size.0);
                if a.len() < 3
                    || b.len() < 3
                    || (a[0].bbox.center().1.0 - b[0].bbox.center().1.0).abs() > size * 8.0
                {
                    return false;
                }
                let mut last_x = f32::NEG_INFINITY;
                let mut matches = 0;
                for value in a {
                    let x = value.bbox.center().0.0;
                    if x - last_x < size * 1.5 {
                        continue;
                    }
                    if b.iter()
                        .any(|other| (x - other.bbox.center().0.0).abs() < size * 0.8)
                    {
                        matches += 1;
                        last_x = x;
                    }
                }
                matches >= 3
            })
        });
        if !aligned {
            continue;
        }
        let bottom = records
            .iter()
            .map(|s| s.bbox.bottom.0)
            .fold(f32::INFINITY, f32::min);
        let top = records
            .iter()
            .map(|s| s.bbox.top.0)
            .fold(f32::NEG_INFINITY, f32::max);
        let size = records
            .iter()
            .map(|s| s.font_size.0)
            .fold(0.0_f32, f32::max);
        // OCR overlays on old scans also contain years and amounts. A picture
        // behind continuous prose must not turn those words into table cells.
        if texts.iter().any(|span| {
            candidate.bbox.contains_center_of(span.bbox)
                && span.bbox.top.0 >= bottom
                && span.bbox.bottom.0 <= top
                && span.text.chars().filter(|c| c.is_alphabetic()).count() >= 6
                && span.bbox.width().0 > span.font_size.0 * 3.0
        }) {
            continue;
        }
        lines.extend(
            candidate
                .lines
                .iter()
                .filter(|line| {
                    let bbox = line.bbox();
                    let y = bbox.center().1.0;
                    y >= bottom - size * 0.8
                        && y <= top + size * 2.5
                        && bbox.top.0 >= bottom
                        && bbox.bottom.0 <= top + size * 2.5
                })
                .copied(),
        );
    }
}
