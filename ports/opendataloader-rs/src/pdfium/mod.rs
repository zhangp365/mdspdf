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
        AssetExportConfig, DocumentReadabilityKind, ExtractError, ImageAssetSink, LayoutConfig,
        PageIndex, PageTextStatus, PdfPrimitiveSource, RawDocument, RawPage, VisualPageKind,
    },
    scan::{evaluate_page_content_with_annotations, reconcile_document_readability},
};
use geom::PageGeometry;
use handles::{Bitmap, Document, FormFillEnv, LibrarySession, Page, TextPage, load_error};
use std::{ffi::c_ulong, path::Path};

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
    let (raw, readability) = extract_document(document, pages, layout_config.filter_watermarks)?;
    let mut layout_doc = layout::analyze_document(&raw, layout_config);
    export::export_document_assets(
        document,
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
    let page_count = document.page_count()?;
    let selected = resolve_pages(page_count, pages)?;
    let form_env = FormFillEnv::init(document);
    let mut extracted = Vec::with_capacity(selected.len());
    let mut doc_encoding_issues = false;
    for index in selected {
        let page = extract_single_page(document, form_env.as_ref(), index, filter_watermarks)?;
        doc_encoding_issues |= page.stats.has_encoding_issues;
        extracted.push(page);
    }
    let mut raw = RawDocument {
        page_count,
        pages: extracted,
        has_encoding_issues: doc_encoding_issues,
    };
    let readability = reconcile_document_readability(&mut raw);
    if readability.is_born_digital() {
        mark_raster_text_pages(document, &mut raw.pages)?;
    }
    Ok((raw, readability))
}

fn mark_raster_text_pages(
    document: &Document<'_>,
    pages: &mut [RawPage],
) -> Result<(), ExtractError> {
    for raw in pages {
        if !matches!(
            raw.stats.text_status,
            PageTextStatus::VisualOnly(
                VisualPageKind::FullPageRaster | VisualPageKind::PartialRaster
            )
        ) {
            continue;
        }
        let index = i32::try_from(raw.index.zero_based())
            .map_err(|_| ExtractError::Operation("page index overflow"))?;
        let page = Page::load(document, index)?;
        if raster_text::contains_text_bands(&page)? {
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
    let raw_index = i32::try_from(index.zero_based())
        .map_err(|_| ExtractError::Operation("page index overflow"))?;
    let mut page = Page::load(document, raw_index)?;
    if filter_watermarks {
        watermark::disable_visual_watermarks(&page);
    }
    let geometry = PageGeometry::read(&page);
    let page_links = links::extract_links(document, &page, &geometry);
    let page_annots = annots::inspect_page_annotations(&page, form_env, &geometry);

    let mut text_page = TextPage::load(&page)?;
    // SAFETY: text_page 在会话锁内有效。
    let initial_chars = unsafe { ffi::FPDFText_CountChars(text_page.handle.as_ptr()) };
    let needs_flatten = page_annots.should_flatten_for_ap
        || (initial_chars <= 0 && page_annots.has_visible_non_link_annots);
    if needs_flatten {
        drop(text_page);
        // SAFETY: page 在会话锁内有效；将 Stamp/FreeText 等注释外观流扁平化至页面内容流以便提取文本与坐标。
        let flatten_rc =
            unsafe { ffi::FPDFPage_Flatten(page.handle.as_ptr(), ffi::FLAT_NORMALDISPLAY) };
        if flatten_rc == ffi::FLATTEN_SUCCESS {
            drop(page);
            page = Page::load(document, raw_index)?;
            if filter_watermarks {
                watermark::disable_visual_watermarks(&page);
            }
        }
        text_page = TextPage::load(&page)?;
    }

    let mut extracted_objects = objects::extract_page_objects(&page, &geometry);
    let (mut texts, mut char_counts) = text::extract_text_page(
        document,
        &page,
        &text_page,
        &geometry,
        &extracted_objects.text_paint_orders,
    );
    annots::append_annotation_spans(&page_annots.entries, &mut texts, &mut char_counts);
    objects::vector_marks::append_table_marks(&extracted_objects.vector_marks, &mut texts);
    let is_ocr_layered = char_counts.visible_non_whitespace_chars == 0
        && char_counts.invisible_non_whitespace_chars > 0;
    objects::raster_rules::apply_with_text(
        &extracted_objects.raster_rules,
        &texts,
        geometry.effective_box(),
        is_ocr_layered,
        &mut extracted_objects.lines,
        &mut extracted_objects.images,
    );
    let stats = evaluate_page_content_with_annotations(
        geometry.effective_box(),
        char_counts,
        &extracted_objects.images,
        &extracted_objects.line_arts,
        &extracted_objects.rects,
        page_annots.has_visible_non_link_annots,
    );
    Ok(RawPage {
        index,
        media_box: geometry.media_box,
        crop_box: geometry.crop_box,
        rotation: geometry.rotation,
        texts,
        lines: extracted_objects.lines,
        rects: extracted_objects.rects,
        line_arts: extracted_objects.line_arts,
        images: extracted_objects.images,
        links: page_links,
        stats,
    })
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
