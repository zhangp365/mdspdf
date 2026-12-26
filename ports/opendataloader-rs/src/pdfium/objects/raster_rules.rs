use super::{Affine2D, ImageBox, PageGeometry, ffi, read_object_matrix};
use crate::{
    model::{BBox, ImageOrigin, ImageSlot, LineOrientation, Pt, Rgba, TextSpan, VectorLine},
    pdfium::handles::Bitmap,
};
use std::{ffi::c_void, ptr::NonNull};

const MAX_RASTER_PIXELS: u32 = 6_000_000;
const LEGACY_MAX_PIXELS: u32 = 1_000_000;
const MAX_BITMAP_BYTES: usize = 24_000_000;
const WHITE_BG_MIN_RATIO: f32 = 0.78;
const WHITE_BG_MAX_COLORED_RATIO: f32 = 0.15;
const RESIDUAL_CELL_PX: usize = 8;
const RESIDUAL_CELL_MIN_DARK: u16 = 2;
const RESIDUAL_CLUSTER_RADIUS: usize = 3;
const DIAGRAM_MIN_MASKED_VERY_DARK_PX: usize = 500;
const DIAGRAM_MIN_ACTIVE_CELLS: usize = 25;
const DIAGRAM_MIN_MASKED_RATIO_PCT: usize = 25;
const LINE_MASK_PAD_WIDTH: usize = 4;
const LINE_MASK_PAD_ALONG: usize = 2;
const RESIDUAL_MIN_WIDTH_PT: f32 = 24.0;
const RESIDUAL_MIN_HEIGHT_PT: f32 = 14.0;
const RESIDUAL_MIN_DARK_PX: usize = 80;
const RESIDUAL_MIN_VERY_DARK_PX: usize = 25;
const RESIDUAL_CROP_PAD_PT: f32 = 4.0;

pub(crate) struct RasterRules {
    image_slot: Option<ImageSlot>,
    bbox: BBox,
    is_white_background: bool,
    lines: Vec<VectorLine>,
    grid: Option<ResidualGrid>,
}

struct ResidualGrid {
    gw: usize,
    gh: usize,
    transform: PixelTransform,
    raw_dark: Vec<u16>,
    raw_very_dark: Vec<u16>,
    masked_dark: Vec<u16>,
    masked_very_dark: Vec<u16>,
}

#[derive(Clone, Copy)]
struct RawRun {
    orientation: LineOrientation,
    first: usize,
    last: usize,
    lo: usize,
    hi: usize,
}

#[derive(Clone, Copy)]
struct PixelTransform {
    origin: (Pt, Pt),
    x_end: (Pt, Pt),
    y_end: (Pt, Pt),
    width: usize,
    height: usize,
}

impl PixelTransform {
    fn to_bbox(self, x0: usize, y0: usize, x1: usize, y1: usize) -> BBox {
        let sx = (self.x_end.0.0 - self.origin.0.0) / self.width as f32;
        let sy = (self.y_end.1.0 - self.origin.1.0) / self.height as f32;
        let left = self.origin.0.0 + x0 as f32 * sx;
        let right = self.origin.0.0 + x1 as f32 * sx;
        let top = self.y_end.1.0 - y0 as f32 * sy;
        let bottom = self.y_end.1.0 - y1 as f32 * sy;
        BBox::new(
            left.min(right),
            bottom.min(top),
            left.max(right),
            bottom.max(top),
        )
    }

