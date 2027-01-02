pub(crate) mod metadata;
use crate::{
    layout::{
        table::bordered::repeated_margin_header_rows,
        text_utils::{
            HyphenAction, HyphenationPolicy, is_cjk_ideograph, is_cjk_punctuation,
            is_monospace_code_lines, last_word_token, leading_word_token,
            should_join_without_space,
        },
    },
    model::{
        Caption, HeaderFooter, Heading, HiddenTextAudit, LayoutDocument, LayoutNode, LayoutPage,
        ListBlock, ListItem, NodeId, NumberingStyle, PageIndex, Paragraph, Table, TableCell,
        TextFormat, TextLine, is_pdf_whitespace,
    },
};
use metadata::{Captions, preceding_table_title};
pub use metadata::{HeadingLocation, ImageItem, ImageKind, PageMarkdownIndex, TableLocation};
use std::{
    collections::{HashMap, HashSet},
    fmt::Write as _,
};

const LIST_SEPARATOR_MD: &str = "<!-- -->";
const FILTERED_EMPTY_MIN_VISIBLE_CHARS: usize = 20;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TableRenderMode {
    #[default]
    Auto,
    AlwaysGfm,
    AlwaysHtml,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MarkdownConfig {
    pub table_mode: TableRenderMode,
    pub include_header_footer: bool,
    pub include_links: bool,
    pub emit_inline_emphasis: bool,
    pub keep_line_breaks: bool,
    pub image_link_prefix: Option<String>,
    pub collect_index: bool,
    pub collect_images: bool,
    pub label_images: bool,
}

impl Default for MarkdownConfig {
    fn default() -> Self {
        Self {
            table_mode: TableRenderMode::Auto,
            include_header_footer: false,
            include_links: true,
            emit_inline_emphasis: true,
            keep_line_breaks: false,
            image_link_prefix: None,
            collect_index: false,
            collect_images: false,
            label_images: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageOutput {
    pub page: PageIndex,
    pub markdown: String,
    pub needs_ocr: bool,
    pub has_encoding_issues: bool,
    pub has_ocr_text_layer: bool,
    pub has_vector_outlined_text: bool,
    pub has_filtered_empty_output: bool,
    pub is_visual_only: bool,
    pub has_inline_image: bool,
    pub has_dense_math: bool,
    pub hidden_text: HiddenTextAudit,
    pub index: Option<PageMarkdownIndex>,
    pub images: Vec<ImageItem>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocumentOutput {
    pub page_count: u32,
    pub pages: Vec<PageOutput>,
    pub has_encoding_issues: bool,
}

impl DocumentOutput {
    pub fn pages_needing_ocr(&self) -> Vec<PageIndex> {
        self.pages
            .iter()
            .filter(|page| page.needs_ocr)
            .map(|page| page.page)
            .collect()
    }

    pub fn pages_needing_ocr_one_based(&self) -> Vec<u32> {
        self.pages
            .iter()
            .filter(|page| page.needs_ocr)
            .map(|page| page.page.one_based())
            .collect()
    }

    pub fn combined_markdown(&self) -> String {
        let mut out = String::new();
        for page in &self.pages {
            if page.needs_ocr && !page.has_inline_image {
                continue;
            }
            let trimmed = page.markdown.trim();
            if trimmed.is_empty() {
                continue;
            }
            if !out.is_empty() {
                out.push_str("\n\n");
            }
            out.push_str(trimmed);
        }
        out
    }
}

pub fn render_document(doc: &LayoutDocument, config: &MarkdownConfig) -> DocumentOutput {
    let continuations = ParagraphRenderPlan::new(doc);
    let covered_by_tables = collect_merged_table_pages(doc);
    let mut pages = Vec::with_capacity(doc.pages.len());
    let mut previous_margin_table = None;
    for page in &doc.pages {
        let mut renderer = MarkdownRenderer::new(config);
        renderer.continuations = Some(&continuations);
        if config.collect_index {
            renderer.index = Some(IndexWriter::new(&page.nodes));
        }
        let margin_table = top_margin_table(page);
        if !config.include_header_footer
            && let Some(previous) = previous_margin_table
            && let Some(current) = margin_table
            && let Some(id) = current.id
            && !has_standalone_table_caption(page, id)
        {
            renderer.repeated_table_header =
                Some((id, repeated_margin_header_rows(previous, current)));
        }
        previous_margin_table = margin_table;
        renderer.write_block_slice(&page.nodes, false);
        let has_inline_image = renderer.has_inline_image;
        let index = renderer.index.take().map(|index| index.locations);
        let markdown = renderer.finish();
        let needs_ocr = page.stats.needs_ocr;
        let has_filtered_empty_output =
            detect_filtered_empty_output(page, &markdown, &covered_by_tables);
        pages.push(PageOutput {
            page: page.index,
            markdown,
            needs_ocr,
            has_encoding_issues: page.stats.has_encoding_issues,
            has_ocr_text_layer: page.stats.has_ocr_text_layer,
            has_vector_outlined_text: page.stats.has_vector_outlined_text,
            has_filtered_empty_output,
            is_visual_only: page.stats.is_visual_only,
            has_inline_image,
            has_dense_math: page.has_dense_math,
            hidden_text: page.hidden_text,
            index,
            images: Vec::new(),
        });
    }
    DocumentOutput {
        page_count: doc.page_count,
        pages,
        has_encoding_issues: doc.has_encoding_issues,
    }
}

#[derive(Default)]
struct ParagraphRenderPlan {
    heads: HashMap<NodeId, Vec<TextLine>>,
    followers: HashSet<NodeId>,
}

impl ParagraphRenderPlan {
    fn new(doc: &LayoutDocument) -> Self {
        let paragraphs: HashMap<_, _> = doc
            .pages
            .iter()
            .flat_map(|page| &page.nodes)
            .filter_map(|node| {
                if let LayoutNode::Paragraph(p) = node {
                    p.id.map(|id| (id, p))
                } else {
                    None
                }
            })
            .collect();
        let mut plan = Self::default();
        for (&id, &head) in &paragraphs {
            if head.continuation_to.is_none()
                || head
                    .continuation_from
                    .is_some_and(|prev| paragraphs.contains_key(&prev))
            {
                continue;
            }
            let mut chain = Vec::new();
            let mut current = head;
            let mut current_id = id;
            while let Some(next_id) = current.continuation_to {
                if next_id == id || chain.contains(&next_id) {
                    break;
                }
                let Some(&next) = paragraphs.get(&next_id) else {
                    break;
                };
                if next.continuation_from != Some(current_id) {
                    break;
                }
                chain.push(next_id);
                current = next;
                current_id = next_id;
            }
            if chain.is_empty() {
                continue;
            }
            let mut lines = head.lines.clone();
            for next_id in chain {
                lines.extend(paragraphs[&next_id].lines.iter().cloned());
                plan.followers.insert(next_id);
            }
            plan.heads.insert(id, lines);
        }
        plan
    }
}

fn has_standalone_table_caption(page: &LayoutPage, table_id: NodeId) -> bool {
    page.nodes.iter().any(|node| {
        let LayoutNode::Caption(caption) = node else {
            return false;
        };
        if caption.linked_content_id != Some(table_id) {
            return false;
        }
        let text = caption.paragraph.text();
        let lower = text.to_ascii_lowercase();
        !(text.contains("续表")
            || text.contains("（续）")
            || text.contains("(续)")
            || lower.contains("continued")
            || lower.contains("cont."))
    })
}

fn top_margin_table(page: &LayoutPage) -> Option<&Table> {
    let margin = page.media_box.top.0 - page.media_box.height().0 * 0.14;
    page.nodes.iter().find_map(|node| match node {
        LayoutNode::Table(table)
            if table.bbox.top.0 >= margin
                && table.rows.first().is_some_and(|row| row.is_header_row) =>
        {
            Some(table)
        }
        _ => None,
    })
}

fn detect_filtered_empty_output(
    page: &LayoutPage,
    markdown: &str,
    covered_by_tables: &HashSet<PageIndex>,
) -> bool {
    let visible = page.stats.visible_non_whitespace_chars;
    if page.stats.needs_ocr
        || visible < FILTERED_EMPTY_MIN_VISIBLE_CHARS
        || !markdown.trim().is_empty()
        || covered_by_tables.contains(&page.index)
    {
        return false;
    }
    let stripped_hf: usize = page
        .headers_footers
        .iter()
        .map(|hf| count_non_whitespace_in_nodes(&hf.contents))
        .sum();
    stripped_hf * 2 < visible
}

fn collect_merged_table_pages(doc: &LayoutDocument) -> HashSet<PageIndex> {
    let mut pages = HashSet::new();
    for page in &doc.pages {
        collect_table_pages_in_nodes(&page.nodes, &mut pages);
    }
    pages
}

fn collect_table_pages_in_nodes(nodes: &[LayoutNode], pages: &mut HashSet<PageIndex>) {
    for node in nodes {
        match node {
            LayoutNode::Table(table) => {
                for seg in &table.page_segments {
                    pages.insert(seg.page);
                }
                for p in table.page.zero_based()..=table.end_page.zero_based() {
                    pages.insert(PageIndex::from_zero_based(p));
                }
            }
            LayoutNode::List(list) => {
                for item in &list.items {
                    collect_table_pages_in_nodes(&item.contents, pages);
                }
            }
            LayoutNode::HeaderFooter(hf) => collect_table_pages_in_nodes(&hf.contents, pages),
            _ => {}
        }
    }
}

fn count_non_whitespace_in_nodes(nodes: &[LayoutNode]) -> usize {
    let mut total = 0usize;
    for node in nodes {
        match node {
            LayoutNode::TextLine(line) => total += count_non_ws(&line.text()),
            LayoutNode::Paragraph(para) => total += count_non_ws(&para.text()),
            LayoutNode::Heading(heading) => total += count_non_ws(&heading.paragraph.text()),
            LayoutNode::Caption(caption) => total += count_non_ws(&caption.paragraph.text()),
            LayoutNode::List(list) => total += count_non_ws(&list.text()),
            LayoutNode::Table(table) => total += count_non_ws(&table.text()),
            LayoutNode::HeaderFooter(hf) => total += count_non_whitespace_in_nodes(&hf.contents),
            _ => {}
        }
    }
    total
}

fn count_non_ws(text: &str) -> usize {
    text.chars().filter(|&ch| !is_pdf_whitespace(ch)).count()
}

pub fn render_page(page: &LayoutPage, config: &MarkdownConfig) -> String {
    render_nodes(&page.nodes, config)
}

pub fn render_nodes(nodes: &[LayoutNode], config: &MarkdownConfig) -> String {
    render_blocks(nodes, config).finish()
}

fn render_blocks<'a>(nodes: &[LayoutNode], config: &'a MarkdownConfig) -> MarkdownRenderer<'a> {
    let mut renderer = MarkdownRenderer::new(config);
    renderer.write_block_slice(nodes, false);
    renderer
}

pub fn render_table(table: &Table, mode: TableRenderMode) -> String {
    if mode == TableRenderMode::Auto && table.is_text_block() {
        return render_single_column_table_blocks(table, &MarkdownConfig::default(), None);
    }
    let use_html = match mode {
        TableRenderMode::Auto => !table.is_simple_table(),
        TableRenderMode::AlwaysGfm => false,
        TableRenderMode::AlwaysHtml => true,
    };
    if use_html {
        render_html_table(table)
    } else {
        render_gfm_table(table)
    }
}

pub fn render_gfm_table(table: &Table) -> String {
    render_gfm_table_with_config(table, &MarkdownConfig::default())
}

pub fn render_html_table(table: &Table) -> String {
    render_html_table_rows(table, 0, &MarkdownConfig::default())
}

fn render_html_table_rows(
    table: &Table,
    skip_header_rows: usize,
    config: &MarkdownConfig,
) -> String {
    if table.rows.is_empty() || table.col_count == 0 {
        return String::new();
    }
    let header_end = leading_header_row_count(table);
    let mut out = String::from("<table>\n");
    if header_end > skip_header_rows {
        out.push_str("<thead>\n");
        for r in skip_header_rows..header_end {
            push_html_row(&mut out, table, r, config);
        }
        out.push_str("</thead>\n");
    }
    if header_end < table.rows.len() {
        out.push_str("<tbody>\n");
        for r in header_end..table.rows.len() {
            push_html_row(&mut out, table, r, config);
        }
        out.push_str("</tbody>\n");
    }
    out.push_str("</table>");
    out
}

pub fn escape_markdown_text(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    push_escaped_markdown(&mut out, value, false, false);
    out
}

pub fn escape_html_text(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '\u{0000}' => {}
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(ch),
        }
    }
    out
}

fn push_escaped_markdown(out: &mut String, text: &str, in_link: bool, in_gfm_table: bool) {
    let bytes = text.as_bytes();
    let mut in_escaped_tag = false;
    for (idx, ch) in text.char_indices() {
        match ch {
            '\u{0000}' => {}
            '&' if looks_like_html_entity(&bytes[idx..]) => out.push_str("&amp;"),
            '<' if starts_potential_html_tag(&bytes[idx..]) => {
                in_escaped_tag = true;
                out.push_str("&lt;");
            }
            '>' if in_escaped_tag => {
                in_escaped_tag = false;
                out.push_str("&gt;");
            }
            '\\' | '[' | ']' if in_link => {
                out.push('\\');
                out.push(ch);
            }
            '|' if in_gfm_table => out.push_str("\\|"),
            _ => {
                if ch == '\n' {
                    in_escaped_tag = false;
                }
                out.push(ch);
            }
        }
    }
}

fn starts_potential_html_tag(tail: &[u8]) -> bool {
    matches!(
        tail.get(1).copied(),
        Some(b'A'..=b'Z' | b'a'..=b'z' | b'/' | b'!' | b'?')
    )
}

fn looks_like_html_entity(tail: &[u8]) -> bool {
    if tail.len() < 4 || tail[0] != b'&' {
        return false;
    }
    if tail[1] == b'#' {
        let (start, is_hex) = if matches!(tail.get(2), Some(b'x' | b'X')) {
            (3usize, true)
        } else {
            (2usize, false)
        };
        let max_len = if is_hex { 6 } else { 7 };
        let mut digits = 0usize;
        while let Some(&b) = tail.get(start + digits) {
            if b == b';' {
                return digits > 0;
            }
            let valid = if is_hex {
                b.is_ascii_hexdigit()
            } else {
                b.is_ascii_digit()
            };
            if !valid || digits >= max_len {
                return false;
            }
            digits += 1;
        }
        return false;
    }
    if !tail[1].is_ascii_alphabetic() {
        return false;
    }
    let mut len = 1usize;
    while let Some(&b) = tail.get(1 + len) {
        if b == b';' {
            return len >= 2;
        }
        if !b.is_ascii_alphanumeric() || len >= 32 {
            return false;
        }
        len += 1;
    }
    false
}

pub fn format_markdown_link_destination(path: &str) -> String {
    let mut out = String::with_capacity(path.len() + 2);
    out.push('<');
    for ch in path.chars() {
        match ch {
            '<' | '>' | '\\' => {
                out.push('\\');
                out.push(ch);
            }
            '\n' | '\r' => out.push(' '),
            _ => out.push(ch),
        }
    }
    out.push('>');
    out
}

pub fn format_markdown_uri_destination(uri: &str) -> String {
    let mut out = String::with_capacity(uri.len());
    for ch in uri.chars() {
        match ch {
            '(' | ')' | '\\' => {
                out.push('\\');
                out.push(ch);
            }
            c if (c as u32) <= 0x20 || c == '\u{007F}' => {
                let _ = write!(out, "%{:02X}", c as u32);
            }
            _ => out.push(ch),
        }
    }
    out
}

pub fn escape_leading_block_marker(text: &str) -> String {
    let spaces = text.bytes().take_while(|&b| b == b' ').count();
    if spaces > 3 {
        return text.to_string();
    }
    let rest = &text[spaces..];
    if let Some(insert_at) = leading_block_escape_offset(rest) {
        let pos = spaces + insert_at;
        let mut out = String::with_capacity(text.len() + 1);
        out.push_str(&text[..pos]);
        out.push('\\');
        out.push_str(&text[pos..]);
        return out;
    }
    text.to_string()
}

fn leading_block_escape_offset(rest: &str) -> Option<usize> {
    if rest.is_empty() {
        return None;
    }
    let bytes = rest.as_bytes();
    if bytes[0] == b'#' {
        let hashes = bytes.iter().take_while(|&&b| b == b'#').count();
        if hashes <= 6 && is_marker_terminator(rest.as_bytes().get(hashes).copied()) {
            return Some(0);
        }
    }
    if bytes[0] == b'>' {
        return Some(0);
    }
    if matches!(bytes[0], b'-' | b'+' | b'*') && is_marker_terminator(bytes.get(1).copied()) {
        return Some(0);
    }
    if is_thematic_break_line(rest) || rest.starts_with("```") || rest.starts_with("~~~") {
        return Some(0);
    }
    let digits = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
    if (1..=9).contains(&digits)
        && matches!(bytes.get(digits), Some(b'.' | b')'))
        && is_marker_terminator(bytes.get(digits + 1).copied())
    {
        return Some(digits);
    }
    None
}

fn is_marker_terminator(next: Option<u8>) -> bool {
    matches!(next, None | Some(b' ' | b'\t' | b'\n'))
}

fn is_thematic_break_line(rest: &str) -> bool {
    let line = rest.split('\n').next().unwrap_or("");
    let Some(first) = line.bytes().next() else {
        return false;
    };
    if !matches!(first, b'-' | b'*' | b'_') {
        return false;
    }
    let mut count = 0usize;
    for b in line.bytes() {
        if b == first {
            count += 1;
        } else if !matches!(b, b' ' | b'\t') {
            return false;
        }
    }
    count >= 3
}

struct IndentingWriter {
    buf: String,
    widths: Vec<usize>,
    indent: String,
    at_line_start: bool,
}

impl IndentingWriter {
    fn new() -> Self {
        Self {
            buf: String::new(),
            widths: Vec::new(),
            indent: String::new(),
            at_line_start: true,
        }
    }

    fn push_indent(&mut self, width: usize) {
        self.widths.push(width);
        for _ in 0..width {
            self.indent.push(' ');
        }
    }

    fn pop_indent(&mut self) {
        if let Some(width) = self.widths.pop() {
            let next_len = self.indent.len().saturating_sub(width);
            self.indent.truncate(next_len);
        }
    }

    fn write_str(&mut self, text: &str) {
        if self.indent.is_empty() {
            self.buf.push_str(text);
            if let Some(last) = text.as_bytes().last() {
                self.at_line_start = *last == b'\n';
            }
            return;
        }
        let mut start = 0;
        for (idx, ch) in text.char_indices() {
            if self.at_line_start && ch != '\n' {
                self.buf.push_str(&text[start..idx]);
                self.buf.push_str(&self.indent);
                start = idx;
            }
            self.at_line_start = ch == '\n';
        }
        self.buf.push_str(&text[start..]);
    }

    fn into_string(self) -> String {
        self.buf
    }
}

fn is_private_use(ch: char) -> bool {
    matches!(ch as u32, 0xE000..=0xF8FF | 0xF0000..=0xFFFFD | 0x100000..=0x10FFFD)
}

struct MarkdownRenderer<'a> {
    config: &'a MarkdownConfig,
    writer: IndentingWriter,
    table_nesting: usize,
    open_ordered_delimiter: Option<char>,
    has_inline_image: bool,
    repeated_table_header: Option<(NodeId, usize)>,
    index: Option<IndexWriter>,
    continuations: Option<&'a ParagraphRenderPlan>,
}

