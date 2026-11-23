use super::*;

pub(super) fn reference(
    args: &Args,
    markdown: &Path,
    task: &Path,
) -> Result<(PathBuf, String), Failure> {
    if let Some(path) = &args.reference_doc {
        return Ok((input(path)?, path.to_string_lossy().into_owned()));
    }
    let text = fs::read_to_string(markdown).map_err(|e| process_error(e.into()))?;
    let chinese = match args.docx_template.as_deref().unwrap_or("auto") {
        "zh" => true,
        "default" => false,
        _ => is_chinese(&text),
    };
    let (bytes, label) = if chinese {
        (
            include_bytes!("../../../../assets/templates/reference-zh.docx").as_slice(),
            "builtin:zh",
        )
    } else {
        (
            include_bytes!("../../../../assets/templates/reference-default.docx").as_slice(),
            "builtin:default",
        )
    };
    let path = task.join("reference.docx");
    fs::write(&path, bytes).map_err(|e| process_error(e.into()))?;
    Ok((path, label.into()))
}

fn is_chinese(text: &str) -> bool {
    let mut cjk = 0usize;
    let mut total = 0usize;
    for event in pulldown_cmark::Parser::new_ext(text, pulldown_cmark::Options::ENABLE_TABLES) {
        let (pulldown_cmark::Event::Text(text) | pulldown_cmark::Event::Code(text)) = event else {
            continue;
        };
        for ch in text.chars().filter(|c| c.is_alphanumeric()) {
            total += 1;
            if matches!(ch as u32, 0x3400..=0x4dbf | 0x4e00..=0x9fff | 0xf900..=0xfaff | 0x20000..=0x323af)
            {
                cjk += 1;
            }
        }
    }
    total > 0 && cjk * 5 >= total
}

pub(super) fn verify_media(path: &Path, expected: u64) -> Result<(), Failure> {
    let mut package = zip::ZipArchive::new(File::open(path).map_err(|e| process_error(e.into()))?)
        .map_err(|e| process_error(e.into()))?;
    let mut count = 0u64;
    for i in 0..package.len() {
        let entry = package.by_index(i).map_err(|e| process_error(e.into()))?;
        if entry.name().starts_with("word/media/") && !entry.is_dir() && entry.size() > 0 {
            count += 1;
        }
    }
    if count != expected {
        return Err(Failure::from_code(
            ErrorCode::EngineFailed,
            format!("DOCX 图片数量不符：预期 {expected}，实际 {count}"),
        ));
    }
    Ok(())
}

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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn language_threshold() {
        assert!(is_chinese("中文合同内容"));
        assert!(!is_chinese("Editable English body"));
        assert!(is_chinese("中abcd"));
        assert!(!is_chinese("中abcde"));
    }
}
