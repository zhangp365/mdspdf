mod annots;
mod export;
mod ffi;
mod geom;
mod handles;
mod links;
mod objects;
mod outline;
mod probe;
mod raster_text;
mod rasterizer;
mod render;
mod text;
mod watermark;

pub use probe::{
    estimate_tokens, probe_document_bytes, probe_document_file, visit_search_text_bytes,
    visit_search_text_file,
};
pub use render::{RasterPage, RasterSource, render_pages, render_pages_with_crop};

use crate::{
    layout,
    markdown::{DocumentOutput, MarkdownConfig, render_document},
    model::{
        AssetExportConfig, DocumentReadabilityKind, ExtractError, ImageAssetSink, ImageBox,
        ImageSlot, LayoutConfig, PageIndex, PageTextStatus, PdfPrimitiveSource, RawDocument,
        RawPage, RawRasterCandidate, VisualPageKind,
    },
    scan::{evaluate_page_content_with_annotations, reconcile_document_readability},
};
use geom::PageGeometry;
use handles::{Bitmap, Document, FormFillEnv, LibrarySession, Page, TextPage, load_error};
use std::{borrow::Cow, ffi::c_ulong, path::Path};

const MAX_CACHED_PAGES: usize = 24;

struct PageSessionCache<'a> {
    pages: Vec<Option<Page<'a>>>,
    watermark_indices: Vec<Vec<i32>>,
    geometries: Vec<PageGeometry>,
}

impl<'a> PageSessionCache<'a> {
    fn new(capacity: usize) -> Self {
        Self {
            pages: Vec::with_capacity(capacity),
            watermark_indices: Vec::with_capacity(capacity),
            geometries: Vec::with_capacity(capacity),
        }
    }

    fn push(
        &mut self,
        page: Option<Page<'a>>,
        watermark_indices: Vec<i32>,
        geometry: PageGeometry,
    ) {
        self.pages.push(page);
        self.watermark_indices.push(watermark_indices);
        self.geometries.push(geometry);
    }

    fn take_or_load(
        &mut self,
        document: &'a Document<'a>,
        slot: usize,
        page_index: PageIndex,
        filter_watermarks: bool,
    ) -> Result<(Page<'a>, PageGeometry), ExtractError> {
        if let Some(page) = self.pages.get_mut(slot).and_then(Option::take)
            && let Some(&geometry) = self.geometries.get(slot)
        {
            return Ok((page, geometry));
        }
        let raw_index = i32::try_from(page_index.zero_based())
            .map_err(|_| ExtractError::Operation("page index overflow"))?;
        let page = Page::load(document, raw_index)?;
        if filter_watermarks {
            if let Some(indices) = self.watermark_indices.get(slot) {
                watermark::disable_object_indices(&page, indices);
            } else {
                watermark::disable_visual_watermarks(&page);
            }
        }
        let geometry = self
            .geometries
            .get(slot)
            .copied()
            .unwrap_or_else(|| PageGeometry::read(&page));
        Ok((page, geometry))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageCount(pub u32);

#[derive(Debug, PartialEq, Eq)]
pub struct ProbeReport {
    pub pages: PageCount,
    pub characters: usize,
    pub text: String,
    pub first_fill_rgba: Option<[u32; 4]>,
    pub render_checksum: u64,
}

#[derive(Debug)]
pub enum PdfiumError {
    Load(c_ulong),
    Operation(&'static str),
}

impl std::fmt::Display for PdfiumError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "PDFium: {self:?}")
    }
}

impl std::error::Error for PdfiumError {}

