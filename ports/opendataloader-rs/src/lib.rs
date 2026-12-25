pub mod layout;
pub mod markdown;
pub mod model;
pub mod scan;

#[cfg(feature = "pdfium")]
pub mod pdfium;

pub use markdown::{
    DocumentOutput, MarkdownConfig, PageOutput, TableRenderMode, render_document, render_nodes,
    render_page, render_table,
};

#[cfg(feature = "pdfium")]
use model::{AssetExportConfig, DocumentProbe, ImageAssetSink};
use model::{ExtractError, LayoutConfig, PageIndex, PdfPrimitiveSource, RawDocument};
use std::path::Path;

pub fn analyze_and_render(
    raw: &RawDocument,
    layout_config: &LayoutConfig,
    md_config: &MarkdownConfig,
) -> DocumentOutput {
    let layout_doc = layout::analyze_document(raw, layout_config);
    render_document(&layout_doc, md_config)
}

pub fn extract_file_with_source(
    source: &dyn PdfPrimitiveSource,
    path: &Path,
    pages: Option<&[PageIndex]>,
    layout_config: &LayoutConfig,
    md_config: &MarkdownConfig,
) -> Result<DocumentOutput, ExtractError> {
    let mut raw = source.extract_path(path, pages)?;
    scan::reconcile_document_readability(&mut raw);
    Ok(analyze_and_render(&raw, layout_config, md_config))
}

pub fn extract_bytes_with_source(
    source: &dyn PdfPrimitiveSource,
    bytes: &[u8],
    pages: Option<&[PageIndex]>,
    layout_config: &LayoutConfig,
    md_config: &MarkdownConfig,
) -> Result<DocumentOutput, ExtractError> {
    let mut raw = source.extract_bytes(bytes, pages)?;
    scan::reconcile_document_readability(&mut raw);
    Ok(analyze_and_render(&raw, layout_config, md_config))
}

#[cfg(feature = "pdfium")]
pub fn extract_file(
    path: &Path,
    pages: Option<&[PageIndex]>,
) -> Result<DocumentOutput, ExtractError> {
    extract_file_with_config(
        path,
        pages,
        &LayoutConfig::default(),
        &MarkdownConfig::default(),
    )
}

#[cfg(feature = "pdfium")]
pub fn extract_bytes(
    bytes: &[u8],
    pages: Option<&[PageIndex]>,
) -> Result<DocumentOutput, ExtractError> {
    extract_bytes_with_config(
        bytes,
        pages,
        &LayoutConfig::default(),
        &MarkdownConfig::default(),
    )
}

#[cfg(feature = "pdfium")]
pub fn extract_file_with_config(
    path: &Path,
    pages: Option<&[PageIndex]>,
    layout_config: &LayoutConfig,
    md_config: &MarkdownConfig,
) -> Result<DocumentOutput, ExtractError> {
    pdfium::extract_file_with_config(path, pages, layout_config, md_config)
}

#[cfg(feature = "pdfium")]
pub fn extract_bytes_with_config(
    bytes: &[u8],
    pages: Option<&[PageIndex]>,
    layout_config: &LayoutConfig,
    md_config: &MarkdownConfig,
) -> Result<DocumentOutput, ExtractError> {
    pdfium::extract_bytes_with_config(bytes, pages, layout_config, md_config)
}

#[cfg(feature = "pdfium")]
pub fn extract_file_with_assets(
    path: &Path,
    pages: Option<&[PageIndex]>,
    layout_config: &LayoutConfig,
    md_config: &MarkdownConfig,
    asset_config: &AssetExportConfig,
    sink: &mut dyn ImageAssetSink,
) -> Result<DocumentOutput, ExtractError> {
    pdfium::extract_file_with_assets(path, pages, layout_config, md_config, asset_config, sink)
}

#[cfg(feature = "pdfium")]
pub fn extract_bytes_with_assets(
    bytes: &[u8],
    pages: Option<&[PageIndex]>,
    layout_config: &LayoutConfig,
    md_config: &MarkdownConfig,
    asset_config: &AssetExportConfig,
    sink: &mut dyn ImageAssetSink,
) -> Result<DocumentOutput, ExtractError> {
    pdfium::extract_bytes_with_assets(bytes, pages, layout_config, md_config, asset_config, sink)
}

#[cfg(feature = "pdfium")]
pub fn probe_file(
    path: &Path,
    pages: Option<&[PageIndex]>,
    deep: bool,
) -> Result<DocumentProbe, ExtractError> {
    pdfium::probe_document_file(path, pages, deep)
}

#[cfg(feature = "pdfium")]
pub fn probe_bytes(
    bytes: &[u8],
    pages: Option<&[PageIndex]>,
    deep: bool,
) -> Result<DocumentProbe, ExtractError> {
    pdfium::probe_document_bytes(bytes, pages, deep)
}
