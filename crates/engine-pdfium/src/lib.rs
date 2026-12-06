use anyhow::Result;
use mdspdf_core::{BaselineReport, ExtractedPage, PageNumber, TextExtractor, versions};
use opendataloader_rs::{DocumentOutput, model::PageIndex};
use std::{path::Path, time::Instant};

const ENGINE_LABEL: &str = "pdfium 149.0.7809.0 + opendataloader-rs 0.1.0";

#[derive(Clone, Copy, Debug, Default)]
pub struct PdfiumEngine;

impl TextExtractor for PdfiumEngine {
    fn extract(&self, input: &Path, pages: &[PageNumber]) -> Result<Vec<ExtractedPage>> {
        let indices = to_page_indices(pages);
        let output = opendataloader_rs::extract_file(input, Some(&indices))?;
        Ok(to_extracted_pages(output))
    }

    fn extract_memory(&self, input: &[u8], pages: &[PageNumber]) -> Result<Vec<ExtractedPage>> {
        let indices = to_page_indices(pages);
        let output = opendataloader_rs::extract_bytes(input, Some(&indices))?;
        Ok(to_extracted_pages(output))
    }

    fn baseline(&self, input: &Path) -> Result<BaselineReport> {
        let started = Instant::now();
        let output = opendataloader_rs::extract_file(input, None)?;
        Ok(to_baseline_report(output, started.elapsed().as_millis()))
    }

    fn baseline_memory(&self, input: &[u8]) -> Result<BaselineReport> {
        let started = Instant::now();
        let output = opendataloader_rs::extract_bytes(input, None)?;
        Ok(to_baseline_report(output, started.elapsed().as_millis()))
    }
}

fn to_page_indices(pages: &[PageNumber]) -> Vec<PageIndex> {
    pages
        .iter()
        .map(|page| PageIndex::from_zero_based(page.index()))
        .collect()
}

fn to_extracted_pages(output: DocumentOutput) -> Vec<ExtractedPage> {
    output
        .pages
        .into_iter()
        .map(|page| ExtractedPage {
            page: page.page.one_based(),
            markdown: page.markdown,
            needs_ocr: page.needs_ocr,
            has_encoding_issues: page.has_encoding_issues,
            has_ocr_text_layer: page.has_ocr_text_layer,
            has_vector_outlined_text: page.has_vector_outlined_text,
            has_filtered_empty_output: page.has_filtered_empty_output,
        })
        .collect()
}

fn to_baseline_report(output: DocumentOutput, elapsed_ms: u128) -> BaselineReport {
    debug_assert_eq!(versions::PDFIUM_VERSION, "149.0.7809.0");
    debug_assert_eq!(versions::OPENDATALOADER_RS_VERSION, "0.1.0");
    let pages_needing_ocr = output.pages_needing_ocr_one_based();
    let markdown = output.combined_markdown();
    BaselineReport {
        engine: ENGINE_LABEL,
        pages: output.page_count,
        elapsed_ms,
        pages_needing_ocr,
        has_encoding_issues: output.has_encoding_issues,
        markdown: Some(markdown),
    }
}