impl From<PdfiumError> for ExtractError {
    fn from(value: PdfiumError) -> Self {
        match value {
            PdfiumError::Load(code) => load_error(code),
            PdfiumError::Operation(operation) => ExtractError::Operation(operation),
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct PdfiumExtractor;

impl PdfPrimitiveSource for PdfiumExtractor {
    fn page_count_path(&self, path: &Path) -> Result<u32, ExtractError> {
        let library = LibrarySession::acquire();
        let document = Document::load_file(&library, path)?;
        Ok(document.page_count()?)
    }

    fn page_count_bytes(&self, bytes: &[u8]) -> Result<u32, ExtractError> {
        let library = LibrarySession::acquire();
        let document = Document::load(&library, bytes)?;
        Ok(document.page_count()?)
    }

    fn extract_path(
        &self,
        path: &Path,
        pages: Option<&[PageIndex]>,
    ) -> Result<RawDocument, ExtractError> {
        let library = LibrarySession::acquire();
        let document = Document::load_file(&library, path)?;
        extract_document(&document, pages, true).map(|(raw, _)| raw)
    }

    fn extract_bytes(
        &self,
        bytes: &[u8],
        pages: Option<&[PageIndex]>,
    ) -> Result<RawDocument, ExtractError> {
        let library = LibrarySession::acquire();
        let document = Document::load(&library, bytes)?;
        extract_document(&document, pages, true).map(|(raw, _)| raw)
    }
}

pub fn extract_file_with_config(
    path: &Path,
    pages: Option<&[PageIndex]>,
    layout_config: &LayoutConfig,
    md_config: &MarkdownConfig,
) -> Result<DocumentOutput, ExtractError> {
    let library = LibrarySession::acquire();
    let document = Document::load_file(&library, path)?;
    let (raw, _) = extract_document(&document, pages, layout_config.filter_watermarks)?;
    let layout_doc = layout::analyze_document(&raw, layout_config);
    Ok(render_document(&layout_doc, md_config))
}

pub fn extract_bytes_with_config(
    bytes: &[u8],
    pages: Option<&[PageIndex]>,
    layout_config: &LayoutConfig,
    md_config: &MarkdownConfig,
) -> Result<DocumentOutput, ExtractError> {
    let library = LibrarySession::acquire();
    let document = Document::load(&library, bytes)?;
    let (raw, _) = extract_document(&document, pages, layout_config.filter_watermarks)?;
    let layout_doc = layout::analyze_document(&raw, layout_config);
    Ok(render_document(&layout_doc, md_config))
}

pub fn extract_file_with_assets(
    path: &Path,
    pages: Option<&[PageIndex]>,
    layout_config: &LayoutConfig,
    md_config: &MarkdownConfig,
    asset_config: &AssetExportConfig,
    sink: &mut dyn ImageAssetSink,
) -> Result<DocumentOutput, ExtractError> {
    let library = LibrarySession::acquire();
    let document = Document::load_file(&library, path)?;
    analyze_export_and_render(
        &document,
        pages,
        layout_config,
        md_config,
        asset_config,
        sink,
    )
}

pub fn extract_bytes_with_assets(
    bytes: &[u8],
    pages: Option<&[PageIndex]>,
    layout_config: &LayoutConfig,
    md_config: &MarkdownConfig,
    asset_config: &AssetExportConfig,
    sink: &mut dyn ImageAssetSink,
) -> Result<DocumentOutput, ExtractError> {
    let library = LibrarySession::acquire();
    let document = Document::load(&library, bytes)?;
    analyze_export_and_render(
        &document,
        pages,
        layout_config,
        md_config,
        asset_config,
        sink,
    )
}

fn analyze_export_and_render(
    document: &Document<'_>,
    pages: Option<&[PageIndex]>,
    layout_config: &LayoutConfig,
    md_config: &MarkdownConfig,
    asset_config: &AssetExportConfig,
    sink: &mut dyn ImageAssetSink,
) -> Result<DocumentOutput, ExtractError> {
    let form_env = FormFillEnv::init(document);
    let (raw, readability, mut cache) = extract_document_with_cache(
        document,
        form_env.as_ref(),
        pages,
        layout_config.filter_watermarks,
        true,
    )?;
    let mut layout_doc = layout::analyze_document(&raw, layout_config);
    export::export_document_assets(
        document,
        form_env.as_ref(),
        &mut cache,
        &raw.pages,
        readability,
        &mut layout_doc,
        asset_config,
        layout_config.filter_watermarks,
        sink,
    )?;
    if !md_config.collect_images && !md_config.label_images {
        return Ok(render_document(&layout_doc, md_config));
    }
    let images = layout_doc
        .pages
        .iter_mut()
        .map(|page| {
            crate::markdown::metadata::collect_page_images(
                page,
                md_config.label_images,
                md_config.collect_images,
            )
        })
        .collect::<Vec<_>>();
    let mut output = render_document(&layout_doc, md_config);
    for (page, images) in output.pages.iter_mut().zip(images) {
        page.images = images;
    }
    Ok(output)
}

fn extract_document(
    document: &Document<'_>,
    pages: Option<&[PageIndex]>,
    filter_watermarks: bool,
) -> Result<(RawDocument, DocumentReadabilityKind), ExtractError> {
    let form_env = FormFillEnv::init(document);
    let (raw, readability, _) =
        extract_document_with_cache(document, form_env.as_ref(), pages, filter_watermarks, false)?;
    Ok((raw, readability))
}

fn extract_document_with_cache<'a>(
    document: &'a Document<'a>,
    form_env: Option<&FormFillEnv<'a>>,
    pages: Option<&[PageIndex]>,
    filter_watermarks: bool,
    keep_handles_for_export: bool,
) -> Result<(RawDocument, DocumentReadabilityKind, PageSessionCache<'a>), ExtractError> {
    let page_count = document.page_count()?;
    let selected = resolve_pages(page_count, pages)?;
    let retain_pages = keep_handles_for_export && selected.len() <= MAX_CACHED_PAGES;
    let mut cache = PageSessionCache::new(selected.len());
    let mut extracted = Vec::with_capacity(selected.len());
    let mut doc_encoding_issues = false;
    for index in selected {
        let (page, cached_handle, wm_indices, geometry) = extract_single_page_with_cache(
            document,
            form_env,
            index,
            filter_watermarks,
            retain_pages,
        )?;
        doc_encoding_issues |= page.stats.has_encoding_issues;
        extracted.push(page);
        cache.push(cached_handle, wm_indices, geometry);
    }
    let mut raw = RawDocument {
        page_count,
        pages: extracted,
        has_encoding_issues: doc_encoding_issues,
    };
    let readability = reconcile_document_readability(&mut raw);
    if readability.is_born_digital() {
        mark_raster_text_pages_with_cache(document, Some(&cache), &mut raw.pages)?;
    }
    Ok((raw, readability, cache))
}

fn mark_raster_text_pages(
    document: &Document<'_>,
    pages: &mut [RawPage],
) -> Result<(), ExtractError> {
    mark_raster_text_pages_with_cache(document, None, pages)
}

fn mark_raster_text_pages_with_cache(
    document: &Document<'_>,
    cache: Option<&PageSessionCache<'_>>,
    pages: &mut [RawPage],
) -> Result<(), ExtractError> {
    for (slot, raw) in pages.iter_mut().enumerate() {
        if !matches!(
            raw.stats.text_status,
            PageTextStatus::VisualOnly(
                VisualPageKind::FullPageRaster | VisualPageKind::PartialRaster
            )
        ) {
            continue;
        }
        let has_bands =
            if let Some(cached) = cache.and_then(|c| c.pages.get(slot).and_then(Option::as_ref)) {
                raster_text::contains_text_bands(cached)?
            } else {
                let index = i32::try_from(raw.index.zero_based())
                    .map_err(|_| ExtractError::Operation("page index overflow"))?;
                let page = Page::load(document, index)?;
                raster_text::contains_text_bands(&page)?
            };
        if has_bands {
            raw.stats.text_status = PageTextStatus::RasterText;
            raw.stats.needs_ocr = true;
            raw.stats.is_visual_only = false;
        }
    }
    Ok(())
}

fn resolve_pages(
    page_count: u32,
    pages: Option<&[PageIndex]>,
) -> Result<Vec<PageIndex>, ExtractError> {
    match pages {
        Some(requested) => {
            for &page in requested {
                if page.zero_based() >= page_count {
                    return Err(ExtractError::InvalidPageSelection { page, page_count });
                }
            }
            Ok(requested.to_vec())
        }
        None => Ok((0..page_count).map(PageIndex::from_zero_based).collect()),
    }
}

fn extract_single_page(
    document: &Document<'_>,
    form_env: Option<&FormFillEnv<'_>>,
    index: PageIndex,
    filter_watermarks: bool,
) -> Result<RawPage, ExtractError> {
    extract_single_page_with_cache(document, form_env, index, filter_watermarks, false)
        .map(|(raw, _, _, _)| raw)
}

fn extract_single_page_with_cache<'a>(
    document: &'a Document<'a>,
    form_env: Option<&FormFillEnv<'a>>,
    index: PageIndex,
    filter_watermarks: bool,
    retain_page: bool,
) -> Result<(RawPage, Option<Page<'a>>, Vec<i32>, PageGeometry), ExtractError> {
    let raw_index = i32::try_from(index.zero_based())
        .map_err(|_| ExtractError::Operation("page index overflow"))?;
    let mut page = Page::load(document, raw_index)?;
    let mut wm_indices = disable_watermarks_if_enabled(&page, filter_watermarks);
    let geometry = PageGeometry::read(&page);
    let page_links = links::extract_links(document, &page, &geometry);
    let page_annots = annots::inspect_page_annotations(&page, form_env, &geometry);
    flatten_page_if_needed(
        document,
        raw_index,
        &mut page,
        &mut wm_indices,
        filter_watermarks,
        page_annots.should_flatten_for_ap,
        page_annots.has_visible_non_link_annots,
    )?;

    let extracted_objects = objects::extract_page_objects(&page, &geometry);
    let (mut texts, mut char_counts) = {
        let text_page = TextPage::load(&page)?;
        text::extract_text_page(
            document,
            &page,
            &text_page,
            &geometry,
            &extracted_objects.text_paint_orders,
        )
    };
    annots::append_annotation_spans(&page_annots.entries, &mut texts, &mut char_counts);
    objects::vector_marks::append_table_marks(&extracted_objects.vector_marks, &mut texts);
    let is_ocr_layered = char_counts.visible_non_whitespace_chars == 0
        && char_counts.invisible_non_whitespace_chars > 0;
    let raster_candidates = objects::raster_rules::probe_with_text(
        &extracted_objects.raster_rules,
        &texts,
        geometry.effective_box(),
        is_ocr_layered,
    );
    let stats_images = effective_images_for_stats(
        &extracted_objects.images,
        &raster_candidates,
        geometry.effective_box().area().max(1.0),
    );
    let stats = evaluate_page_content_with_annotations(
        geometry.effective_box(),
        char_counts,
        &stats_images,
        &extracted_objects.line_arts,
        &extracted_objects.rects,
        page_annots.has_visible_non_link_annots,
    );
    let raw_page = RawPage {
        index,
        media_box: geometry.media_box,
        crop_box: geometry.crop_box,
        rotation: geometry.rotation,
        texts,
        lines: extracted_objects.lines,
        rects: extracted_objects.rects,
        line_arts: extracted_objects.line_arts,
        images: extracted_objects.images,
        raster_candidates,
        links: page_links,
        stats,
    };
    Ok((raw_page, retain_page.then_some(page), wm_indices, geometry))
}

fn disable_watermarks_if_enabled(page: &Page<'_>, filter_watermarks: bool) -> Vec<i32> {
    if filter_watermarks {
        watermark::disable_visual_watermarks(page)
    } else {
        Vec::new()
    }
}

fn flatten_page_if_needed<'a>(
    document: &'a Document<'a>,
    raw_index: i32,
    page: &mut Page<'a>,
    wm_indices: &mut Vec<i32>,
    filter_watermarks: bool,
    should_flatten_for_ap: bool,
    has_visible_non_link_annots: bool,
) -> Result<(), ExtractError> {
    let needs_flatten = if should_flatten_for_ap {
        true
    } else if has_visible_non_link_annots {
        let text_page = TextPage::load(page)?;
        unsafe { ffi::FPDFText_CountChars(text_page.handle.as_ptr()) <= 0 }
    } else {
        false
    };
    if needs_flatten {
        let flatten_rc =
            unsafe { ffi::FPDFPage_Flatten(page.handle.as_ptr(), ffi::FLAT_NORMALDISPLAY) };
        if flatten_rc == ffi::FLATTEN_SUCCESS {
            *page = Page::load(document, raw_index)?;
            *wm_indices = disable_watermarks_if_enabled(page, filter_watermarks);
        }
    }
    Ok(())
}

