use std::{
    env,
    fmt::Write,
    fs,
    path::{Path, PathBuf},
};

fn main() {
    let manifest_dir = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("missing manifest"));
    let repo_root = manifest_dir
        .parent()
        .and_then(Path::parent)
        .expect("missing repository root");
    let licenses_dir = repo_root.join("assets").join("licenses");
    let root_license = repo_root.join("LICENSE");
    let port_notice = repo_root
        .join("ports")
        .join("opendataloader-rs")
        .join("THIRD_PARTY_NOTICES.md");
    let manifest_json = licenses_dir.join("manifest.json");

    emit_rerun(&root_license);
    emit_rerun(&port_notice);
    emit_rerun(&manifest_json);

    let mut files = Vec::new();
    collect_files(&licenses_dir, &licenses_dir, &mut files);
    files.sort_by(|a, b| a.0.cmp(&b.0));

    let mut code = String::new();
    writeln!(
        code,
        "pub const PROJECT_LICENSE_TEXT: &str = include_str!({:?});",
        root_license
    )
    .unwrap();
    writeln!(
        code,
        "pub const PORT_NOTICE_TEXT: &str = include_str!({:?});",
        port_notice
    )
    .unwrap();
    writeln!(
        code,
        "pub const MANIFEST_JSON: &str = include_str!({:?});",
        manifest_json
    )
    .unwrap();
    writeln!(code, "pub const ASSET_NOTICE_FILES: &[(&str, &[u8])] = &[").unwrap();
    for (rel, abs) in &files {
        writeln!(code, "    ({rel:?}, include_bytes!({abs:?})),").unwrap();
    }
    writeln!(code, "];").unwrap();

    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("missing OUT_DIR"));
    fs::write(out_dir.join("embedded_licenses.rs"), code).expect("write embedded_licenses.rs");
}

fn emit_rerun(path: &Path) {
    println!("cargo:rerun-if-changed={}", path.display());
}

fn collect_files(root: &Path, dir: &Path, out: &mut Vec<(String, PathBuf)>) {
    emit_rerun(dir);
    let mut entries = fs::read_dir(dir)
        .expect("read licenses directory")
        .map(|entry| entry.expect("read directory entry").path())
        .collect::<Vec<_>>();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            collect_files(root, &path, out);
            continue;
        }
        if path.file_name().is_some_and(|name| name == "manifest.json") {
            continue;
        }
        emit_rerun(&path);
        let rel = path
            .strip_prefix(root)
            .expect("strip prefix")
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/");
        out.push((rel, path));
    }
}
