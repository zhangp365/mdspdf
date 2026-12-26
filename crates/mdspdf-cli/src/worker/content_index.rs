use mdspdf_core::{DocumentIndex, DocumentPageLocation, LineRange, MarkdownIndexEntries};
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct MarkdownIndex {
    entries: MarkdownIndexEntries,
    pages: BTreeMap<u32, Vec<LineRange>>,
}

impl MarkdownIndex {
    pub fn record(
        &mut self,
        page: u32,
        lines: Option<LineRange>,
        leading_newlines: usize,
        index: Option<MarkdownIndexEntries>,
    ) {
        self.pages.entry(page).or_default();
        let Some(lines) = lines else { return };
        let Some(mut index) = index else {
            self.pages.entry(page).or_default().push(lines);
            return;
        };
        let absolute =
            |relative: usize| lines.start_line + relative.saturating_sub(1 + leading_newlines);
        index.headings.retain_mut(|heading| {
            let normalized = heading
                .text
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            if !is_meaningful_heading(&normalized) {
                return false;
            }
            heading.text = normalized;
            heading.line = absolute(heading.line);
            true
        });
        let mut next = lines.start_line;
        let mut own = Vec::new();
        for table in &mut index.tables {
            table.lines.start_line = absolute(table.lines.start_line);
            table.lines.end_line = absolute(table.lines.end_line);
            table.caption = table.caption.as_deref().and_then(clean_table_caption);
            if table.caption.is_none() {
                let previous = index
                    .headings
                    .partition_point(|heading| heading.line < table.lines.start_line);
                table.caption = previous
                    .checked_sub(1)
                    .and_then(|i| index.headings.get(i))
                    .filter(|heading| {
                        table.lines.start_line - heading.line <= 8
                            && heading.text.chars().any(char::is_alphabetic)
                    })
                    .map(|heading| truncate_caption(&heading.text, MAX_TABLE_CAPTION_CHARS));
            }
            for continuation in &mut table.continuation {
                let start_line = absolute(continuation.lines.start_line);
                let end_line = absolute(continuation.lines.end_line);
                continuation.lines = LineRange {
                    start_line,
                    end_line,
                };
                self.pages
                    .entry(continuation.page)
                    .or_default()
                    .push(continuation.lines);
                if next < start_line {
                    own.push(LineRange {
                        start_line: next,
                        end_line: start_line - 1,
                    });
                }
                next = end_line + 1;
            }
        }
        if next <= lines.end_line {
            own.push(LineRange {
                start_line: next,
                end_line: lines.end_line,
            });
        }
        self.pages.entry(page).or_default().extend(own);
        self.entries.headings.extend(index.headings);
        self.entries.tables.extend(index.tables);
    }

    pub fn finish(self) -> DocumentIndex {
        let pages = self
            .pages
            .into_iter()
            .map(|(page, mut ranges)| {
                ranges.sort_unstable_by_key(|span| span.start_line);
                let mut merged: Vec<LineRange> = Vec::new();
                for range in ranges {
                    if let Some(last) = merged.last_mut()
                        && range.start_line <= last.end_line + 1
                    {
                        last.end_line = last.end_line.max(range.end_line);
                    } else {
                        merged.push(range);
                    }
                }
                DocumentPageLocation {
                    page,
                    start_line: merged.first().map(|range| range.start_line),
                    end_line: merged.last().map(|range| range.end_line),
                    ranges: if merged.len() > 1 { merged } else { Vec::new() },
                }
            })
            .collect();
        DocumentIndex {
            pages,
            entries: self.entries,
        }
    }
}

fn is_cjk(ch: char) -> bool {
    matches!(
        ch as u32,
        0x3040..=0x30FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xAC00..=0xD7AF
            | 0xF900..=0xFAFF
    )
}

fn is_meaningful_heading(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return false;
    }
    let mut non_ws = 0usize;
    let mut alpha = 0usize;
    let mut upper_alpha = 0usize;
    let mut alnum = 0usize;
    let mut cjk = 0usize;
    let mut max_alpha_run = 0usize;
    let mut cur_alpha_run = 0usize;
    let mut repeat_punct_run = 0usize;
    let mut prev_punct: Option<char> = None;
    for ch in trimmed.chars() {
        if ch.is_whitespace() {
            cur_alpha_run = 0;
            prev_punct = None;
            continue;
        }
        if matches!(ch, '<' | '>' | '\\' | '|') {
            return false;
        }
        non_ws += 1;
        if is_cjk(ch) {
            cjk += 1;
            alpha += 1;
            alnum += 1;
            cur_alpha_run += 1;
            max_alpha_run = max_alpha_run.max(cur_alpha_run);
            prev_punct = None;
        } else if ch.is_alphabetic() {
            alpha += 1;
            if ch.is_uppercase() {
                upper_alpha += 1;
            }
            alnum += 1;
            cur_alpha_run += 1;
            max_alpha_run = max_alpha_run.max(cur_alpha_run);
            prev_punct = None;
        } else if ch.is_numeric() {
            alnum += 1;
            cur_alpha_run = 0;
            prev_punct = None;
        } else {
            cur_alpha_run = 0;
            if prev_punct == Some(ch) {
                repeat_punct_run += 1;
            } else {
                prev_punct = Some(ch);
                repeat_punct_run = 1;
            }
            if repeat_punct_run >= 4 && matches!(ch, '.' | ',' | '_' | '-' | '\'') {
                return false;
            }
        }
    }
    if cjk > 0 {
        return cjk >= 2 || (cjk == 1 && alnum >= 2);
    }
    if alpha <= 2 && alnum == alpha && upper_alpha != alpha {
        return false;
    }
    // Non-CJK: require at least 2 letters, a contiguous >=2-letter word, and mostly alphanumeric.
    alpha >= 2 && max_alpha_run >= 2 && alnum * 2 >= non_ws
}

