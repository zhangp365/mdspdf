use mdspdf_core::{ErrorCode, Failure, Operation};
use serde_json::{Value, json};
use std::fmt::Write;

include!(concat!(env!("OUT_DIR"), "/embedded_licenses.rs"));

const SUMMARY_PATH: &str = "THIRD_PARTY_NOTICES.md";

fn parse_manifest() -> Result<Value, Failure> {
    serde_json::from_str(MANIFEST_JSON)
        .map_err(|e| Failure::from_code(ErrorCode::InternalError, format!("内置许可清单损坏：{e}")))
}

fn find_asset(path: &str) -> Result<String, Failure> {
    let bytes = ASSET_NOTICE_FILES
        .iter()
        .find_map(|(name, content)| (*name == path).then_some(*content))
        .ok_or_else(|| {
            Failure::from_code(
                ErrorCode::InternalError,
                format!("缺少内嵌许可文件：{path}"),
            )
        })?;
    Ok(decode_license_text(bytes))
}

fn decode_license_text(bytes: &[u8]) -> String {
    let text = match std::str::from_utf8(bytes) {
        Ok(valid) => valid.to_owned(),
        Err(_) => bytes.iter().map(|&b| char::from(b)).collect(),
    };
    normalize_lf(&text)
}

fn normalize_lf(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

pub fn report() -> Result<Value, Failure> {
    let manifest = parse_manifest()?;
    let project_license = manifest["project_license"]
        .as_str()
        .unwrap_or("GPL-3.0-or-later");
    let port_notice_path = manifest["port_notice"]
        .as_str()
        .unwrap_or("ports/opendataloader-rs/THIRD_PARTY_NOTICES.md");
    let files = manifest["files"]
        .as_array()
        .ok_or_else(|| Failure::from_code(ErrorCode::InternalError, "内置许可清单缺少文件表"))?;

    let root_text = normalize_lf(PROJECT_LICENSE_TEXT);
    let port_text = normalize_lf(PORT_NOTICE_TEXT);
    let mut notices = Vec::with_capacity(files.len() + 2);
    notices.push(json!({
        "path": "LICENSE",
        "bytes": root_text.len(),
        "content": root_text,
    }));
    notices.push(json!({
        "path": port_notice_path,
        "bytes": port_text.len(),
        "content": port_text,
    }));
    for entry in files {
        let path = entry["path"]
            .as_str()
            .ok_or_else(|| Failure::from_code(ErrorCode::InternalError, "许可文件路径缺失"))?;
        let content = find_asset(path)?;
        notices.push(json!({
            "path": path,
            "bytes": entry["bytes"],
            "sha256": entry["sha256"],
            "content": content,
        }));
    }

    Ok(json!({
        "schema_version": 1,
        "status": "ok",
        "operation": Operation::Licenses.as_str(),
        "outputs": [],
        "project": {
            "name": "mdspdf",
            "version": env!("CARGO_PKG_VERSION"),
            "license": project_license,
            "license_file": "LICENSE",
        },
        "locked_versions": manifest["locked_versions"],
        "components": manifest["components"],
        "notices": notices,
        "warnings": [],
    }))
}

pub fn format_text() -> Result<String, Failure> {
    let manifest = parse_manifest()?;
    let project_license = manifest["project_license"]
        .as_str()
        .unwrap_or("GPL-3.0-or-later");
    let port_notice_path = manifest["port_notice"]
        .as_str()
        .unwrap_or("ports/opendataloader-rs/THIRD_PARTY_NOTICES.md");
    let files = manifest["files"]
        .as_array()
        .ok_or_else(|| Failure::from_code(ErrorCode::InternalError, "内置许可清单缺少文件表"))?;

    let mut out = String::new();
    let _ = writeln!(out, "mdspdf {}", env!("CARGO_PKG_VERSION"));
    let _ = writeln!(out, "License: {project_license}\n");
    out.push_str(find_asset(SUMMARY_PATH)?.trim_end());
    out.push_str("\n\n");

    append_section(&mut out, "LICENSE", &normalize_lf(PROJECT_LICENSE_TEXT));
    append_section(&mut out, port_notice_path, &normalize_lf(PORT_NOTICE_TEXT));
    for entry in files {
        let path = entry["path"]
            .as_str()
            .ok_or_else(|| Failure::from_code(ErrorCode::InternalError, "许可文件路径缺失"))?;
        if path == SUMMARY_PATH {
            continue;
        }
        append_section(&mut out, path, &find_asset(path)?);
    }
    Ok(out)
}

fn append_section(out: &mut String, title: &str, content: &str) {
    let _ = writeln!(out, "===== {title} =====\n");
    out.push_str(content.trim_end());
    out.push_str("\n\n");
}
