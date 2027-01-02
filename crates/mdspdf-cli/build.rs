use std::{
    env,
    fmt::Write,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

fn main() {
    let manifest_dir = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("missing manifest"));
    let repo_root = manifest_dir
        .parent()
        .and_then(Path::parent)
        .expect("missing repository root");
    emit_build_metadata(repo_root);
    emit_embedded_licenses(repo_root);
    emit_linux_arm64_lld();
}

fn emit_linux_arm64_lld() {
    println!("cargo:rerun-if-env-changed=CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_RUSTFLAGS");
    println!("cargo:rerun-if-env-changed=RUSTFLAGS");
    if env::var("TARGET").as_deref() != Ok("aarch64-unknown-linux-gnu") {
        return;
    }
    let has_lld_flag = [
        "CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_RUSTFLAGS",
        "RUSTFLAGS",
    ]
    .into_iter()
    .filter_map(|key| env::var(key).ok())
    .any(|val| val.contains("-fuse-ld="));
    if has_lld_flag {
        return;
    }
    let Ok(host) = env::var("HOST") else {
        return;
    };
    let rustc = env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let Ok(output) = Command::new(rustc).args(["--print", "sysroot"]).output() else {
        return;
    };
    if !output.status.success() {
        return;
    }
    let sysroot = PathBuf::from(String::from_utf8_lossy(&output.stdout).trim());
    let gcc_ld = sysroot.join("lib/rustlib").join(host).join("bin/gcc-ld");
    if gcc_ld.join("ld.lld").is_file() {
        println!("cargo:rustc-link-arg=-B{}", gcc_ld.display());
        println!("cargo:rustc-link-arg=-fuse-ld=lld");
    }
}

fn emit_build_metadata(repo_root: &Path) {
    println!("cargo:rerun-if-env-changed=MDSPDF_GIT_COMMIT");
    let target = env::var("TARGET").expect("missing TARGET");
    println!("cargo:rustc-env=MDSPDF_TARGET_TRIPLE={target}");

    let commit_file = repo_root.join("BUILD_COMMIT.txt");
    if commit_file.is_file() {
        emit_rerun(&commit_file);
    }
    let git_head = repo_root.join(".git").join("HEAD");
    if git_head.is_file() {
        emit_rerun(&git_head);
        if let Ok(head) = fs::read_to_string(&git_head)
            && let Some(ref_path) = head.trim().strip_prefix("ref: ")
        {
            let full_ref = repo_root.join(".git").join(ref_path);
            if full_ref.is_file() {
                emit_rerun(&full_ref);
            }
        }
    }
    let commit = resolve_git_commit(repo_root, &commit_file);
    println!("cargo:rustc-env=MDSPDF_GIT_COMMIT={commit}");
}

fn resolve_git_commit(repo_root: &Path, commit_file: &Path) -> String {
    if let Ok(val) = env::var("MDSPDF_GIT_COMMIT") {
        let trimmed = val.trim();
        if !trimmed.is_empty() {
            return trimmed.to_owned();
        }
    }
    if let Ok(val) = fs::read_to_string(commit_file) {
        let trimmed = val.trim();
        if !trimmed.is_empty() {
            return trimmed.to_owned();
        }
    }
    Command::new("git")
        .args(["rev-parse", "--short=12", "HEAD"])
        .current_dir(repo_root)
        .output()
        .ok()
        .filter(|out| out.status.success())
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "unknown".to_owned())
}

fn emit_embedded_licenses(repo_root: &Path) {
    let licenses_dir = repo_root.join("assets").join("licenses");
    let root_license = repo_root.join("LICENSE");
    let root_mpl_license = repo_root.join("LICENSE-MPL-2.0");
    let port_notice = repo_root
        .join("ports")
        .join("opendataloader-rs")
        .join("THIRD_PARTY_NOTICES.md");
    let manifest_json = licenses_dir.join("manifest.json");

    emit_rerun(&root_license);
    emit_rerun(&root_mpl_license);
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
        "pub const PROJECT_MPL_LICENSE_TEXT: &str = include_str!({:?});",
        root_mpl_license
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