const MAX_TABLE_CAPTION_CHARS: usize = 120;

fn clean_table_caption(raw: &str) -> Option<String> {
    let normalized = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if normalized.is_empty() {
        return None;
    }
    if is_explicit_table_label(&normalized) {
        return Some(truncate_caption(&normalized, MAX_TABLE_CAPTION_CHARS));
    }
    // Reject long or multi-sentence body paragraphs mis-linked as table captions so
    // the caller can fall back to the nearest heading instead of bloating JSON output.
    if normalized.chars().count() > MAX_TABLE_CAPTION_CHARS || has_multiple_sentences(&normalized) {
        return None;
    }
    Some(normalized)
}

fn is_explicit_table_label(text: &str) -> bool {
    let trimmed = text.trim_start();
    if trimmed.starts_with('表') {
        return true;
    }
    let Some(first) = trimmed.split_whitespace().next() else {
        return false;
    };
    let head = first.trim_end_matches(['.', ':', '-', '–', '—']);
    head.eq_ignore_ascii_case("table") || head.eq_ignore_ascii_case("tbl")
}

fn has_multiple_sentences(text: &str) -> bool {
    let has_cjk_split = text
        .find('。')
        .is_some_and(|idx| !text[idx + '。'.len_utf8()..].trim().is_empty());
    has_cjk_split || text.contains(". ")
}

fn truncate_caption(text: &str, max_chars: usize) -> String {
    let normalized = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let char_count = normalized.chars().count();
    if char_count <= max_chars {
        return normalized;
    }
    let keep = max_chars.saturating_sub(3);
    let prefix: String = normalized.chars().take(keep).collect();
    let clipped = prefix
        .rfind(char::is_whitespace)
        .filter(|&pos| pos >= prefix.len() / 2)
        .map_or(prefix.as_str(), |pos| &prefix[..pos])
        .trim_end();
    format!("{clipped}...")
}

#[cfg(test)]
mod tests {
    use super::*;
    use mdspdf_core::{HeadingLocation, TableLocation};

    #[test]
    fn rejects_long_body_paragraph_caption_and_falls_back_to_heading() {
        let mut index = MarkdownIndex::default();
        let body_prose = "Noninterest expense declined $3.6 billion (2.4 percent) from the previous quarter due to the reduction of nonrecurring expenses incurred by large banks. Salaries and employee benefits also decreased $3.1 billion.";
        index.record(
            2,
            Some(LineRange {
                start_line: 39,
                end_line: 84,
            }),
            0,
            Some(MarkdownIndexEntries {
                headings: vec![HeadingLocation {
                    level: 2,
                    text: "QUARTERLY PERFORMANCE SUMMARY".into(),
                    page: 2,
                    line: 12,
                }],
                tables: vec![TableLocation {
                    page: 2,
                    lines: LineRange {
                        start_line: 15,
                        end_line: 34,
                    },
                    caption: Some(body_prose.into()),
                    continuation: Vec::new(),
                }],
            }),
        );
        let doc = index.finish();
        assert_eq!(
            doc.entries.tables[0].caption.as_deref(),
            Some("QUARTERLY PERFORMANCE SUMMARY")
        );
    }

    #[test]
    fn keeps_and_truncates_explicit_table_caption() {
        let long_table = format!(
            "Table I-A. {}",
            "Selected Indicators for FDIC-Insured Institutions Across Regions ".repeat(3)
        );
        let cleaned = clean_table_caption(&long_table).expect("explicit table caption is kept");
        assert!(cleaned.starts_with("Table I-A."));
        assert!(cleaned.ends_with("..."));
        assert!(cleaned.chars().count() <= MAX_TABLE_CAPTION_CHARS);
    }

    #[test]
    fn keeps_short_single_phrase_caption_and_cjk_table_label() {
        assert_eq!(
            clean_table_caption("Summary of Quarterly Results").as_deref(),
            Some("Summary of Quarterly Results")
        );
        assert_eq!(
            clean_table_caption("表 1-1 季度核心财务指标汇总").as_deref(),
            Some("表 1-1 季度核心财务指标汇总")
        );
    }

    #[test]
    fn filters_ocr_noise_headings_while_preserving_real_headings() {
        assert!(!is_meaningful_heading("9"));
        assert!(!is_meaningful_heading("o"));
        assert!(!is_meaningful_heading("° _"));
        assert!(!is_meaningful_heading("-7--o_"));
        assert!(!is_meaningful_heading("_ ,oo/ \\"));
        assert!(!is_meaningful_heading("U\nE\n0"));
        assert!(!is_meaningful_heading(", 1...... , , I. ,,,,,_ , l., ...."));
        assert!(!is_meaningful_heading("Y"));
        assert!(!is_meaningful_heading("Io"));
        assert!(!is_meaningful_heading("Cj"));
        assert!(!is_meaningful_heading("ooOC><S"));
        assert!(is_meaningful_heading("II"));
        assert!(is_meaningful_heading("NOTE"));
        assert!(is_meaningful_heading("SUMMARY"));
        assert!(is_meaningful_heading("Chart 4"));
        assert!(is_meaningful_heading("Table I-B. Selected Indicators"));
        assert!(is_meaningful_heading("附录"));
        assert!(is_meaningful_heading("表1"));
    }
}
