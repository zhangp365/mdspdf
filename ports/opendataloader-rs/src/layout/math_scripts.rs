use crate::model::{TextFormat, TextLine};

/// Attach a detached small math label using glyph geometry, before paragraph
/// and heading inference. No dictionary of variable names is involved.
pub(super) fn attach(lines: &mut Vec<TextLine>) {
    let mut attachments = Vec::new();
    for (index, candidate) in lines.iter().enumerate() {
        if candidate.spans.iter().any(|s| s.render_mode.is_invisible()) {
            continue;
        }
        if candidate
            .spans
            .iter()
            .flat_map(|s| s.text.chars())
            .filter(|c| !c.is_whitespace())
            .count()
            > 8
            || candidate
                .spans
                .iter()
                .any(|s| s.text.chars().any(|c| !c.is_alphanumeric()))
        {
            continue;
        }
        let mut best = None;
        for (target, line) in lines.iter().enumerate() {
            if target == index {
                continue;
            }
            for span in &line.spans {
                if span.render_mode.is_invisible() {
                    continue;
                }
                let math = super::line::is_math_font_name(&span.font_name)
                    || span.format != TextFormat::Normal;
                if !math
                    || span.text.chars().count() > 12
                    || candidate.font_size.0 > span.font_size.0 * 0.86
                {
                    continue;
                }
                let dy = span.baseline.0 - candidate.baseline.0;
                let gap = candidate.bbox.left.0 - span.bbox.right.0;
                if dy <= span.font_size.0 * 0.08
                    || dy > span.font_size.0 * 1.25
                    || gap < -span.font_size.0 * 0.5
                    || gap > span.font_size.0 * 0.7
                {
                    continue;
                }
                let score = gap.abs() + dy * 0.4;
                if best.is_none_or(|(_, previous)| score < previous) {
                    best = Some((target, score));
                }
            }
        }
        if let Some((target, _)) = best {
            attachments.push((index, target));
        }
    }
    // A script may itself have been a proposed host. Do not create cycles or
    // discard its contents: resolve the attachment chain to the surviving host.
    let mut removed = vec![false; lines.len()];
    for &(index, target) in &attachments {
        let mut root = target;
        let mut steps = 0;
        while let Some(&(_, next)) = attachments.iter().find(|&&(source, _)| source == root) {
            root = next;
            steps += 1;
            if steps > attachments.len() {
                break;
            }
        }
        if root == index || steps > attachments.len() {
            continue;
        }
        let mut spans = std::mem::take(&mut lines[index].spans);
        for span in &mut spans {
            span.format = TextFormat::Subscript;
        }
        for span in spans {
            lines[root].push_span(span);
        }
        removed[index] = true;
    }
    let mut index = 0;
    lines.retain(|_| {
        let keep = !removed[index];
        index += 1;
        keep
    });
}