struct IndexWriter {
    locations: PageMarkdownIndex,
    captions: Captions,
    scanned_bytes: usize,
    line: usize,
}

impl IndexWriter {
    fn new(nodes: &[LayoutNode]) -> Self {
        Self {
            locations: PageMarkdownIndex::default(),
            captions: Captions::new(nodes),
            scanned_bytes: 0,
            line: 1,
        }
    }

    fn line_at_end(&mut self, buffer: &str) -> usize {
        self.line += newline_count(&buffer[self.scanned_bytes..]);
        self.scanned_bytes = buffer.len();
        self.line
    }
}

fn newline_count(text: &str) -> usize {
    text.bytes().filter(|&byte| byte == b'\n').count()
}

enum TableRowLines {
    Gfm,
    Html { skip: usize, header_end: usize },
    Blocks(Vec<(usize, usize, usize)>),
}

impl TableRowLines {
    fn range(&self, start: usize, end: usize) -> Option<(usize, usize)> {
        match self {
            Self::Gfm => Some((start + 1 + usize::from(start > 0), end + 1)),
            Self::Html { skip, header_end } => {
                let start = start.max(*skip);
                let line =
                    |row| row - skip + 3 + 2 * usize::from(header_end > skip && row >= *header_end);
                (start < end).then(|| (line(start), line(end - 1)))
            }
            Self::Blocks(rows) => {
                let from = rows.partition_point(|&(row, _, _)| row < start);
                let to = rows.partition_point(|&(row, _, _)| row < end);
                (from < to).then(|| (rows[from].1, rows[to - 1].2))
            }
        }
    }
}

