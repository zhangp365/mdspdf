use super::geometry::{ImageFingerprint, PageIndex, RenderDpi};
use super::primitive::RawDocument;
use std::{error::Error, fmt, io, path::Path};

#[derive(Debug)]
pub enum ExtractError {
    Io(io::Error),
    InvalidPageSelection { page: PageIndex, page_count: u32 },
    LoadFailed { code: u64, message: &'static str },
    RenderSize { page: PageIndex },
    Operation(&'static str),
    Asset(String),
}

impl fmt::Display for ExtractError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "IO error: {error}"),
            Self::InvalidPageSelection { page, page_count } => write!(
                f,
                "page {} out of range (total pages: {page_count})",
                page.one_based()
            ),
            Self::LoadFailed { code, message } => {
                write!(f, "failed to load PDF ({code}): {message}")
            }
            Self::RenderSize { page } => write!(
                f,
                "render size for page {} exceeds 8192 pixels per side or 40 megapixels; lower --dpi",
                page.one_based()
            ),
            Self::Operation(operation) => write!(f, "PDF primitive extraction failed: {operation}"),
            Self::Asset(message) => write!(f, "image asset export failed: {message}"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ExportedPixelFormat {
    Jpeg,
    Rgb8,
    Rgba8,
}

pub struct ExportImagePayload<'a> {
    pub page: PageIndex,
    pub width: u32,
    pub height: u32,
    pub format: ExportedPixelFormat,
    pub data: &'a [u8],
    pub fingerprint: ImageFingerprint,
    pub is_vector_figure: bool,
    pub is_ocr_page: bool,
}

/// Pixels detached from PDFium; safe to move to an encoder thread.
pub struct OwnedExportImagePayload {
    pub page: PageIndex,
    pub width: u32,
    pub height: u32,
    pub format: ExportedPixelFormat,
    pub data: Vec<u8>,
    pub fingerprint: ImageFingerprint,
    pub is_vector_figure: bool,
    pub is_ocr_page: bool,
}

impl OwnedExportImagePayload {
    pub fn as_borrowed(&self) -> ExportImagePayload<'_> {
        ExportImagePayload {
            page: self.page,
            width: self.width,
            height: self.height,
            format: self.format,
            data: &self.data,
            fingerprint: self.fingerprint,
            is_vector_figure: self.is_vector_figure,
            is_ocr_page: self.is_ocr_page,
        }
    }
}

impl ExportImagePayload<'_> {
    pub fn into_owned(self) -> OwnedExportImagePayload {
        OwnedExportImagePayload {
            page: self.page,
            width: self.width,
            height: self.height,
            format: self.format,
            data: self.data.to_vec(),
            fingerprint: self.fingerprint,
            is_vector_figure: self.is_vector_figure,
            is_ocr_page: self.is_ocr_page,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssetWriteResult {
    pub file_name: String,
    pub width: u32,
    pub height: u32,
}

pub trait ImageAssetSink {
    fn write_image(
        &mut self,
        payload: ExportImagePayload<'_>,
    ) -> Result<AssetWriteResult, ExtractError>;

    fn write_owned_image(
        &mut self,
        payload: OwnedExportImagePayload,
    ) -> Result<AssetWriteResult, ExtractError> {
        self.write_image(payload.as_borrowed())
    }

    fn record_skipped(&mut self, _page: PageIndex, _reason: &str) {}
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AssetExportConfig {
    pub figure_dpi: RenderDpi,
    pub max_image_pixels: u64,
    pub max_figure_pixels: u64,
    pub min_image_pixels: u32,
    pub min_image_pt: f32,
    pub export_header_footer_images: bool,
}

impl Default for AssetExportConfig {
    fn default() -> Self {
        Self {
            figure_dpi: RenderDpi::DEFAULT,
            max_image_pixels: 200_000_000,
            max_figure_pixels: 4_000_000,
            min_image_pixels: 16,
            min_image_pt: 12.0,
            export_header_footer_images: false,
        }
    }
}

impl Error for ExtractError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            _ => None,
        }
    }
}

impl From<io::Error> for ExtractError {
    fn from(value: io::Error) -> Self {
        Self::Io(value)
    }
}

pub trait PdfPrimitiveSource {
    fn page_count_path(&self, path: &Path) -> Result<u32, ExtractError>;

    fn page_count_bytes(&self, bytes: &[u8]) -> Result<u32, ExtractError>;

    fn extract_path(
        &self,
        path: &Path,
        pages: Option<&[PageIndex]>,
    ) -> Result<RawDocument, ExtractError>;

    fn extract_bytes(
        &self,
        bytes: &[u8],
        pages: Option<&[PageIndex]>,
    ) -> Result<RawDocument, ExtractError>;
}
