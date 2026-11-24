//! 同一源码分别构建 qpdf 基线和 qpdf + PDFium，用于比较依赖与 release 体积。
use anyhow::{Result, ensure};
use engine_qpdf::QpdfEngine;
use mdspdf_core::{PageNumber, PdfEngine, PdfSource};
#[cfg(feature = "pdfium-spike")]
use opendataloader_rs::{model::PdfPrimitiveSource, pdfium::PdfiumExtractor};
use std::{io::Write, path::Path};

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
    report["qpdf_memory_bytes"] = memory.as_ref().len().into();
    ensure!(QpdfEngine.page_count(&path)? == pages);
    report["qpdf_images"] = extract_image_checksums(source)?.into();
    verify_exception_alternation(&path, memory.as_ref(), pages)?;
    report["exception_alternation_passed"] = true.into();
    println!("{}", serde_json::to_string(&report)?);
    Ok(())
}

fn extract_image_checksums(source: PdfSource<'_>) -> Result<Vec<serde_json::Value>> {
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
    images["images"]
        .as_array()
        .unwrap()
        .iter()
        .map(|image| {
            let bytes = std::fs::read(directory.path().join(image["file"].as_str().unwrap()))?;
            let checksum = bytes.iter().fold(0_u64, |sum, &byte| {
                sum.wrapping_mul(31).wrapping_add(u64::from(byte))
            });
            Ok(serde_json::json!({
                "bytes": bytes.len(),
                "checksum": checksum,
                "format": image["format"]
            }))
        })
        .collect()
}

fn verify_exception_alternation(valid_path: &Path, valid_bytes: &[u8], pages: u32) -> Result<()> {
    let mut bad_xref = tempfile::NamedTempFile::new()?;
    bad_xref.write_all(b"%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 99 0 R >>\nendobj\nxref\n0 2\n0000000000 65535 f \n0000000009 00000 n \ntrailer\n<< /Size 2 /Root 1 0 R >>\nstartxref\n999999\n%%EOF\n")?;
    bad_xref.flush()?;

    let bad_flate_xref = b"%PDF-1.5\n\
1 0 obj\n<< /Type /XRef /Size 2 /W [1 2 1] /Filter /FlateDecode /Length 24 >>\nstream\n\x78\x9cINVALID_ZLIB_PAYLOAD!!\nendstream\nendobj\n\
startxref\n9\n%%EOF\n";
    let mut bad_flate_file = tempfile::NamedTempFile::new()?;
    bad_flate_file.write_all(bad_flate_xref)?;
    bad_flate_file.flush()?;

    let corrupted_content_stream = b"%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R >>\nendobj\n\
4 0 obj\n<< /Filter /FlateDecode /Length 24 >>\nstream\n\x78\x9cINVALID_ZLIB_PAYLOAD!!\nendstream\nendobj\n\
xref\n0 5\n0000000000 65535 f \n0000000009 00000 n \n0000000058 00000 n \n0000000115 00000 n \n0000000202 00000 n \n\
trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n295\n%%EOF\n";

    for _ in 0..3 {
        ensure!(QpdfEngine.page_count(bad_xref.path()).is_err());
        ensure!(
            QpdfEngine
                .decrypt_to_memory(PdfSource::from(bad_flate_file.path()))
                .is_err()
        );
        #[cfg(feature = "pdfium-spike")]
        {
            ensure!(PdfiumExtractor.extract_path(bad_xref.path(), None).is_err());
            ensure!(PdfiumExtractor.extract_bytes(bad_flate_xref, None).is_err());
            let _ = PdfiumExtractor.extract_bytes(corrupted_content_stream, None);
            let extracted = PdfiumExtractor.extract_bytes(valid_bytes, None)?;
            ensure!(extracted.page_count == pages);
        }
        let _ = (valid_bytes, corrupted_content_stream);
        ensure!(QpdfEngine.page_count(valid_path)? == pages);
    }
    Ok(())
}
