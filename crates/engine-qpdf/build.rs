use std::{
    env,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum NativeTarget {
    WindowsX64,
    LinuxX64,
    LinuxArm64,
    MacosArm64,
}

impl NativeTarget {
    fn from_triple(triple: &str) -> Self {
        match triple {
            "x86_64-pc-windows-msvc" => Self::WindowsX64,
            "x86_64-unknown-linux-gnu" => Self::LinuxX64,
            "aarch64-unknown-linux-gnu" => Self::LinuxArm64,
            "aarch64-apple-darwin" => Self::MacosArm64,
            other => panic!("不支持的目标平台：{other}"),
        }
    }

    fn static_lib(self, name: &str) -> String {
        match self {
            Self::WindowsX64 => format!("{name}.lib"),
            Self::LinuxX64 | Self::LinuxArm64 | Self::MacosArm64 => format!("lib{name}.a"),
        }
    }

    fn lib_names(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::WindowsX64 => ("qpdf", "jpeg-static", "zlibstatic"),
            Self::LinuxX64 | Self::LinuxArm64 | Self::MacosArm64 => ("qpdf", "jpeg", "z"),
        }
    }
}

fn main() {
    println!("cargo:rerun-if-changed=native/bridge.cc");
    println!("cargo:rerun-if-changed=native/images.hh");
    println!("cargo:rerun-if-changed=native/watermarks.hh");
    println!("cargo:rerun-if-changed=native/bridge.h");
    println!("cargo:rerun-if-env-changed=MDSPDF_NATIVE_DIR");
    let triple = env::var("TARGET").unwrap();
    let target = NativeTarget::from_triple(&triple);
    let prefix = resolve_prefix(&triple);
    emit_archive_rerun_hints(&prefix, target);
    let build = compile_bridge(&prefix, target);
    if matches!(target, NativeTarget::LinuxX64 | NativeTarget::LinuxArm64) {
        link_gcc_eh(&build);
    }
    link_native_libs(&prefix, target);
}

fn resolve_prefix(triple: &str) -> PathBuf {
    let prefix = env::var_os("MDSPDF_NATIVE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../target/native")
                .join(triple)
        });
    assert!(
        prefix.join("include/qpdf/QPDFJob.hh").exists(),
        "先运行 python xtask/native.py 构建静态 qpdf"
    );
    prefix
}

fn emit_archive_rerun_hints(prefix: &Path, target: NativeTarget) {
    let (qpdf, jpeg, zlib) = target.lib_names();
    for name in [qpdf, jpeg, zlib] {
        println!(
            "cargo:rerun-if-changed={}",
            prefix.join("lib").join(target.static_lib(name)).display()
        );
    }
}

fn compile_bridge(prefix: &Path, target: NativeTarget) -> cc::Build {
    let mut build = cc::Build::new();
    build
        .cpp(true)
        .file("native/bridge.cc")
        .include(prefix.join("include"))
        .define("POINTERHOLDER_TRANSITION", "4");
    match target {
        NativeTarget::WindowsX64 => {
            build.static_crt(true).flag("/std:c++20").flag("/EHsc");
        }
        NativeTarget::LinuxX64 | NativeTarget::LinuxArm64 => {
            build
                .flag("-std=c++20")
                .cpp_link_stdlib("stdc++")
                .cpp_link_stdlib_static(true);
        }
        NativeTarget::MacosArm64 => {
            build.flag("-std=c++20").cpp_link_stdlib("c++");
        }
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

fn link_native_libs(prefix: &Path, target: NativeTarget) {
    println!(
        "cargo:rustc-link-search=native={}",
        prefix.join("lib").display()
    );
    let (qpdf, jpeg, zlib) = target.lib_names();
    for name in [qpdf, jpeg, zlib] {
        println!("cargo:rustc-link-lib=static={name}");
    }
    if target == NativeTarget::WindowsX64 {
        for lib in [
            "advapi32", "ws2_32", "shell32", "gdi32", "user32", "crypt32",
        ] {
            println!("cargo:rustc-link-lib={lib}");
        }
    }
}
