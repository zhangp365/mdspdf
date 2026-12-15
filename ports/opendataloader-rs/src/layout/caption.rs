use super::text_utils::{EPSILON, FLOATING_POINT_EPS, are_close_eps, uniform_probability};
use crate::model::{BBox, Bounded, Caption, ImageBox, LayoutNode, NodeId, PageIndex, Paragraph};

pub const CAPTION_PROBABILITY: f32 = 0.75;

const CAPTION_VERTICAL_OFFSET_RATIO: f32 = 1.0;
const CAPTION_HORIZONTAL_OFFSET_RATIO: f32 = 1.0;
const SUBTLE_IMAGE_RATIO_THRESHOLD: f32 = 0.01;
const INTERVAL_BEFORE_IMAGE: [f32; 2] = [-0.2, 1.8];
const INTERVAL_AFTER_IMAGE: [f32; 2] = [0.0, 1.8];
const INTERVAL_LEFT_SIDE: [f32; 2] = [0.0, 1.8];
const INTERVAL_RIGHT_SIDE: [f32; 2] = [0.0, 1.8];
const INTERVAL_STANDARD: f32 = 1.0;
const WITH_TOLERANCE_FACTOR: f32 = 0.33;
const CAPTION_PARAMS: [f32; 8] = [1.0, 0.95, 0.9, 0.85, 0.2, 0.1, 0.03, 0.003];

#[derive(Clone, Copy, Debug)]
struct VisualTarget {
    id: Option<NodeId>,
    page: PageIndex,
    bbox: BBox,
    is_table: bool,
}

pub fn process_captions(contents: &mut [LayoutNode]) {
    for node in contents.iter_mut() {
        if let LayoutNode::Table(table) = node {
            for cell in &mut table.cells {
                process_captions(&mut cell.contents);
            }
        }
    }
    // Figure extraction already classified these captions before heading/list
    // inference. Their containing visual now has its final document node ID.
    if contents
        .iter()
        .any(|n| matches!(n, LayoutNode::Caption(c) if c.linked_content_id.is_none()))
    {
        let figures: Vec<_> = contents
            .iter()
            .filter_map(|n| match n {
                LayoutNode::LineArt(a) if a.is_figure => Some((a.page, a.bbox, a.id)),
                _ => None,
            })
            .collect();
        for node in contents.iter_mut() {
            if let LayoutNode::Caption(c) = node
                && c.linked_content_id.is_none()
            {
                c.linked_content_id = figures
                    .iter()
                    .filter(|(page, bbox, _)| {
                        *page == c.page && bbox.contains_center_of(c.paragraph.bbox)
                    })
                    .min_by(|a, b| a.1.area().total_cmp(&b.1.area()))
                    .and_then(|(_, _, id)| *id);
            }
        }
    }
    let mut target: Option<VisualTarget> = None;
    let mut last_text_idx: Option<usize> = None;
    for idx in 0..contents.len() {
        let action = classify_caption_step(&contents[idx]);
        match action {
            CaptionStep::Skip => {}
            CaptionStep::Paragraph => {
                if let Some(vis) = target
                    && is_node_not_contained(contents, idx, vis.bbox)
                {
                    accept_caption(contents, vis, last_text_idx, Some(idx));
                    target = None;
                }
                last_text_idx = Some(idx);
            }
            CaptionStep::NonCaptionText => {
                if let Some(vis) = target {
                    accept_caption(contents, vis, last_text_idx, Some(idx));
                    target = None;
                }
                last_text_idx = Some(idx);
            }
            CaptionStep::Visual(next_target) => {
                if let Some(vis) = target
                    && last_text_idx.is_none_or(|t| is_node_not_contained(contents, t, vis.bbox))
                {
                    accept_caption(contents, vis, last_text_idx, None);
                    last_text_idx = None;
                }
                target = Some(next_target);
            }
        }
    }
    if let Some(vis) = target {
        accept_caption(contents, vis, last_text_idx, None);
    }
}

enum CaptionStep {
    Skip,
    Paragraph,
    NonCaptionText,
    Visual(VisualTarget),
}

