mod ffi;
mod handles;

use handles::{Bitmap, Document, LibrarySession, Page, TextPage};
use std::ffi::c_ulong;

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

/// 静态链接探针：验证内存加载、文字与填充色，不实现版面分析或 OCR 判定。
pub fn probe(input: &[u8]) -> Result<ProbeReport, PdfiumError> {
    let library = LibrarySession::acquire();
    let document = Document::load(&library, input)?;
    // SAFETY: 文档持有会话锁，所有调用都在句柄的有效生命周期内。
    let count = unsafe { ffi::FPDF_GetPageCount(document.handle.as_ptr()) };
    let mut report = ProbeReport {
        pages: PageCount(
            count
                .try_into()
                .map_err(|_| PdfiumError::Operation("page count"))?,
        ),
        characters: 0,
        text: String::new(),
        first_fill_rgba: None,
        render_checksum: 0,
    };
    let mut buffer = Vec::new();
    for index in 0..count {
        let page = Page::load(&document, index)?;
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

    #[test]
    fn static_pdfium_reads_text_and_color_and_can_reopen() {
        let input = include_bytes!("../../tests/fixtures/probe.pdf");
        let report = probe(input).unwrap();
        assert_eq!(report.pages, PageCount(1));
        assert!(report.text.contains("mdspdf"), "{}", report.text);
        assert_eq!(report.first_fill_rgba, Some([0, 0, 0, 255]));
        assert_eq!(probe(input).unwrap(), report);
        assert!(probe(b"invalid PDF").is_err());
        // 验证错误路径释放会话锁与全部原生句柄。
        assert_eq!(probe(input).unwrap(), report);
    }
}
