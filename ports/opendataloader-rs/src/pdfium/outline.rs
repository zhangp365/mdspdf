use super::{ffi, handles::Document};
use crate::model::{OutlineItem, PageIndex};
use std::{
    collections::HashSet,
    ffi::{c_ulong, c_void},
};

const MAX_OUTLINE_DEPTH: u8 = 16;
const MAX_OUTLINE_ITEMS: usize = 4096;

pub(super) fn extract_outline(document: &Document<'_>, page_count: u32) -> Vec<OutlineItem> {
    let doc_ptr = document.handle.as_ptr();
    let mut items = Vec::new();
    let mut visited = HashSet::new();
    let mut title_buf = Vec::new();
    let mut stack: Vec<(*mut c_void, u8)> = Vec::new();

    // SAFETY: doc_ptr 在 PDFium 会话锁内有效。
    let first = unsafe { ffi::FPDFBookmark_GetFirstChild(doc_ptr, std::ptr::null_mut()) };
    if !first.is_null() {
        stack.push((first, 1));
    }

    while let Some((bookmark, level)) = stack.pop() {
        if items.len() >= MAX_OUTLINE_ITEMS || !visited.insert(bookmark as usize) {
            continue;
        }
        // SAFETY: bookmark 属于当前有效文档会话。
        let sibling = unsafe { ffi::FPDFBookmark_GetNextSibling(doc_ptr, bookmark) };
        if !sibling.is_null() {
            stack.push((sibling, level));
        }
        if level < MAX_OUTLINE_DEPTH {
            // SAFETY: bookmark 属于当前有效文档会话。
            let child = unsafe { ffi::FPDFBookmark_GetFirstChild(doc_ptr, bookmark) };
            if !child.is_null() {
                stack.push((child, level + 1));
            }
        }
        let title = read_bookmark_title(bookmark, &mut title_buf);
        if title.is_empty() {
            continue;
        }
        let page = resolve_bookmark_page(doc_ptr, bookmark, page_count);
        items.push(OutlineItem { title, level, page });
    }
    items
}

fn read_bookmark_title(bookmark: *mut c_void, buf: &mut Vec<u16>) -> String {
    // SAFETY: 传入空指针和 0 长度查询 UTF-16LE 字节数。
    let bytes = unsafe { ffi::FPDFBookmark_GetTitle(bookmark, std::ptr::null_mut(), 0) };
    let Ok(byte_len) = usize::try_from(bytes) else {
        return String::new();
    };
    if !(2..=64 * 1024).contains(&byte_len) {
        return String::new();
    }
    let units = byte_len.div_ceil(2);
    buf.clear();
    buf.resize(units, 0);
    let buflen = c_ulong::try_from(units * 2).unwrap_or(0);
    // SAFETY: buf 容量为 units * 2 字节，足够写入 UTF-16LE 标题。
    let written = unsafe { ffi::FPDFBookmark_GetTitle(bookmark, buf.as_mut_ptr().cast(), buflen) };
    let written_units = usize::try_from(written).unwrap_or(0) / 2;
    let slice = &buf[..written_units.min(buf.len())];
    let trimmed = slice.strip_suffix(&[0]).unwrap_or(slice);
    let decoded = String::from_utf16_lossy(trimmed);
    decoded.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn resolve_bookmark_page(
    doc_ptr: *mut c_void,
    bookmark: *mut c_void,
    page_count: u32,
) -> Option<PageIndex> {
    // SAFETY: doc_ptr 与 bookmark 在同一文档会话内有效。
    let mut dest = unsafe { ffi::FPDFBookmark_GetDest(doc_ptr, bookmark) };
    if dest.is_null() {
        // SAFETY: 查询书签动作以解析 GoTo 目标页。
        let action = unsafe { ffi::FPDFBookmark_GetAction(bookmark) };
        if !action.is_null() {
            let kind = unsafe { ffi::FPDFAction_GetType(action) };
            if kind == ffi::PDFACTION_GOTO {
                dest = unsafe { ffi::FPDFAction_GetDest(doc_ptr, action) };
            }
        }
    }
    if dest.is_null() {
        return None;
    }
    // SAFETY: dest 为当前文档有效目标句柄。
    let index = unsafe { ffi::FPDFDest_GetDestPageIndex(doc_ptr, dest) };
    let zero_based = u32::try_from(index).ok()?;
    (zero_based < page_count).then(|| PageIndex::from_zero_based(zero_based))
}
