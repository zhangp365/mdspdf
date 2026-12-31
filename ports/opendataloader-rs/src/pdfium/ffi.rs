use std::ffi::{c_char, c_int, c_uchar, c_uint, c_ulong, c_void};

pub const FPDF_ERR_FORMAT: c_ulong = 3;
pub const FPDF_ERR_PASSWORD: c_ulong = 4;
pub const FPDF_ERR_SECURITY: c_ulong = 5;
pub const FPDF_ERR_PAGE: c_ulong = 6;
pub const FPDF_ERR_FILE: c_ulong = 2;

pub const FPDF_PAGEOBJ_TEXT: c_int = 1;
pub const FPDF_PAGEOBJ_PATH: c_int = 2;
pub const FPDF_PAGEOBJ_IMAGE: c_int = 3;
pub const FPDF_PAGEOBJ_SHADING: c_int = 4;
pub const FPDF_PAGEOBJ_FORM: c_int = 5;

pub const FPDF_SEGMENT_LINETO: c_int = 0;
pub const FPDF_SEGMENT_BEZIERTO: c_int = 1;
pub const FPDF_SEGMENT_MOVETO: c_int = 2;

pub const FPDF_FILLMODE_NONE: c_int = 0;
pub const FPDF_FILLMODE_ALTERNATE: c_int = 1;
pub const FPDF_FILLMODE_WINDING: c_int = 2;

pub const PDFACTION_GOTO: c_ulong = 1;
pub const PDFACTION_URI: c_ulong = 3;

pub const FPDF_ANNOT: c_int = 0x01;

pub const FPDF_ANNOT_TEXT: c_int = 1;
pub const FPDF_ANNOT_LINK: c_int = 2;
pub const FPDF_ANNOT_FREETEXT: c_int = 3;
pub const FPDF_ANNOT_LINE: c_int = 4;
pub const FPDF_ANNOT_SQUARE: c_int = 5;
pub const FPDF_ANNOT_CIRCLE: c_int = 6;
pub const FPDF_ANNOT_POLYGON: c_int = 7;
pub const FPDF_ANNOT_POLYLINE: c_int = 8;
pub const FPDF_ANNOT_STAMP: c_int = 13;
pub const FPDF_ANNOT_POPUP: c_int = 16;
pub const FPDF_ANNOT_WIDGET: c_int = 20;

pub const FPDF_ANNOT_FLAG_INVISIBLE: c_int = 1 << 0;
pub const FPDF_ANNOT_FLAG_HIDDEN: c_int = 1 << 1;
pub const FPDF_ANNOT_FLAG_NOVIEW: c_int = 1 << 5;

pub const FPDF_FORMFIELD_CHECKBOX: c_int = 2;
pub const FPDF_FORMFIELD_RADIOBUTTON: c_int = 3;
pub const FPDF_FORMFIELD_COMBOBOX: c_int = 4;
pub const FPDF_FORMFIELD_LISTBOX: c_int = 5;
pub const FPDF_FORMFIELD_TEXTFIELD: c_int = 6;

pub const FLAT_NORMALDISPLAY: c_int = 0;
pub const FLATTEN_SUCCESS: c_int = 1;

pub const FPDF_BITMAP_GRAY: c_int = 1;
pub const FPDF_BITMAP_BGR: c_int = 2;
pub const FPDF_BITMAP_BGRX: c_int = 3;
pub const FPDF_BITMAP_BGRA: c_int = 4;

pub const FPDF_COLORSPACE_DEVICEGRAY: c_int = 1;
pub const FPDF_COLORSPACE_DEVICERGB: c_int = 2;
pub const FPDF_COLORSPACE_DEVICECMYK: c_int = 3;

#[repr(C)]
pub struct FpdfFormFillInfo {
    pub version: c_int,
    _pad: c_int,
    _callbacks: [*const c_void; 48],
}