    fn run_to_line(self, run: RawRun) -> VectorLine {
        let sx = (self.x_end.0.0 - self.origin.0.0) / self.width as f32;
        let sy = (self.y_end.1.0 - self.origin.1.0) / self.height as f32;
        let (start, end, thickness) = match run.orientation {
            LineOrientation::Horizontal => {
                let y = self.y_end.1.0 - (run.first + run.last + 1) as f32 * 0.5 * sy;
                (
                    (Pt(self.origin.0.0 + run.lo as f32 * sx), Pt(y)),
                    (Pt(self.origin.0.0 + run.hi as f32 * sx), Pt(y)),
                    (run.last - run.first + 1) as f32 * sy.abs(),
                )
            }
            LineOrientation::Vertical => {
                let x = self.origin.0.0 + (run.first + run.last + 1) as f32 * 0.5 * sx;
                (
                    (Pt(x), Pt(self.y_end.1.0 - run.hi as f32 * sy)),
                    (Pt(x), Pt(self.y_end.1.0 - run.lo as f32 * sy)),
                    (run.last - run.first + 1) as f32 * sx.abs(),
                )
            }
        };
        VectorLine {
            start,
            end,
            thickness: Pt(thickness),
            orientation: run.orientation,
            color: Rgba::BLACK,
            is_dashed: false,
            is_stroked: false,
        }
    }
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
    fn rgb_min_max(&self, x: usize, y: usize) -> (u8, u8, u8) {
        let i = y * self.stride + x * self.channels;
        let pixel = &self.data[i..i + self.channels];
        let alpha = if self.alpha { pixel[3] } else { 255 };
        let rgb = &pixel[..self.channels.min(3)];
        let lo = rgb.iter().copied().min().unwrap_or(255);
        let hi = rgb.iter().copied().max().unwrap_or(0);
        (lo, hi, alpha)
    }

    fn dark(&self, x: usize, y: usize) -> bool {
        let (lo, hi, alpha) = self.rgb_min_max(x, y);
        alpha >= 128 && (!self.ignore_black || hi > 32) && lo < 175
    }
}

struct BackgroundStats {
    white_ratio: f32,
    colored_ratio: f32,
    black_ratio: f32,
}

pub(super) fn extract(
    object: *mut c_void,
    parent: Affine2D,
    geometry: &PageGeometry,
    image: &ImageBox,
) -> Option<RasterRules> {
    let pixels_count = image.pixel_width.checked_mul(image.pixel_height)?;
    if image.has_transparency
        || pixels_count > MAX_RASTER_PIXELS
        || image.pixel_width < 80
        || image.pixel_height < 60
        || image.bbox.width().0 < 100.0
        || image.bbox.height().0 < 50.0
    {
        return None;
    }
    let frame = axis_aligned_frame(object, parent, geometry)?;
    let handle = NonNull::new(unsafe { ffi::FPDFImageObj_GetBitmap(object) })?;
    let bitmap = Bitmap { handle };
    let mut pixels = borrow_bitmap_pixels(&bitmap)?;
    let bg = sample_background(&pixels);
    let is_white_bg =
        bg.white_ratio >= WHITE_BG_MIN_RATIO && bg.colored_ratio <= WHITE_BG_MAX_COLORED_RATIO;
    if pixels_count > LEGACY_MAX_PIXELS && !is_white_bg {
        return None;
    }
    pixels.ignore_black = bg.black_ratio >= 0.60;
    let transform = PixelTransform {
        origin: frame.origin,
        x_end: frame.x_end,
        y_end: frame.y_end,
        width: pixels.width,
        height: pixels.height,
    };
    let raw_runs = scan_axis_runs(&pixels);
    let lines: Vec<VectorLine> = raw_runs
        .iter()
        .map(|&run| transform.run_to_line(run))
        .filter(|line| image.bbox.contains_center_of(line.bbox()))
        .collect();
    if !is_white_bg {
        return (lines.len() >= 6 && lines.len() <= 300).then_some(RasterRules {
            image_slot: image.object_slot,
            bbox: image.bbox,
            is_white_background: false,
            lines,
            grid: None,
        });
    }
    if lines.len() > 800 {
        return None;
    }
    let grid = build_residual_grid(&pixels, &raw_runs, transform);
    Some(RasterRules {
        image_slot: image.object_slot,
        bbox: image.bbox,
        is_white_background: true,
        lines,
        grid: Some(grid),
    })
}

struct AxisFrame {
    origin: (Pt, Pt),
    x_end: (Pt, Pt),
    y_end: (Pt, Pt),
}

