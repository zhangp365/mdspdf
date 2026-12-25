use crate::{
    Budget, DecryptedPdf, DocumentProbeReport, HiddenTextSummary, ImageItem, MarkdownIndexEntries,
    PageNumber, Password, PdfInspection, PdfSource, Rotation, SearchFileOutcome, SearchQuery,
};
use anyhow::Result;
use serde::Serialize;
use std::{ffi::OsString, path::Path};

#[derive(Clone, Debug, Serialize)]
pub struct ExtractedPage {
    pub page: u32,
    pub markdown: String,
    pub needs_ocr: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub has_encoding_issues: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub has_ocr_text_layer: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub has_vector_outlined_text: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub has_filtered_empty_output: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_visual_only: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub has_inline_image: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub has_dense_math: bool,
    #[serde(default, skip_serializing_if = "is_empty_hidden_audit")]
    pub hidden_text: HiddenTextSummary,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub index: Option<MarkdownIndexEntries>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<ImageItem>,
}

fn is_empty_hidden_audit(audit: &HiddenTextSummary) -> bool {
    audit.total_chars() == 0
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct ExportedImageSummary {
    pub embedded: usize,
    pub occurrences: usize,
    pub vector_figures: usize,
    pub skipped: Vec<serde_json::Value>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ExtractedDocument {
    pub pages: Vec<ExtractedPage>,
    pub images: ExportedImageSummary,
}

#[derive(Clone, Copy, Debug)]
pub struct TextExtractOptions {
    pub collect_index: bool,
    pub filter_watermarks: bool,
}

impl Default for TextExtractOptions {
    fn default() -> Self {
        Self {
            collect_index: false,
            filter_watermarks: true,
        }
    }
}

pub struct ImageExportOptions<'a> {
    pub output_dir: &'a Path,
    pub link_prefix: &'a str,
    pub max_bytes: u64,
    pub max_files: usize,
    pub collect_index: bool,
    pub collect_images: bool,
    pub label_images: bool,
    pub filter_watermarks: bool,
}

impl<'a> ImageExportOptions<'a> {
    pub fn new(
        output_dir: &'a Path,
        link_prefix: &'a str,
        max_bytes: u64,
        max_files: usize,
    ) -> Self {
        Self {
            output_dir,
            link_prefix,
            max_bytes,
            max_files,
            collect_index: false,
            collect_images: false,
            label_images: false,
            filter_watermarks: true,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct BaselineReport {
    pub engine: &'static str,
    pub pages: u32,
    pub elapsed_ms: u128,
    pub pages_needing_ocr: Vec<u32>,
    pub has_encoding_issues: bool,
    pub markdown: Option<String>,
}

pub struct ConvertRequest<'a> {
    pub input: &'a Path,
    pub output: &'a Path,
    pub from: &'a str,
    pub to: &'a str,
    pub resource_path: Option<&'a OsString>,
    pub reference_doc: Option<&'a Path>,
    pub title: Option<&'a str>,
}

pub trait PdfEngine {
    fn inspect(&self, source: PdfSource<'_>, strict_signatures: bool) -> Result<PdfInspection>;
    fn merge(&self, inputs: &[PdfSource<'_>], output: &Path) -> Result<()>;
    fn extract_pages(
        &self,
        input: PdfSource<'_>,
        output: &Path,
        pages: &[PageNumber],
    ) -> Result<()>;
    fn rotate(
        &self,
        input: PdfSource<'_>,
        output: &Path,
        rotation: Rotation,
        pages: &[PageNumber],
    ) -> Result<()>;
    fn optimize(&self, input: PdfSource<'_>, output: &Path) -> Result<()>;
    fn encrypt(
        &self,
        input: PdfSource<'_>,
        output: &Path,
        user: Option<&Password>,
        owner: &Password,
    ) -> Result<()>;
    fn decrypt(&self, input: PdfSource<'_>, output: &Path) -> Result<()>;
    fn extract_images(
        &self,
        input: PdfSource<'_>,
        pages: &[PageNumber],
        staging_dir: &Path,
        max_pixels: u64,
    ) -> Result<serde_json::Value>;
    fn decrypt_to_memory(&self, input: PdfSource<'_>) -> Result<DecryptedPdf>;
    fn strip_watermarks_to_memory(&self, _input: PdfSource<'_>) -> Result<Option<DecryptedPdf>> {
        Ok(None)
    }
    fn check(&self, config: &serde_json::Value) -> Result<i32>;
    fn page_count(&self, path: &Path) -> Result<u32>;
}

pub trait TextExtractor {
    fn extract(&self, input: &Path, pages: &[PageNumber]) -> Result<Vec<ExtractedPage>> {
        self.extract_configured(input, pages, false)
    }
    fn extract_memory(&self, input: &[u8], pages: &[PageNumber]) -> Result<Vec<ExtractedPage>> {
        self.extract_memory_configured(input, pages, false)
    }
    fn extract_configured(
        &self,
        input: &Path,
        pages: &[PageNumber],
        collect_index: bool,
    ) -> Result<Vec<ExtractedPage>> {
        self.extract_with_options(
            input,
            pages,
            TextExtractOptions {
                collect_index,
                ..TextExtractOptions::default()
            },
        )
    }
    fn extract_memory_configured(
        &self,
        input: &[u8],
        pages: &[PageNumber],
        collect_index: bool,
    ) -> Result<Vec<ExtractedPage>> {
        self.extract_memory_with_options(
            input,
            pages,
            TextExtractOptions {
                collect_index,
                ..TextExtractOptions::default()
            },
        )
    }
    fn extract_with_options(
        &self,
        input: &Path,
        pages: &[PageNumber],
        options: TextExtractOptions,
    ) -> Result<Vec<ExtractedPage>>;
    fn extract_memory_with_options(
        &self,
        input: &[u8],
        pages: &[PageNumber],
        options: TextExtractOptions,
    ) -> Result<Vec<ExtractedPage>>;
    fn extract_with_images(
        &self,
        input: &Path,
        pages: &[PageNumber],
        options: &ImageExportOptions<'_>,
    ) -> Result<ExtractedDocument>;
    fn extract_memory_with_images(
        &self,
        input: &[u8],
        pages: &[PageNumber],
        options: &ImageExportOptions<'_>,
    ) -> Result<ExtractedDocument>;
    fn baseline_memory(&self, input: &[u8]) -> Result<BaselineReport>;
    fn baseline(&self, input: &Path) -> Result<BaselineReport>;
    fn probe(
        &self,
        input: &Path,
        pages: Option<&[PageNumber]>,
        deep: bool,
    ) -> Result<DocumentProbeReport>;
    fn probe_memory(
        &self,
        input: &[u8],
        pages: Option<&[PageNumber]>,
        deep: bool,
    ) -> Result<DocumentProbeReport>;
    fn search(
        &self,
        input: &Path,
        display_file: &str,
        pages: Option<&[PageNumber]>,
        query: &SearchQuery,
    ) -> Result<SearchFileOutcome>;
    fn search_memory(
        &self,
        input: &[u8],
        display_file: &str,
        pages: Option<&[PageNumber]>,
        query: &SearchQuery,
    ) -> Result<SearchFileOutcome>;
}

pub trait DocumentConverter {
    fn version(&self) -> &str;
    fn executable(&self) -> &Path;
    fn convert(&self, request: &ConvertRequest<'_>, deadline: Budget) -> Result<()>;
    fn advanced(&self, args: &[OsString], deadline: Budget) -> Result<i32>;
}