impl<'a> MarkdownRenderer<'a> {
    fn new(config: &'a MarkdownConfig) -> Self {
        Self {
            config,
            writer: IndentingWriter::new(),
            table_nesting: 0,
            open_ordered_delimiter: None,
            has_inline_image: false,
            repeated_table_header: None,
            index: None,
            continuations: None,
        }
    }

    fn allow_inline_emphasis(&self) -> bool {
        self.config.emit_inline_emphasis && self.table_nesting == 0
    }

    fn finish(self) -> String {
        let mut markdown = self.writer.into_string();
        markdown.retain(|ch| !ch.is_control() || matches!(ch, '\n' | '\r' | '\t'));
        markdown.truncate(markdown.trim_end_matches('\n').len());
        if markdown.chars().any(is_private_use) {
            markdown = markdown
                .chars()
                .map(|ch| if is_private_use(ch) { '\u{FFFD}' } else { ch })
                .collect();
        }
        markdown
    }

    fn is_supported(&self, node: &LayoutNode) -> bool {
        match node {
            LayoutNode::HeaderFooter(_) => self.config.include_header_footer,
            LayoutNode::Image(img) => {
                self.config.image_link_prefix.is_some() && img.asset_file.is_some()
            }
            LayoutNode::Figure(fig) => {
                self.config.image_link_prefix.is_some() && fig.asset_file.is_some()
            }
            LayoutNode::LineArt(_) => false,
            _ => true,
        }
    }

    fn write_block_slice(&mut self, nodes: &[LayoutNode], in_table: bool) {
        let mut wrote_any = false;
        let mut idx = 0;
        while idx < nodes.len() {
            let node = &nodes[idx];
            if !self.is_supported(node) {
                idx += 1;
                continue;
            }
            let saved_len = self.writer.buf.len();
            let saved_start = self.writer.at_line_start;
            if wrote_any {
                self.write_block_separator(in_table);
            }
            let (emitted, consumed) = if !in_table {
                self.try_write_code_paragraph_run(nodes, idx)
                    .map_or_else(|| (self.write_node(node), 1), |n| (true, n))
            } else {
                (self.write_node(node), 1)
            };
            if emitted {
                wrote_any = true;
            } else {
                self.writer.buf.truncate(saved_len);
                self.writer.at_line_start = saved_start;
            }
            idx += consumed;
        }
    }

    fn try_write_code_paragraph_run(
        &mut self,
        nodes: &[LayoutNode],
        start: usize,
    ) -> Option<usize> {
        let LayoutNode::Paragraph(first) = &nodes[start] else {
            return None;
        };
        if first.is_code_block || !is_monospace_paragraph_candidate(first) {
            return None;
        }
        let mut end = start + 1;
        let mut prev_para = first;
        while end < nodes.len() {
            let LayoutNode::Paragraph(next) = &nodes[end] else {
                break;
            };
            if !is_monospace_paragraph_candidate(next)
                || !are_adjacent_code_paragraphs(prev_para, next)
            {
                break;
            }
            prev_para = next;
            end += 1;
        }
        let mut combined: Vec<TextLine> = Vec::new();
        for node in &nodes[start..end] {
            if let LayoutNode::Paragraph(p) = node {
                combined.extend(p.lines.iter().cloned());
            }
        }
        if !is_monospace_code_lines(&combined) {
            return None;
        }
        let fenced = render_fenced_code_block(&combined);
        if fenced.is_empty() {
            return None;
        }
        self.open_ordered_delimiter = None;
        self.writer.write_str(&fenced);
        Some(end - start)
    }

    fn write_block_separator(&mut self, in_table: bool) {
        if in_table {
            self.writer.write_str("<br>");
        } else {
            self.writer.write_str("\n\n");
        }
    }

    fn write_node(&mut self, node: &LayoutNode) -> bool {
        match node {
            LayoutNode::Heading(heading) => self.write_heading(heading),
            LayoutNode::Paragraph(para) => self.write_paragraph(para),
            LayoutNode::Caption(caption) => self.write_caption(caption),
            LayoutNode::TextLine(line) => self.write_text_line(line),
            LayoutNode::List(list) => self.write_list(list),
            LayoutNode::Table(table) => self.write_table(table),
            LayoutNode::HeaderFooter(hf) => self.write_header_footer(hf),
            LayoutNode::Image(img) => {
                self.write_asset_image(img.asset_file.as_deref(), img.alt_text.as_deref())
            }
            LayoutNode::Figure(fig) => {
                self.write_asset_image(fig.asset_file.as_deref(), fig.alt_text.as_deref())
            }
            LayoutNode::LineArt(_) => false,
        }
    }

