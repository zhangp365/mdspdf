#![no_main]

use engine_pdfium::{PdfiumEngine, RenderDestination, RenderOptions};
use libfuzzer_sys::fuzz_target;
use mdspdf_core::{ImageFormat, PageNumber, RenderDpi};
use std::{cell::RefCell, fs, path::PathBuf};
use tempfile::TempDir;

const MAX_INPUT_BYTES: usize = 2 * 1024 * 1024;

struct Scratch {
    _dir: TempDir,
    dummy: PathBuf,
    output: PathBuf,
}

thread_local! {
    static SCRATCH: RefCell<Option<Scratch>> = const { RefCell::new(None) };
}

fuzz_target!(|data: &[u8]| {
    if data.is_empty() || data.len() > MAX_INPUT_BYTES {
        return;
    }
    let page = PageNumber::try_from(1).expect("page 1");
    let dpi = RenderDpi::try_from(72).expect("72 dpi");
    SCRATCH.with(|slot| {
        let mut guard = slot.borrow_mut();
        let scratch = guard.get_or_insert_with(|| {
            let dir = TempDir::new().expect("create fuzz tempdir");
            let dummy = dir.path().join("mem.pdf");
            let output = dir.path().join("page.png");
            Scratch {
                _dir: dir,
                dummy,
                output,
            }
        });
        let _ = PdfiumEngine.render(
            &scratch.dummy,
            Some(data),
            &[page],
            RenderDestination::File(&scratch.output),
            RenderOptions {
                dpi,
                format: ImageFormat::Png,
                crop: None,
                rotation: None,
            },
        );
        let _ = fs::remove_file(&scratch.output);
    });
});
