use super::{
    ffi,
    geom::PageGeometry,
    handles::{Bitmap, Document, Page},
    objects::{PageImageHandle, collect_page_image_handles},
    watermark,
};
use crate::model::{
    AssetExportConfig, BBox, DocumentReadabilityKind, ExportedPixelFormat, ExtractError,
    ImageAssetSink, ImageBox, ImageFingerprint, ImageNode, LayoutDocument, LayoutNode, LineArtNode,
    OwnedExportImagePayload, PageIndex, PageTextStatus, RawPage,
};
use std::{
    collections::{HashMap, HashSet},
    ffi::{c_int, c_ulong, c_void},
    hash::{DefaultHasher, Hasher},
    ptr::NonNull,
};

const FIGURE_PADDING_PT: f32 = 4.0;
const MAX_RAW_JPEG_BYTES: usize = 64 * 1024 * 1024;
const MIN_FULL_PAGE_IMAGE_OVERLAP: f32 = 0.995;
const MARGIN_LOGO_MIN_PAGES: usize = 3;
const MARGIN_LOGO_BAND_RATIO: f32 = 0.14;
const MARGIN_LOGO_MAX_WIDTH_RATIO: f32 = 0.45;
const MARGIN_LOGO_MAX_HEIGHT_RATIO: f32 = 0.15;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct RepeatedMarginLogoKey {
    left_q: i32,
    bottom_q: i32,
    right_q: i32,
    top_q: i32,
    pixel_width: u32,
    pixel_height: u32,
}

pub(super) struct ImageData {
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) format: ExportedPixelFormat,
    pub(super) data: Vec<u8>,
}

#[derive(Default)]
struct FigureTextBounds(Vec<BBox>);

impl FigureTextBounds {
    fn collect(&mut self, nodes: &[LayoutNode]) {
        for node in nodes {
            let lines = match node {
                LayoutNode::TextLine(line) => std::slice::from_ref(line),
                LayoutNode::Paragraph(paragraph) => &paragraph.lines,
                LayoutNode::Heading(heading) => &heading.paragraph.lines,
                LayoutNode::Caption(caption) => &caption.paragraph.lines,
                LayoutNode::List(list) => {
                    for item in &list.items {
                        self.0.extend(item.lines.iter().map(|line| line.bbox));
                        self.collect(&item.contents);
                    }
                    continue;
                }
                LayoutNode::Table(table) => {
                    for cell in &table.cells {
                        self.collect(&cell.contents);
                    }
                    continue;
                }
                LayoutNode::HeaderFooter(hf) => {
                    self.collect(&hf.contents);
                    continue;
                }
                _ => continue,
            };
            self.0.extend(lines.iter().map(|line| line.bbox));
        }
    }
}

pub(super) fn export_document_assets(
    document: &Document<'_>,
    raw_pages: &[RawPage],
    readability: DocumentReadabilityKind,
    layout_doc: &mut LayoutDocument,
    config: &AssetExportConfig,
    filter_watermarks: bool,
    sink: &mut dyn ImageAssetSink,
) -> Result<(), ExtractError> {
    debug_assert_eq!(raw_pages.len(), layout_doc.pages.len());
    let repeated_logos = if config.export_header_footer_images {
        HashSet::new()
    } else {
        collect_repeated_margin_logos(layout_doc)
    };
    for (raw, page) in raw_pages.iter().zip(&mut layout_doc.pages) {
        debug_assert_eq!(raw.index, page.index);
        let preserve_ocr_page = readability.has_readable_pages() && page.stats.needs_ocr;
        if !preserve_ocr_page
            && (page.stats.needs_ocr
                || (!page.stats.is_visual_only
                    && !has_asset_node(
                        &page.nodes,
                        config.export_header_footer_images,
                        is_exportable,
                    )))
        {
            continue;
        }
        let raw_index = i32::try_from(page.index.zero_based())
            .map_err(|_| ExtractError::Operation("page index overflow"))?;
        let pdf_page = Page::load(document, raw_index)?;
        if filter_watermarks {
            watermark::disable_visual_watermarks(&pdf_page);
        }
        let geometry = PageGeometry::read(&pdf_page);
        if preserve_ocr_page {
            // 仅在图像成功落盘后替换版面，避免把零碎文本或局部配图视为整页交付。
            if let Some(image) = export_ocr_page(document, &pdf_page, &geometry, raw, config, sink)?
            {
                page.nodes.clear();
                page.nodes.push(image);
            }
            continue;
        }
        let handles = if has_asset_node(&page.nodes, config.export_header_footer_images, |node| {
            matches!(node, LayoutNode::Image(_))
        }) {
            collect_page_image_handles(&pdf_page, &geometry)
        } else {
            Vec::new()
        };
        let mut text_bounds = FigureTextBounds::default();
        if has_asset_node(
            &page.nodes,
            config.export_header_footer_images,
            |node| matches!(node, LayoutNode::LineArt(art) if art.is_figure),
        ) {
            text_bounds.collect(&page.nodes);
        }
        export_nodes(
            document,
            &pdf_page,
            page.index,
            &geometry,
            &handles,
            &mut page.nodes,
            config,
            &repeated_logos,
            &text_bounds,
            sink,
        )?;
        if page.stats.is_visual_only
            && !has_asset_node(
                &page.nodes,
                config.export_header_footer_images,
                has_asset_file,
            )
            && let Some(image) = export_full_page_image(&pdf_page, &geometry, raw, config, sink)?
        {
            page.nodes.push(image);
        }
    }
    Ok(())
}