    fn write_asset_image(&mut self, file: Option<&str>, alt: Option<&str>) -> bool {
        let (Some(prefix), Some(file)) = (self.config.image_link_prefix.as_deref(), file) else {
            return false;
        };
        let target = if prefix.is_empty() {
            file.to_owned()
        } else {
            format!("{prefix}/{file}")
        };
        let mut alt_escaped = String::new();
        if let Some(raw_alt) = alt {
            for ch in raw_alt.chars() {
                match ch {
                    '\n' | '\r' => alt_escaped.push(' '),
                    '\\' | '[' | ']' => {
                        alt_escaped.push('\\');
                        alt_escaped.push(ch);
                    }
                    _ => alt_escaped.push(ch),
                }
            }
        }
        let formatted_target = if target
            .chars()
            .any(|ch| ch.is_whitespace() || matches!(ch, '(' | ')' | '<' | '>'))
        {
            format!("<{target}>")
        } else {
            target
        };
        self.open_ordered_delimiter = None;
        self.writer.write_str("![");
        self.writer.write_str(alt_escaped.trim());
        self.writer.write_str("](");
        self.writer.write_str(&formatted_target);
        self.writer.write_str(")");
        self.has_inline_image = true;
        true
    }

    fn write_header_footer(&mut self, hf: &HeaderFooter) -> bool {
        if !self.config.include_header_footer || hf.contents.is_empty() {
            return false;
        }
        self.write_block_slice(&hf.contents, self.table_nesting > 0);
        true
    }

    fn write_heading(&mut self, heading: &Heading) -> bool {
        let uniform_bold = is_uniformly_bold(&heading.paragraph.lines);
        let opts = InlineRenderOpts {
            allow_links: self.config.include_links,
            allow_emphasis: self.allow_inline_emphasis(),
            allow_bold: !uniform_bold,
            in_gfm_table: self.table_nesting > 0,
            keep_line_breaks: false,
            skip_leading_chars: 0,
            preserve_leading_spaces: false,
        };
        let body = render_lines_inline(
            &heading.paragraph.lines,
            &heading.paragraph.hyphenation,
            opts,
        );
        if body.trim().is_empty() {
            return false;
        }
        self.open_ordered_delimiter = None;
        if self.table_nesting == 0 {
            let level = heading.level.value().clamp(1, 6);
            if let Some(index) = &mut self.index {
                let line = index.line_at_end(&self.writer.buf);
                index.locations.headings.push(HeadingLocation {
                    level,
                    text: heading.paragraph.text(),
                    line,
                });
            }
            let hashes = &"######"[..usize::from(level)];
            self.writer.write_str(hashes);
            self.writer.write_str(" ");
        }
        self.writer.write_str(body.trim());
        true
    }

    fn write_paragraph(&mut self, para: &Paragraph) -> bool {
        if self
            .continuations
            .is_some_and(|plan| para.id.is_some_and(|id| plan.followers.contains(&id)))
        {
            return false;
        }
        if self.table_nesting == 0 && (para.is_code_block || is_monospace_code_lines(&para.lines)) {
            let fenced = render_fenced_code_block(&para.lines);
            if fenced.is_empty() {
                return false;
            }
            self.open_ordered_delimiter = None;
            self.writer.write_str(&fenced);
            return true;
        }
        let opts = InlineRenderOpts {
            allow_links: self.config.include_links,
            allow_emphasis: self.allow_inline_emphasis(),
            allow_bold: true,
            in_gfm_table: self.table_nesting > 0,
            keep_line_breaks: self.config.keep_line_breaks,
            skip_leading_chars: 0,
            preserve_leading_spaces: false,
        };
        let lines = self
            .continuations
            .and_then(|plan| para.id.and_then(|id| plan.heads.get(&id)))
            .map_or(para.lines.as_slice(), Vec::as_slice);
        let raw = render_lines_inline(lines, &para.hyphenation, opts);
        if raw.trim().is_empty() {
            return false;
        }
        let text = if self.table_nesting > 0 {
            raw.replace('\n', "<br>")
        } else {
            escape_leading_block_marker(&raw)
        };
        self.open_ordered_delimiter = None;
        self.writer.write_str(&text);
        true
    }

    fn write_caption(&mut self, caption: &Caption) -> bool {
        self.write_paragraph(&caption.paragraph)
    }

    fn write_text_line(&mut self, line: &TextLine) -> bool {
        let para = Paragraph::from_line(line.clone());
        self.write_paragraph(&para)
    }

    fn write_table(&mut self, table: &Table) -> bool {
        if table.rows.is_empty() || table.col_count == 0 {
            return false;
        }
        self.open_ordered_delimiter = None;
        if self.table_nesting > 0 {
            let flat = escape_markdown_text(&table.text())
                .replace('|', "\\|")
                .replace('\n', "<br>");
            if flat.trim().is_empty() {
                return false;
            }
            self.writer.write_str(flat.trim());
            return true;
        }
        let skip_header_rows = self
            .repeated_table_header
            .filter(|&(id, _)| table.id == Some(id))
            .map_or(0, |(_, rows)| rows);
        let (rendered, rows) =
            if self.config.table_mode == TableRenderMode::Auto && table.is_text_block() {
                let mut rows = Vec::new();
                let track_rows = self.index.is_some() && table.page_segments.len() > 1;
                let rendered = render_single_column_table_blocks(
                    table,
                    self.config,
                    track_rows.then_some(&mut rows),
                );
                (rendered, TableRowLines::Blocks(rows))
            } else {
                if skip_header_rows >= table.rows.len() {
                    return false;
                }
                let gfm = match self.config.table_mode {
                    TableRenderMode::Auto => skip_header_rows == 0 && table.is_simple_table(),
                    TableRenderMode::AlwaysGfm => true,
                    TableRenderMode::AlwaysHtml => false,
                };
                if gfm {
                    (
                        render_gfm_table_with_config(table, self.config),
                        TableRowLines::Gfm,
                    )
                } else {
                    let header_end = if self.index.is_some() && table.page_segments.len() > 1 {
                        leading_header_row_count(table)
                    } else {
                        0
                    };
                    (
                        render_html_table_rows(table, skip_header_rows, self.config),
                        TableRowLines::Html {
                            skip: skip_header_rows,
                            header_end,
                        },
                    )
                }
            };
        if rendered.is_empty() {
            return false;
        }
        self.has_inline_image |= rendered.contains("<img ") || rendered.contains("![");
        if let Some(index) = &mut self.index
            && (!table.is_text_block() || table.page_segments.len() > 1)
        {
            let start_line = index.line_at_end(&self.writer.buf);
            let continuation = table
                .page_segments
                .iter()
                .filter(|segment| segment.page != table.page)
                .filter_map(|segment| {
                    let (start, end) = rows.range(segment.start_row, segment.end_row())?;
                    Some((segment.page, start_line + start - 1, start_line + end - 1))
                })
                .collect();
            let caption = preceding_table_title(&self.writer.buf)
                .or_else(|| index.captions.find(table.id, table.bbox, true))
                .map(str::to_owned);
            index.locations.tables.push(TableLocation {
                start_line,
                end_line: start_line + newline_count(&rendered),
                caption,
                continuation,
            });
        }
        self.writer.write_str(&rendered);
        true
    }

    fn write_list(&mut self, list: &ListBlock) -> bool {
        if list.items.is_empty() {
            return false;
        }
        let in_table = self.table_nesting > 0;
        let ordered_markers = if in_table {
            None
        } else {
            detect_ordered_list_markers(list)
        };
        let delimiter = ordered_markers
            .as_ref()
            .and_then(|m| m.first())
            .and_then(|s| s.chars().last());
        if !in_table && delimiter.is_some() && delimiter == self.open_ordered_delimiter {
            self.writer.write_str(LIST_SEPARATOR_MD);
            self.writer.write_str("\n\n");
        }
        if ordered_markers.is_none() {
            self.open_ordered_delimiter = None;
        }
        for (idx, item) in list.items.iter().enumerate() {
            if idx > 0 {
                self.writer.write_str(if in_table { "<br>" } else { "\n" });
            }
            let marker = ordered_markers
                .as_ref()
                .map_or("-", |markers| markers[idx].as_str());
            self.write_list_item(list, item, marker, ordered_markers.is_some(), in_table);
        }
        self.open_ordered_delimiter = delimiter;
        true
    }

    fn write_list_item(
        &mut self,
        list: &ListBlock,
        item: &ListItem,
        marker: &str,
        is_native_ordered: bool,
        in_table: bool,
    ) {
        let strip_label =
            !in_table && (is_native_ordered || list.numbering_style == NumberingStyle::Unordered);
        let opts = InlineRenderOpts {
            allow_links: self.config.include_links,
            allow_emphasis: self.allow_inline_emphasis(),
            allow_bold: true,
            in_gfm_table: in_table,
            keep_line_breaks: self.config.keep_line_breaks,
            skip_leading_chars: if strip_label { item.label_length } else { 0 },
            preserve_leading_spaces: !is_native_ordered
                && list.numbering_style == NumberingStyle::Unordered,
        };
        let mut body = render_lines_inline(&item.lines, &item.hyphenation, opts);
        if is_native_ordered {
            body = body.trim_start_matches(is_pdf_whitespace).to_string();
        }
        if !in_table && strip_label {
            body = escape_leading_block_marker(&body);
        } else if in_table {
            body = body.replace('\n', "<br>");
        }
        if !in_table {
            self.writer.write_str(marker);
            self.writer.write_str(" ");
        }
        self.writer.write_str(&body);
        self.write_list_item_children(item, marker, &body, in_table);
    }