fn classify_caption_step(node: &LayoutNode) -> CaptionStep {
    match node {
        LayoutNode::Paragraph(para) => {
            if para.is_space_only() {
                CaptionStep::Skip
            } else {
                CaptionStep::Paragraph
            }
        }
        LayoutNode::Heading(_) | LayoutNode::List(_) => CaptionStep::NonCaptionText,
        LayoutNode::Table(table) if !table.is_text_block() => CaptionStep::Visual(VisualTarget {
            id: table.id,
            page: table.page,
            bbox: table.bbox,
            is_table: true,
        }),
        LayoutNode::Image(img) if !is_image_subtle(&img.image) => {
            CaptionStep::Visual(VisualTarget {
                id: img.id,
                page: img.page,
                bbox: img.image.bbox,
                is_table: false,
            })
        }
        LayoutNode::LineArt(art) if is_captionable_line_art(art.bbox) => {
            CaptionStep::Visual(VisualTarget {
                id: art.id,
                page: art.page,
                bbox: art.bbox,
                is_table: false,
            })
        }
        _ => CaptionStep::Skip,
    }
}

fn is_captionable_line_art(bbox: BBox) -> bool {
    let w = bbox.width().0;
    let h = bbox.height().0;
    if w < 40.0 || h < 30.0 {
        return false;
    }
    let ratio = w.min(h) / w.max(h);
    ratio >= 0.1
}

fn is_node_not_contained(contents: &[LayoutNode], idx: usize, bbox: BBox) -> bool {
    match &contents[idx] {
        LayoutNode::Paragraph(para) => is_text_not_contained_in_target(bbox, para),
        _ => true,
    }
}

pub fn is_image_subtle(image: &ImageBox) -> bool {
    let width = image.bbox.width().0;
    let height = image.bbox.height().0;
    if are_close_eps(width, 0.0, EPSILON) || are_close_eps(height, 0.0, EPSILON) {
        return true;
    }
    let ratio = width.min(height) / width.max(height);
    ratio < SUBTLE_IMAGE_RATIO_THRESHOLD
}

pub fn is_text_not_contained_in_target(target_bbox: BBox, para: &Paragraph) -> bool {
    let size = para.font_size().0;
    !target_bbox.contains_with_margin(
        para.bbox,
        size * CAPTION_HORIZONTAL_OFFSET_RATIO,
        size * CAPTION_VERTICAL_OFFSET_RATIO,
    )
}

fn accept_caption(
    contents: &mut [LayoutNode],
    target: VisualTarget,
    prev_idx: Option<usize>,
    next_idx: Option<usize>,
) {
    let prev_prob = prev_idx.map_or(0.0, |i| node_caption_probability(&contents[i], target));
    let next_prob = next_idx.map_or(0.0, |i| node_caption_probability(&contents[i], target));
    let (best_prob, best_idx) = if prev_prob > next_prob {
        (prev_prob, prev_idx)
    } else {
        (next_prob, next_idx)
    };
    if best_prob >= CAPTION_PROBABILITY
        && let Some(idx) = best_idx
        && let LayoutNode::Paragraph(para) = &contents[idx]
    {
        let caption = Caption::from_paragraph(para.clone(), target.id);
        contents[idx] = LayoutNode::Caption(caption);
    }
}

fn node_caption_probability(node: &LayoutNode, target: VisualTarget) -> f32 {
    match node {
        LayoutNode::Paragraph(para) => {
            if target.is_table {
                table_caption_probability(para, target.page, target.bbox)
            } else {
                image_caption_probability(para, target.page, target.bbox)
            }
        }
        _ => 0.0,
    }
}

pub fn image_caption_probability(para: &Paragraph, image_page: PageIndex, image_bbox: BBox) -> f32 {
    let content_prob = caption_content_probability(para, false);
    let lines_prob = lines_number_caption_probability(para);
    let vertical_prob = caption_vertical_probability(para, image_page, image_bbox);
    let horizontal_prob = caption_horizontal_probability(para, image_bbox);
    let normal = vertical_prob * horizontal_prob * lines_prob + content_prob;

    let side = if content_prob > EPSILON {
        side_caption_horizontal_probability(para, image_bbox)
            * side_caption_vertical_probability(para, image_page, image_bbox)
            * side_caption_spacing_probability(para, image_bbox)
            * lines_prob
            + content_prob
    } else {
        0.0
    };
    normal.max(side).min(1.0)
}

pub fn table_caption_probability(para: &Paragraph, table_page: PageIndex, table_bbox: BBox) -> f32 {
    let prob = caption_vertical_probability(para, table_page, table_bbox)
        * caption_horizontal_probability(para, table_bbox)
        * lines_number_caption_probability(para)
        + caption_content_probability(para, true);
    prob.min(1.0)
}

fn lines_number_caption_probability(para: &Paragraph) -> f32 {
    let extra = para.lines.len().saturating_sub(1) as f32;
    (1.0 - CAPTION_PARAMS[7] * extra * extra).max(0.0)
}

