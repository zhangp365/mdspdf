use std::{env, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-env-changed=MDSPDF_NATIVE_DIR");
    if env::var_os("CARGO_FEATURE_PDFIUM").is_none() {
        return;
    }
    let target = env::var("TARGET").unwrap();
    let windows = target == "x86_64-pc-windows-msvc";
    assert!(
        windows || target == "x86_64-unknown-linux-gnu",
        "仅支持 Windows x64 MSVC 和 Linux x86_64 GNU"
    );
    let prefix = env::var_os("MDSPDF_NATIVE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../target/native")
                .join(target)
        })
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