    fn write_list_item_children(
        &mut self,
        item: &ListItem,
        marker: &str,
        rendered_body: &str,
        in_table: bool,
    ) {
        let supported_any = item.contents.iter().any(|n| self.is_supported(n));
        if !supported_any {
            return;
        }
        let leading_lists = if in_table {
            0
        } else {
            count_leading_lists(&item.contents, self.config.include_header_footer)
        };
        if leading_lists > 0 {
            let indent_width = content_column_width(marker, rendered_body);
            self.writer.write_str("\n\n");
            self.writer.push_indent(indent_width);
            self.write_block_slice(&item.contents[..leading_lists], false);
            self.writer.pop_indent();
        }
        let rest = &item.contents[leading_lists..];
        if rest.iter().any(|n| self.is_supported(n)) {
            self.write_block_separator(in_table);
            self.write_block_slice(rest, in_table);
        }
    }
}

fn count_leading_lists(contents: &[LayoutNode], include_header_footer: bool) -> usize {
    let mut count = 0;
    for node in contents {
        match node {
            LayoutNode::List(_) => count += 1,
            LayoutNode::Image(_) | LayoutNode::Figure(_) | LayoutNode::LineArt(_) => count += 1,
            LayoutNode::HeaderFooter(_) if !include_header_footer => count += 1,
            _ => break,
        }
    }
    count
}

fn content_column_width(marker: &str, text: &str) -> usize {
    let mut width = marker.chars().count() + 1;
    let bytes = text.as_bytes();
    let spaces_prefix = bytes.iter().take_while(|&&b| b == b' ').count();
    if spaces_prefix > 3 {
        return width;
    }
    let digits = bytes[spaces_prefix..]
        .iter()
        .take_while(|b| b.is_ascii_digit())
        .count();
    let delim_pos = spaces_prefix + digits;
    if (1..=9).contains(&digits)
        && matches!(bytes.get(delim_pos), Some(b'.' | b')'))
        && is_marker_terminator(bytes.get(delim_pos + 1).copied())
    {
        let after = delim_pos + 1;
        let spaces = bytes[after..].iter().take_while(|&&b| b == b' ').count();
        width += after + if spaces == 0 || spaces > 4 { 1 } else { spaces };
    }
    width
}

fn detect_ordered_list_markers(list: &ListBlock) -> Option<Vec<String>> {
    if !matches!(
        list.numbering_style,
        NumberingStyle::Arabic | NumberingStyle::Ordered
    ) {
        return None;
    }
    let mut markers = Vec::with_capacity(list.items.len());
    let mut expected: Option<u64> = None;
    let mut delimiter: Option<char> = None;
    for item in &list.items {
        if item.label_length == 0 {
            return None;
        }
        let first_line = item.first_line()?;
        if label_has_strikethrough(first_line, item.label_length) {
            return None;
        }
        let label: String = first_line.text().chars().take(item.label_length).collect();
        let (num, delim) = parse_ordered_marker(label.trim())?;
        if expected.is_some_and(|exp| num != exp) || delimiter.is_some_and(|d| d != delim) {
            return None;
        }
        delimiter = Some(delim);
        expected = Some(num + 1);
        markers.push(format!("{num}{delim}"));
    }
    (!markers.is_empty()).then_some(markers)
}

fn label_has_strikethrough(line: &TextLine, label_len: usize) -> bool {
    let mut remaining = label_len;
    for span in &line.spans {
        if remaining == 0 {
            break;
        }
        let len = span.char_len();
        if len == 0 {
            continue;
        }
        if span.is_strikethrough {
            let slice_end = remaining.min(len);
            if span
                .text
                .chars()
                .take(slice_end)
                .any(|c| !is_pdf_whitespace(c))
            {
                return true;
            }
        }
        remaining = remaining.saturating_sub(len);
    }
    false
}

fn parse_ordered_marker(label: &str) -> Option<(u64, char)> {
    let delim = label.chars().last()?;
    if !matches!(delim, '.' | ')') {
        return None;
    }
    let num_str = &label[..label.len() - delim.len_utf8()];
    if num_str.is_empty() || num_str.len() > 9 || !num_str.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((num_str.parse::<u64>().ok()?, delim))
}

fn is_monospace_paragraph_candidate(para: &Paragraph) -> bool {
    let mut non_empty = 0usize;
    for line in &para.lines {
        if line.is_whitespace_only() {
            continue;
        }
        if !line.is_monospace() {
            return false;
        }
        non_empty += 1;
    }
    non_empty > 0
}

fn are_adjacent_code_paragraphs(prev: &Paragraph, next: &Paragraph) -> bool {
    if prev.page != next.page {
        return false;
    }
    let horizontally_disjoint =
        prev.bbox.right.0 < next.bbox.left.0 - 12.0 || next.bbox.right.0 < prev.bbox.left.0 - 12.0;
    if horizontally_disjoint {
        return false;
    }
    let font = prev
        .font_size()
        .value()
        .max(next.font_size().value())
        .max(8.0);
    let gap = prev.bbox.bottom.0 - next.bbox.top.0;
    gap >= -font * 0.5 && gap <= font * 2.5
}

fn render_fenced_code_block(lines: &[TextLine]) -> String {
    let non_empty: Vec<&TextLine> = lines
        .iter()
        .filter(|line| !line.is_whitespace_only())
        .collect();
    if non_empty.is_empty() {
        return String::new();
    }
    let min_left = non_empty
        .iter()
        .map(|l| l.bbox.left.0)
        .fold(f32::INFINITY, f32::min);
    let mut font_sizes: Vec<f32> = non_empty
        .iter()
        .map(|l| l.font_size.0)
        .filter(|&fs| fs > 0.0)
        .collect();
    font_sizes.sort_by(f32::total_cmp);
    let base_font_size = font_sizes.get(font_sizes.len() / 2).copied().unwrap_or(9.0);
    let char_w = (base_font_size * 0.6).max(3.0);
    let mut rendered_lines = Vec::with_capacity(non_empty.len());
    let mut max_backticks = 0usize;
    for line in &non_empty {
        let raw = render_monospace_line_with_gaps(line, char_w);
        let trimmed_end = raw.trim_end_matches(is_pdf_whitespace);
        let delta = (line.bbox.left.0 - min_left).max(0.0);
        let indent_spaces = if delta >= char_w * 0.75 {
            ((delta / char_w).round() as usize).min(32)
        } else {
            0
        };
        let mut line_out = String::with_capacity(indent_spaces + trimmed_end.len());
        for _ in 0..indent_spaces {
            line_out.push(' ');
        }
        let body = if indent_spaces > 0 {
            trimmed_end.trim_start_matches(is_pdf_whitespace)
        } else {
            trimmed_end
        };
        line_out.push_str(body);
        max_backticks = max_backticks.max(longest_backtick_run(&line_out));
        rendered_lines.push(line_out);
    }
    let fence: String = "`".repeat(max_backticks.max(2) + 1);
    format!("{fence}\n{}\n{fence}", rendered_lines.join("\n"))
}

fn render_monospace_line_with_gaps(line: &TextLine, char_w: f32) -> String {
    let mut out = String::new();
    let mut prev_right: Option<f32> = None;
    let mut saw_space_span = false;
    for span in &line.spans {
        let cleaned = span.text.replace('\u{0000}', "");
        if cleaned.is_empty() {
            continue;
        }
        if cleaned.chars().all(is_pdf_whitespace) {
            saw_space_span = true;
            continue;
        }
        if let Some(prev_r) = prev_right {
            let gap = span.bbox.left.0 - prev_r;
            if gap >= char_w * 1.9 {
                let extra = ((gap / char_w).round() as usize).clamp(2, 64);
                let trailing_spaces = out.chars().rev().take_while(|&c| c == ' ').count();
                let needed = extra.saturating_sub(trailing_spaces);
                for _ in 0..needed {
                    out.push(' ');
                }
            } else if (saw_space_span || gap >= char_w * 0.45) && !out.ends_with(' ') {
                out.push(' ');
            }
        }
        out.push_str(&cleaned);
        prev_right = Some(span.bbox.right.0);
        saw_space_span = false;
    }
    out
}

