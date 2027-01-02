use mdspdf_core::{ErrorCode, Failure, Operation};
use serde::Deserialize;
use serde_json::{Value, json};
use std::fmt::Write;

include!(concat!(env!("OUT_DIR"), "/embedded_licenses.rs"));

const PROJECT_LICENSE_PATH: &str = "LICENSE";
const PROJECT_MPL_LICENSE_PATH: &str = "LICENSE-MPL-2.0";
const SUMMARY_PATH: &str = "THIRD_PARTY_NOTICES.md";

#[derive(Deserialize)]
struct LicenseFile {
    path: String,
    bytes: u64,
    sha256: String,
}

#[derive(Deserialize)]
struct LicenseManifest {
    #[serde(default = "default_project_license")]
    project_license: String,
    #[serde(default = "default_port_notice")]
    port_notice: String,
    locked_versions: Value,
    components: Value,
    files: Vec<LicenseFile>,
}

fn default_project_license() -> String {
    "Apache-2.0 AND MPL-2.0".to_owned()
}

fn default_port_notice() -> String {
    "ports/opendataloader-rs/THIRD_PARTY_NOTICES.md".to_owned()
}

impl LicenseManifest {
    fn load() -> Result<Self, Failure> {
        serde_json::from_str(MANIFEST_JSON).map_err(|e| {
            Failure::from_code(
                ErrorCode::InternalError,
                format!("embedded license manifest is corrupted: {e}"),
            )
        })
    }
}

fn find_asset(path: &str) -> Result<String, Failure> {
    let bytes = ASSET_NOTICE_FILES
        .iter()
        .find_map(|(name, content)| (*name == path).then_some(*content))
        .ok_or_else(|| {
            Failure::from_code(
                ErrorCode::InternalError,
                format!("missing embedded license file: {path}"),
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

fn project_metadata(manifest: &LicenseManifest) -> Value {
    json!({
        "name": "mdspdf",
        "version": env!("CARGO_PKG_VERSION"),
        "license": manifest.project_license,
        "license_file": PROJECT_LICENSE_PATH,
        "license_files": [PROJECT_LICENSE_PATH, PROJECT_MPL_LICENSE_PATH],
    })
}

pub fn report() -> Result<Value, Failure> {
    let manifest = LicenseManifest::load()?;
    let root_text = normalize_lf(PROJECT_LICENSE_TEXT);
    let mpl_text = normalize_lf(PROJECT_MPL_LICENSE_TEXT);
    let port_text = normalize_lf(PORT_NOTICE_TEXT);
    let mut notices = Vec::with_capacity(manifest.files.len() + 3);
    notices.push(json!({
        "path": PROJECT_LICENSE_PATH,
        "bytes": root_text.len(),
        "content": root_text,
    }));
    notices.push(json!({
        "path": PROJECT_MPL_LICENSE_PATH,
        "bytes": mpl_text.len(),
        "content": mpl_text,
    }));
    notices.push(json!({
        "path": manifest.port_notice,
        "bytes": port_text.len(),
        "content": port_text,
    }));
    for entry in &manifest.files {
        let content = find_asset(&entry.path)?;
        notices.push(json!({
            "path": entry.path,
            "bytes": entry.bytes,
            "sha256": entry.sha256,
            "content": content,
        }));
    }

    Ok(json!({
        "schema_version": 1,
        "status": "ok",
        "operation": Operation::Licenses.as_str(),
        "outputs": [],
        "project": project_metadata(&manifest),
        "locked_versions": manifest.locked_versions,
        "components": manifest.components,
        "notices": notices,
        "warnings": [],
    }))
}

pub fn format_text() -> Result<String, Failure> {
    let manifest = LicenseManifest::load()?;
    let mut out = String::new();
    let _ = writeln!(out, "mdspdf {}", env!("CARGO_PKG_VERSION"));
    let _ = writeln!(out, "License: {}\n", manifest.project_license);
    out.push_str(find_asset(SUMMARY_PATH)?.trim_end());
    out.push_str("\n\n");

    append_section(
        &mut out,
        PROJECT_LICENSE_PATH,
        &normalize_lf(PROJECT_LICENSE_TEXT),
    );
    append_section(
        &mut out,
        PROJECT_MPL_LICENSE_PATH,
        &normalize_lf(PROJECT_MPL_LICENSE_TEXT),
    );
    append_section(
        &mut out,
        &manifest.port_notice,
        &normalize_lf(PORT_NOTICE_TEXT),
    );
    for entry in &manifest.files {
        if entry.path == SUMMARY_PATH {
            continue;
        }
        append_section(&mut out, &entry.path, &find_asset(&entry.path)?);
    }
    Ok(out)
}

pub fn summary_report() -> Result<Value, Failure> {
    let manifest = LicenseManifest::load()?;
    let mut notice_paths = vec![
        PROJECT_LICENSE_PATH.to_owned(),
        PROJECT_MPL_LICENSE_PATH.to_owned(),
        SUMMARY_PATH.to_owned(),
        manifest.port_notice.clone(),
    ];
    for entry in &manifest.files {
        if entry.path != SUMMARY_PATH && !notice_paths.contains(&entry.path) {
            notice_paths.push(entry.path.clone());
        }
    }
    let components = manifest
        .components
        .as_array()
        .map(|items| {
            items
                .iter()
                .map(|item| {
                    json!({
                        "id": item.get("id").cloned().unwrap_or(Value::Null),
                        "name": item.get("name").cloned().unwrap_or(Value::Null),
                        "version": item.get("version").cloned().unwrap_or(Value::Null),
                        "license": item.get("license").cloned().unwrap_or(Value::Null),
                    })
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    Ok(json!({
        "schema_version": 1,
        "status": "ok",
        "operation": Operation::Licenses.as_str(),
        "summary": true,
        "outputs": [],
        "project": project_metadata(&manifest),
        "locked_versions": manifest.locked_versions,
        "components": components,
        "notice_paths": notice_paths,
        "warnings": [],
    }))
}

pub fn format_summary_text() -> Result<String, Failure> {
    let manifest = LicenseManifest::load()?;
    let mut out = String::new();
    let _ = writeln!(out, "mdspdf {}", env!("CARGO_PKG_VERSION"));
    let _ = writeln!(out, "License: {}\n", manifest.project_license);
    let _ = writeln!(out, "Bundled components:");
    if let Some(items) = manifest.components.as_array() {
        for item in items {
            let name = item
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("unknown");
            let version = item.get("version").and_then(Value::as_str).unwrap_or("-");
            let license = item.get("license").and_then(Value::as_str).unwrap_or("-");
            let _ = writeln!(out, "- {name} {version} ({license})");
        }
    }
    let _ = writeln!(out, "\nFull license and NOTICE paths:");
    let _ = writeln!(out, "- {PROJECT_LICENSE_PATH}");
    let _ = writeln!(out, "- {PROJECT_MPL_LICENSE_PATH}");
    let _ = writeln!(out, "- {SUMMARY_PATH}");
    let _ = writeln!(out, "- {}", manifest.port_notice);
    let _ = writeln!(
        out,
        "(Run `mdspdf licenses` or `mdspdf licenses --json` for full texts)"
    );
    Ok(out)
}

fn append_section(out: &mut String, title: &str, content: &str) {
    let _ = writeln!(out, "===== {title} =====\n");
    out.push_str(content.trim_end());
    out.push_str("\n\n");
}
