use super::figure::{FigureNode, ImageNode, LineArtNode};
use super::geometry::{
    BBox, Bounded, FontSize, HeadingLevel, LooseBBox, NodeId, PageIndex, PaintOrder, Pt, Rgba,
    RotationDeg,
};
use super::primitive::{HiddenTextAudit, PageStats, TextRenderMode, TextSpan};
use super::table::Table;
use crate::layout::text_utils::{HyphenationPolicy, join_lines_text_with_policy};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TextFormat {
    #[default]
    Normal,
    Superscript,
    Subscript,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextAlignment {
    Left,
    Right,
    Center,
    Justify,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HeaderFooterKind {
    Header,
    Footer,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum NumberingStyle {
    Unordered,
    Arabic,
    RomanUpper,
    RomanLower,
    Roman,
    AlphaUpper,
    AlphaLower,
    Alpha,
    Korean,
    CircledArabic,
    Chinese,
    Ordered,
    Description,
    #[default]
    Unknown,
}

impl NumberingStyle {
    pub const fn is_unordered(self) -> bool {
        matches!(self, Self::Unordered)
    }

    pub const fn is_ordered(self) -> bool {
        !matches!(self, Self::Unordered | Self::Description | Self::Unknown)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SemanticLevel {
    DocTitle,
    Subtitle,
    Depth(usize),
}

impl SemanticLevel {
    pub fn as_label(self) -> String {
        match self {
            Self::DocTitle => "Doctitle".to_string(),
            Self::Subtitle => "Subtitle".to_string(),
            Self::Depth(depth) => depth.to_string(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct StyledSpan {
    pub text: String,
    pub bbox: BBox,
    pub loose_bbox: LooseBBox,
    pub origin_x: Pt,
    pub baseline: Pt,
    pub font_name: String,
    pub font_size: FontSize,
    pub font_weight: f32,
    pub is_bold: bool,
    pub is_italic: bool,
    pub is_monospace: bool,
    pub rotation: RotationDeg,
    pub fill_color: Rgba,
    pub stroke_color: Option<Rgba>,
    pub render_mode: TextRenderMode,
    pub paint_order: PaintOrder,
    pub format: TextFormat,
    pub is_strikethrough: bool,
    pub is_underlined: bool,
    pub is_hidden: bool,
    pub uri: Option<String>,
    pub symbol_ends: Vec<f32>,
    pub glyph_boxes: Vec<BBox>,
    pub preceded_by_space: bool,
    pub followed_by_space: bool,
    pub ends_with_pdf_hyphen: bool,
}

impl StyledSpan {
    pub fn from_raw(span: &TextSpan) -> Self {
        let bbox = if !span.loose_bbox.is_empty() && span.rotation.0.to_radians().cos().abs() >= 0.7
        {
            BBox::new(
                span.bbox.left.0,
                span.loose_bbox.bottom.0.min(span.bbox.bottom.0),
                span.bbox.right.0,
                span.loose_bbox.top.0.max(span.bbox.top.0),
            )
        } else {
            span.bbox
        };
        let loose_bbox = if span.loose_bbox.is_empty() {
            LooseBBox::new(bbox)
        } else {
            LooseBBox::new(span.loose_bbox)
        };
        Self {
            text: span.text.clone(),
            bbox,
            loose_bbox,
            origin_x: span.origin.0,
            baseline: span.origin.1,
            font_name: span.font_name.clone(),
            font_size: span.font_size,
            font_weight: span.effective_font_weight(),
            is_bold: span.is_bold,
            is_italic: span.is_italic,
            is_monospace: span.is_monospace(),
            rotation: span.rotation,
            fill_color: span.fill_color,
            stroke_color: span.stroke_color,
            render_mode: span.render_mode,
            paint_order: span.paint_order,
            format: TextFormat::Normal,
            is_strikethrough: false,
            is_underlined: false,
            is_hidden: false,
            uri: None,
            symbol_ends: span.symbol_ends.clone(),
            glyph_boxes: span.glyph_boxes.clone(),
            preceded_by_space: false,
            followed_by_space: span.followed_by_space,
            ends_with_pdf_hyphen: span.ends_with_pdf_hyphen,
        }
    }

    pub fn space(left: f32, right: f32, template: &Self) -> Self {
        let bbox = BBox::new(left, template.bbox.bottom.0, right, template.bbox.top.0);
        Self {
            text: " ".to_string(),
            bbox,
            loose_bbox: LooseBBox::new(bbox),
            origin_x: Pt(left),
            baseline: template.baseline,
            font_name: template.font_name.clone(),
            font_size: template.font_size,
            font_weight: template.font_weight,
            is_bold: template.is_bold,
            is_italic: template.is_italic,
            is_monospace: template.is_monospace,
            rotation: template.rotation,
            fill_color: template.fill_color,
            stroke_color: template.stroke_color,
            render_mode: template.render_mode,
            paint_order: template.paint_order,
            format: template.format,
            is_strikethrough: false,
            is_underlined: false,
            is_hidden: template.is_hidden,
            uri: None,
            symbol_ends: vec![bbox.left.0, bbox.right.0],
            glyph_boxes: vec![bbox],
            preceded_by_space: false,
            followed_by_space: false,
            ends_with_pdf_hyphen: false,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub fn is_whitespace_only(&self) -> bool {
        self.text.chars().all(is_pdf_whitespace)
    }

    pub fn char_len(&self) -> usize {
        self.text.chars().count()
    }

    pub fn symbol_start_x(&self, char_idx: usize) -> Option<f32> {
        let count = self.char_len();
        if char_idx >= count {
            return None;
        }
        if self.symbol_ends.len() == count + 1 {
            return Some(self.symbol_ends[char_idx]);
        }
        let step = self.bbox.width().0 / count as f32;
        Some(self.bbox.left.0 + step * char_idx as f32)
    }

    pub fn symbol_end_x(&self, char_idx: usize) -> Option<f32> {
        let count = self.char_len();
        if char_idx >= count {
            return None;
        }
        if self.symbol_ends.len() == count + 1 {
            return Some(self.symbol_ends[char_idx + 1]);
        }
        let step = self.bbox.width().0 / count as f32;
        Some(self.bbox.left.0 + step * (char_idx + 1) as f32)
    }

    pub fn symbol_width(&self, char_idx: usize) -> Option<f32> {
        let start = self.symbol_start_x(char_idx)?;
        let end = self.symbol_end_x(char_idx)?;
        Some((end - start).max(0.0))
    }

    pub fn has_char_positions(&self) -> bool {
        let count = self.char_len();
        count > 0 && (self.glyph_boxes.len() == count || self.symbol_ends.len() == count + 1)
    }

    pub fn char_bbox(&self, char_idx: usize) -> Option<BBox> {
        let count = self.char_len();
        if char_idx >= count {
            return None;
        }
        if self.glyph_boxes.len() == count {
            return Some(self.glyph_boxes[char_idx]);
        }
        if self.symbol_ends.len() == count + 1 {
            return Some(BBox::new(
                self.symbol_ends[char_idx],
                self.bbox.bottom.0,
                self.symbol_ends[char_idx + 1],
                self.bbox.top.0,
            ));
        }
        Some(interpolated_char_bbox(
            self.bbox,
            self.rotation,
            char_idx,
            count,
        ))
    }

    pub fn slice_chars(&self, start: usize, end: usize) -> Option<Self> {
        let count = self.char_len();
        let start = start.min(count);
        let end = end.min(count);
        if start >= end {
            return None;
        }
        let byte_start = char_to_byte_index(&self.text, start);
        let byte_end = char_to_byte_index(&self.text, end);
        let symbol_ends = if self.symbol_ends.len() == count + 1 {
            self.symbol_ends[start..=end].to_vec()
        } else {
            Vec::new()
        };
        let glyph_boxes = if self.glyph_boxes.len() == count {
            self.glyph_boxes[start..end].to_vec()
        } else {
            Vec::new()
        };
        let bbox = self.sliced_bbox(start, end, &glyph_boxes);
        let loose_bbox = self.sliced_loose_bbox(start, end, count, bbox);
        let slice_text = &self.text[byte_start..byte_end];
        let ends_with_pdf_hyphen = self.ends_with_pdf_hyphen
            && (end == count
                || (self.text[byte_end..].chars().all(is_pdf_whitespace)
                    && slice_text
                        .chars()
                        .last()
                        .is_some_and(|c| matches!(c, '-' | '\u{00AD}'))));
        Some(Self {
            text: slice_text.to_string(),
            bbox,
            loose_bbox,
            origin_x: self.origin_x,
            baseline: self.baseline,
            font_name: self.font_name.clone(),
            font_size: self.font_size,
            font_weight: self.font_weight,
            is_bold: self.is_bold,
            is_italic: self.is_italic,
            is_monospace: self.is_monospace,
            rotation: self.rotation,
            fill_color: self.fill_color,
            stroke_color: self.stroke_color,
            render_mode: self.render_mode,
            paint_order: self.paint_order,
            format: self.format,
            is_strikethrough: self.is_strikethrough,
            is_underlined: self.is_underlined,
            is_hidden: self.is_hidden,
            uri: self.uri.clone(),
            symbol_ends,
            glyph_boxes,
            preceded_by_space: start == 0 && self.preceded_by_space,
            followed_by_space: end == count && self.followed_by_space,
            ends_with_pdf_hyphen,
        })
    }

    fn sliced_bbox(&self, start: usize, end: usize, glyph_boxes: &[BBox]) -> BBox {
        let is_horizontal_ltr = self.rotation.0.to_radians().cos() >= 0.7;
        if let Some((first, rest)) = glyph_boxes.split_first() {
            let union_box = rest.iter().fold(*first, |acc, &b| acc.union(b));
            return if is_horizontal_ltr {
                BBox::new(
                    union_box.left.0,
                    self.bbox.bottom.0,
                    union_box.right.0,
                    self.bbox.top.0,
                )
            } else {
                union_box
            };
        }
        if is_horizontal_ltr {
            let left = self.symbol_start_x(start).unwrap_or(self.bbox.left.0);
            let right = self.symbol_end_x(end - 1).unwrap_or(self.bbox.right.0);
            return BBox::new(left, self.bbox.bottom.0, right, self.bbox.top.0);
        }
        let mut merged: Option<BBox> = None;
        for idx in start..end {
            if let Some(cb) = self.char_bbox(idx) {
                merged = Some(merged.map_or(cb, |acc| acc.union(cb)));
            }
        }
        merged.unwrap_or(self.bbox)
    }

    fn sliced_loose_bbox(&self, start: usize, end: usize, count: usize, tight: BBox) -> LooseBBox {
        if self.loose_bbox.is_empty() {
            return LooseBBox::new(tight);
        }
        if start == 0 && end == count {
            return self.loose_bbox;
        }
        let is_horizontal_ltr = self.rotation.0.to_radians().cos() >= 0.7;
        if !is_horizontal_ltr {
            return LooseBBox::new(tight);
        }
        let orig = self.loose_bbox.inner();
        let left = if start == 0 {
            orig.left.0.min(tight.left.0)
        } else {
            tight.left.0
        };
        let right = if end == count {
            orig.right.0.max(tight.right.0)
        } else {
            tight.right.0
        };
        LooseBBox::new(BBox::new(
            left,
            orig.bottom.0.min(tight.bottom.0),
            right,
            orig.top.0.max(tight.top.0),
        ))
    }

    pub fn symbol_boundary_x(&self, idx: usize) -> Option<f32> {
        let count = self.char_len();
        if idx > count {
            return None;
        }
        if self.symbol_ends.len() == count + 1 {
            return Some(self.symbol_ends[idx]);
        }
        if count == 0 {
            return Some(self.bbox.left.0);
        }
        let step = self.bbox.width().0 / count as f32;
        Some(self.bbox.left.0 + step * idx as f32)
    }

    pub fn symbol_start_index_by_x(&self, coord: f32) -> Option<usize> {
        let count = self.char_len();
        (0..=count).find(|&idx| self.symbol_boundary_x(idx).is_some_and(|x| x >= coord))
    }

    pub fn symbol_end_index_by_x(&self, coord: f32) -> Option<usize> {
        let count = self.char_len();
        (0..=count)
            .rev()
            .find(|&idx| self.symbol_boundary_x(idx).is_some_and(|x| x < coord))
    }

    pub fn trimmed(&self) -> Option<Self> {
        let chars: Vec<char> = self.text.chars().collect();
        let leading = chars.iter().take_while(|&&c| is_pdf_whitespace(c)).count();
        let trailing = chars
            .iter()
            .rev()
            .take_while(|&&c| is_pdf_whitespace(c))
            .count();
        let end = chars.len().saturating_sub(trailing);
        if leading >= end {
            return None;
        }
        if leading == 0 && trailing == 0 {
            Some(self.clone())
        } else {
            self.slice_chars(leading, end)
        }
    }

    pub fn slice_x_range(&self, left_x: f32, right_x: f32, trim: bool) -> Option<Self> {
        let count = self.char_len();
        let start = self.symbol_start_index_by_x(left_x)?;
        let raw_end = self.symbol_end_index_by_x(right_x)?;
        let end = if raw_end != count {
            raw_end + 1
        } else {
            raw_end
        };
        let sliced = self.slice_chars(start, end)?;
        if trim { sliced.trimmed() } else { Some(sliced) }
    }

    pub fn slice_before_x(&self, left_x: f32) -> Option<Self> {
        let count = self.char_len();
        let raw_end = self.symbol_end_index_by_x(left_x)?;
        let end = if raw_end != count {
            raw_end + 1
        } else {
            raw_end
        };
        self.slice_chars(0, end)?.trimmed()
    }

    pub fn slice_after_x(&self, right_x: f32) -> Option<Self> {
        let count = self.char_len();
        let start = self.symbol_start_index_by_x(right_x)?;
        self.slice_chars(start, count)?.trimmed()
    }
}

impl Bounded for StyledSpan {
    fn bbox(&self) -> BBox {
        self.bbox
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TextLine {
    pub page: PageIndex,
    pub bbox: BBox,
    pub baseline: Pt,
    pub font_size: FontSize,
    pub rotation: RotationDeg,
    pub spans: Vec<StyledSpan>,
    pub is_hidden: bool,
    pub is_list_line: bool,
    pub connected_bullet: Option<BBox>,
}

impl TextLine {
    pub fn from_span(page: PageIndex, span: StyledSpan) -> Self {
        let bbox = span.bbox;
        let baseline = span.baseline;
        let font_size = span.font_size;
        let rotation = span.rotation;
        let is_hidden = span.is_hidden;
        Self {
            page,
            bbox,
            baseline,
            font_size,
            rotation,
            spans: vec![span],
            is_hidden,
            is_list_line: false,
            connected_bullet: None,
        }
    }

    pub fn from_spans(page: PageIndex, spans: Vec<StyledSpan>) -> Option<Self> {
        let mut iter = spans.into_iter();
        let first = iter.next()?;
        let mut line = Self::from_span(page, first);
        for span in iter {
            line.push_span(span);
        }
        Some(line)
    }

    pub fn push_span(&mut self, span: StyledSpan) {
        let prev_space_only = self.is_whitespace_only();
        let next_space_only = span.is_whitespace_only();
        if self.spans.is_empty() {
            self.bbox = span.bbox;
            self.baseline = span.baseline;
            self.font_size = span.font_size;
            self.rotation = span.rotation;
            self.is_hidden = span.is_hidden;
        } else {
            self.bbox = self.bbox.union(span.bbox);
            if !next_space_only && (prev_space_only || span.font_size.0 > self.font_size.0) {
                self.font_size = span.font_size;
                self.baseline = span.baseline;
            }
            self.is_hidden &= span.is_hidden;
        }
        self.spans.push(span);
    }

    pub fn text(&self) -> String {
        let cap: usize = self.spans.iter().map(|s| s.text.len()).sum();
        let mut out = String::with_capacity(cap);
        for span in &self.spans {
            out.push_str(&span.text);
        }
        out
    }

    pub fn is_empty(&self) -> bool {
        self.spans.is_empty() || self.spans.iter().all(StyledSpan::is_empty)
    }

    pub fn is_whitespace_only(&self) -> bool {
        self.spans.iter().all(StyledSpan::is_whitespace_only)
    }

    pub fn first_span(&self) -> Option<&StyledSpan> {
        self.spans.first()
    }

    pub fn last_span(&self) -> Option<&StyledSpan> {
        self.spans.last()
    }

    pub fn last_normal_span(&self) -> Option<&StyledSpan> {
        if self.spans.len() < 2 {
            return None;
        }
        self.spans[..self.spans.len() - 1]
            .iter()
            .rev()
            .find(|span| span.format == TextFormat::Normal)
    }

    pub fn dominant_font_weight(&self) -> f32 {
        dominant_f32(
            self.spans
                .iter()
                .filter(|s| !s.is_whitespace_only())
                .map(|s| (s.font_weight, s.char_len().max(1))),
        )
        .unwrap_or(400.0)
    }

    pub fn dominant_font_name(&self) -> &str {
        dominant_str(
            self.spans
                .iter()
                .filter(|s| !s.is_whitespace_only())
                .map(|s| (s.font_name.as_str(), s.char_len().max(1))),
        )
        .unwrap_or("")
    }

    pub fn dominant_fill_color(&self) -> Rgba {
        dominant_rgba(
            self.spans
                .iter()
                .filter(|s| !s.is_whitespace_only())
                .map(|s| (s.fill_color, s.char_len().max(1))),
        )
        .unwrap_or(Rgba::BLACK)
    }

    pub fn symbol_start_x(&self, char_idx: usize) -> Option<f32> {
        let mut offset = 0usize;
        for span in &self.spans {
            let len = span.char_len();
            if char_idx < offset + len {
                return span.symbol_start_x(char_idx - offset);
            }
            offset += len;
        }
        None
    }

    pub fn symbol_end_x(&self, char_idx: usize) -> Option<f32> {
        let mut offset = 0usize;
        for span in &self.spans {
            let len = span.char_len();
            if char_idx < offset + len {
                return span.symbol_end_x(char_idx - offset);
            }
            offset += len;
        }
        None
    }

    pub fn is_monospace(&self) -> bool {
        let mut mono = 0usize;
        let mut total = 0usize;
        for span in &self.spans {
            if !span.is_whitespace_only() {
                let len = span.char_len().max(1);
                total += len;
                if span.is_monospace {
                    mono += len;
                }
            }
        }
        total > 0 && mono * 2 >= total
    }

    pub fn is_italic(&self) -> bool {
        let mut italic = 0usize;
        let mut total = 0usize;
        for span in &self.spans {
            if !span.is_whitespace_only() {
                let len = span.char_len().max(1);
                total += len;
                if span.is_italic {
                    italic += len;
                }
            }
        }
        total > 0 && italic * 2 >= total
    }

    pub fn ends_with_pdf_hyphen(&self) -> bool {
        self.spans
            .iter()
            .rev()
            .find(|span| !span.is_whitespace_only())
            .is_some_and(|span| {
                span.ends_with_pdf_hyphen
                    && span
                        .text
                        .trim_end_matches(is_pdf_whitespace)
                        .chars()
                        .last()
                        .is_some_and(|ch| matches!(ch, '-' | '\u{00AD}'))
            })
    }
}

impl Bounded for TextLine {
    fn bbox(&self) -> BBox {
        self.bbox
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum HyphenationMode {
    #[default]
    Smart,
    KeepHyphen,
    RemoveHyphen,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Paragraph {
    pub id: Option<NodeId>,
    pub continuation_from: Option<NodeId>,
    pub continuation_to: Option<NodeId>,
    pub page: PageIndex,
    pub bbox: BBox,
    pub lines: Vec<TextLine>,
    pub alignment: Option<TextAlignment>,
    pub has_start_line: bool,
    pub has_end_line: bool,
    pub is_hidden: bool,
    pub is_code_block: bool,
    pub level: Option<SemanticLevel>,
    pub hyphenation: HyphenationMode,
}

impl Paragraph {
    pub fn from_line(line: TextLine) -> Self {
        let page = line.page;
        let bbox = line.bbox;
        let is_hidden = line.is_hidden;
        Self {
            id: None,
            continuation_from: None,
            continuation_to: None,
            page,
            bbox,
            lines: vec![line],
            alignment: None,
            has_start_line: false,
            has_end_line: false,
            is_hidden,
            is_code_block: false,
            level: None,
            hyphenation: HyphenationMode::default(),
        }
    }

    pub fn from_lines(lines: Vec<TextLine>) -> Option<Self> {
        let mut iter = lines.into_iter();
        let first = iter.next()?;
        let mut paragraph = Self::from_line(first);
        for line in iter {
            paragraph.push_line(line);
        }
        Some(paragraph)
    }

    pub fn from_code_lines(lines: Vec<TextLine>) -> Option<Self> {
        let mut paragraph = Self::from_lines(lines)?;
        paragraph.is_code_block = true;
        Some(paragraph)
    }

    pub fn push_line(&mut self, line: TextLine) {
        self.bbox = self.bbox.union(line.bbox);
        self.is_hidden &= line.is_hidden;
        self.lines.push(line);
    }

    pub fn push_lines(&mut self, lines: impl IntoIterator<Item = TextLine>) {
        for line in lines {
            self.push_line(line);
        }
    }

    pub fn first_line(&self) -> Option<&TextLine> {
        self.lines.first()
    }

    pub fn last_line(&self) -> Option<&TextLine> {
        self.lines.last()
    }

    pub fn text(&self) -> String {
        self.text_with_policy(&self.hyphenation)
    }

    pub fn text_with_policy(&self, policy: &dyn HyphenationPolicy) -> String {
        join_lines_text_with_policy(&self.lines, policy)
    }

    pub fn font_size(&self) -> FontSize {
        let value = dominant_f32(
            self.lines
                .iter()
                .flat_map(|line| line.spans.iter())
                .filter(|span| !span.is_whitespace_only())
                .map(|span| (span.font_size.0, span.char_len().max(1))),
        )
        .unwrap_or_else(|| self.first_line().map_or(0.0, |l| l.font_size.0));
        FontSize::new(value)
    }

    pub fn max_font_size(&self) -> FontSize {
        let value = self
            .lines
            .iter()
            .flat_map(|line| line.spans.iter())
            .filter(|span| !span.is_whitespace_only())
            .map(|span| span.font_size.0)
            .fold(0.0_f32, f32::max);
        FontSize::new(value)
    }

    pub fn font_weight(&self) -> f32 {
        dominant_f32(
            self.lines
                .iter()
                .flat_map(|line| line.spans.iter())
                .filter(|span| !span.is_whitespace_only())
                .map(|span| (span.font_weight, span.char_len().max(1))),
        )
        .unwrap_or(400.0)
    }

    pub fn font_name(&self) -> &str {
        dominant_str(
            self.lines
                .iter()
                .flat_map(|line| line.spans.iter())
                .filter(|span| !span.is_whitespace_only())
                .map(|span| (span.font_name.as_str(), span.char_len().max(1))),
        )
        .unwrap_or("")
    }

    pub fn fill_color(&self) -> Rgba {
        dominant_rgba(
            self.lines
                .iter()
                .flat_map(|line| line.spans.iter())
                .filter(|span| !span.is_whitespace_only())
                .map(|span| (span.fill_color, span.char_len().max(1))),
        )
        .unwrap_or(Rgba::BLACK)
    }

    pub fn distinct_font_sizes(&self) -> Vec<f32> {
        let mut sizes = Vec::new();
        for line in &self.lines {
            for span in &line.spans {
                let sz = span.font_size.0;
                if !sizes
                    .iter()
                    .any(|&existing: &f32| (existing - sz).abs() <= 1e-4)
                {
                    sizes.push(sz);
                }
            }
        }
        sizes
    }

    pub fn first_non_space_line(&self) -> Option<&TextLine> {
        self.lines.iter().find(|line| !line.is_whitespace_only())
    }

    pub fn nth_non_space_line(&self, index: usize) -> Option<&TextLine> {
        self.lines
            .iter()
            .filter(|line| !line.is_whitespace_only())
            .nth(index)
    }

    pub fn is_space_only(&self) -> bool {
        self.lines.is_empty() || self.lines.iter().all(TextLine::is_whitespace_only)
    }

    pub fn is_monospace(&self) -> bool {
        let mut mono = 0usize;
        let mut total = 0usize;
        for line in &self.lines {
            for span in &line.spans {
                if !span.is_whitespace_only() {
                    let len = span.char_len().max(1);
                    total += len;
                    if span.is_monospace {
                        mono += len;
                    }
                }
            }
        }
        total > 0 && mono * 2 >= total
    }

    pub fn is_italic(&self) -> bool {
        let mut italic = 0usize;
        let mut total = 0usize;
        for line in &self.lines {
            for span in &line.spans {
                if !span.is_whitespace_only() {
                    let len = span.char_len().max(1);
                    total += len;
                    if span.is_italic {
                        italic += len;
                    }
                }
            }
        }
        total > 0 && italic * 2 >= total
    }

    pub fn first_baseline(&self) -> Pt {
        self.first_line().map_or(Pt::ZERO, |line| line.baseline)
    }

    pub fn last_baseline(&self) -> Pt {
        self.last_line().map_or(Pt::ZERO, |line| line.baseline)
    }

    pub fn last_page(&self) -> PageIndex {
        self.last_line().map_or(self.page, |line| line.page)
    }
}

impl Bounded for Paragraph {
    fn bbox(&self) -> BBox {
        self.bbox
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Heading {
    pub id: Option<NodeId>,
    pub page: PageIndex,
    pub level: HeadingLevel,
    pub semantic_level: Option<SemanticLevel>,
    pub paragraph: Paragraph,
}

impl Heading {
    pub fn from_paragraph(paragraph: Paragraph, level: HeadingLevel) -> Self {
        let id = paragraph.id;
        let page = paragraph.page;
        Self {
            id,
            page,
            level,
            semantic_level: None,
            paragraph,
        }
    }
}

impl Bounded for Heading {
    fn bbox(&self) -> BBox {
        self.paragraph.bbox
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ListItem {
    pub id: Option<NodeId>,
    pub page: PageIndex,
    pub bbox: BBox,
    pub lines: Vec<TextLine>,
    pub label_length: usize,
    pub contents: Vec<LayoutNode>,
    pub hyphenation: HyphenationMode,
}

impl ListItem {
    pub fn from_line(line: TextLine) -> Self {
        let page = line.page;
        let bbox = line.bbox;
        Self {
            id: None,
            page,
            bbox,
            lines: vec![line],
            label_length: 0,
            contents: Vec::new(),
            hyphenation: HyphenationMode::default(),
        }
    }

    pub fn from_lines(lines: Vec<TextLine>) -> Option<Self> {
        let mut iter = lines.into_iter();
        let first = iter.next()?;
        let mut item = Self::from_line(first);
        for line in iter {
            item.push_line(line);
        }
        Some(item)
    }

    pub fn push_line(&mut self, line: TextLine) {
        self.bbox = self.bbox.union(line.bbox);
        self.lines.push(line);
    }

    pub fn push_lines(&mut self, lines: impl IntoIterator<Item = TextLine>) {
        for line in lines {
            self.push_line(line);
        }
    }

    pub fn first_line(&self) -> Option<&TextLine> {
        self.lines.first()
    }

    pub fn last_line(&self) -> Option<&TextLine> {
        self.lines.last()
    }

    pub fn text(&self) -> String {
        self.text_with_policy(&self.hyphenation)
    }

    pub fn text_with_policy(&self, policy: &dyn HyphenationPolicy) -> String {
        join_lines_text_with_policy(&self.lines, policy)
    }

    pub fn label_text(&self) -> String {
        self.text().chars().take(self.label_length).collect()
    }

    pub fn body_text(&self) -> String {
        self.text().chars().skip(self.label_length).collect()
    }

    pub fn font_size(&self) -> FontSize {
        self.as_paragraph()
            .map_or(FontSize::new(0.0), |p| p.font_size())
    }

    pub fn as_paragraph(&self) -> Option<Paragraph> {
        let mut para = Paragraph::from_lines(self.lines.clone())?;
        para.hyphenation = self.hyphenation;
        Some(para)
    }
}

impl Bounded for ListItem {
    fn bbox(&self) -> BBox {
        self.bbox
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ListBlock {
    pub id: Option<NodeId>,
    pub page: PageIndex,
    pub bbox: BBox,
    pub numbering_style: NumberingStyle,
    pub common_prefix: Option<String>,
    pub items: Vec<ListItem>,
    pub level: Option<SemanticLevel>,
    pub previous_list_id: Option<NodeId>,
    pub next_list_id: Option<NodeId>,
}

impl ListBlock {
    pub fn new(page: PageIndex, numbering_style: NumberingStyle) -> Self {
        Self {
            id: None,
            page,
            bbox: BBox::default(),
            numbering_style,
            common_prefix: None,
            items: Vec::new(),
            level: None,
            previous_list_id: None,
            next_list_id: None,
        }
    }

    pub fn push_item(&mut self, item: ListItem) {
        if self.items.is_empty() {
            self.page = item.page;
            self.bbox = item.bbox;
        } else {
            self.bbox = self.bbox.union(item.bbox);
        }
        self.items.push(item);
    }

    pub fn insert_item(&mut self, index: usize, item: ListItem) {
        if self.items.is_empty() {
            self.page = item.page;
            self.bbox = item.bbox;
        } else {
            self.bbox = self.bbox.union(item.bbox);
        }
        self.items.insert(index, item);
    }

    pub fn extend_from(&mut self, other: Self) {
        self.next_list_id = other.next_list_id;
        for item in other.items {
            self.push_item(item);
        }
    }

    pub fn first_item(&self) -> Option<&ListItem> {
        self.items.first()
    }

    pub fn last_item(&self) -> Option<&ListItem> {
        self.items.last()
    }

    pub fn last_item_mut(&mut self) -> Option<&mut ListItem> {
        self.items.last_mut()
    }

    pub fn font_size(&self) -> Option<FontSize> {
        self.first_item().map(ListItem::font_size)
    }

    pub fn text(&self) -> String {
        let mut parts = Vec::new();
        for item in &self.items {
            let own = item.text();
            if !own.is_empty() {
                parts.push(own);
            }
            for child in &item.contents {
                let child_text = child.text();
                if !child_text.is_empty() {
                    parts.push(child_text);
                }
            }
        }
        parts.join("\n")
    }

    pub fn text_with_policy(&self, policy: &dyn HyphenationPolicy) -> String {
        let mut parts = Vec::new();
        for item in &self.items {
            let own = item.text_with_policy(policy);
            if !own.is_empty() {
                parts.push(own);
            }
            for child in &item.contents {
                let child_text = child.text_with_policy(policy);
                if !child_text.is_empty() {
                    parts.push(child_text);
                }
            }
        }
        parts.join("\n")
    }
}

impl Bounded for ListBlock {
    fn bbox(&self) -> BBox {
        self.bbox
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Caption {
    pub id: Option<NodeId>,
    pub page: PageIndex,
    pub paragraph: Paragraph,
    pub linked_content_id: Option<NodeId>,
}

impl Caption {
    pub fn from_paragraph(paragraph: Paragraph, linked_content_id: Option<NodeId>) -> Self {
        let id = paragraph.id;
        let page = paragraph.page;
        Self {
            id,
            page,
            paragraph,
            linked_content_id,
        }
    }
}

impl Bounded for Caption {
    fn bbox(&self) -> BBox {
        self.paragraph.bbox
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct HeaderFooter {
    pub id: Option<NodeId>,
    pub page: PageIndex,
    pub kind: HeaderFooterKind,
    pub bbox: BBox,
    pub contents: Vec<LayoutNode>,
}

impl Bounded for HeaderFooter {
    fn bbox(&self) -> BBox {
        self.bbox
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum LayoutNode {
    TextLine(TextLine),
    Paragraph(Paragraph),
    Heading(Heading),
    List(ListBlock),
    Caption(Caption),
    HeaderFooter(HeaderFooter),
    LineArt(LineArtNode),
    Figure(FigureNode),
    Image(ImageNode),
    Table(Table),
}

impl LayoutNode {
    pub fn id(&self) -> Option<NodeId> {
        match self {
            Self::TextLine(_) => None,
            Self::Paragraph(para) => para.id,
            Self::Heading(heading) => heading.id,
            Self::List(list) => list.id,
            Self::Caption(caption) => caption.id,
            Self::HeaderFooter(hf) => hf.id,
            Self::LineArt(art) => art.id,
            Self::Figure(fig) => fig.id,
            Self::Image(img) => img.id,
            Self::Table(table) => table.id,
        }
    }

    pub fn set_id(&mut self, id: NodeId) {
        match self {
            Self::TextLine(_) => {}
            Self::Paragraph(para) => para.id = Some(id),
            Self::Heading(heading) => {
                heading.id = Some(id);
                heading.paragraph.id = Some(id);
            }
            Self::List(list) => list.id = Some(id),
            Self::Caption(caption) => {
                caption.id = Some(id);
                caption.paragraph.id = Some(id);
            }
            Self::HeaderFooter(hf) => hf.id = Some(id),
            Self::LineArt(art) => art.id = Some(id),
            Self::Figure(fig) => fig.id = Some(id),
            Self::Image(img) => img.id = Some(id),
            Self::Table(table) => table.id = Some(id),
        }
    }

    pub fn level(&self) -> Option<SemanticLevel> {
        match self {
            Self::Paragraph(para) => para.level,
            Self::Heading(heading) => heading.semantic_level,
            Self::List(list) => list.level,
            Self::Caption(caption) => caption.paragraph.level,
            Self::Table(table) => table.level,
            _ => None,
        }
    }

    pub fn is_header_or_footer(&self) -> bool {
        matches!(self, Self::HeaderFooter(_))
    }

    pub fn page(&self) -> PageIndex {
        match self {
            Self::TextLine(line) => line.page,
            Self::Paragraph(para) => para.page,
            Self::Heading(heading) => heading.page,
            Self::List(list) => list.page,
            Self::Caption(caption) => caption.page,
            Self::HeaderFooter(hf) => hf.page,
            Self::LineArt(art) => art.page,
            Self::Figure(fig) => fig.page,
            Self::Image(img) => img.page,
            Self::Table(table) => table.page,
        }
    }

    pub fn font_size(&self) -> Option<FontSize> {
        match self {
            Self::TextLine(line) => Some(line.font_size),
            Self::Paragraph(para) => Some(para.font_size()),
            Self::Heading(heading) => Some(heading.paragraph.font_size()),
            Self::List(list) => list.font_size(),
            Self::Caption(caption) => Some(caption.paragraph.font_size()),
            Self::HeaderFooter(_)
            | Self::LineArt(_)
            | Self::Figure(_)
            | Self::Image(_)
            | Self::Table(_) => None,
        }
    }

    pub fn text(&self) -> String {
        match self {
            Self::TextLine(line) => line.text(),
            Self::Paragraph(para) => para.text(),
            Self::Heading(heading) => heading.paragraph.text(),
            Self::List(list) => list.text(),
            Self::Caption(caption) => caption.paragraph.text(),
            Self::HeaderFooter(hf) => hf
                .contents
                .iter()
                .map(Self::text)
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join("\n"),
            Self::Table(table) => table.text(),
            Self::LineArt(_) | Self::Figure(_) | Self::Image(_) => String::new(),
        }
    }

    pub fn text_with_policy(&self, policy: &dyn HyphenationPolicy) -> String {
        match self {
            Self::TextLine(line) => line.text(),
            Self::Paragraph(para) => para.text_with_policy(policy),
            Self::Heading(heading) => heading.paragraph.text_with_policy(policy),
            Self::List(list) => list.text_with_policy(policy),
            Self::Caption(caption) => caption.paragraph.text_with_policy(policy),
            Self::HeaderFooter(hf) => hf
                .contents
                .iter()
                .map(|child| child.text_with_policy(policy))
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join("\n"),
            Self::Table(table) => table.text_with_policy(policy),
            Self::LineArt(_) | Self::Figure(_) | Self::Image(_) => String::new(),
        }
    }
}

impl Bounded for LayoutNode {
    fn bbox(&self) -> BBox {
        match self {
            Self::TextLine(line) => line.bbox,
            Self::Paragraph(para) => para.bbox,
            Self::Heading(heading) => heading.paragraph.bbox,
            Self::List(list) => list.bbox,
            Self::Caption(caption) => caption.paragraph.bbox,
            Self::HeaderFooter(hf) => hf.bbox,
            Self::LineArt(art) => art.bbox,
            Self::Figure(fig) => fig.bbox,
            Self::Image(img) => img.image.bbox,
            Self::Table(table) => table.bbox,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LayoutPage {
    pub index: PageIndex,
    pub media_box: BBox,
    pub nodes: Vec<LayoutNode>,
    pub headers_footers: Vec<HeaderFooter>,
    pub stats: PageStats,
    pub hidden_text: HiddenTextAudit,
    pub has_dense_math: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LayoutDocument {
    pub page_count: u32,
    pub pages: Vec<LayoutPage>,
    pub has_encoding_issues: bool,
}

pub fn is_pdf_whitespace(ch: char) -> bool {
    ch.is_whitespace() || matches!(ch, '\u{00A0}' | '\u{2007}' | '\u{202F}')
}

fn char_to_byte_index(text: &str, char_idx: usize) -> usize {
    text.char_indices()
        .nth(char_idx)
        .map_or(text.len(), |(byte_idx, _)| byte_idx)
}

fn interpolated_char_bbox(bbox: BBox, rotation: RotationDeg, idx: usize, count: usize) -> BBox {
    let t0 = idx as f32 / count as f32;
    let t1 = (idx + 1) as f32 / count as f32;
    let w = bbox.width().0;
    let h = bbox.height().0;
    let rad = rotation.0.to_radians();
    let (cos_a, sin_a) = (rad.cos(), rad.sin());
    if cos_a >= 0.7 {
        BBox::new(
            bbox.left.0 + w * t0,
            bbox.bottom.0,
            bbox.left.0 + w * t1,
            bbox.top.0,
        )
    } else if cos_a <= -0.7 {
        BBox::new(
            bbox.right.0 - w * t1,
            bbox.bottom.0,
            bbox.right.0 - w * t0,
            bbox.top.0,
        )
    } else if sin_a >= 0.7 {
        BBox::new(
            bbox.left.0,
            bbox.bottom.0 + h * t0,
            bbox.right.0,
            bbox.bottom.0 + h * t1,
        )
    } else if sin_a <= -0.7 {
        BBox::new(
            bbox.left.0,
            bbox.top.0 - h * t1,
            bbox.right.0,
            bbox.top.0 - h * t0,
        )
    } else {
        let (x0, x1) = if cos_a >= 0.0 {
            (bbox.left.0 + w * t0, bbox.left.0 + w * t1)
        } else {
            (bbox.right.0 - w * t1, bbox.right.0 - w * t0)
        };
        let (y0, y1) = if sin_a >= 0.0 {
            (bbox.bottom.0 + h * t0, bbox.bottom.0 + h * t1)
        } else {
            (bbox.top.0 - h * t1, bbox.top.0 - h * t0)
        };
        BBox::new(x0, y0, x1, y1)
    }
}

fn dominant_by<T, F>(items: impl Iterator<Item = (T, usize)>, same: F) -> Option<T>
where
    F: Fn(&T, &T) -> bool,
{
    let mut buckets: Vec<(T, usize)> = Vec::new();
    for (val, weight) in items {
        if let Some(entry) = buckets.iter_mut().find(|(k, _)| same(k, &val)) {
            entry.1 += weight;
        } else {
            buckets.push((val, weight));
        }
    }
    buckets
        .into_iter()
        .max_by_key(|(_, weight)| *weight)
        .map(|(val, _)| val)
}

fn dominant_f32(items: impl Iterator<Item = (f32, usize)>) -> Option<f32> {
    dominant_by(items, |a, b| (*a - *b).abs() <= 1e-3)
}

fn dominant_str<'a>(items: impl Iterator<Item = (&'a str, usize)>) -> Option<&'a str> {
    dominant_by(items, |a, b| a == b)
}

fn dominant_rgba(items: impl Iterator<Item = (Rgba, usize)>) -> Option<Rgba> {
    dominant_by(items, |a, b| a == b)
}

const ALLOWED_LINK_SCHEMES: &[&str] = &["http://", "https://", "mailto:"];

pub fn sanitize_uri(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return None;
    }
    ALLOWED_LINK_SCHEMES
        .iter()
        .any(|scheme| {
            trimmed.len() > scheme.len()
                && trimmed.is_char_boundary(scheme.len())
                && trimmed[..scheme.len()].eq_ignore_ascii_case(scheme)
        })
        .then_some(trimmed)
}
