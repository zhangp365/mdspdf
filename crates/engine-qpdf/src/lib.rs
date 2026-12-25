use anyhow::{Context, Result};
pub use mdspdf_core::Rotation;
use mdspdf_core::{DecryptedPdf, PageNumber, Password, PdfEngine, PdfInspection, PdfSource};
use serde_json::{Value, json};
use std::{fmt::Write, path::Path};
use zeroize::{Zeroize, Zeroizing};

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
        password: *const std::ffi::c_char,
        strict_signatures: u8,
        result: *mut *mut u8,
        result_length: *mut u64,
        error: *mut u8,
        capacity: u64,
        error_length: *mut u64,
    ) -> i32;
    fn mdspdf_qpdf_extract_images(
        config: *const u8,
        length: u64,
        password: *const std::ffi::c_char,
        result: *mut *mut u8,
        result_length: *mut u64,
        error: *mut u8,
        capacity: u64,
        error_length: *mut u64,
    ) -> i32;
    fn mdspdf_qpdf_decrypt_memory(
        path: *const u8,
        length: u64,
        password: *const std::ffi::c_char,
        result: *mut *mut u8,
        result_length: *mut u64,
        error: *mut u8,
        capacity: u64,
        error_length: *mut u64,
    ) -> i32;
    fn mdspdf_qpdf_strip_watermarks_memory(
        path: *const u8,
        length: u64,
        password: *const std::ffi::c_char,
        result: *mut *mut u8,
        result_length: *mut u64,
        stripped: *mut u8,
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

#[derive(Clone, Copy, Debug, Default)]
pub struct QpdfEngine;

impl PdfEngine for QpdfEngine {
    fn inspect(&self, source: PdfSource<'_>, strict: bool) -> Result<PdfInspection> {
        inspect_source(source, strict)
    }
    fn merge(&self, inputs: &[PdfSource<'_>], output: &Path) -> Result<()> {
        let pages = inputs
            .iter()
            .map(|s| {
                let mut page = json!({"file": utf8_path(s.path)?});
                add_password(&mut page, s.password);
                Ok(page)
            })
            .collect::<Result<Vec<_>>>()?;
        run_config(json!({"empty":"", "outputFile": utf8_path(output)?, "pages": pages}))
    }
    fn extract_pages(
        &self,
        input: PdfSource<'_>,
        output: &Path,
        pages: &[PageNumber],
    ) -> Result<()> {
        let mut config = rewrite_config(input, output)?;
        config["pages"] = json!([{"file":".","range": page_range(pages)}]);
        run_config(config)
    }
    fn rotate(
        &self,
        input: PdfSource<'_>,
        output: &Path,
        rotation: Rotation,
        pages: &[PageNumber],
    ) -> Result<()> {
        let mut config = rewrite_config(input, output)?;
        config["rotate"] = json!([format!("+{}:{}", rotation.degrees(), page_range(pages))]);
        run_config(config)
    }
    fn optimize(&self, input: PdfSource<'_>, output: &Path) -> Result<()> {
        let mut config = rewrite_config(input, output)?;
        config["objectStreams"] = json!("generate");
        config["recompressFlate"] = json!("");
        config["compressionLevel"] = json!("9");
        run_config(config)
    }
    fn encrypt(
        &self,
        input: PdfSource<'_>,
        output: &Path,
        user: Option<&Password>,
        owner: &Password,
    ) -> Result<()> {
        let mut config = rewrite_config(input, output)?;
        config["encrypt"] = json!({"userPassword":user.map(Password::expose).unwrap_or(""), "ownerPassword":owner.expose(), "256bit":{}});
        run_config(config)
    }
    fn decrypt(&self, input: PdfSource<'_>, output: &Path) -> Result<()> {
        let mut config = rewrite_config(input, output)?;
        config["decrypt"] = json!("");
        run_config(config)
    }
    fn extract_images(
        &self,
        input: PdfSource<'_>,
        pages: &[PageNumber],
        staging_dir: &Path,
        max_pixels: u64,
    ) -> Result<Value> {
        let config = json!({"input":utf8_path(input.path)?, "pages":pages, "staging_dir":utf8_path(staging_dir)?, "max_pixels": max_pixels}).to_string();
        extract_image_config(&config, input.password)
    }
    fn decrypt_to_memory(&self, input: PdfSource<'_>) -> Result<DecryptedPdf> {
        let path = utf8_path(input.path)?;
        let password = password_bytes(input.password);
        let mut result = std::ptr::null_mut();
        let mut size = 0;
        call(|error, capacity, length| unsafe {
            mdspdf_qpdf_decrypt_memory(
                path.as_ptr(),
                path.len() as u64,
                password_ptr(&password),
                &mut result,
                &mut size,
                error,
                capacity,
                length,
            )
        })
        .map_err(|e| password_error(e, input.password))?;
        let bytes = owned_buffer(result, size)?;
        Ok(DecryptedPdf(Zeroizing::new(bytes.to_vec())))
    }
    fn strip_watermarks_to_memory(&self, input: PdfSource<'_>) -> Result<Option<DecryptedPdf>> {
        let path = utf8_path(input.path)?;
        let password = password_bytes(input.password);
        let mut result = std::ptr::null_mut();
        let mut size = 0;
        let mut stripped = 0;
        call(|error, capacity, length| unsafe {
            mdspdf_qpdf_strip_watermarks_memory(
                path.as_ptr(),
                path.len() as u64,
                password_ptr(&password),
                &mut result,
                &mut size,
                &mut stripped,
                error,
                capacity,
                length,
            )
        })
        .map_err(|e| password_error(e, input.password))?;
        if stripped == 0 {
            return Ok(None);
        }
        let bytes = owned_buffer(result, size)?;
        Ok(Some(DecryptedPdf(Zeroizing::new(bytes.to_vec()))))
    }
    fn check(&self, config: &Value) -> Result<i32> {
        check(config)
    }
    fn page_count(&self, path: &Path) -> Result<u32> {
        page_count(path)
    }
}

fn page_range(pages: &[PageNumber]) -> String {
    let mut range = String::new();
    for (i, page) in pages.iter().enumerate() {
        if i > 0 {
            range.push(',');
        }
        write!(range, "{}", page.get()).expect("String write");
    }
    range
}

fn rewrite_config(input: PdfSource<'_>, output: &Path) -> Result<Value> {
    let mut config = json!({"inputFile": utf8_path(input.path)?, "outputFile": utf8_path(output)?});
    add_password(&mut config, input.password);
    Ok(config)
}

fn add_password(config: &mut Value, password: Option<&Password>) {
    if let Some(password) = password {
        config["password"] = json!(password.expose());
    }
}

fn run_config(mut config: Value) -> Result<()> {
    let serialized = Zeroizing::new(config.to_string());
    let result = run_json(&serialized);
    scrub_config(&mut config);
    result
}

fn scrub_config(value: &mut Value) {
    match value {
        Value::String(s) => s.zeroize(),
        Value::Array(a) => a.iter_mut().for_each(scrub_config),
        Value::Object(o) => o.values_mut().for_each(scrub_config),
        _ => (),
    }
}

fn password_bytes(password: Option<&Password>) -> Option<Zeroizing<Vec<u8>>> {
    password.map(|p| {
        let mut bytes = Zeroizing::new(p.expose().as_bytes().to_vec());
        bytes.push(0);
        bytes
    })
}

fn password_ptr(password: &Option<Zeroizing<Vec<u8>>>) -> *const std::ffi::c_char {
    password
        .as_ref()
        .map_or(std::ptr::null(), |p| p.as_ptr().cast())
}

fn password_error(error: anyhow::Error, password: Option<&Password>) -> anyhow::Error {
    if let Some(e) = error.downcast_ref::<QpdfError>()
        && e.kind == 2
    {
        let code = if password.is_some() {
            mdspdf_core::ErrorCode::InvalidPassword
        } else {
            mdspdf_core::ErrorCode::PasswordRequired
        };
        return mdspdf_core::Failure::from_code(
            code,
            "unable to open encrypted PDF; check --password-file",
        )
        .into();
    }
    error
}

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

struct OwnedBuffer(*mut u8, usize);

impl std::ops::Deref for OwnedBuffer {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.0, self.1) }
    }
}

