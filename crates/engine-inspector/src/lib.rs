use anyhow::Result;
use mdspdf_core::{BaselineReport, ExtractedPage, PageNumber, TextExtractor, versions};
use std::{path::Path, time::Instant};

const ENGINE_LABEL: &str = const_engine_label();

const fn const_engine_label() -> &'static str {
    "pdf-inspector 1.26.1"
}

#[derive(Clone, Copy, Debug, Default)]
pub struct InspectorEngine;

impl TextExtractor for InspectorEngine {
    fn extract(&self, input: &Path, pages: &[PageNumber]) -> Result<Vec<ExtractedPage>> {
        extract(input, pages)
    }

    fn extract_memory(&self, input: &[u8], pages: &[PageNumber]) -> Result<Vec<ExtractedPage>> {
        let indices = pages.iter().map(|p| p.index()).collect::<Vec<_>>();
        let result = pdf_inspector::extract_pages_markdown_mem(input, Some(&indices))?;
        Ok(result
            .pages
            .into_iter()
            .map(|p| ExtractedPage {
                page: p.page + 1,
                needs_ocr: p.needs_ocr || p.markdown.trim().is_empty(),
                markdown: p.markdown,
            })
            .collect())
    }
    fn baseline_memory(&self, input: &[u8]) -> Result<BaselineReport> {
        let started = Instant::now();
        let result = pdf_inspector::process_pdf_mem(input)?;
        Ok(BaselineReport {
            engine: ENGINE_LABEL,
            pages: result.page_count,
            elapsed_ms: started.elapsed().as_millis(),
            pages_needing_ocr: result.pages_needing_ocr,
            has_encoding_issues: result.has_encoding_issues,
            markdown: result.markdown,
        })
    }

    fn baseline(&self, input: &Path) -> Result<BaselineReport> {
        baseline(input)
    }
}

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

pub fn baseline(input: &Path) -> Result<BaselineReport> {
    let started = Instant::now();
    let result = pdf_inspector::process_pdf(input)?;
    debug_assert_eq!(versions::INSPECTOR_VERSION, "1.26.1");
    Ok(BaselineReport {
        engine: ENGINE_LABEL,
        pages: result.page_count,
        elapsed_ms: started.elapsed().as_millis(),
        pages_needing_ocr: result.pages_needing_ocr,
        has_encoding_issues: result.has_encoding_issues,
        markdown: result.markdown,
    })
}
