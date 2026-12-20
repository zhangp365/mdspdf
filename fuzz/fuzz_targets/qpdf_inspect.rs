#![no_main]

use engine_qpdf::QpdfEngine;
use libfuzzer_sys::fuzz_target;
use mdspdf_core::{PdfEngine, PdfSource};
use std::{cell::RefCell, fs, path::PathBuf};
use tempfile::TempDir;

const MAX_INPUT_BYTES: usize = 2 * 1024 * 1024;

struct Scratch {
    _dir: TempDir,
    input: PathBuf,
}

thread_local! {
    static SCRATCH: RefCell<Option<Scratch>> = const { RefCell::new(None) };
}

fn with_input_file(data: &[u8], f: impl FnOnce(&PathBuf)) {
    SCRATCH.with(|slot| {
        let mut guard = slot.borrow_mut();
        let scratch = guard.get_or_insert_with(|| {
            let dir = TempDir::new().expect("create fuzz tempdir");
            let input = dir.path().join("input.pdf");
            Scratch { _dir: dir, input }
        });
        if fs::write(&scratch.input, data).is_ok() {
            f(&scratch.input);
        }
    });
}

fuzz_target!(|data: &[u8]| {
    if data.is_empty() || data.len() > MAX_INPUT_BYTES {
        return;
    }
    with_input_file(data, |path| {
        let _ = engine_qpdf::inspect(path, false);
        let _ = engine_qpdf::inspect(path, true);
        let _ = engine_qpdf::page_count(path);
        let source = PdfSource {
            path,
            password: None,
        };
        let _ = QpdfEngine.decrypt_to_memory(source);
    });
});