fn longest_backtick_run(text: &str) -> usize {
    let mut max_run = 0;
    let mut cur = 0;
    for b in text.bytes() {
        if b == b'`' {
            cur += 1;
            max_run = max_run.max(cur);
        } else {
            cur = 0;
        }
    }
    max_run
}

fn is_uniformly_bold(lines: &[TextLine]) -> bool {
    let mut saw_text = false;
    for line in lines {
        for span in &line.spans {
            if span.is_whitespace_only() {
                continue;
            }
            saw_text = true;
            if !span.is_bold {
                return false;
            }
        }
    }
    saw_text
}

#[derive(Clone, Copy)]
struct InlineRenderOpts {
    allow_links: bool,
    allow_emphasis: bool,
    allow_bold: bool,
    in_gfm_table: bool,
    keep_line_breaks: bool,
    skip_leading_chars: usize,
    preserve_leading_spaces: bool,
}

#[derive(Clone, Debug)]
struct InlinePiece {
    text: String,
    bold: bool,
    italic: bool,
    strike: bool,
    script: TextFormat,
    uri: Option<String>,
    is_newline: bool,
}

impl InlinePiece {
    fn same_format(&self, other: &Self) -> bool {
        !self.is_newline
            && !other.is_newline
            && self.bold == other.bold
            && self.italic == other.italic
            && self.strike == other.strike
            && self.script == other.script
            && self.uri == other.uri
    }

    fn is_whitespace_only(&self) -> bool {
        !self.is_newline && self.text.chars().all(is_pdf_whitespace)
    }
}

fn render_lines_inline(
    lines: &[TextLine],
    policy: &dyn HyphenationPolicy,
    opts: InlineRenderOpts,
) -> String {
    let mut pieces = collect_joined_pieces(lines, policy, opts);
    if pieces.is_empty() {
        return String::new();
    }
    bridge_whitespace_styles(&mut pieces);
    let coalesced = coalesce_pieces(pieces);
    emit_inline_pieces(&coalesced, opts.in_gfm_table)
}

fn collect_joined_pieces(
    lines: &[TextLine],
    policy: &dyn HyphenationPolicy,
    opts: InlineRenderOpts,
) -> Vec<InlinePiece> {
    let mut out: Vec<InlinePiece> = Vec::new();
    let mut prev_has_pdf_hyphen = false;
    let mut has_emitted_line = false;
    for (line_idx, line) in lines.iter().enumerate() {
        let skip = if line_idx == 0 {
            opts.skip_leading_chars
        } else {
            0
        };
        let keep_lead = line_idx == 0 && opts.preserve_leading_spaces;
        let line_pieces = extract_line_pieces(line, skip, keep_lead, opts);
        if line_pieces.is_empty() {
            continue;
        }
        if has_emitted_line {
            join_line_boundary(
                &mut out,
                &line_pieces,
                prev_has_pdf_hyphen,
                policy,
                opts.keep_line_breaks,
            );
        }
        out.extend(line_pieces);
        has_emitted_line = true;
        prev_has_pdf_hyphen = line.ends_with_pdf_hyphen();
    }
    out
}

fn extract_line_pieces(
    line: &TextLine,
    mut skip_chars: usize,
    preserve_leading_spaces: bool,
    opts: InlineRenderOpts,
) -> Vec<InlinePiece> {
    let mut pieces = Vec::with_capacity(line.spans.len());
    for span in &line.spans {
        let piece_text = slice_after_skip(&span.text, &mut skip_chars);
        if piece_text.is_empty() {
            continue;
        }
        pieces.push(InlinePiece {
            text: piece_text.to_string(),
            bold: opts.allow_emphasis && opts.allow_bold && span.is_bold,
            italic: opts.allow_emphasis && span.is_italic,
            strike: span.is_strikethrough,
            script: span.format,
            uri: opts.allow_links.then(|| span.uri.clone()).flatten(),
            is_newline: false,
        });
    }
    trim_line_pieces(&mut pieces, preserve_leading_spaces);
    pieces
}

fn slice_after_skip<'a>(text: &'a str, skip_chars: &mut usize) -> &'a str {
    if *skip_chars == 0 {
        return text;
    }
    for (byte_idx, _) in text.char_indices() {
        if *skip_chars == 0 {
            return &text[byte_idx..];
        }
        *skip_chars -= 1;
    }
    ""
}

fn trim_line_pieces(pieces: &mut Vec<InlinePiece>, preserve_leading: bool) {
    if !preserve_leading {
        while let Some(first) = pieces.first_mut() {
            let trimmed = first.text.trim_start_matches(is_pdf_whitespace);
            if trimmed.is_empty() {
                pieces.remove(0);
            } else {
                if trimmed.len() != first.text.len() {
                    first.text = trimmed.to_string();
                }
                break;
            }
        }
    }
    while let Some(last) = pieces.last_mut() {
        let trimmed = last.text.trim_end_matches(is_pdf_whitespace);
        if trimmed.is_empty() {
            pieces.pop();
        } else {
            if trimmed.len() != last.text.len() {
                last.text = trimmed.to_string();
            }
            break;
        }
    }
}

fn join_line_boundary(
    out: &mut Vec<InlinePiece>,
    next_pieces: &[InlinePiece],
    prev_has_pdf_hyphen: bool,
    policy: &dyn HyphenationPolicy,
    keep_line_breaks: bool,
) {
    if keep_line_breaks {
        out.push(InlinePiece {
            text: "\n".to_string(),
            bold: false,
            italic: false,
            strike: false,
            script: TextFormat::Normal,
            uri: None,
            is_newline: true,
        });
        return;
    }
    let Some(last_char) = out.last().and_then(|p| p.text.chars().last()) else {
        return;
    };
    let next_text: String = next_pieces.iter().map(|p| p.text.as_str()).collect();
    let Some(first_char) = next_text.chars().next() else {
        return;
    };
    if last_char == '\u{00AD}' {
        if let Some(last_piece) = out.last_mut() {
            last_piece.text.pop();
        }
        return;
    }
    if last_char == '-' {
        let prev_text: String = out.iter().map(|p| p.text.as_str()).collect();
        let stem = last_word_token(&prev_text).strip_suffix('-').unwrap_or("");
        let right_word = leading_word_token(&next_text);
        match policy.decide(stem, right_word, first_char, prev_has_pdf_hyphen) {
            HyphenAction::RemoveHyphen => {
                if let Some(last_piece) = out.last_mut() {
                    last_piece.text.pop();
                }
                return;
            }
            HyphenAction::KeepHyphen => return,
            HyphenAction::SpaceAfter => {}
        }
    }
    if should_join_without_space(last_char, first_char) {
        return;
    }
    let shared_uri = out
        .last()
        .and_then(|a| a.uri.as_ref())
        .filter(|u| next_pieces.first().and_then(|b| b.uri.as_ref()) == Some(*u))
        .cloned();
    out.push(InlinePiece {
        text: " ".to_string(),
        bold: false,
        italic: false,
        strike: false,
        script: TextFormat::Normal,
        uri: shared_uri,
        is_newline: false,
    });
}

fn bridge_whitespace_styles(pieces: &mut [InlinePiece]) {
    let len = pieces.len();
    for i in 1..len.saturating_sub(1) {
        if !pieces[i].is_whitespace_only() {
            continue;
        }
        let left = (0..i).rev().find(|&j| !pieces[j].is_whitespace_only());
        let right = ((i + 1)..len).find(|&j| !pieces[j].is_whitespace_only());
        let (Some(l), Some(r)) = (left, right) else {
            continue;
        };
        if pieces[l].is_newline || pieces[r].is_newline {
            continue;
        }
        if pieces[l].uri.is_some() && pieces[l].uri == pieces[r].uri {
            pieces[i].uri = pieces[l].uri.clone();
        }
        if pieces[i].uri == pieces[l].uri && pieces[i].uri == pieces[r].uri {
            pieces[i].bold |= pieces[l].bold && pieces[r].bold;
            pieces[i].italic |= pieces[l].italic && pieces[r].italic;
            pieces[i].strike |= pieces[l].strike && pieces[r].strike;
            if pieces[l].script == pieces[r].script {
                pieces[i].script = pieces[l].script;
            }
        }
    }
}

fn coalesce_pieces(pieces: Vec<InlinePiece>) -> Vec<InlinePiece> {
    let mut merged: Vec<InlinePiece> = Vec::with_capacity(pieces.len());
    for piece in pieces {
        if piece.text.is_empty() {
            continue;
        }
        if let Some(prev) = merged.last_mut()
            && prev.same_format(&piece)
        {
            prev.text.push_str(&piece.text);
        } else {
            merged.push(piece);
        }
    }
    suppress_cjk_bold_flicker(&mut merged);
    merged
}

