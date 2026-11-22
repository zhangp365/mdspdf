use anyhow::{Context, Result, bail};
use serde_json::json;
use std::path::Path;

unsafe extern "C" {
    fn mdspdf_qpdf_job(
        json: *const u8,
        length: u64,
        error: *mut u8,
        capacity: u64,
        error_length: *mut u64,
    ) -> i32;
    fn mdspdf_qpdf_probe(
        path: *const u8,
        length: u64,
        pages: *mut u32,
        error: *mut u8,
        capacity: u64,
        error_length: *mut u64,
    ) -> i32;
}

fn call(operation: impl FnOnce(*mut u8, u64, *mut u64) -> i32) -> Result<()> {
    let mut error = [0u8; 4096];
    let mut length = 0;
    if operation(error.as_mut_ptr(), error.len() as u64, &mut length) != 0 {
        bail!(
            "qpdf: {}",
            String::from_utf8_lossy(&error[..length as usize])
        );
    }
    Ok(())
}

fn run_json(config: &str) -> Result<()> {
    // SAFETY: 所有指针在同步调用期间有效，长度与切片相符，C++ 不保留指针。
    call(|error, capacity, length| unsafe {
        mdspdf_qpdf_job(
            config.as_ptr(),
            config.len() as u64,
            error,
            capacity,
            length,
        )
    })
}

fn utf8_path(path: &Path) -> Result<&str> {
    let path = path.to_str().context("qpdf 原型要求路径可表示为 UTF-8")?;
    anyhow::ensure!(!path.contains('\0'), "路径不能包含 NUL");
    Ok(path)
}

pub fn merge(inputs: &[impl AsRef<Path>], output: &Path) -> Result<()> {
    anyhow::ensure!(inputs.len() >= 2, "合并至少需要两个 PDF");
    let pages = inputs
        .iter()
        .map(|p| Ok(json!({"file": utf8_path(p.as_ref())?})))
        .collect::<Result<Vec<_>>>()?;
    run_json(&json!({"empty":"", "outputFile":utf8_path(output)?, "pages":pages}).to_string())
}

#[derive(Clone, Copy, Debug)]
pub struct Rotation(u16);

impl Rotation {
    pub fn new(degrees: u16) -> Result<Self> {
        anyhow::ensure!(
            matches!(degrees, 90 | 180 | 270),
            "旋转角度只接受 90、180、270"
        );
        Ok(Self(degrees))
    }
}

// M0 只旋转全部页面，完整 --pages 语义在 M1/M2 实现。
pub fn rotate(input: &Path, output: &Path, rotation: Rotation) -> Result<()> {
    run_json(&json!({"inputFile":utf8_path(input)?, "outputFile":utf8_path(output)?, "rotate":[format!("+{}:1-z", rotation.0)]}).to_string())
}

pub fn page_count(path: &Path) -> Result<u32> {
    let path = utf8_path(path)?;
    let mut pages = 0;
    // SAFETY: 页数及诊断输出由 Rust 持有，封装仅在调用期间写入。
    call(|error, capacity, length| unsafe {
        mdspdf_qpdf_probe(
            path.as_ptr(),
            path.len() as u64,
            &mut pages,
            error,
            capacity,
            length,
        )
    })?;
    Ok(pages)
}

#[cfg(feature = "test-hooks")]
pub fn inject_exception(unknown: bool) -> Result<()> {
    run_json(if unknown {
        "test:unknown-exception"
    } else {
        "test:std-exception"
    })
}
