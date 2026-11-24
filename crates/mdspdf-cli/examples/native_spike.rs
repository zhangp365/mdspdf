//! 同一源码分别构建 qpdf 基线和 qpdf + PDFium，用于比较依赖与 release 体积。
use anyhow::{Result, ensure};
use engine_qpdf::QpdfEngine;
use mdspdf_core::{PageNumber, PdfEngine, PdfSource};
use std::path::Path;

fn main() -> Result<()> {
    let path = std::env::args_os()
        .nth(1)
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/probe.pdf"));
    let source = PdfSource::from(path.as_path());
    let pages = QpdfEngine.page_count(&path)?;
    let memory = QpdfEngine.decrypt_to_memory(source)?;
    ensure!(pages > 0 && !memory.as_ref().is_empty());
    let mut report = serde_json::json!({"qpdf_pages": pages, "pdfium": false});
    #[cfg(feature = "pdfium-spike")]
    {
        let probe = opendataloader_rs::pdfium::probe(memory.as_ref())?;
        ensure!(probe.pages.0 == pages);
        report["pdfium"] = true.into();
        report["characters"] = probe.characters.into();
        report["text"] = probe.text.into();
        report["first_fill_rgba"] = serde_json::json!(probe.first_fill_rgba);
        report["render_checksum"] = probe.render_checksum.into();
    }
    // 保持无 PDFium 的基线也可通过 -D warnings。
    report["qpdf_memory_bytes"] = memory.as_ref().len().into();
    ensure!(QpdfEngine.page_count(&path)? == pages);
    let directory = tempfile::tempdir()?;
    let images = QpdfEngine.extract_images(
        source,
        &[PageNumber::try_from(1).unwrap()],
        directory.path(),
        1_000_000,
    )?;
    ensure!(
        images["skipped_images"]
            .as_array()
            .is_some_and(Vec::is_empty)
    );
    let decoded = images["images"]
        .as_array()
        .unwrap()
        .iter()
        .map(|image| {
            let bytes = std::fs::read(directory.path().join(image["file"].as_str().unwrap()))?;
            let checksum = bytes.iter().fold(0_u64, |sum, &byte| {
                sum.wrapping_mul(31).wrapping_add(u64::from(byte))
            });
            Ok(serde_json::json!({"bytes":bytes.len(), "checksum":checksum, "format":image["format"]}))
        })
        .collect::<Result<Vec<_>>>()?;
    report["qpdf_images"] = decoded.into();
    let invalid = tempfile::NamedTempFile::new()?;
    ensure!(QpdfEngine.page_count(invalid.path()).is_err());
    println!("{}", serde_json::to_string(&report)?);
    Ok(())
}