fn effective_images_for_stats<'a>(
    images: &'a [ImageBox],
    candidates: &[RawRasterCandidate],
    page_area: f32,
) -> Cow<'a, [ImageBox]> {
    let strip_slots: Vec<ImageSlot> = candidates
        .iter()
        .filter(|cand| cand.should_strip_source)
        .filter_map(|cand| cand.source_slot)
        .collect();
    if strip_slots.is_empty() {
        return Cow::Borrowed(images);
    }
    let mut out: Vec<ImageBox> = images
        .iter()
        .copied()
        .filter(|img| {
            img.object_slot
                .is_none_or(|slot| !strip_slots.contains(&slot))
        })
        .collect();
    for cand in candidates.iter().filter(|c| c.should_strip_source) {
        let Some(slot) = cand.source_slot else {
            continue;
        };
        let Some(orig) = images.iter().find(|img| img.object_slot == Some(slot)) else {
            continue;
        };
        for &crop_box in &cand.residual_boxes {
            let mut sub = *orig;
            sub.bbox = crop_box;
            sub.area_ratio = crop_box.area() / page_area;
            out.push(sub);
        }
    }
    Cow::Owned(out)
}

pub fn probe(input: &[u8]) -> Result<ProbeReport, PdfiumError> {
    let library = LibrarySession::acquire();
    let document = Document::load(&library, input)?;
    let count = document.page_count()?;
    let mut report = ProbeReport {
        pages: PageCount(count),
        characters: 0,
        text: String::new(),
        first_fill_rgba: None,
        render_checksum: 0,
    };
    let mut buffer = Vec::new();
    for index in 0..count {
        let raw_index = i32::try_from(index).map_err(|_| PdfiumError::Operation("page count"))?;
        let page = Page::load(&document, raw_index)?;
        let text = TextPage::load(&page)?;
        append_text(&text, &mut report, &mut buffer)?;
        report.render_checksum = report.render_checksum.wrapping_add(render(&page)?);
    }
    Ok(report)
}

