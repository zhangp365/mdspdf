use super::{
    PageSessionCache, ffi,
    geom::PageGeometry,
    handles::{Bitmap, Document, FormFillEnv, Page},
    objects::{PageImageHandle, collect_page_image_handles},
    rasterizer::{RasterPixels, decode_bitmap_pixels, render_page_crop},
};
use crate::{
    layout::visitor::{LayoutNodeVisitor, VisitControl, any_node, walk_nodes},
    model::{
        AssetExportConfig, AssetRenderPlan, BBox, DocumentReadabilityKind, ExportedPixelFormat,
        ExtractError, FigureNode, FigureOrigin, ImageAssetSink, ImageBox, ImageFingerprint,
        ImageNode, LayoutDocument, LayoutNode, OwnedExportImagePayload, PageIndex, PageTextStatus,
        RawPage,
    },
};
use std::{
    ffi::{c_int, c_ulong, c_void},
    hash::{DefaultHasher, Hasher},
    ptr::NonNull,
};

const FIGURE_PADDING_PT: f32 = 4.0;
const MAX_RAW_JPEG_BYTES: usize = 64 * 1024 * 1024;
const MIN_FULL_PAGE_IMAGE_OVERLAP: f32 = 0.995;

#[derive(Default)]
struct FigureTextBounds(Vec<BBox>);

impl LayoutNodeVisitor for FigureTextBounds {
    fn visit_node(&mut self, node: &LayoutNode) -> VisitControl {
        match node {
            LayoutNode::TextLine(line) => self.0.push(line.bbox),
            LayoutNode::Paragraph(para) => {
                self.0.extend(para.lines.iter().map(|line| line.bbox));
            }
            LayoutNode::Heading(heading) => {
                self.0
                    .extend(heading.paragraph.lines.iter().map(|line| line.bbox));
            }
            LayoutNode::Caption(caption) => {
                self.0
                    .extend(caption.paragraph.lines.iter().map(|line| line.bbox));
            }
            LayoutNode::List(list) => {
                for item in &list.items {
                    self.0.extend(item.lines.iter().map(|line| line.bbox));
                }
            }
            _ => {}
        }
        VisitControl::Continue
    }
}

impl FigureTextBounds {
    fn collect(&mut self, nodes: &[LayoutNode]) {
        walk_nodes(nodes, true, self);
    }
}

