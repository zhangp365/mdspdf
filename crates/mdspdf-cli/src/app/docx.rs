use super::*;

pub(super) fn verify_docx(path: &Path) -> Result<(), Failure> {
    let check = || -> anyhow::Result<()> {
        let mut archive = zip::ZipArchive::new(File::open(path)?)?;
        for entry in [
            "[Content_Types].xml",
            "word/document.xml",
            "word/_rels/document.xml.rels",
        ] {
            anyhow::ensure!(
                archive.by_name(entry)?.size() > 0,
                "DOCX 缺少必要条目：{entry}"
            );
        }
        Ok(())
    };
    check().map_err(|e| Failure::from_code(ErrorCode::EngineFailed, format!("{e:#}")))
}
