#![no_main]

use libfuzzer_sys::fuzz_target;
use opendataloader_rs::{
    MarkdownConfig,
    model::{LayoutConfig, PageIndex},
};

const MAX_INPUT_BYTES: usize = 2 * 1024 * 1024;

fuzz_target!(|data: &[u8]| {
    if data.is_empty() || data.len() > MAX_INPUT_BYTES {
        return;
    }
    let first_page = [PageIndex::from_one_based(1).expect("page 1")];
    let md_config = MarkdownConfig {
        collect_index: true,
        ..MarkdownConfig::default()
    };
    let layout_config = LayoutConfig::default();
    if opendataloader_rs::extract_bytes_with_config(
        data,
        Some(&first_page),
        &layout_config,
        &md_config,
    )
    .is_ok()
    {
        let two_pages = [first_page[0], PageIndex::from_one_based(2).expect("page 2")];
        let _ = opendataloader_rs::extract_bytes_with_config(
            data,
            Some(&two_pages),
            &layout_config,
            &md_config,
        );
    }
});