fn has_asset_node(
    nodes: &[LayoutNode],
    include_header_footer: bool,
    predicate: fn(&LayoutNode) -> bool,
) -> bool {
    nodes.iter().any(|node| {
        predicate(node)
            || match node {
                LayoutNode::List(list) => list
                    .items
                    .iter()
                    .any(|item| has_asset_node(&item.contents, include_header_footer, predicate)),
                LayoutNode::Table(table) => table
                    .cells
                    .iter()
                    .any(|cell| has_asset_node(&cell.contents, include_header_footer, predicate)),
                LayoutNode::HeaderFooter(hf) if include_header_footer => {
                    has_asset_node(&hf.contents, include_header_footer, predicate)
                }
                _ => false,
            }
    })
}

fn margin_logo_key(page_box: BBox, img: ImageBox) -> Option<RepeatedMarginLogoKey> {
    let page_w = page_box.width().0;
    let page_h = page_box.height().0;
    if page_w <= 0.0 || page_h <= 0.0 {
        return None;
    }
    let w = img.bbox.width().0;
    let h = img.bbox.height().0;
    if w <= 0.0
        || h <= 0.0
        || w > page_w * MARGIN_LOGO_MAX_WIDTH_RATIO
        || h > page_h * MARGIN_LOGO_MAX_HEIGHT_RATIO
    {
        return None;
    }
    let top_band = page_box.top.0 - page_h * MARGIN_LOGO_BAND_RATIO;
    let bottom_band = page_box.bottom.0 + page_h * MARGIN_LOGO_BAND_RATIO;
    let in_margin = img.bbox.bottom.0 >= top_band || img.bbox.top.0 <= bottom_band;
    if !in_margin {
        return None;
    }
    let quantize = |v: f32| (v / 4.0).round() as i32;
    Some(RepeatedMarginLogoKey {
        left_q: quantize(img.bbox.left.0 - page_box.left.0),
        bottom_q: quantize(img.bbox.bottom.0 - page_box.bottom.0),
        right_q: quantize(img.bbox.right.0 - page_box.left.0),
        top_q: quantize(img.bbox.top.0 - page_box.bottom.0),
        pixel_width: img.pixel_width,
        pixel_height: img.pixel_height,
    })
}

fn collect_page_margin_logo_keys(
    nodes: &[LayoutNode],
    page_box: BBox,
    out: &mut HashSet<RepeatedMarginLogoKey>,
) {
    for node in nodes {
        match node {
            LayoutNode::Image(img) => {
                if let Some(key) = margin_logo_key(page_box, img.image) {
                    out.insert(key);
                }
            }
            LayoutNode::List(list) => {
                for item in &list.items {
                    collect_page_margin_logo_keys(&item.contents, page_box, out);
                }
            }
            LayoutNode::Table(table) => {
                for cell in &table.cells {
                    collect_page_margin_logo_keys(&cell.contents, page_box, out);
                }
            }
            _ => {}
        }
    }
}

fn collect_repeated_margin_logos(layout_doc: &LayoutDocument) -> HashSet<RepeatedMarginLogoKey> {
    if layout_doc.pages.len() < MARGIN_LOGO_MIN_PAGES {
        return HashSet::new();
    }
    let mut counts: HashMap<RepeatedMarginLogoKey, usize> = HashMap::new();
    let mut page_keys = HashSet::new();
    for page in &layout_doc.pages {
        if page.stats.needs_ocr || page.stats.is_visual_only {
            continue;
        }
        page_keys.clear();
        collect_page_margin_logo_keys(&page.nodes, page.media_box, &mut page_keys);
        for key in &page_keys {
            *counts.entry(*key).or_insert(0) += 1;
        }
    }
    counts
        .into_iter()
        .filter_map(|(key, count)| (count >= MARGIN_LOGO_MIN_PAGES).then_some(key))
        .collect()
}

