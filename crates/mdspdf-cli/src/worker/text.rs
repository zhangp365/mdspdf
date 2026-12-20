use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

/// One-based physical line and byte column in the written text. A form feed
/// separates pages without adding a newline, so two pages can share a line.
#[derive(Clone, Copy)]
pub(super) struct Position {
    pub line: usize,
    pub column: usize,
}

impl Default for Position {
    fn default() -> Self {
        Self { line: 1, column: 1 }
    }
}

impl Position {
    pub fn advance(&mut self, text: &str) {
        if let Some((lines, tail)) = text.rsplit_once('\n') {
            self.line += 1 + lines.bytes().filter(|&byte| byte == b'\n').count();
            self.column = 1 + tail.len();
        } else {
            self.column += text.len();
        }
    }
}

#[derive(Default)]
struct HtmlTextState {
    in_table: bool,
    in_cell: bool,
}

pub(super) fn plain_text(markdown: &str) -> String {
    let mut output = String::new();
    let mut cell = 0usize;
    let mut html_state = HtmlTextState::default();
    for event in Parser::new_ext(
        markdown,
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH,
    ) {
        match event {
            Event::Text(text)
            | Event::Code(text)
            | Event::InlineMath(text)
            | Event::DisplayMath(text) => output.push_str(&text),
            Event::SoftBreak | Event::HardBreak => output.push('\n'),
            Event::Start(Tag::TableHead | Tag::TableRow) => cell = 0,
            Event::Start(Tag::TableCell) => {
                if cell > 0 {
                    output.push('\t');
                }
                cell += 1;
            }
            Event::End(
                TagEnd::TableHead
                | TagEnd::TableRow
                | TagEnd::Paragraph
                | TagEnd::Heading(_)
                | TagEnd::CodeBlock
                | TagEnd::Item,
            ) => {
                if !output.ends_with('\n') {
                    output.push('\n');
                }
            }
            Event::Html(html) | Event::InlineHtml(html) => {
                html_text(&html, &mut output, &mut html_state);
            }
            Event::Rule => output.push('\n'),
            _ => (),
        }
    }
    output.trim().to_owned()
}

pub(crate) fn strip_html_tags(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(start) = rest.find('<') {
        decode_html_entities(&rest[..start], &mut out);
        let Some(end) = rest[start..].find('>') else {
            return out;
        };
        rest = &rest[start + end + 1..];
    }
    decode_html_entities(rest, &mut out);
    out
}

pub(crate) fn decode_html_entities(text: &str, output: &mut String) {
    if !text.contains('&') {
        output.push_str(text);
        return;
    }
    let mut rest = text;
    while let Some(amp) = rest.find('&') {
        output.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        if let Some(semi) = after.find(';')
            && semi <= 10
            && let Some(decoded) = resolve_entity(&after[..semi])
        {
            output.push(decoded);
            rest = &after[semi + 1..];
            continue;
        }
        output.push('&');
        rest = after;
    }
    output.push_str(rest);
}

fn resolve_entity(entity: &str) -> Option<char> {
    match entity {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        "nbsp" => Some(' '),
        _ => {
            let num = entity.strip_prefix('#')?;
            let code = if let Some(hex) = num.strip_prefix('x').or_else(|| num.strip_prefix('X')) {
                u32::from_str_radix(hex, 16).ok()?
            } else {
                num.parse::<u32>().ok()?
            };
            char::from_u32(code)
        }
    }
}

fn html_text(html: &str, output: &mut String, state: &mut HtmlTextState) {
    let mut rest = html;
    while let Some(start) = rest.find('<') {
        push_html_chunk(&rest[..start], output, state);
        let Some(end) = rest[start..].find('>') else {
            return;
        };
        let raw_tag = rest[start + 1..start + end].trim();
        let tag_name = html_tag_name(raw_tag);
        apply_html_tag(&tag_name, output, state);
        rest = &rest[start + end + 1..];
    }
    push_html_chunk(rest, output, state);
}

fn push_html_chunk(chunk: &str, output: &mut String, state: &HtmlTextState) {
    if chunk.is_empty() {
        return;
    }
    if state.in_table && !state.in_cell && chunk.trim().is_empty() {
        return;
    }
    decode_html_entities(chunk, output);
}

fn html_tag_name(raw_tag: &str) -> String {
    let trimmed = raw_tag.trim_end_matches('/').trim();
    trimmed
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
}

fn apply_html_tag(tag: &str, output: &mut String, state: &mut HtmlTextState) {
    match tag {
        "table" => state.in_table = true,
        "/table" => {
            state.in_table = false;
            state.in_cell = false;
            if !output.is_empty() && !output.ends_with('\n') {
                output.push('\n');
            }
        }
        "td" | "th" => state.in_cell = true,
        "/td" | "/th" => {
            state.in_cell = false;
            output.push('\t');
        }
        "/tr" | "/p" => {
            state.in_cell = false;
            if output.ends_with('\t') {
                output.pop();
            }
            if !output.is_empty() && !output.ends_with('\n') {
                output.push('\n');
            }
        }
        "br" => {
            if output.ends_with('\t') {
                output.pop();
            }
            output.push('\n');
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_marks_and_keeps_table_cells() {
        let text = plain_text(
            "# Heading\n\n**bold** [link](https://example.com)\n\n| A | B |\n|---|---|\n| x | y |\n",
        );
        assert_eq!(text, "Heading\nbold link\nA\tB\nx\ty");
    }

    #[test]
    fn degrades_merged_html_table_with_entities_and_line_breaks_cleanly() {
        let md = "\
<table>
<thead>
<tr><th rowspan=\"2\">区域</th><th colspan=\"2\">2024年度</th></tr>
<tr><th>收入</th><th>利润</th></tr>
</thead>
<tbody>
<tr><td rowspan=\"2\">华东区</td><td>520.0</td><td>110.5</td></tr>
<tr><td>480.0<br>含税 &amp; 费 &lt;1%&gt;</td><td>96.2</td></tr>
</tbody>
</table>
";
        assert_eq!(
            plain_text(md),
            "区域\t2024年度\n收入\t利润\n华东区\t520.0\t110.5\n480.0\n含税 & 费 <1%>\t96.2"
        );
    }

    #[test]
    fn strips_tags_and_decodes_entities_for_language_detection() {
        let stripped =
            strip_html_tags("<th rowspan=\"2\" colspan=\"3\">中文 &amp; 合同</th><td>100</td>");
        assert_eq!(stripped, "中文 & 合同100");
    }
}
