use anyhow::Result;
use mdspdf_core::PageNumber;
use serde::Serialize;
use std::{path::Path, time::Instant};

#[derive(Serialize)]
pub struct ExtractedPage {
    pub page: u32,
    pub markdown: String,
    pub needs_ocr: bool,
}

/// 隔离 inspector 的零基页码，外部结果一律使用源 PDF 的一基页码。
pub fn extract(input: &Path, pages: &[PageNumber]) -> Result<Vec<ExtractedPage>> {
    let indices = pages.iter().map(|p| p.index()).collect::<Vec<_>>();
    let result = pdf_inspector::extract_pages_markdown(input, Some(&indices))?;
    Ok(result
        .pages
        .into_iter()
        .map(|page| ExtractedPage {
            page: page.page + 1,
            needs_ocr: page.needs_ocr || page.markdown.trim().is_empty(),
            markdown: page.markdown,
        })
        .collect())
}

#[derive(Serialize)]
pub struct Baseline {
    pub engine: &'static str,
    pub pages: u32,
    pub elapsed_ms: u128,
    pub pages_needing_ocr: Vec<u32>,
    pub has_encoding_issues: bool,
    pub markdown: Option<String>,
}

/// M0 收集原始提取结果，文字、表格和阅读顺序评分由人工对照原件填写。
pub fn baseline(input: &Path) -> Result<Baseline> {
    let started = Instant::now();
    let result = pdf_inspector::process_pdf(input)?;
    Ok(Baseline {
        engine: "pdf-inspector 1.26.1",
        pages: result.page_count,
        elapsed_ms: started.elapsed().as_millis(),
        pages_needing_ocr: result.pages_needing_ocr,
        has_encoding_issues: result.has_encoding_issues,
        markdown: result.markdown,
    })
}