fn owned_buffer(ptr: *mut u8, size: u64) -> Result<OwnedBuffer> {
    anyhow::ensure!(
        !ptr.is_null() && size <= isize::MAX as u64,
        "invalid qpdf buffer"
    );
    Ok(OwnedBuffer(ptr, size as usize))
}

impl Drop for OwnedBuffer {
    fn drop(&mut self) {
        unsafe {
            std::slice::from_raw_parts_mut(self.0, self.1).zeroize();
            mdspdf_qpdf_free(self.0);
        }
    }
}

pub fn inspect(path: &Path, strict_signatures: bool) -> Result<PdfInspection> {
    inspect_source(path.into(), strict_signatures)
}

pub fn inspect_source(source: PdfSource<'_>, strict_signatures: bool) -> Result<PdfInspection> {
    let path = utf8_path(source.path)?;
    let password = password_bytes(source.password);
    let mut result = std::ptr::null_mut();
    let mut size = 0;
    call(|error, capacity, length| unsafe {
        mdspdf_qpdf_inspect(
            path.as_ptr(),
            path.len() as u64,
            password_ptr(&password),
            u8::from(strict_signatures),
            &mut result,
            &mut size,
            error,
            capacity,
            length,
        )
    })
    .map_err(|e| password_error(e, source.password))?;
    let buffer = owned_buffer(result, size)?;
    Ok(serde_json::from_slice(&buffer)?)
}

