use super::{filter::FilteredPage, line};
use crate::model::{LayoutConfig, LayoutNode, Paragraph, StyledSpan};
use std::collections::{HashMap, HashSet};

/// Preserve one linked document notice, outside table inference. Require both
/// repeated link identity and an explicit parenthesized status abbreviation;
/// repeated websites, page numbers and ordinary running titles are not notices.
pub(super) fn extract(
    pages: &mut [FilteredPage],
    config: &LayoutConfig,
) -> Vec<(usize, LayoutNode)> {
    let mut groups: HashMap<String, Vec<(usize, Vec<&StyledSpan>)>> = HashMap::new();
    for (slot, page) in pages.iter().enumerate() {
        let mut linked: HashMap<&str, Vec<&StyledSpan>> = HashMap::new();
        for span in &page.spans {
            if let Some(uri) = span.uri.as_deref().or_else(|| {
                page.links
                    .iter()
                    .find(|link| link.bbox.contains_center_of(span.bbox))
                    .map(|link| link.uri.as_str())
            }) {
                linked.entry(uri).or_default().push(span);
            }
        }
        for (uri, spans) in linked {
            groups
                .entry(uri.to_owned())
                .or_default()
                .push((slot, spans));
        }
    }
    let mut remove = HashSet::new();
    let mut notices = Vec::new();
    for (uri, occurrences) in groups {
        if occurrences.len() < 3 {
            continue;
        }
        let Some((slot, spans)) = occurrences
            .iter()
            .find(|(_, spans)| has_status_abbreviation(spans))
        else {
            continue;
        };
        if occurrences
            .iter()
            .filter(|(_, spans)| has_status_abbreviation(spans))
            .count()
            < 3
        {
            continue;
        }
        let lines = line::process_text_lines(
            pages[*slot].page,
            spans.iter().map(|span| (*span).clone()).collect(),
            &[],
            &[],
            config,
        );
        if let Some(para) = Paragraph::from_lines(lines) {
            notices.push((*slot, LayoutNode::Paragraph(para)));
            remove.insert(uri);
        }
    }
    for page in pages {
        page.spans.retain(|s| {
            let uri = s.uri.as_deref().or_else(|| {
                page.links
                    .iter()
                    .find(|link| link.bbox.contains_center_of(s.bbox))
                    .map(|link| link.uri.as_str())
            });
            uri.is_none_or(|uri| !remove.contains(uri))
        });
    }
    notices.sort_by_key(|(slot, _)| *slot);
    notices
}

fn has_status_abbreviation(spans: &[&StyledSpan]) -> bool {
    let text: String = spans.iter().map(|s| s.text.as_str()).collect();
    if text.chars().filter(|c| c.is_alphabetic()).count() < 10 {
        return false;
    }
    let Some((_, suffix)) = text.split_once(['(', '（']) else {
        return false;
    };
    let token = suffix.split([')', '）']).next().unwrap_or("").trim();
    (2..=10).contains(&token.len()) && token.bytes().all(|c| c.is_ascii_uppercase())
}