fn render(page: &Page<'_>) -> Result<u64, PdfiumError> {
    let bitmap = Bitmap::new()?;
    let handle = bitmap.handle.as_ptr();
    // SAFETY: 位图由 PDFium 创建且仍然有效；先填白以初始化全部像素。
    if unsafe { ffi::FPDFBitmap_FillRect(handle, 0, 0, 32, 32, 0xffff_ffff) } == 0 {
        return Err(PdfiumError::Operation("FPDFBitmap_FillRect"));
    }
    // SAFETY: 页面和位图在会话锁内有效；尺寸与 Bitmap::new 一致。
    unsafe { ffi::FPDF_RenderPageBitmap(handle, page.handle.as_ptr(), 0, 0, 32, 32, 0, 0) };
    // SAFETY: PDFium 分配的 BGRA 位图，stride 表示每行真实字节数。
    let (buffer, stride) = unsafe {
        (
            ffi::FPDFBitmap_GetBuffer(handle),
            ffi::FPDFBitmap_GetStride(handle),
        )
    };
    if buffer.is_null() || stride != 32 * 4 {
        return Err(PdfiumError::Operation("bitmap buffer"));
    }
    // SAFETY: 位图持有 32 行，每行 stride 字节，且在读完前不会释放。
    let bytes = unsafe { std::slice::from_raw_parts(buffer.cast::<u8>(), stride as usize * 32) };
    Ok(bytes.iter().fold(0_u64, |sum, &byte| {
        sum.wrapping_mul(31).wrapping_add(u64::from(byte))
    }))
}

