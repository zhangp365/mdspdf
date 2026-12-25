use super::{
    extract_single_page, ffi,
    handles::{Document, FormFillEnv, LibrarySession, Page, TextPage},
    mark_raster_text_pages,
    outline::extract_outline,
    resolve_pages,
};
use crate::{
    layout::{
        filter::{filter_page, is_dense_math_counts, is_math_symbol},
        line::is_math_font_name,
    },
    model::{
        DocumentProbe, ExtractError, LayoutConfig, OutlineItem, PageIndex, PageProfileSummary,
        ProbeScanMode, RawPage, is_pdf_whitespace,
    },
    scan::reconcile_pages_with_baseline,
};
use std::{
    ffi::{c_int, c_ulong},
    path::Path,
};

const FAST_PROSE_MIN_CHARS: u32 = 40;
const FAST_MODE_PAGE_THRESHOLD: u32 = 64;
const MAX_FAST_EXACT_FALLBACK_PAGES: usize = 48;
const DENSE_TABLE_MIN_RULES: u32 = 14;
const TEXT_RENDER_INVISIBLE: i32 = 3;

pub fn probe_document_file(
    path: &Path,
    pages: Option<&[PageIndex]>,
    deep: bool,
) -> Result<DocumentProbe, ExtractError> {
    let library = LibrarySession::acquire();
    let document = Document::load_file(&library, path)?;
    probe_document(&document, pages, deep)
}

pub fn probe_document_bytes(
    bytes: &[u8],
    pages: Option<&[PageIndex]>,
    deep: bool,
) -> Result<DocumentProbe, ExtractError> {
    let library = LibrarySession::acquire();
    let document = Document::load(&library, bytes)?;
    probe_document(&document, pages, deep)
}

pub fn visit_search_text_file<E, F>(
    path: &Path,
    pages: Option<&[PageIndex]>,
    visit: F,
) -> Result<(u32, Vec<OutlineItem>), E>
where
    E: From<ExtractError>,
    F: FnMut(PageIndex, &str) -> Result<bool, E>,
{
    let library = LibrarySession::acquire();
    let document = Document::load_file(&library, path)?;
    visit_search_document(&document, pages, visit)
}

pub fn visit_search_text_bytes<E, F>(
    bytes: &[u8],
    pages: Option<&[PageIndex]>,
    visit: F,
) -> Result<(u32, Vec<OutlineItem>), E>
where
    E: From<ExtractError>,
    F: FnMut(PageIndex, &str) -> Result<bool, E>,
{
    let library = LibrarySession::acquire();
    let document = Document::load(&library, bytes).map_err(ExtractError::from)?;
    visit_search_document(&document, pages, visit)
}

fn visit_search_document<E, F>(
    document: &Document<'_>,
    pages: Option<&[PageIndex]>,
    mut visit: F,
) -> Result<(u32, Vec<OutlineItem>), E>
where
    E: From<ExtractError>,
    F: FnMut(PageIndex, &str) -> Result<bool, E>,
{
    let page_count = document.page_count().map_err(ExtractError::from)?;
    let selected = resolve_pages(page_count, pages)?;
    let outline = extract_outline(document, page_count);
    let mut utf16_buf = Vec::new();
    let mut text_buf = String::new();
    for index in selected {
        let raw_index = i32::try_from(index.zero_based())
            .map_err(|_| ExtractError::Operation("page index overflow"))?;
        let page = Page::load(document, raw_index).map_err(ExtractError::from)?;
        let text_page = TextPage::load(&page).map_err(ExtractError::from)?;
        read_page_text_into(&text_page, &mut utf16_buf, &mut text_buf);
        if !visit(index, &text_buf)? {
            break;
        }
    }
    Ok((page_count, outline))
}