fn caption_vertical_probability(
    para: &Paragraph,
    target_page: PageIndex,
    target_bbox: BBox,
) -> f32 {
    if para.page != para.last_page() || para.page != target_page {
        return 0.0;
    }
    let font_size = para.font_size().0;
    if font_size <= 0.0 {
        return 0.0;
    }
    if para.last_baseline().0 > target_bbox.top.0 + FLOATING_POINT_EPS {
        return uniform_probability(
            INTERVAL_BEFORE_IMAGE,
            (para.bbox.bottom.0 - target_bbox.top.0) / font_size,
            INTERVAL_STANDARD,
        );
    }
    if para.first_baseline().0 < target_bbox.bottom.0 - FLOATING_POINT_EPS {
        return uniform_probability(
            INTERVAL_AFTER_IMAGE,
            (target_bbox.bottom.0 - para.bbox.top.0) / font_size,
            INTERVAL_STANDARD,
        );
    }
    0.0
}

pub fn caption_horizontal_probability(para: &Paragraph, target_bbox: BBox) -> f32 {
    if box_contains_para(target_bbox, para) && are_strong_center_overlapping(para, target_bbox) {
        return CAPTION_PARAMS[0];
    }
    if box_contains_para(target_bbox, para) && are_center_overlapping(para, target_bbox) {
        return CAPTION_PARAMS[1];
    }
    if para_contains_box(para, target_bbox) && are_strong_center_overlapping(para, target_bbox) {
        return CAPTION_PARAMS[2];
    }
    if para_contains_box(para, target_bbox) && are_center_overlapping(para, target_bbox) {
        return CAPTION_PARAMS[3];
    }
    0.0
}

fn box_contains_para(target: BBox, para: &Paragraph) -> bool {
    let tol = WITH_TOLERANCE_FACTOR * para.font_size().0;
    para.bbox.left.0 + tol > target.left.0 && para.bbox.right.0 < target.right.0 + tol
}

fn para_contains_box(para: &Paragraph, target: BBox) -> bool {
    let tol = WITH_TOLERANCE_FACTOR * para.font_size().0;
    target.left.0 + tol > para.bbox.left.0 && target.right.0 < para.bbox.right.0 + tol
}

fn are_strong_center_overlapping(para: &Paragraph, target: BBox) -> bool {
    let tol = WITH_TOLERANCE_FACTOR * para.font_size().0;
    let text_center = para.bbox.center().0.0;
    let target_center = target.center().0.0;
    if text_center + tol > target.right.0 || text_center < target.left.0 + tol {
        return false;
    }
    if target_center + tol > para.bbox.right.0 || target_center < para.bbox.left.0 + tol {
        return false;
    }
    true
}

fn are_center_overlapping(para: &Paragraph, target: BBox) -> bool {
    let tol = WITH_TOLERANCE_FACTOR * para.font_size().0;
    let text_center = para.bbox.center().0.0;
    let target_center = target.center().0.0;
    (text_center + tol < target.right.0 && text_center > target.left.0 + tol)
        || (target_center + tol < para.bbox.right.0 && target_center > para.bbox.left.0 + tol)
}

fn side_caption_horizontal_probability(para: &Paragraph, target: BBox) -> f32 {
    if para.bbox.left.0 > target.right.0 || para.bbox.right.0 < target.left.0 {
        1.0
    } else {
        0.0
    }
}

fn side_caption_vertical_probability(
    para: &Paragraph,
    target_page: PageIndex,
    target: BBox,
) -> f32 {
    if para.page != para.last_page() || para.page != target_page {
        return 0.0;
    }
    if para.bbox.top.0 < target.top.0 - FLOATING_POINT_EPS
        && para.bbox.bottom.0 > target.bottom.0 + FLOATING_POINT_EPS
    {
        1.0
    } else {
        0.0
    }
}

fn side_caption_spacing_probability(para: &Paragraph, target: BBox) -> f32 {
    let font_size = para.font_size().0;
    if font_size <= 0.0 {
        return 0.0;
    }
    if para.bbox.left.0 > target.right.0 {
        return uniform_probability(
            INTERVAL_RIGHT_SIDE,
            (para.bbox.left.0 - target.right.0) / font_size,
            INTERVAL_STANDARD,
        );
    }
    if para.bbox.right.0 < target.left.0 {
        return uniform_probability(
            INTERVAL_LEFT_SIDE,
            (target.left.0 - para.bbox.right.0) / font_size,
            INTERVAL_STANDARD,
        );
    }
    0.0
}

