use super::{PdfiumError, ffi};
use std::{
    ffi::c_void,
    ptr::NonNull,
    sync::{Mutex, MutexGuard},
};

static PDFIUM: Mutex<()> = Mutex::new(());

// 锁覆盖初始化、全部句柄的生命周期与销毁；不会并行进入 PDFium。
pub(super) struct LibrarySession {
    _guard: MutexGuard<'static, ()>,
}

impl LibrarySession {
    pub fn new() -> Self {
        let guard = PDFIUM.lock().unwrap_or_else(|error| error.into_inner());
        // SAFETY: 全局锁保证没有其他活动的 PDFium 会话。
        unsafe { ffi::FPDF_InitLibrary() };
        Self { _guard: guard }
    }
}

impl Drop for LibrarySession {
    fn drop(&mut self) {
        // SAFETY: 所有文档必须先于其借用的会话销毁。
        unsafe { ffi::FPDF_DestroyLibrary() };
    }
}

pub(super) struct Document<'a> {
    pub handle: NonNull<c_void>,
    _library: &'a LibrarySession,
    _input: &'a [u8],
}

impl<'a> Document<'a> {
    pub fn load(library: &'a LibrarySession, input: &'a [u8]) -> Result<Self, PdfiumError> {
        // SAFETY: input 与会话均被文档借用，直到 FPDF_CloseDocument 后才可释放。
        let raw = unsafe {
            ffi::FPDF_LoadMemDocument64(input.as_ptr().cast(), input.len(), std::ptr::null())
        };
        let handle = NonNull::new(raw).ok_or_else(|| {
            // SAFETY: 仍持有全局会话锁，读取刚才的加载错误。
            PdfiumError::Load(unsafe { ffi::FPDF_GetLastError() })
        })?;
        Ok(Self {
            handle,
            _library: library,
            _input: input,
        })
    }
}

impl Drop for Document<'_> {
    fn drop(&mut self) {
        // SAFETY: 私有句柄唯一所有权，且会话与 input 仍然有效。
        unsafe { ffi::FPDF_CloseDocument(self.handle.as_ptr()) };
    }
}

pub(super) struct Page<'a> {
    pub handle: NonNull<c_void>,
    _document: &'a Document<'a>,
}

impl<'a> Page<'a> {
    pub fn load(document: &'a Document<'a>, index: i32) -> Result<Self, PdfiumError> {
        // SAFETY: document 已成功加载，页面借用它以保证析构顺序。
        let raw = unsafe { ffi::FPDF_LoadPage(document.handle.as_ptr(), index) };
        let handle = NonNull::new(raw).ok_or(PdfiumError::Operation("FPDF_LoadPage"))?;
        Ok(Self {
            handle,
            _document: document,
        })
    }
}

impl Drop for Page<'_> {
    fn drop(&mut self) {
        // SAFETY: 页面唯一所有权，所属文档仍然有效。
        unsafe { ffi::FPDF_ClosePage(self.handle.as_ptr()) };
    }
}

pub(super) struct TextPage<'a> {
    pub handle: NonNull<c_void>,
    _page: &'a Page<'a>,
}

impl<'a> TextPage<'a> {
    pub fn load(page: &'a Page<'a>) -> Result<Self, PdfiumError> {
        // SAFETY: 页面有效且被文字页借用。
        let raw = unsafe { ffi::FPDFText_LoadPage(page.handle.as_ptr()) };
        let handle = NonNull::new(raw).ok_or(PdfiumError::Operation("FPDFText_LoadPage"))?;
        Ok(Self {
            handle,
            _page: page,
        })
    }
}

impl Drop for TextPage<'_> {
    fn drop(&mut self) {
        // SAFETY: 文字页唯一所有权，所属页面仍然有效。
        unsafe { ffi::FPDFText_ClosePage(self.handle.as_ptr()) };
    }
}

pub(super) struct Bitmap {
    pub handle: NonNull<c_void>,
}

impl Bitmap {
    pub fn new() -> Result<Self, PdfiumError> {
        // SAFETY: 固定小尺寸，调用者持有会话锁，alpha=1 使用 BGRA。
        let raw = unsafe { ffi::FPDFBitmap_Create(32, 32, 1) };
        let handle = NonNull::new(raw).ok_or(PdfiumError::Operation("FPDFBitmap_Create"))?;
        Ok(Self { handle })
    }
}

impl Drop for Bitmap {
    fn drop(&mut self) {
        // SAFETY: 位图唯一所有权，在会话内销毁。
        unsafe { ffi::FPDFBitmap_Destroy(self.handle.as_ptr()) };
    }
}