pub fn extract_pages(input: &Path, output: &Path, pages: &[u32]) -> Result<()> {
    let mut range = String::new();
    for (i, page) in pages.iter().enumerate() {
        if i != 0 {
            range.push(',');
        }
        write!(range, "{page}")?;
    }
    run_json(
        &json!({
            "inputFile": utf8_path(input)?,
            "outputFile": utf8_path(output)?,
            "pages": [{"file": ".", "range": range}]
        })
        .to_string(),
    )
}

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
    let path = path.to_str().context("qpdf requires UTF-8 file paths")?;
    anyhow::ensure!(!path.contains('\0'), "path cannot contain NUL bytes");
    Ok(path)
}

pub fn merge(inputs: &[impl AsRef<Path>], output: &Path) -> Result<()> {
    anyhow::ensure!(inputs.len() >= 2, "merge requires at least two PDF files");
    let pages = inputs
        .iter()
        .map(|p| Ok(json!({"file": utf8_path(p.as_ref())?})))
        .collect::<Result<Vec<_>>>()?;
    run_json(
        &json!({
            "empty": "",
            "outputFile": utf8_path(output)?,
            "pages": pages
        })
        .to_string(),
    )
}

pub fn rotate(input: &Path, output: &Path, rotation: Rotation) -> Result<()> {
    run_json(
        &json!({
            "inputFile": utf8_path(input)?,
            "outputFile": utf8_path(output)?,
            "rotate": [format!("+{}:1-z", rotation.degrees())]
        })
        .to_string(),
    )
}

pub fn page_count(path: &Path) -> Result<u32> {
    let path = utf8_path(path)?;
    let mut pages = 0;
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

fn extract_image_config(config: &str, password: Option<&Password>) -> Result<Value> {
    let bytes = password_bytes(password);
    let mut result = std::ptr::null_mut();
    let mut size = 0;
    call(|error, capacity, length| unsafe {
        mdspdf_qpdf_extract_images(
            config.as_ptr(),
            config.len() as u64,
            password_ptr(&bytes),
            &mut result,
            &mut size,
            error,
            capacity,
            length,
        )
    })
    .map_err(|e| password_error(e, password))?;
    let buffer = owned_buffer(result, size)?;
    Ok(serde_json::from_slice(&buffer)?)
}

#[cfg(feature = "test-hooks")]
pub fn inject_image_exception() -> Result<()> {
    extract_image_config("{\"inject_exception\":true}", None).map(|_| ())
}
