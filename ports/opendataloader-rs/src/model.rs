use std::{
    error::Error,
    fmt, io,
    ops::{Add, Sub},
    path::Path,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PageIndex(u32);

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
    pub font_size: FontSize,
    pub font_weight: Option<i32>,
    pub font_flags: FontFlags,
    pub is_bold: bool,
    pub is_italic: bool,
    pub rotation: RotationDeg,
    pub fill_color: Rgba,
    pub stroke_color: Option<Rgba>,
    pub render_mode: TextRenderMode,
    pub has_unicode_map_error: bool,
    pub is_generated: bool,
    pub char_count: usize,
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

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FilledRect {
    pub bbox: BBox,
    pub fill_color: Rgba,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ImageBox {
    pub bbox: BBox,
    pub pixel_width: u32,
    pub pixel_height: u32,
    pub area_ratio: f32,
    pub has_transparency: bool,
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
    pub images: Vec<ImageBox>,
    pub links: Vec<LinkAnnot>,
    pub stats: PageStats,
}

impl RawPage {
    pub fn effective_box(&self) -> BBox {
        self.crop_box.unwrap_or(self.media_box)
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
