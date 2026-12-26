use super::{GroupedLine, caption, is_body_prose, is_cjk_character, is_prose_sentence};
use crate::model::BBox;

pub(super) struct ProtectedTextRegions {
    pub multi_line_prose: Vec<BBox>,
    pub single_line_prose: Vec<BBox>,
    pub headings: Vec<BBox>,
}

impl ProtectedTextRegions {
    pub(super) fn all_prose(&self) -> impl Iterator<Item = BBox> + '_ {
        self.multi_line_prose
            .iter()
            .copied()
            .chain(self.single_line_prose.iter().copied())
    }

    pub(super) fn all(&self) -> impl Iterator<Item = BBox> + '_ {
        self.all_prose().chain(self.headings.iter().copied())
    }

    pub(super) fn overlaps_hard_protected(&self, bbox: BBox, min_ratio: f32) -> bool {
        self.multi_line_prose
            .iter()
            .copied()
            .chain(self.headings.iter().copied())
            .any(|protected| protected.intersection_percent(bbox) > min_ratio)
    }
}

pub(super) fn collect_protected_regions(lines: &[GroupedLine]) -> ProtectedTextRegions {
    let multi_line_prose = consecutive_prose_blocks(lines);
    let mut single_line_prose = Vec::new();
    let mut note_baseline: Option<f32> = None;
    for line in lines {
        let text = line.text.trim();
        if caption::is_source_or_note_line(text)
            || note_baseline.is_some_and(|y| (y - line.baseline).abs() <= 16.0)
        {
            note_baseline = Some(line.baseline);
            continue;
        }
        note_baseline = None;
        if (!line.is_bold || is_prose_sentence(text))
            && line.bbox.width().0 >= line.font_size * 12.0
            && is_body_prose(text)
        {
            single_line_prose.push(line.bbox);
        }
    }
    let headings = collect_page_heading_regions(lines);
    ProtectedTextRegions {
        multi_line_prose,
        single_line_prose,
        headings,
    }
}

pub(super) fn estimate_page_body_font_size(lines: &[GroupedLine]) -> f32 {
    let mut weighted: Vec<(f32, usize)> = Vec::new();
    for line in lines {
        if line.font_size < 6.0 {
            continue;
        }
        let weight = line.text.chars().filter(|c| !c.is_whitespace()).count();
        if weight > 0 {
            weighted.push((line.font_size, weight));
        }
    }
    if weighted.is_empty() {
        return 10.0;
    }
    weighted.sort_by(|a, b| a.0.total_cmp(&b.0));
    let total: usize = weighted.iter().map(|(_, w)| *w).sum();
    let half = total / 2;
    let mut acc = 0usize;
    for (size, weight) in weighted {
        acc += weight;
        if acc >= half {
            return size;
        }
    }
    10.0
}

fn collect_page_heading_regions(lines: &[GroupedLine]) -> Vec<BBox> {
    let body_font = estimate_page_body_font_size(lines);
    let mut headings = Vec::new();
    for line in lines {
        if is_protected_page_heading(line, body_font) {
            headings.push(line.bbox);
        }
    }
    headings
}

pub(super) fn is_protected_page_heading(line: &GroupedLine, body_font: f32) -> bool {
    let trimmed = line.text.trim();
    if trimmed.is_empty()
        || caption::is_figure_caption_text(trimmed)
        || caption::is_table_caption_text(trimmed)
        || caption::is_source_or_note_line(trimmed)
    {
        return false;
    }
    let non_space = trimmed.chars().filter(|c| !c.is_whitespace()).count();
    let letters = trimmed
        .chars()
        .filter(|&c| c.is_alphabetic() || is_cjk_character(c))
        .count();
    if non_space < 8 || letters * 2 < non_space {
        return false;
    }
    let is_large_title = line.font_size >= (body_font * 1.35).max(14.5);
    let is_numbered_section = has_section_heading_prefix(trimmed)
        && ((line.font_size >= (body_font * 1.12).max(11.0))
            || (line.is_bold && line.font_size >= body_font * 1.05));
    is_large_title || is_numbered_section
}