pub fn caption_content_probability(para: &Paragraph, is_table: bool) -> f32 {
    let Some(first_line) = para.first_line() else {
        return 0.0;
    };
    let text = first_line.text();
    let trimmed = text.trim_start();
    if trimmed.is_empty() {
        return 0.0;
    }
    if let Some(prob) = match_chinese_caption(trimmed, is_table) {
        return prob;
    }
    match_english_caption(trimmed, is_table)
}

fn match_english_caption(trimmed: &str, is_table: bool) -> f32 {
    let word_end = trimmed.find(char::is_whitespace).unwrap_or(trimmed.len());
    let word = &trimmed[..word_end];
    let lower = word.to_ascii_lowercase();
    let matched = if is_table {
        matches!(lower.as_str(), "table" | "tab." | "tab")
    } else {
        matches!(lower.as_str(), "figure" | "image" | "fig." | "fig")
    };
    if !matched {
        return 0.0;
    }
    let rest = trimmed[word_end..].trim_start();
    let num_len = english_caption_label_len(rest);
    if !rest.is_empty() && num_len == 0 && !rest.starts_with([':', '.']) {
        return 0.0;
    }
    let after_num = rest[num_len..].trim_start();
    let (has_delim, after_delim) = match after_num.strip_prefix(['.', ':']) {
        Some(tail) => (true, tail.trim_start()),
        None => (false, after_num),
    };
    let mut prob = CAPTION_PARAMS[5];
    if num_len > 0 {
        prob += CAPTION_PARAMS[5];
    }
    if after_delim.is_empty() != has_delim {
        prob += CAPTION_PARAMS[5];
    }
    prob
}

fn english_caption_label_len(rest: &str) -> usize {
    let bytes = rest.as_bytes();
    if bytes.first().is_some_and(u8::is_ascii_digit) {
        return bytes.iter().take_while(|b| b.is_ascii_digit()).count();
    }
    let token_end = rest
        .find(|c: char| c.is_whitespace() || matches!(c, '.' | ':' | '-' | '–'))
        .unwrap_or(rest.len());
    let token = &rest[..token_end];
    if token.is_empty() {
        return 0;
    }
    let is_roman = token.len() <= 6
        && token
            .chars()
            .all(|c| matches!(c, 'I' | 'V' | 'X' | 'L' | 'C'));
    let is_appendix_num = token.len() <= 4
        && token.as_bytes()[0].is_ascii_uppercase()
        && token.as_bytes()[1..].iter().all(u8::is_ascii_digit)
        && (token.len() >= 2 || rest[token_end..].starts_with(['.', ':']));
    if is_roman || is_appendix_num {
        token_end
    } else {
        0
    }
}

fn match_chinese_caption(trimmed: &str, is_table: bool) -> Option<f32> {
    let prefixes: &[&str] = if is_table {
        &["附表", "图表", "表格", "续表", "表"]
    } else {
        &["附图", "插图", "图表", "图"]
    };
    let rest = prefixes.iter().find_map(|p| trimmed.strip_prefix(p))?;
    let after_space = rest.trim_start();
    let num_len = chinese_or_ascii_caption_number_len(after_space);
    if num_len == 0 {
        return None;
    }
    let after_num = after_space[num_len..].trim_start();
    let (has_delim, tail) = match after_num.strip_prefix(['.', ':', '：', '、']) {
        Some(t) => (true, t.trim_start()),
        None => (false, after_num),
    };
    let mut prob = CAPTION_PARAMS[5] * 2.0;
    if has_delim || tail.is_empty() || after_space[num_len..].starts_with(char::is_whitespace) {
        prob += CAPTION_PARAMS[5];
    }
    Some(prob)
}

pub(crate) fn is_figure_caption_text(trimmed: &str) -> bool {
    let trimmed = trimmed.trim_start();
    if trimmed.is_empty() {
        return false;
    }
    if !trimmed.starts_with("图表")
        && let Some(rest) = ["附图", "插图", "图"]
            .iter()
            .find_map(|p| trimmed.strip_prefix(p))
    {
        let after = rest.trim_start();
        if chinese_or_ascii_caption_number_len(after) > 0 {
            return true;
        }
    }
    let word_end = trimmed.find(char::is_whitespace).unwrap_or(trimmed.len());
    let lower = trimmed[..word_end].to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "figure" | "fig." | "fig" | "chart" | "image"
    ) {
        let rest = trimmed[word_end..].trim_start();
        if rest.bytes().next().is_some_and(|b| b.is_ascii_digit()) {
            let is_bare_decimal_metric = matches!(lower.as_str(), "image" | "chart")
                && !rest.contains(char::is_whitespace)
                && rest.split_once('.').is_some_and(|(_, frac)| {
                    frac.len() >= 2 && frac.bytes().all(|b| b.is_ascii_digit())
                });
            if !is_bare_decimal_metric {
                return true;
            }
        }
    }
    false
}

