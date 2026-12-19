use super::{PdfiumError, ffi};
use crate::model::ExtractError;
use std::{
    ffi::{c_int, c_uchar, c_ulong, c_void},
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
    path::Path,
    ptr::NonNull,
    sync::{Mutex, MutexGuard, Once},
};

const IN_MEMORY_FILE_LIMIT: u64 = 64 * 1024 * 1024;
const STREAM_BUFFER_BYTES: usize = 64 * 1024;

static PDFIUM: Mutex<()> = Mutex::new(());
static PDFIUM_INIT: Once = Once::new();

pub(super) struct LibrarySession {
    _guard: MutexGuard<'static, ()>,
}

impl LibrarySession {
    pub fn acquire() -> Self {
        let guard = PDFIUM.lock().unwrap_or_else(|error| error.into_inner());
        PDFIUM_INIT.call_once(|| {
            // SAFETY: 全局互斥锁与 Once 保证进程生命周期内仅初始化 PDFium 一次。
            unsafe { ffi::FPDF_InitLibrary() };
        });
        Self { _guard: guard }
    }
}

struct FileReader {
    file: File,
    len: u64,
    buf_offset: u64,
    buf_len: usize,
    buf: Vec<u8>,
}

impl FileReader {
    fn new(file: File, len: u64) -> Self {
        Self {
            file,
            len,
            buf_offset: 0,
            buf_len: 0,
            buf: vec![0_u8; STREAM_BUFFER_BYTES],
        }
    }

    fn read_at(&mut self, pos: u64, target: &mut [u8]) -> bool {
        if pos.saturating_add(target.len() as u64) > self.len {
            return false;
        }
        if target.len() > self.buf.len() {
            return self.file.seek(SeekFrom::Start(pos)).is_ok()
                && self.file.read_exact(target).is_ok();
        }
        let buf_end = self.buf_offset.saturating_add(self.buf_len as u64);
        if pos < self.buf_offset || pos.saturating_add(target.len() as u64) > buf_end {
            let chunk = ((self.len - pos) as usize).min(self.buf.len());
            if self.file.seek(SeekFrom::Start(pos)).is_err()
                || self.file.read_exact(&mut self.buf[..chunk]).is_err()
            {
                self.buf_len = 0;
                return false;
            }
            self.buf_offset = pos;
            self.buf_len = chunk;
        }
        let offset = (pos - self.buf_offset) as usize;
        target.copy_from_slice(&self.buf[offset..offset + target.len()]);
        true
    }
}

fn c_ulong_to_u64(value: c_ulong) -> u64 {
    #[allow(clippy::useless_conversion)]
    {
        u64::from(value)
    }
}

unsafe extern "C" fn read_file_block(
    param: *mut c_void,
    position: c_ulong,
    buf: *mut c_uchar,
    size: c_ulong,
) -> c_int {
    if param.is_null() || buf.is_null() {
        return 0;
    }
    let pos = c_ulong_to_u64(position);
    let Ok(len) = usize::try_from(size) else {
        return 0;
    };
    // SAFETY: param 指向 Document 持有的稳定堆分配 FileReader，且处于全局会话锁内。
    let reader = unsafe { &mut *param.cast::<FileReader>() };
    // SAFETY: PDFium 保证 buf 至少可写 len 字节。
    let target = unsafe { std::slice::from_raw_parts_mut(buf, len) };
    c_int::from(reader.read_at(pos, target))
}

enum DocumentBacking<'a> {
    Memory { _bytes: &'a [u8] },
    OwnedMemory { _bytes: Vec<u8> },
    File { _reader: Box<FileReader> },
}

pub(super) struct Document<'a> {
    pub handle: NonNull<c_void>,
    _library: &'a LibrarySession,
    _backing: DocumentBacking<'a>,
}