fn axis_aligned_frame(
    object: *mut c_void,
    parent: Affine2D,
    geometry: &PageGeometry,
) -> Option<AxisFrame> {
    let ctm = parent.concat(read_object_matrix(object));
    let origin = geometry.map_point(ctm.e, ctm.f);
    let x_raw = ctm.transform_point(1.0, 0.0);
    let x_end = geometry.map_point(x_raw.0, x_raw.1);
    let y_raw = ctm.transform_point(0.0, 1.0);
    let y_end = geometry.map_point(y_raw.0, y_raw.1);
    let valid = (x_end.1.0 - origin.1.0).abs() <= 0.5
        && (y_end.0.0 - origin.0.0).abs() <= 0.5
        && (x_end.0.0 - origin.0.0).abs() >= 0.5
        && (y_end.1.0 - origin.1.0).abs() >= 0.5;
    valid.then_some(AxisFrame {
        origin,
        x_end,
        y_end,
    })
}

fn borrow_bitmap_pixels<'a>(bitmap: &'a Bitmap) -> Option<Pixels<'a>> {
    let raw = bitmap.handle.as_ptr();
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
    if length > MAX_BITMAP_BYTES {
        return None;
    }
    let data = unsafe { std::slice::from_raw_parts(buffer as *const u8, length) };
    Some(Pixels {
        data,
        width: width as usize,
        height: height as usize,
        stride: stride as usize,
        channels: channels as usize,
        alpha: format == 4,
        ignore_black: false,
    })
}

fn sample_background(pixels: &Pixels<'_>) -> BackgroundStats {
    const SAMPLES: usize = 512;
    let mut white = 0usize;
    let mut colored = 0usize;
    let mut black = 0usize;
    for i in 0..SAMPLES {
        let x = (i * 73 + 13) % pixels.width;
        let y = (i * 59 + 11) % pixels.height;
        let (lo, hi, alpha) = pixels.rgb_min_max(x, y);
        if alpha < 128 || lo >= 230 {
            white += 1;
        }
        if alpha >= 128 && hi.saturating_sub(lo) >= 28 {
            colored += 1;
        }
        if alpha >= 128 && hi < 32 {
            black += 1;
        }
    }
    let total = SAMPLES as f32;
    BackgroundStats {
        white_ratio: white as f32 / total,
        colored_ratio: colored as f32 / total,
        black_ratio: black as f32 / total,
    }
}

fn scan_axis_runs(pixels: &Pixels<'_>) -> Vec<RawRun> {
    let mut result = Vec::new();
    for orientation in [LineOrientation::Horizontal, LineOrientation::Vertical] {
        let (axes, along) = match orientation {
            LineOrientation::Horizontal => (pixels.height, pixels.width),
            LineOrientation::Vertical => (pixels.width, pixels.height),
        };
        let min_len = (along / 40).clamp(24, 40);
        let mut runs: Vec<(usize, usize, usize, usize)> = Vec::new();
        for axis in 0..axes {
            scan_single_axis(pixels, orientation, axis, along, min_len, &mut runs);
        }
        for (first, last, lo, hi) in runs {
            if last - first <= 5 {
                result.push(RawRun {
                    orientation,
                    first,
                    last,
                    lo,
                    hi,
                });
            }
        }
    }
    result
}

fn scan_single_axis(
    pixels: &Pixels<'_>,
    orientation: LineOrientation,
    axis: usize,
    along: usize,
    min_len: usize,
    runs: &mut Vec<(usize, usize, usize, usize)>,
) {
    let dark = |i| match orientation {
        LineOrientation::Horizontal => pixels.dark(i, axis),
        LineOrientation::Vertical => pixels.dark(axis, i),
    };
    let mut start = 0;
    while start < along {
        while start < along && !dark(start) {
            start += 1;
        }
        if start >= along {
            break;
        }
        let mut end = start + 1;
        while end < along {
            if dark(end) {
                end += 1;
            } else if end + 1 < along && dark(end + 1) {
                end += 2;
            } else {
                break;
            }
        }
        if end - start >= min_len {
            if let Some(prev) = runs
                .iter_mut()
                .rev()
                .take(32)
                .find(|r| r.1 + 1 == axis && r.2.abs_diff(start) <= 3 && r.3.abs_diff(end) <= 3)
            {
                prev.1 = axis;
                prev.2 = prev.2.min(start);
                prev.3 = prev.3.max(end);
            } else {
                runs.push((axis, axis, start, end));
            }
        }
        start = end + 1;
    }
}