fn probe_document(
    document: &Document<'_>,
    pages: Option<&[PageIndex]>,
    deep: bool,
) -> Result<DocumentProbe, ExtractError> {
    let page_count = document.page_count()?;
    let selected = resolve_pages(page_count, pages)?;
    let outline = extract_outline(document, page_count);
    let scan_mode = if pages.is_some() {
        ProbeScanMode::Selected
    } else if deep || page_count <= FAST_MODE_PAGE_THRESHOLD {
        ProbeScanMode::Full
    } else {
        ProbeScanMode::Fast
    };
    let fast_budget = if scan_mode == ProbeScanMode::Fast {
        MAX_FAST_EXACT_FALLBACK_PAGES
    } else {
        usize::MAX
    };

    let mut form_env: Option<Option<FormFillEnv<'_>>> = None;
    let mut utf16_buf = Vec::new();
    let mut text_buf = String::new();
    let mut summaries = Vec::with_capacity(selected.len());
    let mut exact_raw_pages: Vec<(usize, RawPage)> = Vec::new();
    let mut fast_non_blank = 0usize;
    let mut fast_native = 0usize;
    let mut fast_native_chars = 0usize;

    for (slot, &index) in selected.iter().enumerate() {
        let fast = probe_page_fast(document, index, &mut utf16_buf, &mut text_buf)?;
        let needs_exact = deep || fast.needs_exact_check;
        if needs_exact && exact_raw_pages.len() < fast_budget {
            let env = form_env.get_or_insert_with(|| FormFillEnv::init(document));
            let raw = extract_single_page(document, env.as_ref(), index, true)?;
            exact_raw_pages.push((slot, raw));
        } else if fast.summary.char_count > 0 {
            fast_non_blank += 1;
            if !fast.summary.needs_ocr {
                fast_native += 1;
                fast_native_chars =
                    fast_native_chars.saturating_add(fast.summary.char_count as usize);
            }
        }
        summaries.push(fast.summary);
    }

    apply_exact_reconciliation(
        document,
        &mut summaries,
        exact_raw_pages,
        fast_non_blank,
        fast_native,
        fast_native_chars,
    )?;
    let estimated_tokens = summaries
        .iter()
        .map(|s| u64::from(s.estimated_tokens))
        .sum();

    Ok(DocumentProbe {
        page_count,
        scanned_pages: selected.len() as u32,
        scan_mode,
        estimated_tokens,
        outline,
        pages: summaries,
    })
}

fn apply_exact_reconciliation(
    document: &Document<'_>,
    summaries: &mut [PageProfileSummary],
    exact_entries: Vec<(usize, RawPage)>,
    extra_non_blank: usize,
    extra_native: usize,
    extra_native_chars: usize,
) -> Result<(), ExtractError> {
    if exact_entries.is_empty() {
        return Ok(());
    }
    let slots: Vec<usize> = exact_entries.iter().map(|(slot, _)| *slot).collect();
    let mut raw_pages: Vec<RawPage> = exact_entries.into_iter().map(|(_, raw)| raw).collect();
    let readability = reconcile_pages_with_baseline(
        &mut raw_pages,
        extra_non_blank,
        extra_native,
        extra_native_chars,
    );
    if readability.is_born_digital() {
        mark_raster_text_pages(document, &mut raw_pages)?;
    }
    let layout_cfg = LayoutConfig::default();
    for (slot, raw) in slots.into_iter().zip(raw_pages.iter()) {
        let filtered = filter_page(raw, &layout_cfg);
        let summary = &mut summaries[slot];
        summary.needs_ocr = raw.stats.needs_ocr;
        summary.is_visual_only = raw.stats.is_visual_only;
        summary.has_encoding_issues = raw.stats.has_encoding_issues;
        summary.has_ocr_text_layer = raw.stats.has_ocr_text_layer;
        summary.has_vector_outlined_text = raw.stats.has_vector_outlined_text;
        summary.has_dense_math = filtered.has_dense_math;
        summary.hidden_text = filtered.hidden_text;
    }
    Ok(())
}

struct FastPageResult {
    summary: PageProfileSummary,
    needs_exact_check: bool,
}

