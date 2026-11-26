use std::{
    error::Error,
    fmt, io,
    ops::{Add, Sub},
    path::Path,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PageIndex(u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SelectedPageSlot(pub usize);

impl SelectedPageSlot {
    pub const fn new(index: usize) -> Self {
        Self(index)
    }

    pub const fn index(self) -> usize {
        self.0
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PaintOrder(pub u32);

impl PaintOrder {
    pub const fn new(order: u32) -> Self {
        Self(order)
    }

    pub const fn value(self) -> u32 {
        self.0
    }
}

impl PageIndex {
    pub const fn from_zero_based(index: u32) -> Self {
        Self(index)
    }

    pub const fn from_one_based(page: u32) -> Option<Self> {
        match page.checked_sub(1) {
            Some(index) => Some(Self(index)),
            None => None,
        }
    }

    pub const fn zero_based(self) -> u32 {
        self.0
    }

    pub const fn one_based(self) -> u32 {
        self.0 + 1
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, PartialOrd)]
pub struct Pt(pub f32);

impl Pt {
    pub const ZERO: Self = Self(0.0);

    pub const fn new(value: f32) -> Self {
        Self(value)
    }

    pub const fn value(self) -> f32 {
        self.0
    }

    pub fn abs(self) -> Self {
        Self(self.0.abs())
    }

    pub fn min(self, other: Self) -> Self {
        Self(self.0.min(other.0))
    }

    pub fn max(self, other: Self) -> Self {
        Self(self.0.max(other.0))
    }
}

impl Add for Pt {
    type Output = Self;

    fn add(self, rhs: Self) -> Self::Output {
        Self(self.0 + rhs.0)
    }
}

impl Sub for Pt {
    type Output = Self;

    fn sub(self, rhs: Self) -> Self::Output {
        Self(self.0 - rhs.0)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, PartialOrd)]
pub struct FontSize(pub f32);

impl FontSize {
    pub const fn new(value: f32) -> Self {
        Self(value)
    }

    pub const fn value(self) -> f32 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, PartialOrd)]
pub struct RotationDeg(pub f32);

impl RotationDeg {
    pub const ZERO: Self = Self(0.0);

    pub fn normalized(degrees: f32) -> Self {
        if !degrees.is_finite() {
            return Self::ZERO;
        }
        let mut value = degrees % 360.0;
        if value < 0.0 {
            value += 360.0;
        }
        if (value - 360.0).abs() < 1e-4 || value.abs() < 1e-4 {
            value = 0.0;
        }
        Self(value)
    }

    pub const fn value(self) -> f32 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NodeId(pub usize);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct HeadingLevel(u8);

impl HeadingLevel {
    pub const fn new(level: u8) -> Option<Self> {
        if level >= 1 && level <= 6 {
            Some(Self(level))
        } else {
            None
        }
    }

    pub const fn value(self) -> u8 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba {
    pub const BLACK: Self = Self::new(0, 0, 0, 255);
    pub const WHITE: Self = Self::new(255, 255, 255, 255);
    pub const TRANSPARENT: Self = Self::new(0, 0, 0, 0);

    pub const fn new(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    pub fn from_u32_clamped(r: u32, g: u32, b: u32, a: u32) -> Self {
        Self {
            r: r.min(255) as u8,
            g: g.min(255) as u8,
            b: b.min(255) as u8,
            a: a.min(255) as u8,
        }
    }

    pub const fn is_transparent(self) -> bool {
        self.a == 0
    }

    pub const fn is_near(self, other: Self, tolerance: u8) -> bool {
        self.r.abs_diff(other.r) <= tolerance
            && self.g.abs_diff(other.g) <= tolerance
            && self.b.abs_diff(other.b) <= tolerance
            && self.a.abs_diff(other.a) <= tolerance
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BBox {
    pub left: Pt,
    pub bottom: Pt,
    pub right: Pt,
    pub top: Pt,
}

impl BBox {
    pub fn new(left: f32, bottom: f32, right: f32, top: f32) -> Self {
        let (x0, x1) = sanitize_pair(left, right);
        let (y0, y1) = sanitize_pair(bottom, top);
        Self {
            left: Pt(x0),
            bottom: Pt(y0),
            right: Pt(x1),
            top: Pt(y1),
        }
    }

    pub fn width(self) -> Pt {
        Pt((self.right.0 - self.left.0).max(0.0))
    }

    pub fn height(self) -> Pt {
        Pt((self.top.0 - self.bottom.0).max(0.0))
    }

    pub fn area(self) -> f32 {
        self.width().0 * self.height().0
    }

    pub fn center(self) -> (Pt, Pt) {
        (
            Pt((self.left.0 + self.right.0) * 0.5),
            Pt((self.bottom.0 + self.top.0) * 0.5),
        )
    }

    pub fn is_empty(self) -> bool {
        self.width().0 <= 0.0 || self.height().0 <= 0.0
    }

    pub fn union(self, other: Self) -> Self {
        Self {
            left: self.left.min(other.left),
            bottom: self.bottom.min(other.bottom),
            right: self.right.max(other.right),
            top: self.top.max(other.top),
        }
    }

    pub fn intersect(self, other: Self) -> Option<Self> {
        let left = self.left.max(other.left);
        let bottom = self.bottom.max(other.bottom);
        let right = self.right.min(other.right);
        let top = self.top.min(other.top);
        if right.0 > left.0 && top.0 > bottom.0 {
            Some(Self {
                left,
                bottom,
                right,
                top,
            })
        } else {
            None
        }
    }

    pub fn overlap_area(self, other: Self) -> f32 {
        self.intersect(other).map_or(0.0, Self::area)
    }

    pub fn overlap_ratio(self, other: Self) -> f32 {
        let area = self.area();
        if area <= 0.0 {
            return 0.0;
        }
        (self.overlap_area(other) / area).clamp(0.0, 1.0)
    }

    pub fn contains_point(self, x: Pt, y: Pt) -> bool {
        x.0 >= self.left.0 && x.0 <= self.right.0 && y.0 >= self.bottom.0 && y.0 <= self.top.0
    }

    pub fn contains_center_of(self, other: Self) -> bool {
        let (cx, cy) = other.center();
        self.contains_point(cx, cy)
    }

    pub fn overlaps(self, other: Self) -> bool {
        self.right.0 >= other.left.0
            && other.right.0 >= self.left.0
            && self.top.0 >= other.bottom.0
            && other.top.0 >= self.bottom.0
    }

    pub fn horizontal_overlap(self, other: Self) -> f32 {
        (self.right.0.min(other.right.0) - self.left.0.max(other.left.0)).max(0.0)
    }

    pub fn are_horizontally_overlapping(self, other: Self) -> bool {
        self.left.0 < other.right.0 && other.left.0 < self.right.0
    }

    pub fn vertical_gap(self, other: Self) -> f32 {
        if self.bottom.0 > other.top.0 {
            self.bottom.0 - other.top.0
        } else if other.bottom.0 > self.top.0 {
            other.bottom.0 - self.top.0
        } else {
            0.0
        }
    }

    pub fn contains_with_margin(self, other: Self, margin_x: f32, margin_y: f32) -> bool {
        other.left.0 >= self.left.0 - margin_x
            && other.right.0 <= self.right.0 + margin_x
            && other.bottom.0 >= self.bottom.0 - margin_y
            && other.top.0 <= self.top.0 + margin_y
    }

    pub fn is_close_to(self, other: Self, eps: f32) -> bool {
        (self.left.0 - other.left.0).abs() <= eps
            && (self.bottom.0 - other.bottom.0).abs() <= eps
            && (self.right.0 - other.right.0).abs() <= eps
            && (self.top.0 - other.top.0).abs() <= eps
    }
}

pub trait Bounded {
    fn bbox(&self) -> BBox;
}

impl Bounded for BBox {
    fn bbox(&self) -> BBox {
        *self
    }
}

fn sanitize_pair(a: f32, b: f32) -> (f32, f32) {
    let a = if a.is_finite() { a } else { 0.0 };
    let b = if b.is_finite() { b } else { 0.0 };
    if a <= b { (a, b) } else { (b, a) }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct FontFlags(u32);

impl FontFlags {
    pub const FIXED_PITCH: u32 = 1 << 0;
    pub const SERIF: u32 = 1 << 1;
    pub const SYMBOLIC: u32 = 1 << 2;
    pub const SCRIPT: u32 = 1 << 3;
    pub const NONSYMBOLIC: u32 = 1 << 5;
    pub const ITALIC: u32 = 1 << 6;
    pub const ALL_CAP: u32 = 1 << 16;
    pub const SMALL_CAP: u32 = 1 << 17;
    pub const FORCE_BOLD: u32 = 1 << 18;

    pub const fn from_raw(bits: u32) -> Self {
        Self(bits)
    }

    pub const fn raw(self) -> u32 {
        self.0
    }

    pub const fn contains(self, mask: u32) -> bool {
        (self.0 & mask) != 0
    }

    pub const fn is_fixed_pitch(self) -> bool {
        self.contains(Self::FIXED_PITCH)
    }

    pub const fn is_serif(self) -> bool {
        self.contains(Self::SERIF)
    }

    pub const fn is_symbolic(self) -> bool {
        self.contains(Self::SYMBOLIC)
    }

    pub const fn is_italic(self) -> bool {
        self.contains(Self::ITALIC)
    }

    pub const fn is_force_bold(self) -> bool {
        self.contains(Self::FORCE_BOLD)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TextRenderMode {
    #[default]
    Fill,
    Stroke,
    FillStroke,
    Invisible,
    FillClip,
    StrokeClip,
    FillStrokeClip,
    Clip,
    Unknown,
}

impl TextRenderMode {
    pub const fn is_invisible(self) -> bool {
        matches!(self, Self::Invisible | Self::Clip)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TextSpan {
    pub text: String,
    pub bbox: BBox,
    pub loose_bbox: BBox,
    pub origin: (Pt, Pt),
    pub font_name: String,
    pub raw_font_size: FontSize,
    pub font_size: FontSize,
    pub font_weight: Option<i32>,
    pub font_flags: FontFlags,
    pub is_bold: bool,
    pub is_italic: bool,
    pub rotation: RotationDeg,
    pub fill_color: Rgba,
    pub stroke_color: Option<Rgba>,
    pub render_mode: TextRenderMode,
    pub paint_order: PaintOrder,
    pub has_unicode_map_error: bool,
    pub is_generated: bool,
    pub char_count: usize,
    pub symbol_ends: Vec<f32>,
    pub followed_by_space: bool,
    pub ends_with_pdf_hyphen: bool,
}

impl TextSpan {
    pub fn effective_font_weight(&self) -> f32 {
        let base = match self.font_weight {
            Some(weight) if weight > 0 => weight as f32,
            _ => 400.0,
        };
        if self.is_bold { base.max(700.0) } else { base }
    }

    pub fn is_monospace(&self) -> bool {
        if self.font_flags.is_fixed_pitch() {
            return true;
        }
        let lower = self.font_name.to_ascii_lowercase();
        [
            "courier",
            "mono",
            "consolas",
            "menlo",
            "inconsolata",
            "fira",
            "sourcecode",
            "jetbrains",
        ]
        .iter()
        .any(|token| lower.contains(token))
    }
}

impl Bounded for TextSpan {
    fn bbox(&self) -> BBox {
        self.bbox
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LineOrientation {
    Horizontal,
    Vertical,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VectorLine {
    pub start: (Pt, Pt),
    pub end: (Pt, Pt),
    pub thickness: Pt,
    pub orientation: LineOrientation,
    pub color: Rgba,
    pub is_dashed: bool,
    pub is_stroked: bool,
}

impl VectorLine {
    pub fn bbox(&self) -> BBox {
        let half = self.thickness.0.max(0.0) * 0.5;
        let x0 = self.start.0.0.min(self.end.0.0);
        let x1 = self.start.0.0.max(self.end.0.0);
        let y0 = self.start.1.0.min(self.end.1.0);
        let y1 = self.start.1.0.max(self.end.1.0);
        match self.orientation {
            LineOrientation::Horizontal => BBox::new(x0, y0 - half, x1, y1 + half),
            LineOrientation::Vertical => BBox::new(x0 - half, y0, x1 + half, y1),
        }
    }

    pub fn length(&self) -> Pt {
        match self.orientation {
            LineOrientation::Horizontal => Pt((self.end.0.0 - self.start.0.0).abs()),
            LineOrientation::Vertical => Pt((self.end.1.0 - self.start.1.0).abs()),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FillRule {
    #[default]
    Winding,
    EvenOdd,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PolygonPath {
    pub subpaths: Vec<Vec<(Pt, Pt)>>,
    pub fill_rule: FillRule,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum FillGeometry {
    #[default]
    ExactRect,
    Polygon(PolygonPath),
    OpaqueApprox,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FilledRect {
    pub bbox: BBox,
    pub fill_color: Rgba,
    pub paint_order: PaintOrder,
    pub is_exact_rect: bool,
    pub color_uncertain: bool,
    pub geometry: FillGeometry,
    pub is_clipped_non_rect: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ImageBox {
    pub bbox: BBox,
    pub pixel_width: u32,
    pub pixel_height: u32,
    pub area_ratio: f32,
    pub has_transparency: bool,
    pub paint_order: PaintOrder,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LinkAnnot {
    pub bbox: BBox,
    pub uri: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PageStats {
    pub total_chars: usize,
    pub non_whitespace_chars: usize,
    pub visible_non_whitespace_chars: usize,
    pub invisible_non_whitespace_chars: usize,
    pub unicode_map_error_chars: usize,
    pub replacement_chars: usize,
    pub pua_chars: usize,
    pub control_chars: usize,
    pub invalid_char_ratio: f32,
    pub image_coverage_ratio: f32,
    pub max_image_coverage_ratio: f32,
    pub has_encoding_issues: bool,
    pub needs_ocr: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RawPage {
    pub index: PageIndex,
    pub media_box: BBox,
    pub crop_box: Option<BBox>,
    pub rotation: RotationDeg,
    pub texts: Vec<TextSpan>,
    pub lines: Vec<VectorLine>,
    pub rects: Vec<FilledRect>,
    pub line_arts: Vec<BBox>,
    pub images: Vec<ImageBox>,
    pub links: Vec<LinkAnnot>,
    pub stats: PageStats,
}

impl RawPage {
    pub fn effective_box(&self) -> BBox {
        match self.crop_box {
            Some(crop) if !self.media_box.is_empty() => {
                self.media_box.intersect(crop).unwrap_or(crop)
            }
            Some(crop) => crop,
            None => self.media_box,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RawDocument {
    pub page_count: u32,
    pub pages: Vec<RawPage>,
    pub has_encoding_issues: bool,
}

impl RawDocument {
    pub fn pages_needing_ocr(&self) -> Vec<PageIndex> {
        self.pages
            .iter()
            .filter(|page| page.stats.needs_ocr)
            .map(|page| page.index)
            .collect()
    }
}

#[derive(Debug)]
pub enum ExtractError {
    Io(io::Error),
    InvalidPageSelection { page: PageIndex, page_count: u32 },
    LoadFailed { code: u64, message: &'static str },
    Operation(&'static str),
}

impl fmt::Display for ExtractError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "IO error: {error}"),
            Self::InvalidPageSelection { page, page_count } => write!(
                f,
                "page {} out of range (total pages: {page_count})",
                page.one_based()
            ),
            Self::LoadFailed { code, message } => {
                write!(f, "failed to load PDF ({code}): {message}")
            }
            Self::Operation(operation) => write!(f, "PDF primitive extraction failed: {operation}"),
        }
    }
}

impl Error for ExtractError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            _ => None,
        }
    }
}

impl From<io::Error> for ExtractError {
    fn from(value: io::Error) -> Self {
        Self::Io(value)
    }
}

pub trait PdfPrimitiveSource {
    fn page_count_path(&self, path: &Path) -> Result<u32, ExtractError>;

    fn page_count_bytes(&self, bytes: &[u8]) -> Result<u32, ExtractError>;

    fn extract_path(
        &self,
        path: &Path,
        pages: Option<&[PageIndex]>,
    ) -> Result<RawDocument, ExtractError>;

    fn extract_bytes(
        &self,
        bytes: &[u8],
        pages: Option<&[PageIndex]>,
    ) -> Result<RawDocument, ExtractError>;
}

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
        Self {
            text: span.text.clone(),
            bbox,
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

    pub fn slice_chars(&self, start: usize, end: usize) -> Option<Self> {
        let count = self.char_len();
        let start = start.min(count);
        let end = end.min(count);
        if start >= end {
            return None;
        }
        let byte_start = char_to_byte_index(&self.text, start);
        let byte_end = char_to_byte_index(&self.text, end);
        let left = self.symbol_start_x(start).unwrap_or(self.bbox.left.0);
        let right = self.symbol_end_x(end - 1).unwrap_or(self.bbox.right.0);
        let symbol_ends = if self.symbol_ends.len() == count + 1 {
            self.symbol_ends[start..=end].to_vec()
        } else {
            Vec::new()
        };
        Some(Self {
            text: self.text[byte_start..byte_end].to_string(),
            bbox: BBox::new(left, self.bbox.bottom.0, right, self.bbox.top.0),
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
            preceded_by_space: start == 0 && self.preceded_by_space,
            followed_by_space: end == count && self.followed_by_space,
            ends_with_pdf_hyphen: end == count && self.ends_with_pdf_hyphen,
        })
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
            if !next_space_only {
                if prev_space_only {
                    self.font_size = span.font_size;
                    self.baseline = span.baseline;
                } else if span.font_size.0 > self.font_size.0 {
                    self.font_size = span.font_size;
                }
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
}

impl Bounded for TextLine {
    fn bbox(&self) -> BBox {
        self.bbox
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Paragraph {
    pub id: Option<NodeId>,
    pub page: PageIndex,
    pub bbox: BBox,
    pub lines: Vec<TextLine>,
    pub alignment: Option<TextAlignment>,
    pub has_start_line: bool,
    pub has_end_line: bool,
    pub is_hidden: bool,
    pub level: Option<SemanticLevel>,
}

impl Paragraph {
    pub fn from_line(line: TextLine) -> Self {
        let page = line.page;
        let bbox = line.bbox;
        let is_hidden = line.is_hidden;
        Self {
            id: None,
            page,
            bbox,
            lines: vec![line],
            alignment: None,
            has_start_line: false,
            has_end_line: false,
            is_hidden,
            level: None,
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
        crate::layout::text_utils::join_lines_text(&self.lines)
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
        crate::layout::text_utils::join_lines_text(&self.lines)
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
        Paragraph::from_lines(self.lines.clone())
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
pub struct LineArtNode {
    pub id: Option<NodeId>,
    pub page: PageIndex,
    pub bbox: BBox,
    pub rules: Vec<VectorLine>,
}

impl Bounded for LineArtNode {
    fn bbox(&self) -> BBox {
        self.bbox
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ImageNode {
    pub id: Option<NodeId>,
    pub page: PageIndex,
    pub image: ImageBox,
}

impl Bounded for ImageNode {
    fn bbox(&self) -> BBox {
        self.image.bbox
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
    Image(ImageNode),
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
            Self::Image(img) => img.id,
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
            Self::Image(img) => img.id = Some(id),
        }
    }

    pub fn level(&self) -> Option<SemanticLevel> {
        match self {
            Self::Paragraph(para) => para.level,
            Self::Heading(heading) => heading.semantic_level,
            Self::List(list) => list.level,
            Self::Caption(caption) => caption.paragraph.level,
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
            Self::Image(img) => img.page,
        }
    }

    pub fn font_size(&self) -> Option<FontSize> {
        match self {
            Self::TextLine(line) => Some(line.font_size),
            Self::Paragraph(para) => Some(para.font_size()),
            Self::Heading(heading) => Some(heading.paragraph.font_size()),
            Self::List(list) => list.font_size(),
            Self::Caption(caption) => Some(caption.paragraph.font_size()),
            Self::HeaderFooter(_) | Self::LineArt(_) | Self::Image(_) => None,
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
            Self::LineArt(_) | Self::Image(_) => String::new(),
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
            Self::Image(img) => img.image.bbox,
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
}

#[derive(Clone, Debug, PartialEq)]
pub struct LayoutDocument {
    pub page_count: u32,
    pub pages: Vec<LayoutPage>,
    pub has_encoding_issues: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LayoutConfig {
    pub filter_tiny_text: bool,
    pub filter_out_of_page: bool,
    pub filter_hidden_text: bool,
    pub filter_backgrounds: bool,
    pub detect_strikethrough: bool,
    pub include_links: bool,
    pub include_header_footer: bool,
    pub reading_order_xycut: bool,
    pub space_ratio: f32,
    pub replacement_char: String,
    pub threads: usize,
}

impl Default for LayoutConfig {
    fn default() -> Self {
        Self {
            filter_tiny_text: true,
            filter_out_of_page: true,
            filter_hidden_text: true,
            filter_backgrounds: true,
            detect_strikethrough: true,
            include_links: true,
            include_header_footer: false,
            reading_order_xycut: true,
            space_ratio: 0.17,
            replacement_char: "\u{FFFD}".to_string(),
            threads: 0,
        }
    }
}

pub fn is_pdf_whitespace(ch: char) -> bool {
    ch.is_whitespace() || matches!(ch, '\u{00A0}' | '\u{2007}' | '\u{202F}')
}

fn char_to_byte_index(text: &str, char_idx: usize) -> usize {
    text.char_indices()
        .nth(char_idx)
        .map_or(text.len(), |(byte_idx, _)| byte_idx)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_index_and_heading_level_enforce_bounds() {
        assert_eq!(PageIndex::from_one_based(0), None);
        let first = PageIndex::from_one_based(1).unwrap();
        assert_eq!(first.zero_based(), 0);
        assert_eq!(first.one_based(), 1);
        assert_eq!(HeadingLevel::new(0), None);
        assert_eq!(HeadingLevel::new(7), None);
        assert_eq!(HeadingLevel::new(3).unwrap().value(), 3);
    }

    #[test]
    fn bbox_normalizes_and_computes_overlap() {
        let a = BBox::new(100.0, 200.0, 0.0, 100.0);
        assert_eq!(a.left, Pt(0.0));
        assert_eq!(a.right, Pt(100.0));
        assert_eq!(a.bottom, Pt(100.0));
        assert_eq!(a.top, Pt(200.0));
        assert_eq!(a.area(), 10_000.0);

        let b = BBox::new(50.0, 100.0, 150.0, 200.0);
        assert_eq!(a.overlap_area(b), 5_000.0);
        assert!((a.overlap_ratio(b) - 0.5).abs() < 1e-6);
        assert!(a.contains_center_of(BBox::new(20.0, 120.0, 40.0, 140.0)));
    }

    #[test]
    fn rotation_normalizes_and_sanitizes_non_finite() {
        assert_eq!(RotationDeg::normalized(-90.0), RotationDeg(270.0));
        assert_eq!(RotationDeg::normalized(360.0), RotationDeg(0.0));
        assert_eq!(RotationDeg::normalized(f32::NAN), RotationDeg(0.0));
    }
}
