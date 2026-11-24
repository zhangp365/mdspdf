mod ffi;
mod geom;
mod handles;
mod links;
mod objects;
mod text;

use crate::model::{ExtractError, PageIndex, PageStats, PdfPrimitiveSource, RawDocument, RawPage};
use geom::PageGeometry;
use handles::{Bitmap, Document, LibrarySession, Page, TextPage, load_error};
use std::{ffi::c_ulong, path::Path};
use text::TextCharCounts;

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
        extract_document(&document, pages)
    }

    fn extract_bytes(
        &self,
        bytes: &[u8],
        pages: Option<&[PageIndex]>,
    ) -> Result<RawDocument, ExtractError> {
        let library = LibrarySession::acquire();
        let document = Document::load(&library, bytes)?;
        extract_document(&document, pages)
    }
}

fn extract_document(
    document: &Document<'_>,
    pages: Option<&[PageIndex]>,
) -> Result<RawDocument, ExtractError> {
    let page_count = document.page_count()?;
    let selected = resolve_pages(page_count, pages)?;
    let mut extracted = Vec::with_capacity(selected.len());
    let mut doc_encoding_issues = false;
    for index in selected {
        let page = extract_single_page(document, index)?;
        doc_encoding_issues |= page.stats.has_encoding_issues;
        extracted.push(page);
    }
    Ok(RawDocument {
        page_count,
        pages: extracted,
        has_encoding_issues: doc_encoding_issues,
    })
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

fn extract_single_page(document: &Document<'_>, index: PageIndex) -> Result<RawPage, ExtractError> {
    let raw_index = i32::try_from(index.zero_based())
        .map_err(|_| ExtractError::Operation("page index overflow"))?;
    let page = Page::load(document, raw_index)?;
    let geometry = PageGeometry::read(&page);
    let text_page = TextPage::load(&page)?;
    let (texts, char_counts) = text::extract_text_page(&text_page, &geometry);
    let extracted_objects = objects::extract_page_objects(&page, &geometry);
    let page_links = links::extract_links(document, &page, &geometry);
    let stats = raw_stats(char_counts, &extracted_objects.images);
    Ok(RawPage {
        index,
        media_box: geometry.media_box,
        crop_box: geometry.crop_box,
        rotation: geometry.rotation,
        texts,
        lines: extracted_objects.lines,
        rects: extracted_objects.rects,
        images: extracted_objects.images,
        links: page_links,
        stats,
    })
}

fn raw_stats(counts: TextCharCounts, images: &[crate::model::ImageBox]) -> PageStats {
    let bad = counts.unicode_map_error_chars
        + counts.replacement_chars
        + counts.pua_chars
        + counts.control_chars;
    let invalid_char_ratio = if counts.non_whitespace_chars > 0 {
        (bad as f32 / counts.non_whitespace_chars as f32).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let max_image_coverage_ratio = images
        .iter()
        .map(|image| image.area_ratio)
        .fold(0.0_f32, f32::max);
    let image_coverage_ratio = images
        .iter()
        .map(|image| image.area_ratio)
        .sum::<f32>()
        .clamp(0.0, 1.0);
    PageStats {
        total_chars: counts.total_chars,
        non_whitespace_chars: counts.non_whitespace_chars,
        visible_non_whitespace_chars: counts.visible_non_whitespace_chars,
        invisible_non_whitespace_chars: counts.invisible_non_whitespace_chars,
        unicode_map_error_chars: counts.unicode_map_error_chars,
        replacement_chars: counts.replacement_chars,
        pua_chars: counts.pua_chars,
        control_chars: counts.control_chars,
        invalid_char_ratio,
        image_coverage_ratio,
        max_image_coverage_ratio,
        has_encoding_issues: false,
        needs_ocr: false,
    }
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
