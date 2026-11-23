use crate::{Deadline, PageNumber, PdfInspection, PdfSource, Rotation};
use anyhow::Result;
use serde::Serialize;
use std::{ffi::OsString, path::Path};

#[derive(Clone, Debug, Serialize)]
pub struct ExtractedPage {
    pub page: u32,
    pub markdown: String,
    pub needs_ocr: bool,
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
    fn rotate(&self, input: PdfSource<'_>, output: &Path, rotation: Rotation) -> Result<()>;
    fn check(&self, config: &serde_json::Value) -> Result<i32>;
    fn page_count(&self, path: &Path) -> Result<u32>;
}

pub trait TextExtractor {
    fn extract(&self, input: &Path, pages: &[PageNumber]) -> Result<Vec<ExtractedPage>>;
    fn baseline(&self, input: &Path) -> Result<BaselineReport>;
}

pub trait DocumentConverter {
    fn version(&self) -> &str;
    fn executable(&self) -> &Path;
    fn convert(&self, request: &ConvertRequest<'_>, deadline: Deadline) -> Result<()>;
    fn advanced(&self, args: &[OsString], deadline: Deadline) -> Result<i32>;
}
