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
        for heading in &mut index.headings {
            heading.line = absolute(heading.line);
        }
        let mut next = lines.start_line;
        let mut own = Vec::new();
        for table in &mut index.tables {
            table.lines.start_line = absolute(table.lines.start_line);
            table.lines.end_line = absolute(table.lines.end_line);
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
                    .map(|heading| heading.text.clone());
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