fn is_exportable(node: &LayoutNode) -> bool {
    match node {
        LayoutNode::Image(_) => true,
        LayoutNode::LineArt(art) => art.is_figure,
        _ => false,
    }
}

fn has_asset_file(node: &LayoutNode) -> bool {
    match node {
        LayoutNode::Image(image) => image.asset_file.is_some(),
        LayoutNode::LineArt(art) => art.is_figure && art.asset_file.is_some(),
        _ => false,
    }
}

fn export_ocr_page(
    document: &Document<'_>,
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
            let empty_logos = HashSet::new();
            export_image_node(
                document,
                pdf_page,
                raw.index,
                geometry,
                &handles,
                &mut node,
                config,
                &empty_logos,
                sink,
            )?;
            if node.asset_file.is_some() {
                return Ok(Some(LayoutNode::Image(node)));
            }
        }
    }
    export_full_page_image(pdf_page, geometry, raw, config, sink)
}

fn export_full_page_image(
    pdf_page: &Page<'_>,
    geometry: &PageGeometry,
    raw: &RawPage,
    config: &AssetExportConfig,
    sink: &mut dyn ImageAssetSink,
) -> Result<Option<LayoutNode>, ExtractError> {
    let bbox = geometry.effective_box();
    let Some(image) = render_page_crop(pdf_page, geometry, bbox, config, config.max_figure_pixels)?
    else {
        return Ok(None);
    };
    if !raw.stats.needs_ocr && is_visually_blank_image(image.format, &image.data) {
        return Ok(None);
    }
    let is_vector_figure =
        raw.stats.is_visual_only || raw.stats.text_status == PageTextStatus::VectorOutlinedText;
    let file = write_exported_image(sink, raw.index, image, is_vector_figure)?;
    Ok(Some(LayoutNode::LineArt(LineArtNode {
        id: None,
        page: raw.index,
        bbox,
        rules: Vec::new(),
        is_figure: true,
        alt_text: None,
        asset_file: Some(file),
    })))
}