impl<'a> Document<'a> {
    pub fn load(library: &'a LibrarySession, input: &'a [u8]) -> Result<Self, PdfiumError> {
        if input.is_empty() {
            return Err(PdfiumError::Load(ffi::FPDF_ERR_FORMAT));
        }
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
            _backing: DocumentBacking::Memory { _bytes: input },
        })
    }

    pub fn load_file(library: &'a LibrarySession, path: &Path) -> Result<Self, ExtractError> {
        let len = fs::metadata(path)?.len();
        if len == 0 {
            return Err(load_error(ffi::FPDF_ERR_FORMAT));
        }
        if len <= IN_MEMORY_FILE_LIMIT {
            let bytes = fs::read(path)?;
            // SAFETY: bytes 移入 OwnedMemory 且底层堆缓冲区在移动后地址稳定，直到 FPDF_CloseDocument 后释放。
            let raw = unsafe {
                ffi::FPDF_LoadMemDocument64(bytes.as_ptr().cast(), bytes.len(), std::ptr::null())
            };
            let handle = NonNull::new(raw).ok_or_else(|| {
                // SAFETY: 仍持有全局会话锁，读取刚才的加载错误。
                load_error(unsafe { ffi::FPDF_GetLastError() })
            })?;
            return Ok(Self {
                handle,
                _library: library,
                _backing: DocumentBacking::OwnedMemory { _bytes: bytes },
            });
        }
        let file = File::open(path)?;
        let file_len = c_ulong::try_from(len)
            .map_err(|_| ExtractError::Operation("PDF file exceeds FPDF_FILEACCESS limit"))?;
        let mut reader = Box::new(FileReader::new(file, len));
        let mut access = ffi::FpdfFileAccess {
            file_len,
            get_block: read_file_block,
            param: (&mut *reader as *mut FileReader).cast(),
        };
        // SAFETY: reader 在堆上地址稳定并移入 Document，生命周期覆盖 FPDF_CloseDocument。
        let raw = unsafe { ffi::FPDF_LoadCustomDocument(&mut access, std::ptr::null()) };
        let handle = NonNull::new(raw).ok_or_else(|| {
            // SAFETY: 仍持有全局会话锁，读取刚才的加载错误。
            load_error(unsafe { ffi::FPDF_GetLastError() })
        })?;
        Ok(Self {
            handle,
            _library: library,
            _backing: DocumentBacking::File { _reader: reader },
        })
    }

    pub fn page_count(&self) -> Result<u32, PdfiumError> {
        // SAFETY: 文档持有会话锁，句柄在有效生命周期内。
        let count = unsafe { ffi::FPDF_GetPageCount(self.handle.as_ptr()) };
        u32::try_from(count).map_err(|_| PdfiumError::Operation("FPDF_GetPageCount"))
    }
}

impl Drop for Document<'_> {
    fn drop(&mut self) {
        // SAFETY: 私有句柄唯一所有权，且会话与底层存储仍有效。
        unsafe { ffi::FPDF_CloseDocument(self.handle.as_ptr()) };
    }
}

pub(super) struct FormFillEnv<'a> {
    pub handle: NonNull<c_void>,
    _info: Box<ffi::FpdfFormFillInfo>,
    _document: &'a Document<'a>,
}

impl<'a> FormFillEnv<'a> {
    pub fn init(document: &'a Document<'a>) -> Option<Self> {
        let mut info = Box::new(ffi::FpdfFormFillInfo::default());
        // SAFETY: document 有效且 info 堆地址在 FormFillEnv 生命周期内稳定。
        let raw =
            unsafe { ffi::FPDFDOC_InitFormFillEnvironment(document.handle.as_ptr(), &mut *info) };
        let handle = NonNull::new(raw)?;
        Some(Self {
            handle,
            _info: info,
            _document: document,
        })
    }
}

impl Drop for FormFillEnv<'_> {
    fn drop(&mut self) {
        // SAFETY: 表单环境在文档关闭前释放，且 info 仍有效。
        unsafe { ffi::FPDFDOC_ExitFormFillEnvironment(self.handle.as_ptr()) };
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

pub(super) struct Annotation<'a> {
    pub handle: NonNull<c_void>,
    _page: &'a Page<'a>,
}

impl<'a> Annotation<'a> {
    pub fn get(page: &'a Page<'a>, index: c_int) -> Option<Self> {
        // SAFETY: page 有效，index 处于 0..annot_count。
        let raw = unsafe { ffi::FPDFPage_GetAnnot(page.handle.as_ptr(), index) };
        let handle = NonNull::new(raw)?;
        Some(Self {
            handle,
            _page: page,
        })
    }
}

impl Drop for Annotation<'_> {
    fn drop(&mut self) {
        // SAFETY: 注释句柄唯一所有权，所属页面仍有效。
        unsafe { ffi::FPDFPage_CloseAnnot(self.handle.as_ptr()) };
    }
}

pub(super) struct Bitmap {
    pub handle: NonNull<c_void>,
}

impl Bitmap {
    pub fn new() -> Result<Self, PdfiumError> {
        Self::with_size(32, 32, true)
    }

    pub fn opaque(width: c_int, height: c_int) -> Result<Self, PdfiumError> {
        Self::with_size(width, height, false)
    }

    pub fn from_raw(raw: *mut c_void) -> Option<Self> {
        NonNull::new(raw).map(|handle| Self { handle })
    }

    fn with_size(width: c_int, height: c_int, alpha: bool) -> Result<Self, PdfiumError> {
        if width <= 0 || height <= 0 {
            return Err(PdfiumError::Operation("FPDFBitmap_Create"));
        }
        let raw = unsafe { ffi::FPDFBitmap_Create(width, height, c_int::from(alpha)) };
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

pub(super) fn load_error(code: c_ulong) -> ExtractError {
    let message = match code {
        ffi::FPDF_ERR_FILE => "file not found or unreadable",
        ffi::FPDF_ERR_FORMAT => "invalid or corrupted PDF format",
        ffi::FPDF_ERR_PASSWORD => "password required or incorrect",
        ffi::FPDF_ERR_SECURITY => "unsupported PDF security scheme",
        ffi::FPDF_ERR_PAGE => "page not found or content error",
        _ => "unknown PDFium load error",
    };
    ExtractError::LoadFailed {
        code: c_ulong_to_u64(code),
        message,
    }
}