fn append_text(
    text: &TextPage<'_>,
    report: &mut ProbeReport,
    buffer: &mut Vec<u16>,
) -> Result<(), PdfiumError> {
    let handle = text.handle.as_ptr();
    // SAFETY: text 借用页面、文档、会话，且调用被全局锁保护。
    let count = unsafe { ffi::FPDFText_CountChars(handle) };
    let length = usize::try_from(count).map_err(|_| PdfiumError::Operation("character count"))?;
    report.characters += length;
    if length == 0 {
        return Ok(());
    }
    buffer.resize(length + 1, 0);
    // SAFETY: 缓冲区提供 count + 1 个 UTF-16 code unit，包含末尾 NUL 的空间。
    let written = unsafe { ffi::FPDFText_GetText(handle, 0, count, buffer.as_mut_ptr()) };
    let written = usize::try_from(written).map_err(|_| PdfiumError::Operation("text length"))?;
    if written == 0 || written > buffer.len() || buffer[written - 1] != 0 {
        return Err(PdfiumError::Operation("FPDFText_GetText"));
    }
    report
        .text
        .push_str(&String::from_utf16_lossy(&buffer[..written - 1]));
    if report.first_fill_rgba.is_none() {
        let (mut red, mut green, mut blue, mut alpha) = (0, 0, 0, 0);
        // SAFETY: count > 0，索引 0 有效，颜色输出指针各自指向独立 u32。
        let ok = unsafe {
            ffi::FPDFText_GetFillColor(handle, 0, &mut red, &mut green, &mut blue, &mut alpha)
        };
        if ok == 0 {
            return Err(PdfiumError::Operation("FPDFText_GetFillColor"));
        }
        report.first_fill_rgba = Some([red, green, blue, alpha]);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{LineOrientation, Rgba};

    #[test]
    fn static_pdfium_reads_text_and_color_and_can_reopen() {
        let input = include_bytes!("../../tests/fixtures/probe.pdf");
        let report = probe(input).unwrap();
        assert_eq!(report.pages, PageCount(1));
        assert!(report.text.contains("mdspdf"), "{}", report.text);
        assert_eq!(report.first_fill_rgba, Some([0, 0, 0, 255]));
        assert_eq!(probe(input).unwrap(), report);
        assert!(probe(b"invalid PDF").is_err());
        assert_eq!(probe(input).unwrap(), report);
    }

    #[test]
    fn extractor_reads_probe_pdf_primitives() {
        let input = include_bytes!("../../tests/fixtures/probe.pdf");
        let doc = PdfiumExtractor.extract_bytes(input, None).unwrap();
        assert_eq!(doc.page_count, 1);
        assert_eq!(doc.pages.len(), 1);
        let page = &doc.pages[0];
        assert_eq!(page.index, PageIndex::from_zero_based(0));
        assert!(page.media_box.width().value() > 0.0);
        assert!(page.texts.iter().any(|span| span.text.contains("mdspdf")));
        assert_eq!(page.texts[0].fill_color, Rgba::BLACK);
        assert!(page.lines.iter().all(|line| {
            matches!(
                line.orientation,
                LineOrientation::Horizontal | LineOrientation::Vertical
            )
        }));
    }
}