fn build_residual_grid(
    pixels: &Pixels<'_>,
    runs: &[RawRun],
    transform: PixelTransform,
) -> ResidualGrid {
    let total_px = pixels.width * pixels.height;
    let mut mask = vec![0u64; total_px.div_ceil(64)];
    paint_run_mask(&mut mask, pixels.width, pixels.height, runs);
    let gw = pixels.width.div_ceil(RESIDUAL_CELL_PX);
    let gh = pixels.height.div_ceil(RESIDUAL_CELL_PX);
    let mut raw_dark = vec![0u16; gw * gh];
    let mut raw_very_dark = vec![0u16; gw * gh];
    let mut masked_dark = vec![0u16; gw * gh];
    let mut masked_very_dark = vec![0u16; gw * gh];
    for y in 0..pixels.height {
        let row = y * pixels.width;
        let cy = y / RESIDUAL_CELL_PX;
        for x in 0..pixels.width {
            let (lo, _, alpha) = pixels.rgb_min_max(x, y);
            if alpha < 128 || lo >= 215 {
                continue;
            }
            let cell = cy * gw + (x / RESIDUAL_CELL_PX);
            raw_dark[cell] = raw_dark[cell].saturating_add(1);
            if lo < 160 {
                raw_very_dark[cell] = raw_very_dark[cell].saturating_add(1);
            }
            let idx = row + x;
            if (mask[idx >> 6] >> (idx & 63)) & 1 == 0 {
                masked_dark[cell] = masked_dark[cell].saturating_add(1);
                if lo < 160 {
                    masked_very_dark[cell] = masked_very_dark[cell].saturating_add(1);
                }
            }
        }
    }
    ResidualGrid {
        gw,
        gh,
        transform,
        raw_dark,
        raw_very_dark,
        masked_dark,
        masked_very_dark,
    }
}

fn paint_run_mask(mask: &mut [u64], width: usize, height: usize, runs: &[RawRun]) {
    for &run in runs {
        let (x0, x1, y0, y1) = match run.orientation {
            LineOrientation::Horizontal => (
                run.lo.saturating_sub(LINE_MASK_PAD_ALONG),
                (run.hi + LINE_MASK_PAD_ALONG).min(width),
                run.first.saturating_sub(LINE_MASK_PAD_WIDTH),
                (run.last + 1 + LINE_MASK_PAD_WIDTH).min(height),
            ),
            LineOrientation::Vertical => (
                run.first.saturating_sub(LINE_MASK_PAD_WIDTH),
                (run.last + 1 + LINE_MASK_PAD_WIDTH).min(width),
                run.lo.saturating_sub(LINE_MASK_PAD_ALONG),
                (run.hi + LINE_MASK_PAD_ALONG).min(height),
            ),
        };
        for y in y0..y1 {
            let row = y * width;
            for x in x0..x1 {
                let idx = row + x;
                mask[idx >> 6] |= 1u64 << (idx & 63);
            }
        }
    }
}

fn extract_residual_boxes(
    grid: &ResidualGrid,
    image_box: BBox,
    page_box: BBox,
    verified_grid_boxes: &[BBox],
    visible_texts: &[&TextSpan],
) -> Vec<BBox> {
    let gw = grid.gw;
    let gh = grid.gh;
    let mut dark = vec![0u16; gw * gh];
    let mut very_dark = vec![0u16; gw * gh];
    let margin_y = page_box.height().0 * 0.10;
    let top_band = page_box.top.0 - margin_y;
    let bot_band = page_box.bottom.0 + margin_y;
    for cy in 0..gh {
        for cx in 0..gw {
            let idx = cy * gw + cx;
            if grid.raw_dark[idx] == 0 {
                continue;
            }
            let x0 = cx * RESIDUAL_CELL_PX;
            let y0 = cy * RESIDUAL_CELL_PX;
            let x1 = ((cx + 1) * RESIDUAL_CELL_PX).min(grid.transform.width);
            let y1 = ((cy + 1) * RESIDUAL_CELL_PX).min(grid.transform.height);
            let cell_box = grid.transform.to_bbox(x0, y0, x1, y1);
            let center_y = cell_box.center().1.0;
            let in_margin = center_y >= top_band || center_y <= bot_band;
            let in_table = verified_grid_boxes
                .iter()
                .any(|&g| padded_bbox(g, 6.0).overlaps(cell_box));
            if in_table || in_margin {
                dark[idx] = grid.masked_dark[idx];
                very_dark[idx] = grid.masked_very_dark[idx];
            } else {
                dark[idx] = grid.raw_dark[idx];
                very_dark[idx] = grid.raw_very_dark[idx];
            }
        }
    }
    cluster_residual_cells(
        gw,
        gh,
        &dark,
        &very_dark,
        grid.transform,
        image_box,
        visible_texts,
    )
}