fn probe_page_fast(
    document: &Document<'_>,
    index: PageIndex,
    utf16_buf: &mut Vec<u16>,
    text_buf: &mut String,
) -> Result<FastPageResult, ExtractError> {
    let raw_index = i32::try_from(index.zero_based())
        .map_err(|_| ExtractError::Operation("page index overflow"))?;
    let page = Page::load(document, raw_index)?;
    let text_page = TextPage::load(&page)?;
    read_page_text_into(&text_page, utf16_buf, text_buf);
    let text_metrics = measure_text_metrics(text_buf);
    let obj_metrics = measure_page_objects(&page);

    let sample = sample_text_page_signals(&text_page, text_metrics.non_whitespace);
    let fast_dense_math =
        is_dense_math_counts(text_metrics.math_symbols, text_metrics.non_whitespace);
    let needs_exact_check = text_metrics.non_whitespace < FAST_PROSE_MIN_CHARS
        || text_metrics.corrupted * 20 >= text_metrics.non_whitespace.max(1)
        || sample.has_encoding_anomaly
        || sample.has_math_font
        || fast_dense_math
        || obj_metrics.has_invisible_text
        || obj_metrics.dominant_image;

    let summary = PageProfileSummary {
        page: index,
        char_count: text_metrics.non_whitespace,
        cjk_char_count: text_metrics.cjk_chars,
        estimated_tokens: estimate_tokens(text_metrics.non_whitespace, text_metrics.cjk_chars),
        needs_ocr: text_metrics.non_whitespace == 0 && obj_metrics.dominant_image,
        is_visual_only: false,
        has_encoding_issues: sample.has_encoding_anomaly,
        has_ocr_text_layer: false,
        has_vector_outlined_text: false,
        has_dense_math: fast_dense_math,
        has_dense_table: obj_metrics.axis_rules >= DENSE_TABLE_MIN_RULES,
        hidden_text: Default::default(),
    };
    Ok(FastPageResult {
        summary,
        needs_exact_check,
    })
}

fn read_page_text_into(text_page: &TextPage<'_>, utf16_buf: &mut Vec<u16>, text_buf: &mut String) {
    text_buf.clear();
    let handle = text_page.handle.as_ptr();
    // SAFETY: text_page 在 PDFium 会话锁内有效。
    let count = unsafe { ffi::FPDFText_CountChars(handle) };
    if count <= 0 {
        return;
    }
    let needed = (count as usize).saturating_add(1);
    utf16_buf.clear();
    utf16_buf.resize(needed, 0);
    // SAFETY: utf16_buf 至少包含 count + 1 个 u16，满足 FPDFText_GetText 终止符要求。
    let written = unsafe { ffi::FPDFText_GetText(handle, 0, count, utf16_buf.as_mut_ptr()) };
    if written <= 1 {
        return;
    }
    let slice = &utf16_buf[..(written as usize).saturating_sub(1).min(utf16_buf.len())];
    for decoded in char::decode_utf16(slice.iter().copied()) {
        text_buf.push(decoded.unwrap_or('\u{FFFD}'));
    }
}

struct TextMetrics {
    non_whitespace: u32,
    cjk_chars: u32,
    corrupted: u32,
    math_symbols: u32,
}

fn measure_text_metrics(text: &str) -> TextMetrics {
    let mut metrics = TextMetrics {
        non_whitespace: 0,
        cjk_chars: 0,
        corrupted: 0,
        math_symbols: 0,
    };
    for ch in text.chars() {
        if is_pdf_whitespace(ch) {
            continue;
        }
        metrics.non_whitespace = metrics.non_whitespace.saturating_add(1);
        if is_cjk_char(ch) {
            metrics.cjk_chars = metrics.cjk_chars.saturating_add(1);
        }
        if is_corrupted_char(ch) {
            metrics.corrupted = metrics.corrupted.saturating_add(1);
        }
        if is_math_symbol(ch) {
            metrics.math_symbols = metrics.math_symbols.saturating_add(1);
        }
    }
    metrics
}

struct TextSampleSignals {
    has_encoding_anomaly: bool,
    has_math_font: bool,
}

fn sample_text_page_signals(text_page: &TextPage<'_>, non_whitespace: u32) -> TextSampleSignals {
    let handle = text_page.handle.as_ptr();
    let count = unsafe { ffi::FPDFText_CountChars(handle) };
    if count <= 0 {
        return TextSampleSignals {
            has_encoding_anomaly: false,
            has_math_font: false,
        };
    }
    let step = (count / 64).max(1);
    let mut sampled = 0u32;
    let mut errors = 0u32;
    let mut has_math_font = false;
    let mut font_buf = [0u8; 128];
    let mut idx = 0;
    while idx < count {
        sampled += 1;
        if unsafe { ffi::FPDFText_HasUnicodeMapError(handle, idx) } == 1 {
            errors += 1;
            if errors >= 3 || (non_whitespace < 40 && errors >= 1) {
                return TextSampleSignals {
                    has_encoding_anomaly: true,
                    has_math_font,
                };
            }
        }
        if !has_math_font && sample_is_math_font(handle, idx, &mut font_buf) {
            has_math_font = true;
        }
        idx += step;
    }
    TextSampleSignals {
        has_encoding_anomaly: sampled > 0 && errors * 20 >= sampled,
        has_math_font,
    }
}

