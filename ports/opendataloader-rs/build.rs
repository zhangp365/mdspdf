use std::{
    env, fs,
    path::{Path, PathBuf},
};

fn main() {
    println!("cargo:rerun-if-env-changed=MDSPDF_NATIVE_DIR");
    println!("cargo:rerun-if-env-changed=MDSPDF_MSVC_LIB_DIR");
    if env::var_os("CARGO_FEATURE_PDFIUM").is_none() {
        return;
    }
    let target = env::var("TARGET").unwrap();
    let windows = target == "x86_64-pc-windows-msvc";
    assert!(
        windows || target == "x86_64-unknown-linux-gnu",
        "仅支持 Windows x64 MSVC 和 Linux x86_64 GNU"
    );
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    if windows {
        link_local_msvc_stl(&manifest_dir);
    }
    let prefix = env::var_os("MDSPDF_NATIVE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| manifest_dir.join("../../target/native").join(target))
        .join("pdfium");
    let archives: &[&str] = if windows {
        &["pdfium"]
    } else {
        &["pdfium", "c++", "c++abi"]
    };
    println!(
        "cargo:rustc-link-search=native={}",
        prefix.join("lib").display()
    );
    for name in archives {
        let file = if windows {
            format!("{name}.lib")
        } else {
            format!("lib{name}.a")
        };
        let path = prefix.join("lib").join(file);
        println!("cargo:rerun-if-changed={}", path.display());
        assert!(
            path.is_file(),
            "先运行 python xtask/native.py --only-pdfium"
        );
        println!("cargo:rustc-link-lib=static={name}");
    }
    let system: &[&str] = if windows {
        &["gdi32", "user32", "advapi32", "comdlg32", "shell32"]
    } else {
        &["pthread", "dl", "m"]
    };
    for name in system {
        println!("cargo:rustc-link-lib={name}");
    }
    if !windows {
        link_gcc_eh();
    }
}

fn link_local_msvc_stl(manifest_dir: &Path) {
    let dir = env::var_os("MDSPDF_MSVC_LIB_DIR")
        .map(PathBuf::from)
        .filter(|path| path.join("libcpmt.lib").is_file())
        .or_else(|| find_local_msvc_lib_dir(&manifest_dir.join("../../target/tools")));
    if let Some(lib_dir) = dir {
        println!(
            "cargo:rerun-if-changed={}",
            lib_dir.join("libcpmt.lib").display()
        );
        println!("cargo:rustc-link-search=native={}", lib_dir.display());
    }
}

fn find_local_msvc_lib_dir(tools_dir: &Path) -> Option<PathBuf> {
    let entries = fs::read_dir(tools_dir).ok()?;
    let mut best: Option<((u32, u32, u32), PathBuf)> = None;
    for entry in entries.flatten() {
        let name = entry.file_name();
        if !name.to_string_lossy().starts_with("msvc-") {
            continue;
        }
        let msvc_root = entry.path().join("VC/Tools/MSVC");
        let Ok(versions) = fs::read_dir(msvc_root) else {
            continue;
        };
        for ver_entry in versions.flatten() {
            let ver_name = ver_entry.file_name();
            let Some(version) = parse_msvc_version(&ver_name.to_string_lossy()) else {
                continue;
            };
            if version < (14, 44, 0) {
                continue;
            }
            let lib_dir = ver_entry.path().join("lib/x64");
            if lib_dir.join("libcpmt.lib").is_file()
                && best
                    .as_ref()
                    .is_none_or(|(best_ver, _)| version > *best_ver)
            {
                best = Some((version, lib_dir));
            }
        }
    }
    best.map(|(_, path)| path)
}

fn parse_msvc_version(text: &str) -> Option<(u32, u32, u32)> {
    let mut parts = text.split('.').map(|part| part.parse::<u32>().ok());
    Some((
        parts.next()??,
        parts.next()??,
        parts.next().flatten().unwrap_or(0),
    ))
}

fn link_gcc_eh() {
    // 单独使用本 crate 时也不依赖 libgcc_s，不能依赖 qpdf 替我们补齐展开库。
    let output = std::process::Command::new("c++")
        .arg("-print-file-name=libgcc_eh.a")
        .output()
        .expect("查询 GCC 静态展开库失败");
    assert!(output.status.success(), "查询 GCC 静态展开库失败");
    let archive = PathBuf::from(String::from_utf8(output.stdout).unwrap().trim());
    assert!(archive.is_file(), "未找到静态 libgcc_eh.a");
    println!(
        "cargo:rustc-link-search=native={}",
        archive.parent().unwrap().display()
    );
    println!("cargo:rustc-link-lib=static=gcc_eh");
}
