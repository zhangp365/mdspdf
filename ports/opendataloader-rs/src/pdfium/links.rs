use super::{
    ffi,
    geom::PageGeometry,
    handles::{Document, Page},
};
use crate::model::{BBox, LinkAnnot};
use std::ffi::{c_int, c_ulong, c_void};

pub(super) fn extract_links(
    document: &Document<'_>,
    page: &Page<'_>,
    geometry: &PageGeometry,
) -> Vec<LinkAnnot> {
    let doc_handle = document.handle.as_ptr();
    let page_handle = page.handle.as_ptr();
    let mut links = Vec::new();
    let mut start_pos: c_int = 0;
    let mut link: *mut c_void = std::ptr::null_mut();
    let mut uri_buf = Vec::new();
    // SAFETY: page 在会话锁内有效，start_pos 与 link 输出指针合法。
    while unsafe { ffi::FPDFLink_Enumerate(page_handle, &mut start_pos, &mut link) } != 0 {
        if link.is_null() {
            continue;
        }
        let Some(uri) = read_link_uri(doc_handle, link, &mut uri_buf) else {
            continue;
        };
        let mut raw_rect = ffi::FsRectF::default();
        // SAFETY: link 非空且属于当前活动页面。
        if unsafe { ffi::FPDFLink_GetAnnotRect(link, &mut raw_rect) } == 0 {
            continue;
        }
        let bbox = geometry.map_bbox(BBox::new(
            raw_rect.left,
            raw_rect.bottom,
            raw_rect.right,
            raw_rect.top,
        ));
        if !bbox.is_empty() {
            links.push(LinkAnnot { bbox, uri });
        }
    }
    links
}

fn read_link_uri(
    doc_handle: *mut c_void,
    link: *mut c_void,
    buffer: &mut Vec<u8>,
) -> Option<String> {
    // SAFETY: link 非空且属于当前活动页面。
    let action = unsafe { ffi::FPDFLink_GetAction(link) };
    if action.is_null() {
        return None;
    }
    // SAFETY: action 非空且属于当前活动页面。
    if unsafe { ffi::FPDFAction_GetType(action) } != ffi::PDFACTION_URI {
        return None;
    }
    // SAFETY: 首次传空缓冲区查询 URI 所需字节长度（含结尾 NUL）。
    let needed =
        unsafe { ffi::FPDFAction_GetURIPath(doc_handle, action, std::ptr::null_mut(), 0) } as usize;
    if needed <= 1 {
        return None;
    }
    buffer.resize(needed, 0);
    // SAFETY: buffer 已扩容至 needed 字节。
    let written = unsafe {
        ffi::FPDFAction_GetURIPath(
            doc_handle,
            action,
            buffer.as_mut_ptr().cast(),
            needed as c_ulong,
        )
    } as usize;
    if written <= 1 || written > buffer.len() {
        return None;
    }
    let text = String::from_utf8_lossy(&buffer[..written - 1]);
    let trimmed = text.trim_end_matches('\0').trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}