fn sample_is_math_font(handle: *mut std::ffi::c_void, index: c_int, buf: &mut [u8; 128]) -> bool {
    let mut flags: c_int = 0;
    let needed = unsafe {
        ffi::FPDFText_GetFontInfo(
            handle,
            index,
            buf.as_mut_ptr().cast(),
            buf.len() as c_ulong,
            &mut flags,
        )
    } as usize;
    if needed <= 1 {
        return false;
    }
    let len = needed.saturating_sub(1).min(buf.len());
    let name = std::str::from_utf8(&buf[..len]).unwrap_or("");
    is_math_font_name(name.trim_end_matches('\0'))
}

struct ObjectMetrics {
    dominant_image: bool,
    axis_rules: u32,
    has_invisible_text: bool,
}

fn measure_page_objects(page: &Page<'_>) -> ObjectMetrics {
    let handle = page.handle.as_ptr();
    let page_w = unsafe { ffi::FPDF_GetPageWidthF(handle) }.max(1.0);
    let page_h = unsafe { ffi::FPDF_GetPageHeightF(handle) }.max(1.0);
    let page_area = page_w * page_h;
    let count = unsafe { ffi::FPDFPage_CountObjects(handle) };
    let mut metrics = ObjectMetrics {
        dominant_image: false,
        axis_rules: 0,
        has_invisible_text: false,
    };
    let limit = count.min(2000);
    for idx in 0..limit {
        let obj = unsafe { ffi::FPDFPage_GetObject(handle, idx) };
        if obj.is_null() {
            continue;
        }
        let kind = unsafe { ffi::FPDFPageObj_GetType(obj) };
        match kind {
            ffi::FPDF_PAGEOBJ_TEXT => {
                if !metrics.has_invisible_text
                    && unsafe { ffi::FPDFTextObj_GetTextRenderMode(obj) } == TEXT_RENDER_INVISIBLE
                {
                    metrics.has_invisible_text = true;
                }
            }
            ffi::FPDF_PAGEOBJ_IMAGE => {
                let (mut l, mut b, mut r, mut t) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
                if unsafe { ffi::FPDFPageObj_GetBounds(obj, &mut l, &mut b, &mut r, &mut t) } != 0 {
                    let area = (r - l).abs() * (t - b).abs();
                    if area / page_area >= 0.55 {
                        metrics.dominant_image = true;
                    }
                }
            }
            ffi::FPDF_PAGEOBJ_PATH => {
                let (mut l, mut b, mut r, mut t) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
                if unsafe { ffi::FPDFPageObj_GetBounds(obj, &mut l, &mut b, &mut r, &mut t) } != 0 {
                    let w = (r - l).abs();
                    let h = (t - b).abs();
                    if (w >= 36.0 && h <= 2.5) || (h >= 12.0 && w <= 2.5) {
                        metrics.axis_rules = metrics.axis_rules.saturating_add(1);
                    }
                }
            }
            _ => {}
        }
    }
    metrics
}

pub fn estimate_tokens(non_whitespace: u32, cjk_chars: u32) -> u32 {
    let non_cjk = non_whitespace.saturating_sub(cjk_chars);
    let cjk_tokens = cjk_chars.saturating_mul(2).div_ceil(3);
    let latin_tokens = non_cjk.div_ceil(4);
    cjk_tokens.saturating_add(latin_tokens)
}

fn is_cjk_char(ch: char) -> bool {
    matches!(
        ch as u32,
        0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x3040..=0x30FF | 0xAC00..=0xD7AF
    )
}

fn is_corrupted_char(ch: char) -> bool {
    ch == '\u{FFFD}'
        || matches!(ch as u32, 0xE000..=0xF8FF | 0xF0000..=0xFFFFD | 0x100000..=0x10FFFD)
        || (ch.is_control() && !matches!(ch, '\n' | '\r' | '\t'))
}