fn suppress_cjk_bold_flicker(pieces: &mut Vec<InlinePiece>) {
    let mut total_cjk = 0usize;
    let mut bold_cjk = 0usize;
    let mut total_non_ws = 0usize;
    let mut transitions = 0usize;
    let mut bold_runs = 0usize;
    let mut short_bold_runs = 0usize;
    let mut prev_bold: Option<bool> = None;

    for piece in pieces.iter() {
        let mut piece_cjk = 0usize;
        let mut piece_non_ws = 0usize;
        for ch in piece.text.chars() {
            if is_pdf_whitespace(ch) {
                continue;
            }
            piece_non_ws += 1;
            if is_cjk_ideograph(ch) {
                piece_cjk += 1;
            }
        }
        if piece_non_ws == 0 {
            continue;
        }
        total_non_ws += piece_non_ws;
        total_cjk += piece_cjk;
        if piece.bold {
            bold_cjk += piece_cjk;
            if prev_bold != Some(true) {
                bold_runs += 1;
                if piece_non_ws <= 6 {
                    short_bold_runs += 1;
                }
            }
        }
        if let Some(prev) = prev_bold
            && prev != piece.bold
        {
            transitions += 1;
        }
        prev_bold = Some(piece.bold);
    }

    let is_flicker = total_cjk >= 12
        && total_cjk * 10 >= total_non_ws * 4
        && transitions >= 6
        && bold_runs >= 3
        && short_bold_runs * 10 >= bold_runs * 6
        && bold_cjk * 10 >= total_cjk
        && bold_cjk * 10 <= total_cjk * 9;
    if !is_flicker {
        return;
    }
    for piece in pieces.iter_mut() {
        piece.bold = false;
    }
    let mut coalesced: Vec<InlinePiece> = Vec::with_capacity(pieces.len());
    for piece in pieces.drain(..) {
        if let Some(prev) = coalesced.last_mut()
            && prev.same_format(&piece)
        {
            prev.text.push_str(&piece.text);
        } else {
            coalesced.push(piece);
        }
    }
    *pieces = coalesced;
}

fn needs_html_inline_runs(pieces: &[InlinePiece]) -> bool {
    pieces.windows(2).any(|w| {
        !w[0].is_newline
            && !w[1].is_newline
            && ((w[0].bold && w[1].bold && w[0].italic != w[1].italic)
                || (w[0].italic && w[1].italic && w[0].bold != w[1].bold))
    })
}