fn cluster_residual_cells(
    gw: usize,
    gh: usize,
    dark_cells: &[u16],
    very_dark_cells: &[u16],
    transform: PixelTransform,
    image_box: BBox,
    visible_texts: &[&TextSpan],
) -> Vec<BBox> {
    let mut visited = vec![false; gw * gh];
    let mut stack = Vec::new();
    let mut boxes = Vec::new();
    for sy in 0..gh {
        for sx in 0..gw {
            let start = sy * gw + sx;
            if visited[start] || dark_cells[start] < RESIDUAL_CELL_MIN_DARK {
                continue;
            }
            visited[start] = true;
            stack.push((sx, sy));
            let (mut min_x, mut max_x, mut min_y, mut max_y) = (sx, sx, sy, sy);
            let (mut total_dark, mut total_very_dark) = (0usize, 0usize);
            while let Some((cx, cy)) = stack.pop() {
                let idx = cy * gw + cx;
                total_dark += usize::from(dark_cells[idx]);
                total_very_dark += usize::from(very_dark_cells[idx]);
                min_x = min_x.min(cx);
                max_x = max_x.max(cx);
                min_y = min_y.min(cy);
                max_y = max_y.max(cy);
                let y_lo = cy.saturating_sub(RESIDUAL_CLUSTER_RADIUS);
                let y_hi = (cy + RESIDUAL_CLUSTER_RADIUS).min(gh - 1);
                let x_lo = cx.saturating_sub(RESIDUAL_CLUSTER_RADIUS);
                let x_hi = (cx + RESIDUAL_CLUSTER_RADIUS).min(gw - 1);
                for ny in y_lo..=y_hi {
                    for nx in x_lo..=x_hi {
                        let nidx = ny * gw + nx;
                        if !visited[nidx] && dark_cells[nidx] >= RESIDUAL_CELL_MIN_DARK {
                            visited[nidx] = true;
                            stack.push((nx, ny));
                        }
                    }
                }
            }
            if total_dark < RESIDUAL_MIN_DARK_PX || total_very_dark < RESIDUAL_MIN_VERY_DARK_PX {
                continue;
            }
            let x0 = min_x * RESIDUAL_CELL_PX;
            let y0 = min_y * RESIDUAL_CELL_PX;
            let x1 = ((max_x + 1) * RESIDUAL_CELL_PX).min(transform.width);
            let y1 = ((max_y + 1) * RESIDUAL_CELL_PX).min(transform.height);
            let raw_box = transform.to_bbox(x0, y0, x1, y1);
            let bbox = pad_crop_avoiding_outside_text(raw_box, image_box, visible_texts);
            if bbox.width().0 >= RESIDUAL_MIN_WIDTH_PT && bbox.height().0 >= RESIDUAL_MIN_HEIGHT_PT
            {
                boxes.push(bbox);
            }
        }
    }
    boxes
}

fn pad_crop_avoiding_outside_text(
    raw_box: BBox,
    image_box: BBox,
    visible_texts: &[&TextSpan],
) -> BBox {
    let mut padded = padded_bbox(raw_box, RESIDUAL_CROP_PAD_PT)
        .intersect(image_box)
        .unwrap_or(raw_box);
    for span in visible_texts {
        let tb = span.bbox;
        if raw_box.contains_center_of(tb) || !padded.overlaps(tb) {
            continue;
        }
        if tb.bottom.0 >= raw_box.top.0 - 2.0 && tb.bottom.0 < padded.top.0 {
            padded.top = Pt((tb.bottom.0 - 0.5).max(raw_box.top.0 - 2.0));
        } else if tb.top.0 <= raw_box.bottom.0 + 2.0 && tb.top.0 > padded.bottom.0 {
            padded.bottom = Pt((tb.top.0 + 0.5).min(raw_box.bottom.0 + 2.0));
        }
    }
    padded
}

