use anyhow::{Context, Result};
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
    fn mdspdf_qpdf_inspect(
        path: *const u8,
        length: u64,
        result: *mut *mut u8,
        result_length: *mut u64,
        error: *mut u8,
        capacity: u64,
        error_length: *mut u64,
    ) -> i32;
    fn mdspdf_qpdf_free(buffer: *mut u8);
    fn mdspdf_qpdf_check(
        json: *const u8,
        length: u64,
        exit_code: *mut i32,
        error: *mut u8,
        capacity: u64,
        error_length: *mut u64,
    ) -> i32;
}

#[derive(Debug)]
pub struct QpdfError {
    pub kind: i32,
    pub message: String,
}
impl std::fmt::Display for QpdfError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "qpdf: {}", self.message)
    }
}
impl std::error::Error for QpdfError {}

fn call(operation: impl FnOnce(*mut u8, u64, *mut u64) -> i32) -> Result<()> {
    let mut error = [0u8; 4096];
    let mut length = 0;
    let kind = operation(error.as_mut_ptr(), error.len() as u64, &mut length);
    if kind != 0 {
        return Err(QpdfError {
            kind,
            message: String::from_utf8_lossy(&error[..(length as usize).min(error.len())])
                .into_owned(),
        }
        .into());
    }
    Ok(())
}

pub fn inspect(path: &Path) -> Result<serde_json::Value> {
    let path = utf8_path(path)?;
    let mut result = std::ptr::null_mut();
    let mut size = 0;
    // SAFETY: 输入在同步调用期间有效，成功后缓冲区由 Buffer 按分配方 API 释放。
    call(|error, capacity, length| unsafe {
        mdspdf_qpdf_inspect(
            path.as_ptr(),
            path.len() as u64,
            &mut result,
            &mut size,
            error,
            capacity,
            length,
        )
    })?;
    struct Buffer(*mut u8);
    impl Drop for Buffer {
        fn drop(&mut self) {
            unsafe { mdspdf_qpdf_free(self.0) }
        }
    }
    let buffer = Buffer(result);
    anyhow::ensure!(
        !buffer.0.is_null() && size <= isize::MAX as u64,
        "无效的 qpdf 缓冲区"
    );
    let bytes = unsafe { std::slice::from_raw_parts(buffer.0, size as usize) };
    Ok(serde_json::from_slice(bytes)?)
}

pub fn extract_pages(input: &Path, output: &Path, pages: &[u32]) -> Result<()> {
    use std::fmt::Write;
    let mut range = String::new();
    for (i, page) in pages.iter().enumerate() {
        if i != 0 {
            range.push(',');
        }
        write!(range, "{page}")?;
    }
    run_json(
        &json!({"inputFile":utf8_path(input)?, "outputFile":utf8_path(output)?,
        "pages":[{"file":".","range":range}]})
        .to_string(),
    )
}

/// 调用方只提供已校验的检查配置，保留 qpdf 原生标准流和状态。
pub fn check(config: &serde_json::Value) -> Result<i32> {
    let config = config.to_string();
    let mut code = 0;
    call(|error, capacity, length| unsafe {
        mdspdf_qpdf_check(
            config.as_ptr(),
            config.len() as u64,
            &mut code,
            error,
            capacity,
            length,
        )
    })?;
    Ok(code)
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