pub(super) fn has_section_heading_prefix(text: &str) -> bool {
    let trimmed = text.trim_start();
    if trimmed.starts_with([
        '第', '一', '二', '三', '四', '五', '六', '七', '八', '九', '十',
    ]) && (trimmed.contains('章') || trimmed.contains('节') || trimmed.contains('、'))
    {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("chapter ") || lower.starts_with("section ") {
        return true;
    }
    let bytes = trimmed.as_bytes();
    let mut idx = 0;
    while idx < bytes.len() && (bytes[idx].is_ascii_digit() || bytes[idx] == b'.') {
        idx += 1;
    }
    idx >= 2
        && bytes[0].is_ascii_digit()
        && bytes[..idx].contains(&b'.')
        && trimmed[idx..].starts_with(char::is_whitespace)
        && trimmed[idx..]
            .trim_start()
            .chars()
            .next()
            .is_some_and(char::is_alphabetic)
}

struct ProseRun {
    bbox: BBox,
    baseline: f32,
    font_size: f32,
    is_bold: bool,
    lines: usize,
    cjk_chars: usize,
    total_chars: usize,
    has_punctuation: bool,
}

pub(super) fn consecutive_prose_blocks(lines: &[GroupedLine]) -> Vec<BBox> {
    let mut runs: Vec<ProseRun> = Vec::new();
    let mut note_baseline: Option<f32> = None;
    for line in lines {
        let trimmed = line.text.trim();
        if caption::is_source_or_note_line(trimmed)
            || note_baseline.is_some_and(|y| (y - line.baseline).abs() <= 16.0)
        {
            note_baseline = Some(line.baseline);
            continue;
        }
        note_baseline = None;
        if !is_prose_run_candidate(line, trimmed) {
            continue;
        }
        append_to_prose_runs(&mut runs, line, trimmed);
    }
    runs.into_iter()
        .filter(is_confirmed_prose_run)
        .map(|run| run.bbox)
        .collect()
}

fn is_prose_run_candidate(line: &GroupedLine, trimmed: &str) -> bool {
    if trimmed.is_empty()
        || caption::is_figure_caption_text(trimmed)
        || caption::is_table_caption_text(trimmed)
        || line.bbox.width().0 < line.font_size * 5.0
    {
        return false;
    }
    let non_space = trimmed.chars().filter(|c| !c.is_whitespace()).count();
    let cjk = trimmed.chars().filter(|&c| is_cjk_character(c)).count();
    let alpha = trimmed.chars().filter(|c| c.is_alphabetic()).count();
    let words = trimmed.split_whitespace().count();
    let cjk_ok = !line.is_bold && cjk >= 6 && cjk * 2 >= non_space;
    let latin_ok = non_space >= 14 && alpha * 10 >= non_space * 6 && words >= 3;
    cjk_ok || latin_ok
}

fn append_to_prose_runs(runs: &mut Vec<ProseRun>, line: &GroupedLine, trimmed: &str) {
    let cjk = trimmed.chars().filter(|&c| is_cjk_character(c)).count();
    let non_space = trimmed.chars().filter(|c| !c.is_whitespace()).count();
    let has_punct = trimmed.contains(['.', ',', ';', '?', '!', '，', '。', '；', '！', '？']);
    if let Some(run) = runs.iter_mut().find(|r| {
        let gap = r.baseline - line.baseline;
        gap > 0.0
            && gap <= line.font_size.max(r.font_size) * 2.2
            && (r.bbox.left.0 - line.bbox.left.0).abs() <= line.font_size * 1.5
            && (r.font_size - line.font_size).abs() <= 1.2
            && r.is_bold == line.is_bold
    }) {
        run.baseline = line.baseline;
        run.bbox = run.bbox.union(line.bbox);
        run.lines += 1;
        run.cjk_chars += cjk;
        run.total_chars += non_space;
        run.has_punctuation |= has_punct;
    } else {
        runs.push(ProseRun {
            bbox: line.bbox,
            baseline: line.baseline,
            font_size: line.font_size,
            is_bold: line.is_bold,
            lines: 1,
            cjk_chars: cjk,
            total_chars: non_space,
            has_punctuation: has_punct,
        });
    }
}

fn is_confirmed_prose_run(run: &ProseRun) -> bool {
    if !run.has_punctuation {
        return false;
    }
    let cjk_prose = run.lines >= 3 && run.cjk_chars >= 30;
    let multi_line_prose = run.lines >= 2 && run.total_chars >= 75;
    cjk_prose || multi_line_prose
}