pub(in crate::pdfium) fn apply_with_text(
    candidates: &[RasterRules],
    texts: &[TextSpan],
    page_box: BBox,
    is_ocr_layered: bool,
    lines: &mut Vec<VectorLine>,
    images: &mut Vec<ImageBox>,
) {
    if candidates.is_empty() || is_ocr_layered {
        return;
    }
    let visible_texts: Vec<&TextSpan> = texts
        .iter()
        .filter(|span| !span.render_mode.is_invisible() && !span.text.trim().is_empty())
        .collect();
    let visible_chars: usize = visible_texts
        .iter()
        .map(|span| span.text.chars().filter(|c| !c.is_whitespace()).count())
        .sum();
    if visible_chars < 10 {
        return;
    }
    let page_area = page_box.area().max(1.0);
    let mut remove_slots: Vec<ImageSlot> = Vec::new();
    let mut replacement_images: Vec<ImageBox> = Vec::new();
    for candidate in candidates {
        let (grid_lines, grid_boxes) = collect_verified_grid_lines(candidate, &visible_texts);
        if !grid_lines.is_empty() {
            lines.extend(grid_lines);
        } else {
            collect_numeric_table_lines(candidate, texts, lines);
        }
        if !candidate.is_white_background
            || visible_chars < 15
            || candidate.bbox.area() < page_area * 0.50
        {
            continue;
        }
        let residuals = candidate
            .grid
            .as_ref()
            .map(|grid| {
                extract_residual_boxes(grid, candidate.bbox, page_box, &grid_boxes, &visible_texts)
            })
            .unwrap_or_default();
        let filtered_residuals = filter_residual_boxes(&residuals, &grid_boxes, &visible_texts);
        let should_strip = !grid_boxes.is_empty() || filtered_residuals.is_empty();
        if should_strip && let Some(slot) = candidate.image_slot {
            remove_slots.push(slot);
            if let Some(orig) = images.iter().find(|img| img.object_slot == Some(slot)) {
                for &res_box in &filtered_residuals {
                    replacement_images.push(build_cropped_image(orig, res_box, page_area));
                }
            }
        }
    }
    if !remove_slots.is_empty() {
        images.retain(|img| {
            img.object_slot
                .is_none_or(|slot| !remove_slots.contains(&slot))
        });
        images.extend(replacement_images);
    }
}

fn collect_verified_grid_lines(
    candidate: &RasterRules,
    visible_texts: &[&TextSpan],
) -> (Vec<VectorLine>, Vec<BBox>) {
    let n = candidate.lines.len();
    if n < 4 {
        return (Vec::new(), Vec::new());
    }
    let bboxes: Vec<BBox> = candidate.lines.iter().map(VectorLine::bbox).collect();
    let mut parent: Vec<usize> = (0..n).collect();
    for (i, &bbox_i) in bboxes.iter().enumerate() {
        let a = padded_bbox(bbox_i, 4.0);
        for (j, &bbox_j) in bboxes.iter().enumerate().skip(i + 1) {
            if a.overlaps(padded_bbox(bbox_j, 4.0)) {
                union_find_merge(&mut parent, i, j);
            }
        }
    }
    let mut groups: Vec<Vec<usize>> = vec![Vec::new(); n];
    for i in 0..n {
        let root = union_find_root(&mut parent, i);
        groups[root].push(i);
    }
    let mut accepted_lines = Vec::new();
    let mut grid_boxes = Vec::new();
    for group in groups.into_iter().filter(|g| g.len() >= 4) {
        let h_indices: Vec<usize> = group
            .iter()
            .copied()
            .filter(|&i| candidate.lines[i].orientation == LineOrientation::Horizontal)
            .collect();
        let v_indices: Vec<usize> = group
            .iter()
            .copied()
            .filter(|&i| candidate.lines[i].orientation == LineOrientation::Vertical)
            .collect();
        if h_indices.len() < 2 || v_indices.len() < 2 {
            continue;
        }
        let intersections = count_intersections(&bboxes, &h_indices, &v_indices);
        if intersections < 4 {
            continue;
        }
        let Some(grid_box) = group.iter().map(|&i| bboxes[i]).reduce(BBox::union) else {
            continue;
        };
        if has_structured_text_in_grid(grid_box, visible_texts)
            && !has_prose_crossing_vertical_rules(&bboxes, &v_indices, grid_box, visible_texts)
            && !is_raster_diagram_grid(candidate.grid.as_ref(), grid_box, visible_texts)
        {
            accepted_lines.extend(group.iter().map(|&i| candidate.lines[i]));
            grid_boxes.push(grid_box);
        }
    }
    (accepted_lines, grid_boxes)
}

