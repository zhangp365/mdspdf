#![no_main]

use engine_qpdf::QpdfEngine;
use libfuzzer_sys::fuzz_target;
use mdspdf_core::{PageNumber, PdfEngine, PdfSource};
use std::{cell::RefCell, fs, path::PathBuf};
use tempfile::TempDir;

const MAX_INPUT_BYTES: usize = 2 * 1024 * 1024;
const MAX_FUZZ_PIXELS: u64 = 4_000_000;

struct Scratch {
    _dir: TempDir,
    input: PathBuf,
    staging: PathBuf,
}

thread_local! {
    static SCRATCH: RefCell<Option<Scratch>> = const { RefCell::new(None) };
}

fn clean_staging(dir: &PathBuf) {
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                let _ = fs::remove_dir_all(path);
            } else {
                let _ = fs::remove_file(path);
            }
        }
    }
}

fuzz_target!(|data: &[u8]| {
    if data.is_empty() || data.len() > MAX_INPUT_BYTES {
        return;
    }
    let page = PageNumber::try_from(1).expect("valid page number");
    SCRATCH.with(|slot| {
        let mut guard = slot.borrow_mut();
        let scratch = guard.get_or_insert_with(|| {
            let dir = TempDir::new().expect("create fuzz tempdir");
            let input = dir.path().join("input.pdf");
            let staging = dir.path().join("staging");
            fs::create_dir_all(&staging).expect("create staging dir");
            Scratch {
                _dir: dir,
                input,
                staging,
            }
        });
        if fs::write(&scratch.input, data).is_ok() {
            let source = PdfSource {
                path: &scratch.input,
                password: None,
            };
            let _ = QpdfEngine.extract_images(source, &[page], &scratch.staging, MAX_FUZZ_PIXELS);
            clean_staging(&scratch.staging);
        }
    });
});
