use std::{
    env,
    path::{Path, PathBuf},
};

fn main() {
    println!("cargo:rerun-if-changed=native/bridge.cc");
    println!("cargo:rerun-if-changed=native/images.hh");
    println!("cargo:rerun-if-changed=native/bridge.h");
    println!("cargo:rerun-if-env-changed=MDSPDF_NATIVE_DIR");
    let target = env::var("TARGET").unwrap();
    let prefix = resolve_prefix(&target);
    let windows = target == "x86_64-pc-windows-msvc";
    assert!(
        windows || target == "x86_64-unknown-linux-gnu",
        "仅支持 Windows x64 MSVC 和 Linux x86_64 GNU"
    );
    emit_archive_rerun_hints(&prefix, windows);
    let build = compile_bridge(&prefix, windows);
    if !windows {
        link_gcc_eh(&build);
    }
    link_native_libs(&prefix, windows);
}

fn resolve_prefix(target: &str) -> PathBuf {
    let prefix = env::var_os("MDSPDF_NATIVE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../target/native")
                .join(target)
        });
    assert!(
        prefix.join("include/qpdf/QPDFJob.hh").exists(),
        "先运行 python xtask/native.py 构建静态 qpdf"
    );
    prefix
}

fn emit_archive_rerun_hints(prefix: &Path, windows: bool) {
    let archives = if windows {
        ["qpdf.lib", "jpeg-static.lib", "zlibstatic.lib"]
    } else {
        ["libqpdf.a", "libjpeg.a", "libz.a"]
    };
    for name in archives {
        println!(
            "cargo:rerun-if-changed={}",
            prefix.join("lib").join(name).display()
        );
    }
}

fn compile_bridge(prefix: &Path, windows: bool) -> cc::Build {
    let mut build = cc::Build::new();
    build
        .cpp(true)
        .file("native/bridge.cc")
        .include(prefix.join("include"))
        .define("POINTERHOLDER_TRANSITION", "4");
    if windows {
        build.static_crt(true).flag("/std:c++20").flag("/EHsc");
    } else {
        build
            .flag("-std=c++20")
            .cpp_link_stdlib("stdc++")
            .cpp_link_stdlib_static(true);
    }
    if env::var_os("CARGO_FEATURE_TEST_HOOKS").is_some() {
        build.define("MDSPDF_TEST_HOOKS", None);
    }
    build.compile("mdspdf_qpdf_bridge");
    build
}

fn link_gcc_eh(build: &cc::Build) {
    let output = build
        .get_compiler()
        .to_command()
        .arg("-print-file-name=libgcc_eh.a")
        .output()
        .expect("查询 GCC 展开库失败");
    assert!(output.status.success(), "查询 GCC 展开库失败");
    let archive = PathBuf::from(String::from_utf8(output.stdout).unwrap().trim());
    assert!(archive.is_file(), "未找到静态 libgcc_eh.a");
    println!(
        "cargo:rustc-link-search=native={}",
        archive.parent().unwrap().display()
    );
    println!("cargo:rustc-link-lib=static=gcc_eh");
}

fn link_native_libs(prefix: &Path, windows: bool) {
    println!(
        "cargo:rustc-link-search=native={}",
        prefix.join("lib").display()
    );
    println!("cargo:rustc-link-lib=static=qpdf");
    println!(
        "cargo:rustc-link-lib=static={}",
        if windows { "jpeg-static" } else { "jpeg" }
    );
    println!(
        "cargo:rustc-link-lib=static={}",
        if windows { "zlibstatic" } else { "z" }
    );
    if windows {
        for lib in [
            "advapi32", "ws2_32", "shell32", "gdi32", "user32", "crypt32",
        ] {
            println!("cargo:rustc-link-lib={lib}");
        }
    }
}