struct PageExportCtx<'a> {
    document: &'a Document<'a>,
    form: Option<&'a FormFillEnv<'a>>,
    pdf_page: &'a Page<'a>,
    page_index: PageIndex,
    geometry: &'a PageGeometry,
    handles: &'a [PageImageHandle],
    config: &'a AssetExportConfig,
    text_bounds: &'a FigureTextBounds,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn export_document_assets<'a>(
    document: &'a Document<'a>,
    form: Option<&FormFillEnv<'a>>,
    cache: &mut PageSessionCache<'a>,
    raw_pages: &[RawPage],
    readability: DocumentReadabilityKind,
    layout_doc: &mut LayoutDocument,
    config: &AssetExportConfig,
    filter_watermarks: bool,
    sink: &mut dyn ImageAssetSink,
) -> Result<(), ExtractError> {
    debug_assert_eq!(raw_pages.len(), layout_doc.pages.len());
    for (slot, (raw, page)) in raw_pages.iter().zip(&mut layout_doc.pages).enumerate() {
        debug_assert_eq!(raw.index, page.index);
        export_single_page(
            document,
            form,
            cache,
            slot,
            raw,
            readability,
            page,
            config,
            filter_watermarks,
            sink,
        )?;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn export_single_page<'a>(
    document: &'a Document<'a>,
    form: Option<&FormFillEnv<'a>>,
    cache: &mut PageSessionCache<'a>,
    slot: usize,
    raw: &RawPage,
    readability: DocumentReadabilityKind,
    page: &mut crate::model::LayoutPage,
    config: &AssetExportConfig,
    filter_watermarks: bool,
    sink: &mut dyn ImageAssetSink,
) -> Result<(), ExtractError> {
    let preserve_ocr_page = readability.has_readable_pages() && page.stats.needs_ocr;
    let inc_hf = config.export_header_footer_images;
    if !preserve_ocr_page
        && (page.stats.needs_ocr
            || (!page.stats.is_visual_only && !any_node(&page.nodes, inc_hf, is_exportable)))
    {
        return Ok(());
    }
    let (pdf_page, geometry) = cache.take_or_load(document, slot, page.index, filter_watermarks)?;
    if preserve_ocr_page {
        if let Some(node) =
            export_ocr_page(document, form, &pdf_page, &geometry, raw, config, sink)?
        {
            page.nodes.clear();
            page.nodes.push(node);
        }
        return Ok(());
    }
    let handles = if any_node(&page.nodes, inc_hf, needs_embedded_handle) {
        collect_page_image_handles(&pdf_page, &geometry)
    } else {
        Vec::new()
    };
    let mut text_bounds = FigureTextBounds::default();
    if any_node(&page.nodes, inc_hf, |node| {
        matches!(node, LayoutNode::Figure(_))
    }) {
        text_bounds.collect(&page.nodes);
    }
    let ctx = PageExportCtx {
        document,
        form,
        pdf_page: &pdf_page,
        page_index: page.index,
        geometry: &geometry,
        handles: &handles,
        config,
        text_bounds: &text_bounds,
    };
    export_nodes(&ctx, &mut page.nodes, sink)?;
    if page.stats.is_visual_only
        && !any_node(&page.nodes, inc_hf, has_asset_file)
        && let Some(node) = export_full_page_image(&pdf_page, form, &geometry, raw, config, sink)?
    {
        page.nodes.push(node);
    }
    Ok(())
}

fn is_exportable(node: &LayoutNode) -> bool {
    matches!(node, LayoutNode::Image(_) | LayoutNode::Figure(_))
}

fn needs_embedded_handle(node: &LayoutNode) -> bool {
    matches!(
        node,
        LayoutNode::Image(_)
            | LayoutNode::Figure(FigureNode {
                render_plan: AssetRenderPlan::ExtractEmbedded(_),
                ..
            })
    )
}

fn has_asset_file(node: &LayoutNode) -> bool {
    match node {
        LayoutNode::Image(image) => image.asset_file.is_some(),
        LayoutNode::Figure(fig) => fig.asset_file.is_some(),
        _ => false,
    }
}

fn export_ocr_page(
    document: &Document<'_>,
    form: Option<&FormFillEnv<'_>>,
    pdf_page: &Page<'_>,
    geometry: &PageGeometry,
    raw: &RawPage,
    config: &AssetExportConfig,
    sink: &mut dyn ImageAssetSink,
) -> Result<Option<LayoutNode>, ExtractError> {
    let page_box = geometry.effective_box();
    if let [image] = raw.images.as_slice()
        && raw.stats.visible_non_whitespace_chars == 0
        && raw.line_arts.is_empty()
        && raw.lines.is_empty()
        && raw.rects.is_empty()
        && page_box.overlap_ratio(image.bbox) >= MIN_FULL_PAGE_IMAGE_OVERLAP
        && image.bbox.overlap_ratio(page_box) >= MIN_FULL_PAGE_IMAGE_OVERLAP
    {
        let handles = collect_page_image_handles(pdf_page, geometry);
        if let Some(handle) = image
            .object_slot
            .and_then(|slot| handles.get(slot.value() as usize))
            && is_upright_unclipped(geometry, handle, image.has_transparency)
        {
            let mut node = ImageNode {
                id: None,
                page: raw.index,
                image: *image,
                alt_text: None,
                asset_file: None,
            };
            let empty_bounds = FigureTextBounds::default();
            let ctx = PageExportCtx {
                document,
                form,
                pdf_page,
                page_index: raw.index,
                geometry,
                handles: &handles,
                config,
                text_bounds: &empty_bounds,
            };
            export_image_node(&ctx, &mut node, sink)?;
            if node.asset_file.is_some() {
                return Ok(Some(LayoutNode::Image(node)));
            }
        }
    }
    export_full_page_image(pdf_page, form, geometry, raw, config, sink)
}

fn export_full_page_image(
    pdf_page: &Page<'_>,
    form: Option<&FormFillEnv<'_>>,
    geometry: &PageGeometry,
    raw: &RawPage,
    config: &AssetExportConfig,
    sink: &mut dyn ImageAssetSink,
) -> Result<Option<LayoutNode>, ExtractError> {
    let bbox = geometry.effective_box();
    let Some(image) = render_page_crop(
        pdf_page,
        form,
        geometry,
        bbox,
        config,
        config.max_figure_pixels,
    )?
    else {
        return Ok(None);
    };
    if !raw.stats.needs_ocr && is_visually_blank_image(image.format, &image.data) {
        return Ok(None);
    }
    let is_vector_figure =
        raw.stats.is_visual_only || raw.stats.text_status == PageTextStatus::VectorOutlinedText;
    let file = write_exported_image(
        sink,
        raw.index,
        image,
        is_vector_figure,
        raw.stats.needs_ocr,
    )?;
    let origin = if raw.stats.needs_ocr {
        FigureOrigin::OcrFallback
    } else {
        FigureOrigin::FullPageVisual
    };
    let mut node = FigureNode::new_cropped(raw.index, bbox, origin);
    node.asset_file = Some(file);
    Ok(Some(LayoutNode::Figure(node)))
}

fn export_nodes(
    ctx: &PageExportCtx<'_>,
    nodes: &mut [LayoutNode],
    sink: &mut dyn ImageAssetSink,
) -> Result<(), ExtractError> {
    for node in nodes {
        match node {
            LayoutNode::Image(img) => export_image_node(ctx, img, sink)?,
            LayoutNode::Figure(fig) => export_figure_node(ctx, fig, sink)?,
            LayoutNode::List(list) => {
                for item in &mut list.items {
                    export_nodes(ctx, &mut item.contents, sink)?;
                }
            }
            LayoutNode::Table(table) => {
                for cell in &mut table.cells {
                    export_nodes(ctx, &mut cell.contents, sink)?;
                }
            }
            LayoutNode::HeaderFooter(hf) if ctx.config.export_header_footer_images => {
                export_nodes(ctx, &mut hf.contents, sink)?;
            }
            _ => {}
        }
    }
    Ok(())
}

fn is_decorative_strip(img: ImageBox) -> bool {
    let w_pt = img.bbox.width().0.abs();
    let h_pt = img.bbox.height().0.abs();
    let min_pt = w_pt.min(h_pt);
    let max_pt = w_pt.max(h_pt);
    if min_pt > 0.0 && min_pt < 18.0 && max_pt / min_pt > 20.0 {
        return true;
    }
    let min_px = img.pixel_width.min(img.pixel_height) as f32;
    let max_px = img.pixel_width.max(img.pixel_height) as f32;
    min_px > 0.0 && min_px < 24.0 && max_px / min_px > 20.0
}

fn export_image_node(
    ctx: &PageExportCtx<'_>,
    node: &mut ImageNode,
    sink: &mut dyn ImageAssetSink,
) -> Result<(), ExtractError> {
    let img = node.image;
    if img.pixel_width < ctx.config.min_image_pixels
        || img.pixel_height < ctx.config.min_image_pixels
        || img.bbox.width().0 < ctx.config.min_image_pt
        || img.bbox.height().0 < ctx.config.min_image_pt
        || is_decorative_strip(img)
    {
        sink.record_skipped(ctx.page_index, "decorative_image");
        return Ok(());
    }
    if u64::from(img.pixel_width) * u64::from(img.pixel_height) > ctx.config.max_image_pixels {
        sink.record_skipped(ctx.page_index, "pixel_limit");
        return Ok(());
    }
    let Some(handle) = img
        .object_slot
        .and_then(|s| ctx.handles.get(s.value() as usize))
    else {
        return Ok(());
    };
    let upright_unclipped = is_upright_unclipped(ctx.geometry, handle, img.has_transparency);
    let colorspace = read_image_colorspace(ctx.pdf_page, handle.obj);
    if let Some(file_name) = try_export_raw_jpeg(
        sink,
        ctx.page_index,
        handle,
        img,
        colorspace,
        upright_unclipped,
    )? {
        node.asset_file = Some(file_name);
        return Ok(());
    }
    let Some(image) = extract_image_pixels(ctx, handle, img, colorspace, upright_unclipped)? else {
        sink.record_skipped(ctx.page_index, "bitmap_decode_failed");
        return Ok(());
    };
    if is_visually_blank_image(image.format, &image.data) {
        sink.record_skipped(ctx.page_index, "blank_image");
        return Ok(());
    }
    let image = flatten_dark_ink_rgba_over_white(image);
    node.asset_file = Some(write_exported_image(
        sink,
        ctx.page_index,
        image,
        false,
        false,
    )?);
    Ok(())
}

fn try_export_raw_jpeg(
    sink: &mut dyn ImageAssetSink,
    page_index: PageIndex,
    handle: &PageImageHandle,
    img: ImageBox,
    colorspace: Option<c_int>,
    upright_unclipped: bool,
) -> Result<Option<String>, ExtractError> {
    if !upright_unclipped
        || is_oversampled_small_icon(img)
        || !matches!(
            colorspace,
            Some(ffi::FPDF_COLORSPACE_DEVICEGRAY | ffi::FPDF_COLORSPACE_DEVICERGB)
        )
        || !has_single_dct_filter(handle.obj)
    {
        return Ok(None);
    }
    let Some(jpeg) = read_raw_jpeg(handle.obj) else {
        return Ok(None);
    };
    if !is_browser_safe_jpeg(&jpeg) {
        return Ok(None);
    }
    write_exported_image(
        sink,
        page_index,
        RasterPixels {
            width: img.pixel_width,
            height: img.pixel_height,
            format: ExportedPixelFormat::Jpeg,
            data: jpeg,
        },
        false,
        false,
    )
    .map(Some)
}

fn extract_image_pixels(
    ctx: &PageExportCtx<'_>,
    handle: &PageImageHandle,
    img: ImageBox,
    colorspace: Option<c_int>,
    upright_unclipped: bool,
) -> Result<Option<RasterPixels>, ExtractError> {
    let rendered = acquire_rendered_bitmap(ctx.document, ctx.pdf_page, handle.obj)
        .and_then(|bmp| decode_bitmap_pixels(&bmp, ctx.config.max_image_pixels, false));
    if handle.in_form {
        let needs_crop = match &rendered {
            None => true,
            Some(image) => {
                image.width < 4
                    || image.height < 4
                    || is_visually_blank_image(image.format, &image.data)
            }
        };
        if needs_crop {
            return render_page_crop(
                ctx.pdf_page,
                ctx.form,
                ctx.geometry,
                img.bbox,
                ctx.config,
                ctx.config.max_image_pixels,
            );
        }
    }
    let Some(rendered) = rendered else {
        return Ok(acquire_native_bitmap(handle.obj)
            .and_then(|bmp| decode_bitmap_pixels(&bmp, ctx.config.max_image_pixels, false)));
    };
    let can_upgrade_native = upright_unclipped
        && !is_oversampled_small_icon(img)
        && rendered.format != ExportedPixelFormat::Rgba8
        && matches!(
            colorspace,
            Some(
                ffi::FPDF_COLORSPACE_DEVICEGRAY
                    | ffi::FPDF_COLORSPACE_DEVICERGB
                    | ffi::FPDF_COLORSPACE_DEVICECMYK
            )
        )
        && u64::from(img.pixel_width) * u64::from(img.pixel_height)
            > u64::from(rendered.width) * u64::from(rendered.height);
    if can_upgrade_native
        && let Some(native) = acquire_native_bitmap(handle.obj)
            .and_then(|bmp| decode_bitmap_pixels(&bmp, ctx.config.max_image_pixels, false))
        && native.width >= rendered.width
        && native.height >= rendered.height
        && !is_visually_blank_image(native.format, &native.data)
    {
        return Ok(Some(native));
    }
    Ok(Some(rendered))
}

fn is_oversampled_small_icon(img: ImageBox) -> bool {
    let w_pt = img.bbox.width().0;
    let h_pt = img.bbox.height().0;
    w_pt < 80.0
        && h_pt < 80.0
        && ((img.pixel_width as f32) > w_pt * 2.2 || (img.pixel_height as f32) > h_pt * 2.2)
}

fn export_figure_node(
    ctx: &PageExportCtx<'_>,
    node: &mut FigureNode,
    sink: &mut dyn ImageAssetSink,
) -> Result<(), ExtractError> {
    match node.render_plan {
        AssetRenderPlan::CropPageRegion => export_cropped_figure(ctx, node, sink),
        AssetRenderPlan::ExtractEmbedded(slot) => {
            let Some(handle) = ctx.handles.get(slot.value() as usize) else {
                return Ok(());
            };
            let Some(image) = acquire_rendered_bitmap(ctx.document, ctx.pdf_page, handle.obj)
                .and_then(|bmp| decode_bitmap_pixels(&bmp, ctx.config.max_image_pixels, false))
            else {
                return Ok(());
            };
            if is_visually_blank_image(image.format, &image.data) {
                sink.record_skipped(ctx.page_index, "blank_image");
                return Ok(());
            }
            let image = flatten_dark_ink_rgba_over_white(image);
            node.asset_file = Some(write_exported_image(
                sink,
                ctx.page_index,
                image,
                node.is_vector_figure(),
                false,
            )?);
            Ok(())
        }
    }
}

fn export_cropped_figure(
    ctx: &PageExportCtx<'_>,
    node: &mut FigureNode,
    sink: &mut dyn ImageAssetSink,
) -> Result<(), ExtractError> {
    if matches!(node.origin, FigureOrigin::RasterSubCrop { .. }) {
        if node.bbox.width().0 < ctx.config.min_image_pt
            || node.bbox.height().0 < ctx.config.min_image_pt
        {
            sink.record_skipped(ctx.page_index, "decorative_image");
            return Ok(());
        }
        let Some(image) = render_page_crop(
            ctx.pdf_page,
            ctx.form,
            ctx.geometry,
            node.bbox,
            ctx.config,
            ctx.config.max_image_pixels,
        )?
        else {
            return Ok(());
        };
        if is_visually_blank_image(image.format, &image.data) {
            sink.record_skipped(ctx.page_index, "blank_image");
            return Ok(());
        }
        node.asset_file = Some(write_exported_image(
            sink,
            ctx.page_index,
            image,
            false,
            false,
        )?);
        return Ok(());
    }
    let crop = padded_crop_box(node.bbox, ctx.geometry.effective_box(), ctx.text_bounds);
    if crop.width().0 < 20.0 || crop.height().0 < 20.0 {
        return Ok(());
    }
    let Some(image) = render_page_crop(
        ctx.pdf_page,
        ctx.form,
        ctx.geometry,
        crop,
        ctx.config,
        ctx.config.max_figure_pixels,
    )?
    else {
        return Ok(());
    };
    node.asset_file = Some(write_exported_image(
        sink,
        ctx.page_index,
        image,
        node.is_vector_figure(),
        false,
    )?);
    Ok(())
}

fn flatten_dark_ink_rgba_over_white(image: RasterPixels) -> RasterPixels {
    if image.format != ExportedPixelFormat::Rgba8 {
        return image;
    }
    let mut opaque = 0usize;
    let mut non_white_ink = 0usize;
    for px in image.data.chunks_exact(4) {
        if px[3] >= 128 {
            opaque += 1;
            if px[0] < 230 || px[1] < 230 || px[2] < 230 {
                non_white_ink += 1;
            }
        }
    }
    if non_white_ink < 16 || non_white_ink * 4 < opaque {
        return image;
    }
    let mut rgb = Vec::with_capacity((image.data.len() / 4) * 3);
    for px in image.data.chunks_exact(4) {
        let a = u16::from(px[3]);
        let inv = 255 - a;
        rgb.push(((u16::from(px[0]) * a + 255 * inv + 127) / 255) as u8);
        rgb.push(((u16::from(px[1]) * a + 255 * inv + 127) / 255) as u8);
        rgb.push(((u16::from(px[2]) * a + 255 * inv + 127) / 255) as u8);
    }
    RasterPixels {
        width: image.width,
        height: image.height,
        format: ExportedPixelFormat::Rgb8,
        data: rgb,
    }
}

fn write_exported_image(
    sink: &mut dyn ImageAssetSink,
    page: PageIndex,
    image: RasterPixels,
    is_vector_figure: bool,
    is_ocr_page: bool,
) -> Result<String, ExtractError> {
    let RasterPixels {
        width,
        height,
        format,
        data,
    } = image;
    let fingerprint = payload_fingerprint(format, width, height, &data);
    let written = sink.write_owned_image(OwnedExportImagePayload {
        page,
        width,
        height,
        format,
        data,
        fingerprint,
        is_vector_figure,
        is_ocr_page,
    })?;
    Ok(written.file_name)
}

fn padded_crop_box(bbox: BBox, page_box: BBox, text_bounds: &FigureTextBounds) -> BBox {
    let mut expanded = BBox::new(
        bbox.left.0 - FIGURE_PADDING_PT,
        bbox.bottom.0 - FIGURE_PADDING_PT,
        bbox.right.0 + FIGURE_PADDING_PT,
        bbox.top.0 + FIGURE_PADDING_PT,
    );
    for &text in &text_bounds.0 {
        if text.right.0 > bbox.left.0 && text.left.0 < bbox.right.0 {
            if text.top.0 <= bbox.bottom.0 {
                expanded.bottom.0 = expanded.bottom.0.max((text.top.0 + bbox.bottom.0) * 0.5);
            } else if text.bottom.0 >= bbox.top.0 {
                expanded.top.0 = expanded.top.0.min((bbox.top.0 + text.bottom.0) * 0.5);
            }
        }
        if text.top.0 > bbox.bottom.0 && text.bottom.0 < bbox.top.0 {
            if text.right.0 <= bbox.left.0 {
                expanded.left.0 = expanded.left.0.max((text.right.0 + bbox.left.0) * 0.5);
            } else if text.left.0 >= bbox.right.0 {
                expanded.right.0 = expanded.right.0.min((bbox.right.0 + text.left.0) * 0.5);
            }
        }
    }
    if page_box.is_empty() {
        expanded
    } else {
        expanded.intersect(page_box).unwrap_or(expanded)
    }
}

fn is_upright_unclipped(
    geometry: &PageGeometry,
    handle: &PageImageHandle,
    has_transparency: bool,
) -> bool {
    !has_transparency
        && !handle.is_clipped
        && geometry.rotation_steps == 0
        && handle.ctm.a > 0.0
        && handle.ctm.d > 0.0
        && handle.ctm.b.abs() < 1e-3
        && handle.ctm.c.abs() < 1e-3
}

fn read_image_colorspace(pdf_page: &Page<'_>, obj: *mut c_void) -> Option<c_int> {
    let mut meta = ffi::FpdfImageObjMetadata::default();
    if unsafe { ffi::FPDFImageObj_GetImageMetadata(obj, pdf_page.handle.as_ptr(), &mut meta) } == 0
    {
        return None;
    }
    Some(meta.colorspace)
}

fn has_single_dct_filter(obj: *mut c_void) -> bool {
    let count = unsafe { ffi::FPDFImageObj_GetImageFilterCount(obj) };
    if count != 1 {
        return false;
    }
    let len = unsafe { ffi::FPDFImageObj_GetImageFilter(obj, 0, std::ptr::null_mut(), 0) };
    let Ok(size) = usize::try_from(len) else {
        return false;
    };
    if size == 0 || size > 64 {
        return false;
    }
    let mut buf = vec![0_u8; size];
    let written = unsafe { ffi::FPDFImageObj_GetImageFilter(obj, 0, buf.as_mut_ptr().cast(), len) };
    if written == 0 {
        return false;
    }
    let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    &buf[..end] == b"DCTDecode"
}

fn is_browser_safe_jpeg(data: &[u8]) -> bool {
    if data.len() < 4 || data[0] != 0xff || data[1] != 0xd8 {
        return false;
    }
    let mut i = 2;
    let mut sof_components: Option<u8> = None;
    let mut adobe_transform: Option<u8> = None;
    while i + 1 < data.len() {
        while i < data.len() && data[i] == 0xff {
            i += 1;
        }
        if i >= data.len() {
            break;
        }
        let marker = data[i];
        i += 1;
        if marker == 0xd9 || marker == 0xda {
            break;
        }
        if (0xd0..=0xd8).contains(&marker) || marker == 0x01 {
            continue;
        }
        if i + 2 > data.len() {
            return false;
        }
        let seg_len = u16::from_be_bytes([data[i], data[i + 1]]) as usize;
        if seg_len < 2 || i + seg_len > data.len() {
            return false;
        }
        let payload = &data[i + 2..i + seg_len];
        match marker {
            0xc0..=0xc2 if payload.len() >= 6 => sof_components = Some(payload[5]),
            0xee if payload.len() >= 12 && payload.starts_with(b"Adobe") => {
                adobe_transform = Some(payload[11]);
            }
            _ => {}
        }
        i += seg_len;
    }
    let Some(comps) = sof_components else {
        return false;
    };
    if !matches!(comps, 1 | 3) {
        return false;
    }
    match adobe_transform {
        None | Some(1) => true,
        Some(0) => comps == 1,
        _ => false,
    }
}

fn is_visually_blank_image(format: ExportedPixelFormat, pixels: &[u8]) -> bool {
    const VISIBLE_ALPHA_MIN: u8 = 16;
    const WHITE_CHANNEL_MIN: u8 = 248;
    const MIN_VISIBLE_PIXELS: usize = 4;
    match format {
        ExportedPixelFormat::Rgba8 => {
            let total = pixels.len() / 4;
            if total == 0 {
                return true;
            }
            let mut visible_alpha = 0usize;
            let mut min_alpha = u8::MAX;
            let mut non_white = 0usize;
            for px in pixels.chunks_exact(4) {
                let a = px[3];
                min_alpha = min_alpha.min(a);
                if a >= VISIBLE_ALPHA_MIN {
                    visible_alpha += 1;
                }
                if px[0] < WHITE_CHANNEL_MIN
                    || px[1] < WHITE_CHANNEL_MIN
                    || px[2] < WHITE_CHANNEL_MIN
                {
                    non_white += 1;
                }
            }
            if visible_alpha < MIN_VISIBLE_PIXELS && visible_alpha * 1000 < total {
                return true;
            }
            min_alpha >= WHITE_CHANNEL_MIN
                && non_white < MIN_VISIBLE_PIXELS
                && non_white * 2000 < total
        }
        ExportedPixelFormat::Rgb8 => {
            let total = pixels.len() / 3;
            if total == 0 {
                return true;
            }
            let non_white = pixels
                .chunks_exact(3)
                .filter(|px| {
                    px[0] < WHITE_CHANNEL_MIN
                        || px[1] < WHITE_CHANNEL_MIN
                        || px[2] < WHITE_CHANNEL_MIN
                })
                .count();
            non_white < MIN_VISIBLE_PIXELS && non_white * 2000 < total
        }
        ExportedPixelFormat::Jpeg => false,
    }
}

fn read_raw_jpeg(obj: *mut c_void) -> Option<Vec<u8>> {
    let raw_len = unsafe { ffi::FPDFImageObj_GetImageDataRaw(obj, std::ptr::null_mut(), 0) };
    let len = usize::try_from(raw_len).ok()?;
    if !(4..=MAX_RAW_JPEG_BYTES).contains(&len) {
        return None;
    }
    let mut buf = vec![0_u8; len];
    let written = unsafe {
        ffi::FPDFImageObj_GetImageDataRaw(obj, buf.as_mut_ptr().cast(), raw_len as c_ulong)
    };
    let written = usize::try_from(written).ok()?;
    if written < 4 {
        return None;
    }
    buf.truncate(written);
    (buf[0] == 0xff && buf[1] == 0xd8).then_some(buf)
}

fn acquire_rendered_bitmap(
    document: &Document<'_>,
    pdf_page: &Page<'_>,
    obj: *mut c_void,
) -> Option<Bitmap> {
    let rendered = unsafe {
        ffi::FPDFImageObj_GetRenderedBitmap(document.handle.as_ptr(), pdf_page.handle.as_ptr(), obj)
    };
    NonNull::new(rendered).map(|handle| Bitmap { handle })
}

fn acquire_native_bitmap(obj: *mut c_void) -> Option<Bitmap> {
    let native = unsafe { ffi::FPDFImageObj_GetBitmap(obj) };
    NonNull::new(native).map(|handle| Bitmap { handle })
}

fn payload_fingerprint(
    format: ExportedPixelFormat,
    width: u32,
    height: u32,
    data: &[u8],
) -> ImageFingerprint {
    let tag = match format {
        ExportedPixelFormat::Jpeg => 1,
        ExportedPixelFormat::Rgb8 => 2,
        ExportedPixelFormat::Rgba8 => 3,
    };
    let mut hash = DefaultHasher::new();
    hash.write_u32(tag);
    hash.write_u32(width);
    hash.write_u32(height);
    hash.write(data);
    ImageFingerprint::new(hash.finish())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ImageOrigin, PaintOrder};

    #[test]
    fn decorative_strip_filter_ignores_body_images() {
        let strip = ImageBox {
            bbox: BBox::new(36.0, 740.0, 560.0, 752.0),
            pixel_width: 600,
            pixel_height: 16,
            area_ratio: 0.01,
            has_transparency: false,
            paint_order: PaintOrder::default(),
            object_slot: None,
            fingerprint: None,
            origin: ImageOrigin::Embedded,
        };
        assert!(is_decorative_strip(strip));

        let chart = ImageBox {
            bbox: BBox::new(72.0, 260.0, 480.0, 520.0),
            pixel_width: 800,
            pixel_height: 500,
            area_ratio: 0.22,
            has_transparency: false,
            paint_order: PaintOrder::default(),
            object_slot: None,
            fingerprint: None,
            origin: ImageOrigin::Embedded,
        };
        assert!(!is_decorative_strip(chart));
    }

    fn fake_jpeg(components: u8, adobe_transform: Option<u8>) -> Vec<u8> {
        let mut out = vec![0xff, 0xd8];
        if let Some(transform) = adobe_transform {
            out.extend_from_slice(&[0xff, 0xee, 0x00, 0x0e]);
            out.extend_from_slice(b"Adobe");
            out.extend_from_slice(&[0, 100, 0, 0, 0, 0, transform]);
        }
        out.extend_from_slice(&[0xff, 0xc0, 0x00, 0x0b, 8, 0, 16, 0, 16, components]);
        out.extend_from_slice(&[0, 0, 0]);
        out.extend_from_slice(&[0xff, 0xda, 0x00, 0x02, 0xff, 0xd9]);
        out
    }

    #[test]
    fn browser_safe_jpeg_rejects_cmyk_and_ycck() {
        assert!(is_browser_safe_jpeg(&fake_jpeg(3, None)));
        assert!(is_browser_safe_jpeg(&fake_jpeg(3, Some(1))));
        assert!(is_browser_safe_jpeg(&fake_jpeg(1, None)));
        assert!(!is_browser_safe_jpeg(&fake_jpeg(4, None)));
        assert!(!is_browser_safe_jpeg(&fake_jpeg(4, Some(2))));
        assert!(!is_browser_safe_jpeg(&fake_jpeg(3, Some(0))));
    }

    #[test]
    fn visually_blank_image_filters_transparent_and_white_strips() {
        let ghost_strip = [255, 255, 255, 8].repeat(100);
        assert!(is_visually_blank_image(
            ExportedPixelFormat::Rgba8,
            &ghost_strip
        ));

        let solid_white = [255, 255, 255].repeat(100);
        assert!(is_visually_blank_image(
            ExportedPixelFormat::Rgb8,
            &solid_white
        ));

        let mut white_logo_on_transparent = [255, 255, 255, 0].repeat(90);
        white_logo_on_transparent.extend_from_slice(&[255, 255, 255, 255].repeat(10));
        assert!(!is_visually_blank_image(
            ExportedPixelFormat::Rgba8,
            &white_logo_on_transparent
        ));

        let mut chart = [255, 255, 255].repeat(90);
        chart.extend_from_slice(&[30, 80, 140].repeat(10));
        assert!(!is_visually_blank_image(ExportedPixelFormat::Rgb8, &chart));
    }

    #[test]
    fn figure_padding_keeps_tight_captions_and_neighbouring_prose_outside() {
        let figure = BBox::new(50.0, 509.1, 542.0, 720.0);
        let text = FigureTextBounds(vec![
            BBox::new(130.0, 500.0, 465.0, 508.7),
            BBox::new(50.0, 720.4, 542.0, 731.0),
            BBox::new(20.0, 550.0, 49.5, 560.0),
            BBox::new(542.5, 550.0, 580.0, 560.0),
        ]);
        let crop = padded_crop_box(figure, BBox::new(0.0, 0.0, 612.0, 792.0), &text);
        assert!(
            crop.contains_box(figure),
            "figure content was trimmed: {crop:?}"
        );
        for bbox in text.0 {
            assert!(
                !crop.overlaps(bbox),
                "outside text entered crop: {crop:?}, {bbox:?}"
            );
        }
    }

    #[test]
    fn dark_ink_transparent_diagram_flattens_over_white_while_white_logo_stays_rgba() {
        let mut diagram_rgba = [0, 0, 0, 0].repeat(80);
        diagram_rgba.extend_from_slice(&[20, 20, 20, 255].repeat(20));
        let flattened = flatten_dark_ink_rgba_over_white(RasterPixels {
            width: 10,
            height: 10,
            format: ExportedPixelFormat::Rgba8,
            data: diagram_rgba,
        });
        assert_eq!(flattened.format, ExportedPixelFormat::Rgb8);
        assert_eq!(&flattened.data[0..3], &[255, 255, 255]);
        assert_eq!(&flattened.data[80 * 3..80 * 3 + 3], &[20, 20, 20]);

        let mut white_logo = [255, 255, 255, 0].repeat(80);
        white_logo.extend_from_slice(&[255, 255, 255, 255].repeat(20));
        let kept = flatten_dark_ink_rgba_over_white(RasterPixels {
            width: 10,
            height: 10,
            format: ExportedPixelFormat::Rgba8,
            data: white_logo,
        });
        assert_eq!(kept.format, ExportedPixelFormat::Rgba8);
    }
}
