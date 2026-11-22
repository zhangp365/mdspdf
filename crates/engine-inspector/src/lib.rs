use anyhow::Result;
use serde::Serialize;
use std::{path::Path, time::Instant};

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
