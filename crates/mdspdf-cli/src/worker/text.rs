use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

pub(super) fn plain_text(markdown: &str) -> String {
    let mut output = String::new();
    let mut cell = 0usize;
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
            Event::Html(html) | Event::InlineHtml(html) => html_text(&html, &mut output),
            Event::Rule => output.push('\n'),
            _ => (),
        }
    }
    output.trim().to_owned()
}

fn html_text(html: &str, output: &mut String) {
    let mut rest = html;
    while let Some(start) = rest.find('<') {
        output.push_str(&rest[..start]);
        let Some(end) = rest[start..].find('>') else {
            return;
        };
        let tag = rest[start + 1..start + end].trim().to_ascii_lowercase();
        if matches!(tag.as_str(), "/td" | "/th") {
            output.push('\t');
        }
        if matches!(tag.as_str(), "/tr" | "/p" | "br" | "br/" | "br /") {
            if output.ends_with('\t') {
                output.pop();
            }
            output.push('\n');
        }
        rest = &rest[start + end + 1..];
    }
    output.push_str(rest);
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
}
