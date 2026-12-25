use std::{
    env, fs,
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

    fn pdfium_archives(self) -> &'static [&'static str] {
        match self {
            Self::WindowsX64 | Self::MacosArm64 => &["pdfium"],
            Self::LinuxX64 | Self::LinuxArm64 => &["pdfium", "c++", "c++abi"],
        }
    }
}

fn main() {
    println!("cargo:rerun-if-env-changed=MDSPDF_NATIVE_DIR");
    println!("cargo:rerun-if-env-changed=MDSPDF_MSVC_LIB_DIR");
    if env::var_os("CARGO_FEATURE_PDFIUM").is_none() {
        return;
    }
    let triple = env::var("TARGET").unwrap();
    let target = NativeTarget::from_triple(&triple);
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    if target == NativeTarget::WindowsX64 {
        link_local_msvc_stl(&manifest_dir);
    }
    let prefix = env::var_os("MDSPDF_NATIVE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| manifest_dir.join("../../target/native").join(&triple))
        .join("pdfium");
    link_pdfium_archives(&prefix, target);
    link_system_deps(target);
}

fn link_pdfium_archives(prefix: &Path, target: NativeTarget) {
    println!(
        "cargo:rustc-link-search=native={}",
        prefix.join("lib").display()
    );
    for name in target.pdfium_archives() {
        let path = prefix.join("lib").join(target.static_lib(name));
        println!("cargo:rerun-if-changed={}", path.display());
        assert!(
            path.is_file(),
            "先运行 python xtask/native.py --only-pdfium"
        );
        println!("cargo:rustc-link-lib=static={name}");
    }
}

fn link_system_deps(target: NativeTarget) {
    match target {
        NativeTarget::WindowsX64 => {
            for name in ["gdi32", "user32", "advapi32", "comdlg32", "shell32"] {
                println!("cargo:rustc-link-lib={name}");
            }
        }
        NativeTarget::LinuxX64 | NativeTarget::LinuxArm64 => {
            for name in ["pthread", "dl", "m"] {
                println!("cargo:rustc-link-lib={name}");
            }
            link_gcc_eh();
            if target == NativeTarget::LinuxArm64 {
                link_rust_lld();
            }
        }
        NativeTarget::MacosArm64 => {
            println!("cargo:rustc-link-lib=c++");
            for framework in ["CoreFoundation", "CoreGraphics"] {
                println!("cargo:rustc-link-lib=framework={framework}");
            }
        }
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

fn link_rust_lld() {
    println!("cargo:rerun-if-env-changed=CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_RUSTFLAGS");
    println!("cargo:rerun-if-env-changed=RUSTFLAGS");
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
    let Ok(output) = std::process::Command::new(rustc)
        .args(["--print", "sysroot"])
        .output()
    else {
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