fn has_prose_crossing_vertical_rules(
    bboxes: &[BBox],
    v_indices: &[usize],
    grid_box: BBox,
    visible_texts: &[&TextSpan],
) -> bool {
    let expanded = padded_bbox(grid_box, 3.0);
    visible_texts.iter().any(|span| {
        if !expanded.contains_center_of(span.bbox)
            || span.text.chars().filter(|c| c.is_alphabetic()).count() < 6
            || span.bbox.width().0 <= span.font_size.0 * 3.0
        {
            return false;
        }
        let cy = span.bbox.center().1.0;
        let margin = span.font_size.0.max(6.0);
        let min_rule_height = span.font_size.0 * 2.0;
        v_indices.iter().any(|&vi| {
            let vb = bboxes[vi];
            let vx = vb.center().0.0;
            vb.height().0 >= min_rule_height
                && vb.bottom.0 <= cy
                && cy <= vb.top.0
                && span.bbox.left.0 + margin < vx
                && vx < span.bbox.right.0 - margin
        })
    })
}

fn union_find_root(parent: &mut [usize], mut x: usize) -> usize {
    while parent[x] != x {
        parent[x] = parent[parent[x]];
        x = parent[x];
    }
    x
}

fn union_find_merge(parent: &mut [usize], a: usize, b: usize) {
    let ra = union_find_root(parent, a);
    let rb = union_find_root(parent, b);
    if ra != rb {
        parent[rb] = ra;
    }
}

fn padded_bbox(b: BBox, pad: f32) -> BBox {
    BBox::new(
        b.left.0 - pad,
        b.bottom.0 - pad,
        b.right.0 + pad,
        b.top.0 + pad,
    )
}

fn count_intersections(bboxes: &[BBox], h_indices: &[usize], v_indices: &[usize]) -> usize {
    let mut count = 0usize;
    for &hi in h_indices {
        let hb = padded_bbox(bboxes[hi], 4.0);
        for &vi in v_indices {
            if hb.overlaps(padded_bbox(bboxes[vi], 4.0)) {
                count += 1;
            }
        }
    }
    count
}

fn has_structured_text_in_grid(grid_box: BBox, visible_texts: &[&TextSpan]) -> bool {
    let expanded = padded_bbox(grid_box, 3.0);
    let mut y_bands: Vec<f32> = Vec::new();
    let mut x_bands: Vec<f32> = Vec::new();
    let mut count = 0usize;
    for span in visible_texts {
        if !expanded.contains_center_of(span.bbox) {
            continue;
        }
        count += 1;
        let (cx, cy) = span.bbox.center();
        if !y_bands.iter().any(|&y| (y - cy.0).abs() < 6.0) {
            y_bands.push(cy.0);
        }
        if !x_bands.iter().any(|&x| (x - cx.0).abs() < 15.0) {
            x_bands.push(cx.0);
        }
    }
    count >= 3 && (y_bands.len() >= 2 || x_bands.len() >= 2)
}