impl Default for FpdfFormFillInfo {
    fn default() -> Self {
        Self {
            version: 1,
            _pad: 0,
            _callbacks: [std::ptr::null(); 48],
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct FpdfImageObjMetadata {
    pub width: c_uint,
    pub height: c_uint,
    pub horizontal_dpi: f32,
    pub vertical_dpi: f32,
    pub bits_per_pixel: c_uint,
    pub colorspace: c_int,
    pub marked_content_id: c_int,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct FsRectF {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct FsMatrix {
    pub a: f32,
    pub b: f32,
    pub c: f32,
    pub d: f32,
    pub e: f32,
    pub f: f32,
}

pub type GetBlockFn = unsafe extern "C" fn(
    param: *mut c_void,
    position: c_ulong,
    buf: *mut c_uchar,
    size: c_ulong,
) -> c_int;

#[repr(C)]
pub struct FpdfFileAccess {
    pub file_len: c_ulong,
    pub get_block: GetBlockFn,
    pub param: *mut c_void,
}

unsafe extern "C" {
    pub fn FPDF_InitLibrary();
    pub fn FPDF_LoadMemDocument64(
        data: *const c_void,
        length: usize,
        password: *const c_char,
    ) -> *mut c_void;
    pub fn FPDF_LoadCustomDocument(
        file_access: *mut FpdfFileAccess,
        password: *const c_char,
    ) -> *mut c_void;
    pub fn FPDF_GetLastError() -> c_ulong;
    pub fn FPDF_GetPageCount(document: *mut c_void) -> c_int;
    pub fn FPDF_CloseDocument(document: *mut c_void);
    pub fn FPDF_LoadPage(document: *mut c_void, index: c_int) -> *mut c_void;
    pub fn FPDF_ClosePage(page: *mut c_void);
    pub fn FPDF_GetPageWidthF(page: *mut c_void) -> f32;
    pub fn FPDF_GetPageHeightF(page: *mut c_void) -> f32;
    pub fn FPDF_GetPageBoundingBox(page: *mut c_void, rect: *mut FsRectF) -> c_int;
    pub fn FPDFPage_GetMediaBox(
        page: *mut c_void,
        left: *mut f32,
        bottom: *mut f32,
        right: *mut f32,
        top: *mut f32,
    ) -> c_int;
    pub fn FPDFPage_GetCropBox(
        page: *mut c_void,
        left: *mut f32,
        bottom: *mut f32,
        right: *mut f32,
        top: *mut f32,
    ) -> c_int;
    pub fn FPDFPage_GetRotation(page: *mut c_void) -> c_int;
    pub fn FPDFPage_Flatten(page: *mut c_void, n_flag: c_int) -> c_int;

    pub fn FPDFDOC_InitFormFillEnvironment(
        document: *mut c_void,
        form_info: *mut FpdfFormFillInfo,
    ) -> *mut c_void;
    pub fn FPDFDOC_ExitFormFillEnvironment(h_handle: *mut c_void);
    pub fn FORM_OnAfterLoadPage(page: *mut c_void, form: *mut c_void);
    pub fn FORM_OnBeforeClosePage(page: *mut c_void, form: *mut c_void);
    pub fn FPDF_FFLDraw(
        form: *mut c_void,
        bitmap: *mut c_void,
        page: *mut c_void,
        start_x: c_int,
        start_y: c_int,
        size_x: c_int,
        size_y: c_int,
        rotate: c_int,
        flags: c_int,
    );

    pub fn FPDFPage_GetAnnotCount(page: *mut c_void) -> c_int;
    pub fn FPDFPage_GetAnnot(page: *mut c_void, index: c_int) -> *mut c_void;
    pub fn FPDFPage_CloseAnnot(annot: *mut c_void);
    pub fn FPDFAnnot_GetSubtype(annot: *mut c_void) -> c_int;
    pub fn FPDFAnnot_GetRect(annot: *mut c_void, rect: *mut FsRectF) -> c_int;
    pub fn FPDFAnnot_GetFlags(annot: *mut c_void) -> c_int;
    pub fn FPDFAnnot_GetStringValue(
        annot: *mut c_void,
        key: *const c_char,
        buffer: *mut u16,
        buflen: c_ulong,
    ) -> c_ulong;
    pub fn FPDFAnnot_GetFormFieldType(h_handle: *mut c_void, annot: *mut c_void) -> c_int;
    pub fn FPDFAnnot_GetFormFieldValue(
        h_handle: *mut c_void,
        annot: *mut c_void,
        buffer: *mut u16,
        buflen: c_ulong,
    ) -> c_ulong;
    pub fn FPDFAnnot_IsChecked(h_handle: *mut c_void, annot: *mut c_void) -> c_int;

    pub fn FPDFText_LoadPage(page: *mut c_void) -> *mut c_void;
    pub fn FPDFText_ClosePage(text: *mut c_void);
    pub fn FPDFText_CountChars(text: *mut c_void) -> c_int;
    pub fn FPDFText_GetUnicode(text: *mut c_void, index: c_int) -> c_uint;
    pub fn FPDFText_GetText(
        text: *mut c_void,
        start: c_int,
        count: c_int,
        result: *mut u16,
    ) -> c_int;
    pub fn FPDFText_GetTextObject(text: *mut c_void, index: c_int) -> *mut c_void;
    pub fn FPDFText_IsGenerated(text: *mut c_void, index: c_int) -> c_int;
    pub fn FPDFText_IsHyphen(text: *mut c_void, index: c_int) -> c_int;
    pub fn FPDFText_HasUnicodeMapError(text: *mut c_void, index: c_int) -> c_int;
    pub fn FPDFText_GetFontSize(text: *mut c_void, index: c_int) -> f64;
    pub fn FPDFText_GetMatrix(text: *mut c_void, index: c_int, matrix: *mut FsMatrix) -> c_int;
    pub fn FPDFText_GetFontInfo(
        text: *mut c_void,
        index: c_int,
        buffer: *mut c_void,
        buflen: c_ulong,
        flags: *mut c_int,
    ) -> c_ulong;
    pub fn FPDFText_GetFontWeight(text: *mut c_void, index: c_int) -> c_int;
    pub fn FPDFText_GetCharAngle(text: *mut c_void, index: c_int) -> f32;
    pub fn FPDFText_GetCharBox(
        text: *mut c_void,
        index: c_int,
        left: *mut f64,
        right: *mut f64,
        bottom: *mut f64,
        top: *mut f64,
    ) -> c_int;
    pub fn FPDFText_GetLooseCharBox(text: *mut c_void, index: c_int, rect: *mut FsRectF) -> c_int;
    pub fn FPDFText_GetCharOrigin(
        text: *mut c_void,
        index: c_int,
        x: *mut f64,
        y: *mut f64,
    ) -> c_int;
    pub fn FPDFText_GetFillColor(
        text: *mut c_void,
        index: c_int,
        red: *mut c_uint,
        green: *mut c_uint,
        blue: *mut c_uint,
        alpha: *mut c_uint,
    ) -> c_int;
    pub fn FPDFText_GetStrokeColor(
        text: *mut c_void,
        index: c_int,
        red: *mut c_uint,
        green: *mut c_uint,
        blue: *mut c_uint,
        alpha: *mut c_uint,
    ) -> c_int;
    pub fn FPDFTextObj_GetTextRenderMode(text_object: *mut c_void) -> c_int;
    pub fn FPDFTextObj_GetFont(text: *mut c_void) -> *mut c_void;
    pub fn FPDFTextObj_GetFontSize(text: *mut c_void, size: *mut f32) -> c_int;
    pub fn FPDFFont_GetBaseFontName(
        font: *mut c_void,
        buffer: *mut c_char,
        length: usize,
    ) -> usize;
    pub fn FPDFFont_GetFlags(font: *mut c_void) -> c_int;
    pub fn FPDFFont_GetWeight(font: *mut c_void) -> c_int;
    pub fn FPDFPageObj_CountMarks(page_object: *mut c_void) -> c_int;
    pub fn FPDFPageObj_GetMark(page_object: *mut c_void, index: c_ulong) -> *mut c_void;
    pub fn FPDFPageObjMark_GetParamBlobValue(
        mark: *mut c_void,
        key: *const c_char,
        buffer: *mut u8,
        buflen: c_ulong,
        out_buflen: *mut c_ulong,
    ) -> c_int;
    pub fn FPDFTextObj_GetRenderedBitmap(
        document: *mut c_void,
        page: *mut c_void,
        text_object: *mut c_void,
        scale: f32,
    ) -> *mut c_void;

    pub fn FPDFPage_CountObjects(page: *mut c_void) -> c_int;
    pub fn FPDFPage_GetObject(page: *mut c_void, index: c_int) -> *mut c_void;
    pub fn FPDFPageObj_GetType(page_object: *mut c_void) -> c_int;
    pub fn FPDFPageObj_GetIsActive(page_object: *mut c_void, active: *mut c_int) -> c_int;
    pub fn FPDFPageObj_SetIsActive(page_object: *mut c_void, active: c_int) -> c_int;
    pub fn FPDFPageObj_GetBounds(
        page_object: *mut c_void,
        left: *mut f32,
        bottom: *mut f32,
        right: *mut f32,
        top: *mut f32,
    ) -> c_int;
    pub fn FPDFPageObj_GetMatrix(page_object: *mut c_void, matrix: *mut FsMatrix) -> c_int;
    pub fn FPDFPageObj_GetClipPath(page_object: *mut c_void) -> *mut c_void;
    pub fn FPDFClipPath_CountPaths(clip_path: *mut c_void) -> c_int;
    pub fn FPDFClipPath_CountPathSegments(clip_path: *mut c_void, path_index: c_int) -> c_int;
    pub fn FPDFClipPath_GetPathSegment(
        clip_path: *mut c_void,
        path_index: c_int,
        segment_index: c_int,
    ) -> *const c_void;
    pub fn FPDFPageObj_HasTransparency(page_object: *mut c_void) -> c_int;
    pub fn FPDFPageObj_GetFillColor(
        page_object: *mut c_void,
        red: *mut c_uint,
        green: *mut c_uint,
        blue: *mut c_uint,
        alpha: *mut c_uint,
    ) -> c_int;
    pub fn FPDFPageObj_GetStrokeColor(
        page_object: *mut c_void,
        red: *mut c_uint,
        green: *mut c_uint,
        blue: *mut c_uint,
        alpha: *mut c_uint,
    ) -> c_int;
    pub fn FPDFPageObj_GetStrokeWidth(page_object: *mut c_void, width: *mut f32) -> c_int;
    pub fn FPDFPageObj_GetDashCount(page_object: *mut c_void) -> c_int;
    pub fn FPDFPath_CountSegments(path: *mut c_void) -> c_int;
    pub fn FPDFPath_GetPathSegment(path: *mut c_void, index: c_int) -> *const c_void;
    pub fn FPDFPathSegment_GetPoint(segment: *const c_void, x: *mut f32, y: *mut f32) -> c_int;
    pub fn FPDFPathSegment_GetType(segment: *const c_void) -> c_int;
    pub fn FPDFPathSegment_GetClose(segment: *const c_void) -> c_int;
    pub fn FPDFPath_GetDrawMode(
        path: *mut c_void,
        fillmode: *mut c_int,
        stroke: *mut c_int,
    ) -> c_int;
    pub fn FPDFImageObj_GetImagePixelSize(
        image_object: *mut c_void,
        width: *mut c_uint,
        height: *mut c_uint,
    ) -> c_int;
    pub fn FPDFImageObj_GetImageMetadata(
        image_object: *mut c_void,
        page: *mut c_void,
        metadata: *mut FpdfImageObjMetadata,
    ) -> c_int;
    pub fn FPDFImageObj_GetBitmap(image_object: *mut c_void) -> *mut c_void;
    pub fn FPDFImageObj_GetRenderedBitmap(
        document: *mut c_void,
        page: *mut c_void,
        image_object: *mut c_void,
    ) -> *mut c_void;
    pub fn FPDFImageObj_GetImageDataRaw(
        image_object: *mut c_void,
        buffer: *mut c_void,
        buflen: c_ulong,
    ) -> c_ulong;
    pub fn FPDFImageObj_GetImageFilterCount(image_object: *mut c_void) -> c_int;
    pub fn FPDFImageObj_GetImageFilter(
        image_object: *mut c_void,
        index: c_int,
        buffer: *mut c_void,
        buflen: c_ulong,
    ) -> c_ulong;
    pub fn FPDFFormObj_CountObjects(form_object: *mut c_void) -> c_int;
    pub fn FPDFFormObj_GetObject(form_object: *mut c_void, index: c_ulong) -> *mut c_void;

    pub fn FPDFLink_Enumerate(
        page: *mut c_void,
        start_pos: *mut c_int,
        link_annot: *mut *mut c_void,
    ) -> c_int;
    pub fn FPDFLink_GetAnnotRect(link_annot: *mut c_void, rect: *mut FsRectF) -> c_int;
    pub fn FPDFLink_GetAction(link_annot: *mut c_void) -> *mut c_void;
    pub fn FPDFAction_GetType(action: *mut c_void) -> c_ulong;
    pub fn FPDFAction_GetDest(document: *mut c_void, action: *mut c_void) -> *mut c_void;
    pub fn FPDFAction_GetURIPath(
        document: *mut c_void,
        action: *mut c_void,
        buffer: *mut c_void,
        buflen: c_ulong,
    ) -> c_ulong;
    pub fn FPDFBookmark_GetFirstChild(document: *mut c_void, bookmark: *mut c_void) -> *mut c_void;
    pub fn FPDFBookmark_GetNextSibling(document: *mut c_void, bookmark: *mut c_void)
    -> *mut c_void;
    pub fn FPDFBookmark_GetTitle(
        bookmark: *mut c_void,
        buffer: *mut c_void,
        buflen: c_ulong,
    ) -> c_ulong;
    pub fn FPDFBookmark_GetDest(document: *mut c_void, bookmark: *mut c_void) -> *mut c_void;
    pub fn FPDFBookmark_GetAction(bookmark: *mut c_void) -> *mut c_void;
    pub fn FPDFDest_GetDestPageIndex(document: *mut c_void, dest: *mut c_void) -> c_int;

    pub fn FPDFBitmap_Create(width: c_int, height: c_int, alpha: c_int) -> *mut c_void;
    pub fn FPDFBitmap_Destroy(bitmap: *mut c_void);
    pub fn FPDFBitmap_GetBuffer(bitmap: *mut c_void) -> *mut c_void;
    pub fn FPDFBitmap_GetStride(bitmap: *mut c_void) -> c_int;
    pub fn FPDFBitmap_GetFormat(bitmap: *mut c_void) -> c_int;
    pub fn FPDFBitmap_GetWidth(bitmap: *mut c_void) -> c_int;
    pub fn FPDFBitmap_GetHeight(bitmap: *mut c_void) -> c_int;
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
    pub fn FPDF_RenderPageBitmapWithMatrix(
        bitmap: *mut c_void,
        page: *mut c_void,
        matrix: *const FsMatrix,
        clipping: *const FsRectF,
        flags: c_int,
    );
}