fn emit_inline_pieces(pieces: &[InlinePiece], in_gfm_table: bool) -> String {
    if needs_html_inline_runs(pieces) {
        return emit_html_style_runs(pieces, in_gfm_table);
    }
    let mut out = String::new();
    let mut open_uri: Option<&str> = None;
    for (idx, piece) in pieces.iter().enumerate() {
        let next_uri = piece.uri.as_deref();
        let opening_link = if open_uri != next_uri {
            if let Some(uri) = open_uri.take() {
                close_markdown_link(&mut out, uri);
            }
            next_uri
        } else {
            None
        };
        if piece.is_newline {
            out.push('\n');
            continue;
        }
        let prev_ch = out.chars().last();
        let next_ch = pieces
            .get(idx + 1)
            .and_then(|next| next.text.chars().next());
        let opened = append_formatted_piece(
            &mut out,
            piece,
            prev_ch,
            next_ch,
            in_gfm_table,
            opening_link.is_some(),
        );
        if opened {
            open_uri = opening_link;
        }
    }
    if let Some(uri) = open_uri {
        close_markdown_link(&mut out, uri);
    }
    out
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum InlineTag<'a> {
    Link(&'a str),
    Bold,
    Italic,
    Strike,
    Sup,
    Sub,
}

fn inline_tags(piece: &InlinePiece) -> [Option<InlineTag<'_>>; 5] {
    [
        piece.uri.as_deref().map(InlineTag::Link),
        piece.bold.then_some(InlineTag::Bold),
        piece.italic.then_some(InlineTag::Italic),
        piece.strike.then_some(InlineTag::Strike),
        match piece.script {
            TextFormat::Normal => None,
            TextFormat::Superscript => Some(InlineTag::Sup),
            TextFormat::Subscript => Some(InlineTag::Sub),
        },
    ]
}

fn write_inline_tag(out: &mut String, tag: InlineTag<'_>, close: bool) {
    let name = match tag {
        InlineTag::Link(_) => "a",
        InlineTag::Bold => "strong",
        InlineTag::Italic => "em",
        InlineTag::Strike => "del",
        InlineTag::Sup => "sup",
        InlineTag::Sub => "sub",
    };
    out.push('<');
    if close {
        out.push('/');
    }
    out.push_str(name);
    if !close && let InlineTag::Link(uri) = tag {
        out.push_str(" href=\"");
        out.push_str(&escape_html_text(uri).replace('"', "&quot;"));
        out.push('"');
    }
    out.push('>');
}

fn emit_html_style_runs(pieces: &[InlinePiece], in_gfm_table: bool) -> String {
    let mut out = String::new();
    let mut active = [None; 5];
    let mut active_len = 0;
    for piece in pieces {
        let mut tags = [None; 5];
        let mut len = 0;
        if !piece.is_newline {
            for tag in inline_tags(piece).into_iter().flatten() {
                tags[len] = Some(tag);
                len += 1;
            }
        }
        let common = (0..active_len.min(len))
            .take_while(|&i| active[i] == tags[i])
            .count();
        for tag in active[common..active_len].iter().rev().flatten() {
            write_inline_tag(&mut out, *tag, true);
        }
        for tag in tags[common..len].iter().flatten() {
            write_inline_tag(&mut out, *tag, false);
        }
        active = tags;
        active_len = len;
        let escaped = escape_html_text(&piece.text.replace('\u{0000}', ""));
        if in_gfm_table {
            out.push_str(&escaped.replace('|', "&#124;"));
        } else {
            out.push_str(&escaped);
        }
    }
    for tag in active[..active_len].iter().rev().flatten() {
        write_inline_tag(&mut out, *tag, true);
    }
    out
}

fn close_markdown_link(out: &mut String, uri: &str) {
    let trimmed_len = out.trim_end_matches(is_pdf_whitespace).len();
    let trailing = out[trimmed_len..].to_string();
    out.truncate(trimmed_len);
    out.push_str("](");
    out.push_str(&format_markdown_uri_destination(uri));
    out.push(')');
    out.push_str(&trailing);
}

fn append_formatted_piece(
    out: &mut String,
    piece: &InlinePiece,
    prev_ch: Option<char>,
    next_ch: Option<char>,
    in_gfm_table: bool,
    open_link_before_core: bool,
) -> bool {
    let cleaned = piece.text.replace('\u{0000}', "");
    let lead_bytes = cleaned.len() - cleaned.trim_start_matches(is_pdf_whitespace).len();
    let tail_start = cleaned.trim_end_matches(is_pdf_whitespace).len();
    if lead_bytes >= tail_start {
        out.push_str(&cleaned);
        return false;
    }
    let leading = &cleaned[..lead_bytes];
    let core = &cleaned[lead_bytes..tail_start];
    let trailing = &cleaned[tail_start..];
    out.push_str(leading);
    if open_link_before_core {
        out.push('[');
    }

    let escaped = escape_inline_core(core, piece.uri.is_some(), in_gfm_table);
    let left_ctx = leading.chars().last().or(prev_ch);
    let right_ctx = trailing.chars().next().or(next_ch);
    let allow_star = core.chars().any(char::is_alphanumeric)
        && can_flank_emphasis(&escaped, left_ctx, right_ctx);
    let emit_bold = piece.bold && allow_star;
    let emit_italic = piece.italic && allow_star;

    let script_tag = match piece.script {
        TextFormat::Normal => None,
        TextFormat::Superscript => Some(("<sup>", "</sup>")),
        TextFormat::Subscript => Some(("<sub>", "</sub>")),
    };
    if let Some((open, _)) = script_tag {
        out.push_str(open);
    }

    if piece.strike {
        out.push_str("~~");
    }
    if emit_bold && emit_italic {
        out.push_str("***");
    } else if emit_bold {
        out.push_str("**");
    } else if emit_italic {
        out.push('*');
    }
    out.push_str(&escaped);
    if emit_bold && emit_italic {
        out.push_str("***");
    } else if emit_bold {
        out.push_str("**");
    } else if emit_italic {
        out.push('*');
    }
    if piece.strike {
        out.push_str("~~");
    }
    if let Some((_, close)) = script_tag {
        out.push_str(close);
    }
    out.push_str(trailing);
    open_link_before_core
}

fn escape_inline_core(text: &str, in_link: bool, in_gfm_table: bool) -> String {
    let mut out = String::with_capacity(text.len());
    push_escaped_markdown(&mut out, text, in_link, in_gfm_table);
    out
}

fn can_flank_emphasis(core: &str, prev_ch: Option<char>, next_ch: Option<char>) -> bool {
    let (Some(first), Some(last)) = (core.chars().next(), core.chars().last()) else {
        return false;
    };
    let left_ok = !is_markdown_punct(first)
        || prev_ch.is_none_or(|c| c.is_whitespace() || is_markdown_punct(c));
    let right_ok = !is_markdown_punct(last)
        || next_ch.is_none_or(|c| c.is_whitespace() || is_markdown_punct(c));
    left_ok && right_ok
}

fn is_markdown_punct(ch: char) -> bool {
    ch.is_ascii_punctuation()
        || is_cjk_punctuation(ch)
        || matches!(
            ch as u32,
            0x00A1..=0x00BF
                | 0x2010..=0x2027
                | 0x2030..=0x205E
                | 0xFF01..=0xFF0F
                | 0xFF1A..=0xFF20
                | 0xFF3B..=0xFF40
                | 0xFF5B..=0xFF65
        )
}

fn render_single_column_table_blocks(
    table: &Table,
    config: &MarkdownConfig,
    mut rows: Option<&mut Vec<(usize, usize, usize)>>,
) -> String {
    let mut renderer = MarkdownRenderer::new(config);
    let mut wrote_any = false;
    let mut line = 1;
    for (r, row) in table.rows.iter().enumerate() {
        let Some(cell) = row
            .cell_ids
            .first()
            .and_then(|id| table.cells.get(id.index()))
            .filter(|cell| cell.row == r && cell.col == 0)
        else {
            continue;
        };
        let mut cell_renderer = MarkdownRenderer::new(config);
        cell_renderer.write_block_slice(&cell.contents, false);
        let block = cell_renderer.finish();
        if block.trim().is_empty() {
            continue;
        }
        if wrote_any {
            renderer.writer.write_str("\n\n");
            line += 2;
        }
        if let Some(rows) = &mut rows {
            let end = line + newline_count(block.trim());
            rows.push((r, line, end));
            line = end;
        }
        renderer.writer.write_str(block.trim());
        wrote_any = true;
    }
    renderer.finish()
}

fn render_gfm_table_with_config(table: &Table, config: &MarkdownConfig) -> String {
    if table.rows.is_empty() || table.col_count == 0 {
        return String::new();
    }
    let mut lines = Vec::with_capacity(table.rows.len() + 1);
    for (r, row) in table.rows.iter().enumerate() {
        let mut line = String::from("|");
        for c in 0..table.col_count {
            let cell_text = row
                .cell_ids
                .get(c)
                .and_then(|id| table.cells.get(id.index()))
                .filter(|cell| cell.row == r && cell.col == c)
                .map(|cell| format_gfm_cell(cell, config))
                .unwrap_or_else(|| " ".to_string());
            line.push_str(&cell_text);
            line.push('|');
        }
        lines.push(line);
        if r == 0 {
            let mut sep = String::from("|");
            for _ in 0..table.col_count {
                sep.push_str("---|");
            }
            lines.push(sep);
        }
    }
    lines.join("\n")
}

fn format_gfm_cell(cell: &TableCell, config: &MarkdownConfig) -> String {
    let mut renderer = MarkdownRenderer::new(config);
    renderer.table_nesting = 1;
    renderer.write_block_slice(&cell.contents, true);
    let rendered = renderer.finish();
    if rendered.trim().is_empty() {
        " ".to_string()
    } else {
        rendered.replace('\n', "<br>")
    }
}

fn leading_header_row_count(table: &Table) -> usize {
    let mut count = 0;
    for r in 0..table.rows.len() {
        if table.rows[r].is_header_row || table.is_header_row_by_cells(r) {
            count += 1;
        } else {
            break;
        }
    }
    if count == 0 {
        return 0;
    }
    let mut end = count;
    loop {
        let mut extended = end;
        for cell in &table.cells {
            if cell.row < end && cell.row + cell.row_span > extended {
                extended = (cell.row + cell.row_span).min(table.rows.len());
            }
        }
        if extended == end {
            break;
        }
        end = extended;
    }
    end
}

fn push_html_row(out: &mut String, table: &Table, r: usize, config: &MarkdownConfig) {
    out.push_str("<tr>");
    let row = &table.rows[r];
    for c in 0..table.col_count {
        let Some(cell) = row
            .cell_ids
            .get(c)
            .and_then(|id| table.cells.get(id.index()))
            .filter(|cell| cell.row == r && cell.col == c)
        else {
            continue;
        };
        let tag = if cell.is_header() { "th" } else { "td" };
        out.push('<');
        out.push_str(tag);
        if cell.row_span > 1 {
            let _ = write!(out, " rowspan=\"{}\"", cell.row_span);
        }
        if cell.col_span > 1 {
            let _ = write!(out, " colspan=\"{}\"", cell.col_span);
        }
        out.push('>');
        out.push_str(&format_html_cell(cell, config));
        out.push_str("</");
        out.push_str(tag);
        out.push('>');
    }
    out.push_str("</tr>\n");
}

fn format_html_cell(cell: &TableCell, config: &MarkdownConfig) -> String {
    let mut parts = Vec::new();
    for node in &cell.contents {
        collect_html_cell_node(node, &mut parts, config);
    }
    parts.join("<br>")
}

fn collect_html_cell_node(node: &LayoutNode, parts: &mut Vec<String>, config: &MarkdownConfig) {
    match node {
        LayoutNode::Paragraph(paragraph) => {
            push_html_lines(&paragraph.lines, &paragraph.hyphenation, parts);
        }
        LayoutNode::Heading(heading) => {
            push_html_lines(
                &heading.paragraph.lines,
                &heading.paragraph.hyphenation,
                parts,
            );
        }
        LayoutNode::Caption(caption) => {
            push_html_lines(
                &caption.paragraph.lines,
                &caption.paragraph.hyphenation,
                parts,
            );
        }
        LayoutNode::TextLine(line) => {
            push_html_lines(
                std::slice::from_ref(line),
                &crate::model::HyphenationMode::default(),
                parts,
            );
        }
        LayoutNode::List(list) => {
            for item in &list.items {
                push_html_lines(&item.lines, &item.hyphenation, parts);
                for child in &item.contents {
                    collect_html_cell_node(child, parts, config);
                }
            }
        }
        LayoutNode::Table(nested) => {
            for cell in &nested.cells {
                for child in &cell.contents {
                    collect_html_cell_node(child, parts, config);
                }
            }
        }
        LayoutNode::HeaderFooter(hf) => {
            for child in &hf.contents {
                collect_html_cell_node(child, parts, config);
            }
        }
        LayoutNode::Image(image) => push_html_asset(
            image.asset_file.as_deref(),
            image.alt_text.as_deref(),
            config,
            parts,
        ),
        LayoutNode::Figure(figure) => push_html_asset(
            figure.asset_file.as_deref(),
            figure.alt_text.as_deref(),
            config,
            parts,
        ),
        LayoutNode::LineArt(_) => {}
    }
}

fn push_html_asset(
    file: Option<&str>,
    alt: Option<&str>,
    config: &MarkdownConfig,
    parts: &mut Vec<String>,
) {
    let (Some(file), Some(prefix)) = (file, config.image_link_prefix.as_deref()) else {
        return;
    };
    let target = format!("{}/{file}", prefix.trim_end_matches('/'));
    parts.push(format!(
        "<img src=\"{}\" alt=\"{}\">",
        escape_html_text(&target).replace('"', "&quot;"),
        escape_html_text(alt.unwrap_or("")).replace('"', "&quot;")
    ));
}

fn push_html_lines(lines: &[TextLine], policy: &dyn HyphenationPolicy, parts: &mut Vec<String>) {
    if !lines
        .iter()
        .flat_map(|line| &line.spans)
        .any(|span| span.format != TextFormat::Normal)
    {
        let text = crate::layout::text_utils::join_lines_text_with_policy(lines, policy);
        let text = text.trim();
        if !text.is_empty() {
            parts.push(escape_html_text(text).replace('\n', "<br>"));
        }
        return;
    }
    let pieces = coalesce_pieces(collect_joined_pieces(
        lines,
        policy,
        InlineRenderOpts {
            allow_links: false,
            allow_emphasis: false,
            allow_bold: false,
            in_gfm_table: false,
            keep_line_breaks: false,
            skip_leading_chars: 0,
            preserve_leading_spaces: false,
        },
    ));
    let mut html = String::new();
    for piece in pieces {
        let text = escape_html_text(&piece.text);
        let (open, close) = match piece.script {
            TextFormat::Normal => ("", ""),
            TextFormat::Superscript => ("<sup>", "</sup>"),
            TextFormat::Subscript => ("<sub>", "</sub>"),
        };
        html.push_str(open);
        html.push_str(&text);
        html.push_str(close);
    }
    if !html.trim().is_empty() {
        parts.push(html.trim().to_owned());
    }
}