pub(crate) fn is_table_caption_text(text: &str) -> bool {
    let text = text.trim_start();
    for prefix in ["table ", "tab. ", "tab "] {
        if text
            .get(..prefix.len())
            .is_some_and(|s| s.eq_ignore_ascii_case(prefix))
            && chinese_or_ascii_caption_number_len(text[prefix.len()..].trim_start()) > 0
        {
            return true;
        }
    }
    ["图表", "续表", "附表", "表格", "表"].iter().any(|prefix| {
        text.strip_prefix(prefix)
            .is_some_and(|rest| chinese_or_ascii_caption_number_len(rest.trim_start()) > 0)
    })
}

pub(crate) fn is_table_footnote_marker_text(trimmed: &str) -> bool {
    let trimmed = trimmed.trim_start();
    let Some(first) = trimmed.chars().next() else {
        return false;
    };
    if matches!(first, '∗' | '†' | '‡' | '§' | '¶') {
        let rest = trimmed[first.len_utf8()..].trim_start();
        return rest.chars().count() >= 12
            && rest.chars().any(char::is_alphabetic)
            && rest.split_whitespace().count() >= 3;
    }
    if first == '*' {
        let rest = trimmed[1..].trim_start();
        return rest.chars().count() >= 16
            && rest.chars().next().is_some_and(char::is_alphabetic)
            && rest.split_whitespace().count() >= 4;
    }
    false
}

pub(crate) fn is_caption_or_note_text(trimmed: &str) -> bool {
    let trimmed = trimmed.trim_start();
    if trimmed.is_empty() {
        return false;
    }
    if is_figure_caption_text(trimmed) || is_table_footnote_marker_text(trimmed) {
        return true;
    }
    if trimmed.starts_with("图表") || trimmed.starts_with("续表") || trimmed.starts_with("附表")
    {
        return true;
    }
    if let Some(rest) = ["表格", "表"].iter().find_map(|p| trimmed.strip_prefix(p)) {
        let after = rest.trim_start();
        if chinese_or_ascii_caption_number_len(after) > 0
            || rest.starts_with([' ', '\t', ':', '：'])
        {
            return true;
        }
    }
    const CN_NOTES: &[&str] = &[
        "注：",
        "注:",
        "备注：",
        "备注:",
        "来源：",
        "来源:",
        "资料来源",
        "数据来源",
        "单位：",
        "单位:",
    ];
    if CN_NOTES.iter().any(|p| trimmed.starts_with(p)) {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    const EN_PREFIXES: &[&str] = &[
        "table ", "tab. ", "tab ", "figure ", "fig. ", "fig ", "chart ", "exhibit ", "note:",
        "notes:", "source:", "sources:",
    ];
    EN_PREFIXES.iter().any(|p| lower.starts_with(p))
}

fn chinese_or_ascii_caption_number_len(text: &str) -> usize {
    let bytes = text.as_bytes();
    if bytes.first().is_some_and(u8::is_ascii_digit) {
        let mut idx = 0;
        while idx < bytes.len()
            && (bytes[idx].is_ascii_digit() || matches!(bytes[idx], b'.' | b'-'))
        {
            idx += 1;
        }
        while idx > 0 && matches!(bytes[idx - 1], b'.' | b'-') {
            idx -= 1;
        }
        return idx;
    }
    const CN_NUMS: &str = "一二三四五六七八九十百零";
    text.chars()
        .take_while(|&c| CN_NUMS.contains(c))
        .map(char::len_utf8)
        .sum()
}

pub fn is_caption_first_child(caption: Option<BBox>, parent: Option<BBox>) -> bool {
    let (Some(caption), Some(parent)) = (caption, parent) else {
        return true;
    };
    let (cap_cx, cap_cy) = caption.center();
    let (par_cx, par_cy) = parent.center();
    if cap_cy.0 > parent.top.0 {
        true
    } else if cap_cy.0 < parent.bottom.0 {
        false
    } else if cap_cx.0 >= parent.left.0 && cap_cx.0 <= parent.right.0 {
        cap_cy.0 >= par_cy.0
    } else {
        cap_cx.0 < par_cx.0
    }
}

pub fn caption_bbox_for_node(node: &LayoutNode) -> BBox {
    node.bbox()
}