fn is_raster_diagram_grid(
    grid: Option<&ResidualGrid>,
    grid_box: BBox,
    visible_texts: &[&TextSpan],
) -> bool {
    let Some(grid) = grid else {
        return false;
    };
    let inside_texts: Vec<BBox> = visible_texts
        .iter()
        .filter(|span| padded_bbox(grid_box, 3.0).overlaps(span.bbox))
        .map(|span| padded_bbox(span.bbox, 2.0))
        .collect();
    let mut total_raw_vd = 0usize;
    let mut non_text_masked_vd = 0usize;
    let mut non_text_active_cells = 0usize;
    for cy in 0..grid.gh {
        let y0 = cy * RESIDUAL_CELL_PX;
        let y1 = ((cy + 1) * RESIDUAL_CELL_PX).min(grid.transform.height);
        for cx in 0..grid.gw {
            let idx = cy * grid.gw + cx;
            let raw_vd = usize::from(grid.raw_very_dark[idx]);
            if raw_vd == 0 {
                continue;
            }
            let x0 = cx * RESIDUAL_CELL_PX;
            let x1 = ((cx + 1) * RESIDUAL_CELL_PX).min(grid.transform.width);
            let cell_box = grid.transform.to_bbox(x0, y0, x1, y1);
            if !grid_box.overlaps(cell_box) {
                continue;
            }
            total_raw_vd += raw_vd;
            let masked_vd = usize::from(grid.masked_very_dark[idx]);
            if masked_vd == 0 || inside_texts.iter().any(|&tb| tb.overlaps(cell_box)) {
                continue;
            }
            non_text_masked_vd += masked_vd;
            if masked_vd >= 4 {
                non_text_active_cells += 1;
            }
        }
    }
    non_text_masked_vd >= DIAGRAM_MIN_MASKED_VERY_DARK_PX
        && non_text_active_cells >= DIAGRAM_MIN_ACTIVE_CELLS
        && non_text_masked_vd * 100 >= total_raw_vd.max(1) * DIAGRAM_MIN_MASKED_RATIO_PCT
}

fn filter_residual_boxes(
    residuals: &[BBox],
    grid_boxes: &[BBox],
    visible_texts: &[&TextSpan],
) -> Vec<BBox> {
    residuals
        .iter()
        .copied()
        .filter(|&res| {
            let in_grid = grid_boxes
                .iter()
                .any(|&g| res.overlap_area(g) >= res.area() * 0.70);
            let text_area: f32 = visible_texts.iter().map(|s| res.overlap_area(s.bbox)).sum();
            let covered_by_text = text_area >= res.area() * 0.25;
            if in_grid && text_area > 0.0 {
                return false;
            }
            !covered_by_text
        })
        .collect()
}

fn build_cropped_image(orig: &ImageBox, crop_box: BBox, page_area: f32) -> ImageBox {
    let w_ratio = (crop_box.width().0 / orig.bbox.width().0.max(1.0)).clamp(0.0, 1.0);
    let h_ratio = (crop_box.height().0 / orig.bbox.height().0.max(1.0)).clamp(0.0, 1.0);
    ImageBox {
        bbox: crop_box,
        pixel_width: ((orig.pixel_width as f32 * w_ratio).round() as u32).max(1),
        pixel_height: ((orig.pixel_height as f32 * h_ratio).round() as u32).max(1),
        area_ratio: crop_box.area() / page_area,
        has_transparency: orig.has_transparency,
        paint_order: orig.paint_order,
        object_slot: orig.object_slot,
        fingerprint: None,
        origin: ImageOrigin::RasterSubCrop,
    }
}

fn collect_numeric_table_lines(
    candidate: &RasterRules,
    texts: &[TextSpan],
    lines: &mut Vec<VectorLine>,
) {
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
        return;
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
    let aligned = rows
        .iter()
        .enumerate()
        .any(|(i, a)| rows[i + 1..].iter().any(|b| numeric_rows_aligned(a, b)));
    if !aligned {
        return;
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
    if texts.iter().any(|span| {
        candidate.bbox.contains_center_of(span.bbox)
            && span.bbox.top.0 >= bottom
            && span.bbox.bottom.0 <= top
            && span.text.chars().filter(|c| c.is_alphabetic()).count() >= 6
            && span.bbox.width().0 > span.font_size.0 * 3.0
    }) {
        return;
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

fn numeric_rows_aligned(a: &[&TextSpan], b: &[&TextSpan]) -> bool {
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
}