#[allow(clippy::too_many_arguments)]
fn export_nodes(
    document: &Document<'_>,
    pdf_page: &Page<'_>,
    page_index: PageIndex,
    geometry: &PageGeometry,
    handles: &[PageImageHandle],
    nodes: &mut [LayoutNode],
    config: &AssetExportConfig,
    repeated_logos: &HashSet<RepeatedMarginLogoKey>,
    text_bounds: &FigureTextBounds,
    sink: &mut dyn ImageAssetSink,
) -> Result<(), ExtractError> {
    for node in nodes {
        match node {
            LayoutNode::Image(img) => {
                export_image_node(
                    document,
                    pdf_page,
                    page_index,
                    geometry,
                    handles,
                    img,
                    config,
                    repeated_logos,
                    sink,
                )?;
            }
            LayoutNode::LineArt(art) if art.is_figure => {
                export_figure_node(
                    pdf_page,
                    page_index,
                    geometry,
                    art,
                    config,
                    text_bounds,
                    sink,
                )?;
            }
            LayoutNode::List(list) => {
                for item in &mut list.items {
                    export_nodes(
                        document,
                        pdf_page,
                        page_index,
                        geometry,
                        handles,
                        &mut item.contents,
                        config,
                        repeated_logos,
                        text_bounds,
                        sink,
                    )?;
                }
            }
            LayoutNode::Table(table) => {
                for cell in &mut table.cells {
                    export_nodes(
                        document,
                        pdf_page,
                        page_index,
                        geometry,
                        handles,
                        &mut cell.contents,
                        config,
                        repeated_logos,
                        text_bounds,
                        sink,
                    )?;
                }
            }
            LayoutNode::HeaderFooter(hf) if config.export_header_footer_images => {
                export_nodes(
                    document,
                    pdf_page,
                    page_index,
                    geometry,
                    handles,
                    &mut hf.contents,
                    config,
                    repeated_logos,
                    text_bounds,
                    sink,
                )?;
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

fn is_raster_sub_crop(handle: &PageImageHandle, img: ImageBox) -> bool {
    if img.fingerprint.is_some() {
        return false;
    }
    let (mut raw_w, mut raw_h) = (0u32, 0u32);
    if unsafe { ffi::FPDFImageObj_GetImagePixelSize(handle.obj, &mut raw_w, &mut raw_h) } == 0 {
        return false;
    }
    let raw_px = u64::from(raw_w) * u64::from(raw_h);
    let img_px = u64::from(img.pixel_width) * u64::from(img.pixel_height);
    raw_px > 0 && img_px * 10 < raw_px * 9
}

#[allow(clippy::too_many_arguments)]
fn export_image_node(
    document: &Document<'_>,
    pdf_page: &Page<'_>,
    page_index: PageIndex,
    geometry: &PageGeometry,
    handles: &[PageImageHandle],
    node: &mut ImageNode,
    config: &AssetExportConfig,
    repeated_logos: &HashSet<RepeatedMarginLogoKey>,
    sink: &mut dyn ImageAssetSink,
) -> Result<(), ExtractError> {
    let img = node.image;
    if img.pixel_width < config.min_image_pixels
        || img.pixel_height < config.min_image_pixels
        || img.bbox.width().0 < config.min_image_pt
        || img.bbox.height().0 < config.min_image_pt
        || is_decorative_strip(img)
    {
        sink.record_skipped(page_index, "decorative_image");
        return Ok(());
    }
    if !repeated_logos.is_empty()
        && let Some(key) = margin_logo_key(geometry.effective_box(), img)
        && repeated_logos.contains(&key)
    {
        sink.record_skipped(page_index, "repeated_margin_logo");
        return Ok(());
    }
    if u64::from(img.pixel_width) * u64::from(img.pixel_height) > config.max_image_pixels {
        sink.record_skipped(page_index, "pixel_limit");
        return Ok(());
    }
    let Some(handle) = img
        .object_slot
        .and_then(|s| handles.get(s.value() as usize))
    else {
        return Ok(());
    };
    if is_raster_sub_crop(handle, img) {
        let Some(image) = render_page_crop(
            pdf_page,
            geometry,
            img.bbox,
            config,
            config.max_image_pixels,
        )?
        else {
            return Ok(());
        };
        if is_visually_blank_image(image.format, &image.data) {
            sink.record_skipped(page_index, "blank_image");
            return Ok(());
        }
        node.asset_file = Some(write_exported_image(sink, page_index, image, false)?);
        return Ok(());
    }
    let upright_unclipped = is_upright_unclipped(geometry, handle, img.has_transparency);
    let colorspace = read_image_colorspace(pdf_page, handle.obj);
    if let Some(file_name) =
        try_export_raw_jpeg(sink, page_index, handle, img, colorspace, upright_unclipped)?
    {
        node.asset_file = Some(file_name);
        return Ok(());
    }
    let Some(image) = extract_image_pixels(
        document,
        pdf_page,
        geometry,
        handle,
        img,
        colorspace,
        upright_unclipped,
        config,
    )?
    else {
        sink.record_skipped(page_index, "bitmap_decode_failed");
        return Ok(());
    };
    if is_visually_blank_image(image.format, &image.data) {
        sink.record_skipped(page_index, "blank_image");
        return Ok(());
    }
    node.asset_file = Some(write_exported_image(sink, page_index, image, false)?);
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
        ImageData {
            width: img.pixel_width,
            height: img.pixel_height,
            format: ExportedPixelFormat::Jpeg,
            data: jpeg,
        },
        false,
    )
    .map(Some)
}

#[allow(clippy::too_many_arguments)]
fn extract_image_pixels(
    document: &Document<'_>,
    pdf_page: &Page<'_>,
    geometry: &PageGeometry,
    handle: &PageImageHandle,
    img: ImageBox,
    colorspace: Option<c_int>,
    upright_unclipped: bool,
    config: &AssetExportConfig,
) -> Result<Option<ImageData>, ExtractError> {
    let rendered = acquire_rendered_bitmap(document, pdf_page, handle.obj)
        .and_then(|bmp| decode_bitmap_pixels(&bmp, config.max_image_pixels, false));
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
                pdf_page,
                geometry,
                img.bbox,
                config,
                config.max_image_pixels,
            );
        }
    }
    let Some(rendered) = rendered else {
        return Ok(acquire_native_bitmap(handle.obj)
            .and_then(|bmp| decode_bitmap_pixels(&bmp, config.max_image_pixels, false)));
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
            .and_then(|bmp| decode_bitmap_pixels(&bmp, config.max_image_pixels, false))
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
    pdf_page: &Page<'_>,
    page_index: PageIndex,
    geometry: &PageGeometry,
    node: &mut LineArtNode,
    config: &AssetExportConfig,
    text_bounds: &FigureTextBounds,
    sink: &mut dyn ImageAssetSink,
) -> Result<(), ExtractError> {
    let crop = padded_crop_box(node.bbox, geometry.effective_box(), text_bounds);
    if crop.width().0 < 20.0 || crop.height().0 < 20.0 {
        return Ok(());
    }
    let Some(image) = render_page_crop(pdf_page, geometry, crop, config, config.max_figure_pixels)?
    else {
        return Ok(());
    };
    node.asset_file = Some(write_exported_image(sink, page_index, image, true)?);
    Ok(())
}

pub(super) fn render_page_crop(
    pdf_page: &Page<'_>,
    geometry: &PageGeometry,
    crop: BBox,
    config: &AssetExportConfig,
    max_pixels: u64,
) -> Result<Option<ImageData>, ExtractError> {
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
    let page_box = geometry.effective_box();
    let fs_matrix = ffi::FsMatrix {
        a: scale,
        b: 0.0,
        c: 0.0,
        d: scale,
        e: -scale * (crop.left.0 - page_box.left.0),
        f: -scale * (page_box.top.0 - crop.top.0),
    };
    let clip = ffi::FsRectF {
        left: 0.0,
        top: 0.0,
        right: px_w as f32,
        bottom: px_h as f32,
    };
    unsafe {
        ffi::FPDF_RenderPageBitmapWithMatrix(
            raw,
            pdf_page.handle.as_ptr(),
            &fs_matrix,
            &clip,
            ffi::FPDF_ANNOT,
        );
    }
    Ok(decode_bitmap_pixels(&bitmap, max_pixels, true))
}

fn write_exported_image(
    sink: &mut dyn ImageAssetSink,
    page: PageIndex,
    image: ImageData,
    is_vector_figure: bool,
) -> Result<String, ExtractError> {
    let ImageData {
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
    // Padding must not reintroduce a caption/prose line that layout correctly
    // kept outside the figure. Never trim the figure's actual content box.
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

pub(super) fn white_bitmap(width: c_int, height: c_int) -> Result<Bitmap, ExtractError> {
    // 在白底上直接合成，保留 PDFium 在透明目标上会漏绘的渐变等效果。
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
) -> Option<ImageData> {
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
    Some(ImageData {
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
    // Document-local identity only; process bytes in blocks rather than a serial
    // multiply for every byte of a multi-megabyte rendered figure.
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

    #[test]
    fn decorative_strip_and_repeated_margin_logo_filters_ignore_body_images() {
        use crate::model::{LayoutPage, PageStats, PaintOrder};

        let strip = ImageBox {
            bbox: BBox::new(36.0, 740.0, 560.0, 752.0),
            pixel_width: 600,
            pixel_height: 16,
            area_ratio: 0.01,
            has_transparency: false,
            paint_order: PaintOrder::default(),
            object_slot: None,
            fingerprint: None,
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
        };
        assert!(!is_decorative_strip(chart));

        let page_box = BBox::new(0.0, 0.0, 612.0, 792.0);
        let logo = ImageBox {
            bbox: BBox::new(36.0, 730.0, 120.0, 770.0),
            pixel_width: 168,
            pixel_height: 80,
            area_ratio: 0.007,
            has_transparency: false,
            paint_order: PaintOrder::default(),
            object_slot: None,
            fingerprint: None,
        };
        let make_page = |idx: u32, with_chart: bool| {
            let page_idx = PageIndex::from_zero_based(idx);
            let mut nodes = vec![LayoutNode::Image(ImageNode {
                id: None,
                page: page_idx,
                image: logo,
                alt_text: None,
                asset_file: None,
            })];
            if with_chart {
                nodes.push(LayoutNode::Image(ImageNode {
                    id: None,
                    page: page_idx,
                    image: chart,
                    alt_text: None,
                    asset_file: None,
                }));
            }
            LayoutPage {
                index: page_idx,
                media_box: page_box,
                nodes,
                headers_footers: Vec::new(),
                stats: PageStats::default(),
                hidden_text: crate::model::HiddenTextAudit::default(),
                has_dense_math: false,
            }
        };
        let doc = LayoutDocument {
            page_count: 3,
            pages: vec![make_page(0, true), make_page(1, false), make_page(2, false)],
            has_encoding_issues: false,
        };
        let repeated = collect_repeated_margin_logos(&doc);
        assert!(repeated.contains(&margin_logo_key(page_box, logo).unwrap()));
        assert!(margin_logo_key(page_box, chart).is_none());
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
}
