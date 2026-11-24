use std::ffi::{c_int, c_ulong, c_void};

// 签名对应 engines.lock 固定版本的 public/fpdfview.h 和 public/fpdf_text.h。
// 支持的两个 x64 ABI 下，FPDF_CALLCONV 与 extern "C" 一致。
unsafe extern "C" {
    pub fn FPDF_InitLibrary();
    pub fn FPDF_DestroyLibrary();
    pub fn FPDF_LoadMemDocument64(
        data: *const c_void,
        length: usize,
        password: *const i8,
    ) -> *mut c_void;
    pub fn FPDF_GetLastError() -> c_ulong;
    pub fn FPDF_GetPageCount(document: *mut c_void) -> c_int;
    pub fn FPDF_CloseDocument(document: *mut c_void);
    pub fn FPDF_LoadPage(document: *mut c_void, index: c_int) -> *mut c_void;
    pub fn FPDF_ClosePage(page: *mut c_void);
    pub fn FPDFText_LoadPage(page: *mut c_void) -> *mut c_void;
    pub fn FPDFText_CountChars(text: *mut c_void) -> c_int;
    pub fn FPDFText_GetText(
        text: *mut c_void,
        start: c_int,
        count: c_int,
        result: *mut u16,
    ) -> c_int;
    pub fn FPDFText_GetFillColor(
        text: *mut c_void,
        index: c_int,
        red: *mut u32,
        green: *mut u32,
        blue: *mut u32,
        alpha: *mut u32,
    ) -> c_int;
    pub fn FPDFText_ClosePage(text: *mut c_void);
    pub fn FPDFBitmap_Create(width: c_int, height: c_int, alpha: c_int) -> *mut c_void;
    pub fn FPDFBitmap_Destroy(bitmap: *mut c_void);
    pub fn FPDFBitmap_GetBuffer(bitmap: *mut c_void) -> *mut c_void;
    pub fn FPDFBitmap_GetStride(bitmap: *mut c_void) -> c_int;
    pub fn FPDFBitmap_FillRect(
        bitmap: *mut c_void,
        left: c_int,
        top: c_int,
        width: c_int,
        height: c_int,
        color: c_ulong,
    ) -> c_int;
    pub fn FPDF_RenderPageBitmap(
        bitmap: *mut c_void,
        page: *mut c_void,
        x: c_int,
        y: c_int,
        width: c_int,
        height: c_int,
        rotate: c_int,
        flags: c_int,
    );
}
