use crate::layout::text_utils::{HyphenationPolicy, join_lines_text_with_policy};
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ImageSlot(pub u32);

impl ImageSlot {
    pub const fn new(slot: u32) -> Self {
        Self(slot)
    }

    pub const fn value(self) -> u32 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ImageFingerprint(pub u64);

impl ImageFingerprint {
    pub const fn new(hash: u64) -> Self {
        Self(hash)
    }

    pub const fn value(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct RenderDpi(pub f32);

impl RenderDpi {
    pub const DEFAULT: Self = Self(150.0);

    pub const fn new(dpi: f32) -> Self {
        Self(dpi)
    }

    pub const fn value(self) -> f32 {
        self.0
    }
}

impl Default for RenderDpi {
    fn default() -> Self {
        Self::DEFAULT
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

    pub fn contains_box(self, other: Self) -> bool {
        other.left.0 >= self.left.0
            && other.right.0 <= self.right.0
            && other.bottom.0 >= self.bottom.0
            && other.top.0 <= self.top.0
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

    pub fn overlaps_eps(self, other: Self, eps: f32) -> bool {
        self.right.0 + eps >= other.left.0
            && other.right.0 + eps >= self.left.0
            && self.top.0 + eps >= other.bottom.0
            && other.top.0 + eps >= self.bottom.0
    }

    pub fn intersection_percent(self, other: Self) -> f32 {
        let w = self.width().0;
        let h = self.height().0;
        if w <= 0.0 || h <= 0.0 {
            return 0.0;
        }
        let x_inter = w
            .min(other.width().0)
            .min(self.right.0 - other.left.0)
            .min(other.right.0 - self.left.0);
        let y_inter = h
            .min(other.height().0)
            .min(self.top.0 - other.bottom.0)
            .min(other.top.0 - self.bottom.0);
        if x_inter <= 0.0 || y_inter <= 0.0 {
            return 0.0;
        }
        (x_inter / w) * (y_inter / h)
    }

    pub fn vertical_intersection_percent(self, other: Self) -> f32 {
        let h = self.height().0;
        if h <= 0.0 {
            return 0.0;
        }
        let y_inter = h
            .min(other.height().0)
            .min(self.top.0 - other.bottom.0)
            .min(other.top.0 - self.bottom.0);
        if y_inter <= 0.0 { 0.0 } else { y_inter / h }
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

fn coords_monotonic_non_decreasing(coords: &[f32]) -> bool {
    coords.iter().all(|v| v.is_finite()) && coords.windows(2).all(|w| w[0] <= w[1])
}

fn coords_monotonic_non_increasing(coords: &[f32]) -> bool {
    coords.iter().all(|v| v.is_finite()) && coords.windows(2).all(|w| w[0] >= w[1])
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
    pub glyph_boxes: Vec<BBox>,
    pub followed_by_space: bool,
    pub ends_with_pdf_hyphen: bool,
}

impl TextSpan {
    /// Repeated unmapped glyphs with dot-sized ink, rather than unreadable
    /// body characters. Keep the raw warning, but do not demand body OCR.
    pub(crate) fn is_unmapped_leader(&self) -> bool {
        self.char_count >= 3
            && self.text.chars().all(|c| c == '\u{FFFD}')
            && self.bbox.height().0 <= self.font_size.0 * 0.18
            && self.bbox.width().0 >= self.font_size.0
            && self.glyph_boxes.len() == self.char_count
            && self.glyph_boxes.iter().all(|b| {
                b.height().0 <= self.font_size.0 * 0.18 && b.width().0 <= self.font_size.0 * 0.5
            })
    }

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
    pub object_slot: Option<ImageSlot>,
    pub fingerprint: Option<ImageFingerprint>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LinkAnnot {
    pub bbox: BBox,
    pub uri: String,
}

/// 可读有效字符数：非空白字符扣除编码损坏字符后的剩余量。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ValidCharCount(pub usize);

impl ValidCharCount {
    pub const fn value(self) -> usize {
        self.0
    }
}

/// 页面几何占比（0..=1），如图像覆盖率。
#[derive(Clone, Copy, Debug, Default, PartialEq, PartialOrd)]
pub struct PageRatio(pub f32);

impl PageRatio {
    pub const fn value(self) -> f32 {
        self.0
    }
}

/// 视觉主导页的具体形态，仅作信号分类，不直接决定 OCR。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum VisualPageKind {
    /// 整页/大面积位图主导（coverage >= 0.70 或单图 >= 0.65，且 valid_chars < 20）。
    FullPageRaster,
    /// 局部/中幅纯图无字（coverage >= 0.05 且 valid_chars == 0）。
    PartialRaster,
    /// 无字/少字但含大量非字形行排列矢量图元（地图、复杂图表、矢量插画）。
    VectorGraphic,
}

/// 单页文本信号的孤立分类结果；文档级重判会随后修正 needs_ocr。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PageTextStatus {
    /// 正常电子文本页。
    #[default]
    ReadableText,
    /// 带隐形 OCR 层的扫描页。
    OcrLayered,
    /// 空白页。
    Blank,
    /// 位图中有扫描文字特征，但缺少可读文字层。
    RasterText,
    /// 纯图/图表视觉页（弱信号，交由文档级重判定性）。
    VisualOnly(VisualPageKind),
    /// 高置信度矢量转曲正文（硬不可读）。
    VectorOutlinedText,
    /// 严重字体编码损坏（硬不可读）。
    EncodingCorrupted,
}

impl PageTextStatus {
    pub const fn is_hard_unreadable(self) -> bool {
        matches!(
            self,
            Self::RasterText | Self::VectorOutlinedText | Self::EncodingCorrupted
        )
    }

    pub const fn is_visual_only(self) -> bool {
        matches!(self, Self::VisualOnly(_))
    }
}

/// 文档级可读性定性，决定视觉弱信号页最终是切图交付还是拦截。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DocumentReadabilityKind {
    /// 电子文字主导的图文文档：视觉页放行为切图。
    BornDigital,
    /// 电子文字与扫描混排：视觉页按扫描页拦截。
    MixedWithScans,
    /// 扫描主导（含纯扫描件）。
    ScanDominant,
    /// 选中范围内没有非空白页。
    Empty,
}

impl DocumentReadabilityKind {
    pub const fn is_born_digital(self) -> bool {
        matches!(self, Self::BornDigital)
    }

    pub const fn has_readable_pages(self) -> bool {
        matches!(self, Self::BornDigital | Self::MixedWithScans)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HiddenTextAudit {
    pub tiny_chars: u32,
    pub out_of_page_chars: u32,
    pub invisible_mode_chars: u32,
    pub low_contrast_chars: u32,
    pub dropped_spans: u32,
}

impl HiddenTextAudit {
    pub const SUSPICIOUS_CHAR_THRESHOLD: u32 = 20;

    pub const fn total_chars(self) -> u32 {
        self.tiny_chars
            .saturating_add(self.out_of_page_chars)
            .saturating_add(self.invisible_mode_chars)
            .saturating_add(self.low_contrast_chars)
    }

    pub const fn is_suspicious(self) -> bool {
        self.total_chars() >= Self::SUSPICIOUS_CHAR_THRESHOLD
    }

    pub fn merge(&mut self, other: Self) {
        self.tiny_chars = self.tiny_chars.saturating_add(other.tiny_chars);
        self.out_of_page_chars = self
            .out_of_page_chars
            .saturating_add(other.out_of_page_chars);
        self.invisible_mode_chars = self
            .invisible_mode_chars
            .saturating_add(other.invisible_mode_chars);
        self.low_contrast_chars = self
            .low_contrast_chars
            .saturating_add(other.low_contrast_chars);
        self.dropped_spans = self.dropped_spans.saturating_add(other.dropped_spans);
    }

    pub fn reasons(self) -> Vec<&'static str> {
        let mut list = Vec::new();
        if self.tiny_chars > 0 {
            list.push("tiny_font");
        }
        if self.out_of_page_chars > 0 {
            list.push("out_of_page");
        }
        if self.invisible_mode_chars > 0 {
            list.push("invisible_render_mode");
        }
        if self.low_contrast_chars > 0 {
            list.push("low_contrast");
        }
        list
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutlineItem {
    pub title: String,
    pub level: u8,
    pub page: Option<PageIndex>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProbeScanMode {
    Full,
    Fast,
    Selected,
}

impl ProbeScanMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::Fast => "fast",
            Self::Selected => "selected",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageProfileSummary {
    pub page: PageIndex,
    pub char_count: u32,
    pub cjk_char_count: u32,
    pub estimated_tokens: u32,
    pub needs_ocr: bool,
    pub is_visual_only: bool,
    pub has_encoding_issues: bool,
    pub has_ocr_text_layer: bool,
    pub has_vector_outlined_text: bool,
    pub has_dense_math: bool,
    pub has_dense_table: bool,
    pub hidden_text: HiddenTextAudit,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocumentProbe {
    pub page_count: u32,
    pub scanned_pages: u32,
    pub scan_mode: ProbeScanMode,
    pub estimated_tokens: u64,
    pub outline: Vec<OutlineItem>,
    pub pages: Vec<PageProfileSummary>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RenderCrop {
    Normalized {
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    },
    Points {
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    },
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
    pub vector_glyph_candidates: usize,
    pub has_vector_outlined_text: bool,
    pub has_ocr_text_layer: bool,
    pub has_encoding_issues: bool,
    pub needs_ocr: bool,
    pub valid_chars: ValidCharCount,
    pub text_status: PageTextStatus,
    pub is_visual_only: bool,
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

    pub fn visual_only_pages(&self) -> Vec<PageIndex> {
        self.pages
            .iter()
            .filter(|page| page.stats.is_visual_only)
            .map(|page| page.index)
            .collect()
    }
}

#[derive(Debug)]
pub enum ExtractError {
    Io(io::Error),
    InvalidPageSelection { page: PageIndex, page_count: u32 },
    LoadFailed { code: u64, message: &'static str },
    RenderSize { page: PageIndex },
    Operation(&'static str),
    Asset(String),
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
            Self::RenderSize { page } => write!(
                f,
                "render size for page {} exceeds 8192 pixels per side or 40 megapixels; lower --dpi",
                page.one_based()
            ),
            Self::Operation(operation) => write!(f, "PDF primitive extraction failed: {operation}"),
            Self::Asset(message) => write!(f, "image asset export failed: {message}"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ExportedPixelFormat {
    Jpeg,
    Rgb8,
    Rgba8,
}

pub struct ExportImagePayload<'a> {
    pub page: PageIndex,
    pub width: u32,
    pub height: u32,
    pub format: ExportedPixelFormat,
    pub data: &'a [u8],
    pub fingerprint: ImageFingerprint,
    pub is_vector_figure: bool,
}

/// Pixels detached from PDFium; safe to move to an encoder thread.
pub struct OwnedExportImagePayload {
    pub page: PageIndex,
    pub width: u32,
    pub height: u32,
    pub format: ExportedPixelFormat,
    pub data: Vec<u8>,
    pub fingerprint: ImageFingerprint,
    pub is_vector_figure: bool,
}

impl OwnedExportImagePayload {
    pub fn as_borrowed(&self) -> ExportImagePayload<'_> {
        ExportImagePayload {
            page: self.page,
            width: self.width,
            height: self.height,
            format: self.format,
            data: &self.data,
            fingerprint: self.fingerprint,
            is_vector_figure: self.is_vector_figure,
        }
    }
}

impl ExportImagePayload<'_> {
    pub fn into_owned(self) -> OwnedExportImagePayload {
        OwnedExportImagePayload {
            page: self.page,
            width: self.width,
            height: self.height,
            format: self.format,
            data: self.data.to_vec(),
            fingerprint: self.fingerprint,
            is_vector_figure: self.is_vector_figure,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssetWriteResult {
    pub file_name: String,
    pub width: u32,
    pub height: u32,
}

pub trait ImageAssetSink {
    fn write_image(
        &mut self,
        payload: ExportImagePayload<'_>,
    ) -> Result<AssetWriteResult, ExtractError>;

    fn write_owned_image(
        &mut self,
        payload: OwnedExportImagePayload,
    ) -> Result<AssetWriteResult, ExtractError> {
        self.write_image(payload.as_borrowed())
    }

    fn record_skipped(&mut self, _page: PageIndex, _reason: &str) {}
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AssetExportConfig {
    pub figure_dpi: RenderDpi,
    pub max_image_pixels: u64,
    pub max_figure_pixels: u64,
    pub min_image_pixels: u32,
    pub min_image_pt: f32,
    pub export_header_footer_images: bool,
}

impl Default for AssetExportConfig {
    fn default() -> Self {
        Self {
            figure_dpi: RenderDpi::DEFAULT,
            max_image_pixels: 200_000_000,
            max_figure_pixels: 4_000_000,
            min_image_pixels: 16,
            min_image_pt: 12.0,
            export_header_footer_images: false,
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

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LooseBBox(pub BBox);

impl LooseBBox {
    pub const fn new(bbox: BBox) -> Self {
        Self(bbox)
    }

    pub const fn inner(self) -> BBox {
        self.0
    }

    pub fn is_empty(self) -> bool {
        self.0.is_empty()
    }

    pub fn union(self, other: Self) -> Self {
        if self.is_empty() {
            other
        } else if other.is_empty() {
            self
        } else {
            Self(self.0.union(other.0))
        }
    }

    pub fn horizontal_gap_to(self, next: Self) -> f32 {
        next.0.left.0 - self.0.right.0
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
pub struct LineArtNode {
    pub id: Option<NodeId>,
    pub page: PageIndex,
    pub bbox: BBox,
    pub rules: Vec<VectorLine>,
    pub is_figure: bool,
    pub alt_text: Option<String>,
    pub asset_file: Option<String>,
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
    pub alt_text: Option<String>,
    pub asset_file: Option<String>,
}

impl Bounded for ImageNode {
    fn bbox(&self) -> BBox {
        self.image.bbox
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CellId(pub usize);

impl CellId {
    pub const fn new(index: usize) -> Self {
        Self(index)
    }

    pub const fn index(self) -> usize {
        self.0
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TableCellKind {
    Header,
    #[default]
    Data,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HeaderScope {
    Column,
    Row,
    Both,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TableMethod {
    #[default]
    Default,
    Cluster,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TableCell {
    pub id: Option<NodeId>,
    pub page: PageIndex,
    pub row: usize,
    pub col: usize,
    pub row_span: usize,
    pub col_span: usize,
    pub bbox: BBox,
    pub kind: TableCellKind,
    pub contents: Vec<LayoutNode>,
}

impl TableCell {
    pub fn new(
        page: PageIndex,
        row: usize,
        col: usize,
        row_span: usize,
        col_span: usize,
        bbox: BBox,
    ) -> Self {
        Self {
            id: None,
            page,
            row,
            col,
            row_span: row_span.max(1),
            col_span: col_span.max(1),
            bbox,
            kind: TableCellKind::Data,
            contents: Vec::new(),
        }
    }

    pub const fn is_header(&self) -> bool {
        matches!(self.kind, TableCellKind::Header)
    }

    pub fn is_empty(&self) -> bool {
        self.contents.is_empty()
    }

    pub fn text(&self) -> String {
        self.contents
            .iter()
            .map(LayoutNode::text)
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub fn text_with_policy(&self, policy: &dyn HyphenationPolicy) -> String {
        self.contents
            .iter()
            .map(|node| node.text_with_policy(policy))
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

impl Bounded for TableCell {
    fn bbox(&self) -> BBox {
        self.bbox
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TableRow {
    pub id: Option<NodeId>,
    pub row_index: usize,
    pub bbox: BBox,
    pub cell_ids: Vec<CellId>,
    pub is_header_row: bool,
}

impl Bounded for TableRow {
    fn bbox(&self) -> BBox {
        self.bbox
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TablePageSegment {
    pub page: PageIndex,
    pub bbox: BBox,
    pub start_row: usize,
    pub row_count: usize,
    pub x_coords: Vec<f32>,
    pub x_widths: Vec<f32>,
    pub y_coords: Vec<f32>,
    pub y_widths: Vec<f32>,
}

impl TablePageSegment {
    pub const fn end_row(&self) -> usize {
        self.start_row + self.row_count
    }

    pub fn local_row(&self, logical_row: usize) -> Option<usize> {
        (logical_row >= self.start_row && logical_row < self.end_row())
            .then_some(logical_row - self.start_row)
    }

    pub fn row_top(&self, local_row: usize) -> f32 {
        self.y_coords[local_row] + 0.5 * self.y_widths[local_row]
    }

    pub fn row_bottom(&self, local_row: usize) -> f32 {
        self.y_coords[local_row + 1] - 0.5 * self.y_widths[local_row + 1]
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Table {
    pub id: Option<NodeId>,
    pub page: PageIndex,
    pub end_page: PageIndex,
    pub bbox: BBox,
    pub col_count: usize,
    pub x_coords: Vec<f32>,
    pub x_widths: Vec<f32>,
    pub y_coords: Vec<f32>,
    pub y_widths: Vec<f32>,
    pub page_segments: Vec<TablePageSegment>,
    pub rows: Vec<TableRow>,
    pub cells: Vec<TableCell>,
    pub is_borderless: bool,
    pub is_text_block: bool,
    pub level: Option<SemanticLevel>,
    pub previous_table_id: Option<NodeId>,
    pub next_table_id: Option<NodeId>,
}

impl Table {
    pub fn row_count(&self) -> usize {
        self.rows.len()
    }

    pub const fn col_count(&self) -> usize {
        self.col_count
    }

    pub fn is_one_cell_table(&self) -> bool {
        self.rows.len() == 1 && self.col_count == 1
    }

    pub fn is_text_block(&self) -> bool {
        self.is_text_block
            || (self.is_one_cell_table()
                && self
                    .cell_at(0, 0)
                    .is_some_and(|cell| !cell.contents.is_empty()))
    }

    pub fn cell_id_at(&self, row: usize, col: usize) -> Option<CellId> {
        self.rows.get(row)?.cell_ids.get(col).copied()
    }

    pub fn cell_at(&self, row: usize, col: usize) -> Option<&TableCell> {
        let id = self.cell_id_at(row, col)?;
        self.cells.get(id.index())
    }

    pub fn cell_at_mut(&mut self, row: usize, col: usize) -> Option<&mut TableCell> {
        let id = self.cell_id_at(row, col)?;
        self.cells.get_mut(id.index())
    }

    pub fn is_cell_origin(&self, row: usize, col: usize) -> bool {
        self.cell_at(row, col)
            .is_some_and(|cell| cell.row == row && cell.col == col)
    }

    pub fn row_segment(&self, row: usize) -> Option<&TablePageSegment> {
        self.page_segments
            .iter()
            .find(|seg| row >= seg.start_row && row < seg.end_row())
    }

    pub fn row_page(&self, row: usize) -> Option<PageIndex> {
        if row >= self.rows.len() {
            return None;
        }
        Some(self.row_segment(row).map_or(self.page, |seg| seg.page))
    }

    pub fn to_single_page_segment(&self) -> TablePageSegment {
        TablePageSegment {
            page: self.page,
            bbox: self.bbox,
            start_row: 0,
            row_count: self.rows.len(),
            x_coords: self.x_coords.clone(),
            x_widths: self.x_widths.clone(),
            y_coords: self.y_coords.clone(),
            y_widths: self.y_widths.clone(),
        }
    }

    pub fn col_left(&self, col: usize) -> f32 {
        self.x_coords[col] - 0.5 * self.x_widths[col]
    }

    pub fn col_right(&self, col: usize) -> f32 {
        self.x_coords[col + 1] + 0.5 * self.x_widths[col + 1]
    }

    pub fn row_top(&self, row: usize) -> f32 {
        if let Some(seg) = self.row_segment(row)
            && let Some(local) = seg.local_row(row)
            && local + 1 < seg.y_coords.len()
            && local + 1 < seg.y_widths.len()
        {
            return seg.row_top(local);
        }
        self.y_coords[row] + 0.5 * self.y_widths[row]
    }

    pub fn row_bottom(&self, row: usize) -> f32 {
        if let Some(seg) = self.row_segment(row)
            && let Some(local) = seg.local_row(row)
            && local + 1 < seg.y_coords.len()
            && local + 1 < seg.y_widths.len()
        {
            return seg.row_bottom(local);
        }
        self.y_coords[row + 1] - 0.5 * self.y_widths[row + 1]
    }

    pub fn has_merged_cells(&self) -> bool {
        self.cells
            .iter()
            .any(|cell| cell.row_span > 1 || cell.col_span > 1)
    }

    pub fn is_simple_table(&self) -> bool {
        if self.has_merged_cells() || self.col_count <= 1 {
            return false;
        }
        let header_rows = self.rows.iter().take_while(|row| row.is_header_row).count();
        if header_rows > 1 {
            return false;
        }
        self.cells.iter().all(|cell| {
            !cell
                .contents
                .iter()
                .any(|n| matches!(n, LayoutNode::List(_) | LayoutNode::Table(_)))
        })
    }

    pub fn is_header_row_by_cells(&self, row: usize) -> bool {
        let Some(table_row) = self.rows.get(row) else {
            return false;
        };
        for col in 0..self.col_count {
            if let Some(cell) = table_row
                .cell_ids
                .get(col)
                .and_then(|id| self.cells.get(id.index()))
                && cell.row == row
                && cell.col == col
                && !cell.is_header()
            {
                return false;
            }
        }
        true
    }

    pub fn header_scope(&self, row: usize, col: usize) -> HeaderScope {
        if self.is_header_row_by_cells(row) {
            if row == 0 && col == 0 {
                HeaderScope::Both
            } else {
                HeaderScope::Column
            }
        } else if col == 0 {
            HeaderScope::Row
        } else {
            HeaderScope::Both
        }
    }

    pub fn verify_geometry(&self) -> bool {
        let row_count = self.rows.len();
        if self.x_coords.len() != self.col_count + 1
            || self.x_widths.len() != self.x_coords.len()
            || self.y_coords.len() != row_count + 1
            || self.y_widths.len() != self.y_coords.len()
            || !coords_monotonic_non_decreasing(&self.x_coords)
            || !coords_monotonic_non_increasing(&self.y_coords)
        {
            return false;
        }
        if !self.page_segments.is_empty() && !self.verify_page_segments(row_count) {
            return false;
        }
        (0..row_count).all(|r| {
            let top = self.row_top(r);
            let bottom = self.row_bottom(r);
            top.is_finite() && bottom.is_finite() && top >= bottom
        })
    }

    fn verify_page_segments(&self, row_count: usize) -> bool {
        let mut expected_row = 0usize;
        for seg in &self.page_segments {
            if seg.start_row != expected_row
                || seg.row_count == 0
                || seg.x_coords.len() != self.col_count + 1
                || seg.x_widths.len() != seg.x_coords.len()
                || seg.y_coords.len() != seg.row_count + 1
                || seg.y_widths.len() != seg.y_coords.len()
                || !coords_monotonic_non_decreasing(&seg.x_coords)
                || !coords_monotonic_non_increasing(&seg.y_coords)
                || !(0..seg.row_count).all(|r| seg.row_top(r) >= seg.row_bottom(r))
            {
                return false;
            }
            expected_row += seg.row_count;
        }
        expected_row == row_count
    }

    pub fn verify_topology(&self) -> bool {
        let row_count = self.rows.len();
        if row_count == 0 || self.col_count == 0 {
            return false;
        }
        let mut seen = vec![vec![None; self.col_count]; row_count];
        for (idx, cell) in self.cells.iter().enumerate() {
            if cell.row_span == 0
                || cell.col_span == 0
                || cell.row + cell.row_span > row_count
                || cell.col + cell.col_span > self.col_count
            {
                return false;
            }
            for seen_row in seen.iter_mut().skip(cell.row).take(cell.row_span) {
                for slot in seen_row.iter_mut().skip(cell.col).take(cell.col_span) {
                    if slot.is_some() {
                        return false;
                    }
                    *slot = Some(CellId::new(idx));
                }
            }
        }
        for (r, row) in self.rows.iter().enumerate() {
            if row.cell_ids.len() != self.col_count {
                return false;
            }
            for (c, &cell_id) in row.cell_ids.iter().enumerate() {
                if seen[r][c] != Some(cell_id) {
                    return false;
                }
            }
        }
        self.verify_geometry()
    }

    pub fn recalculate_coords_from_cells(&mut self) {
        let row_count = self.rows.len();
        let col_count = self.col_count;
        if row_count == 0 || col_count == 0 {
            return;
        }
        let mut y_coords = Vec::with_capacity(row_count + 1);
        y_coords.push(self.row_edge_top(0));
        for r in 0..row_count - 1 {
            y_coords.push(0.5 * (self.row_edge_bottom(r) + self.row_edge_top(r + 1)));
        }
        y_coords.push(self.row_edge_bottom(row_count - 1));
        let mut x_coords = Vec::with_capacity(col_count + 1);
        x_coords.push(self.col_edge_left(0));
        for c in 0..col_count - 1 {
            x_coords.push(0.5 * (self.col_edge_right(c) + self.col_edge_left(c + 1)));
        }
        x_coords.push(self.col_edge_right(col_count - 1));
        self.y_widths = vec![0.0; y_coords.len()];
        self.x_widths = vec![0.0; x_coords.len()];
        self.y_coords = y_coords;
        self.x_coords = x_coords;
    }

    pub fn check_column_separation(&self) -> bool {
        for col in 0..self.col_count.saturating_sub(1) {
            if self.col_edge_right(col) > self.col_edge_left(col + 1) {
                return false;
            }
        }
        true
    }

    pub fn rewrite_bboxes_from_coords(&mut self) {
        if self.x_coords.len() != self.col_count + 1 || self.y_coords.len() != self.rows.len() + 1 {
            return;
        }
        let table_box = BBox::new(
            self.x_coords[0],
            self.y_coords[self.rows.len()],
            self.x_coords[self.col_count],
            self.y_coords[0],
        );
        self.bbox = self.bbox.union(table_box);
        for cell in &mut self.cells {
            let left = self.x_coords[cell.col] - 0.5 * self.x_widths[cell.col];
            let right = self.x_coords[cell.col + cell.col_span]
                + 0.5 * self.x_widths[cell.col + cell.col_span];
            let top = self.y_coords[cell.row] + 0.5 * self.y_widths[cell.row];
            let bottom = self.y_coords[cell.row + cell.row_span]
                - 0.5 * self.y_widths[cell.row + cell.row_span];
            cell.bbox = BBox::new(left, bottom, right, top);
        }
        for r in 0..self.rows.len() {
            let top = self.row_top(r);
            let bottom = self.row_bottom(r);
            self.rows[r].bbox = BBox::new(self.bbox.left.0, bottom, self.bbox.right.0, top);
        }
    }

    pub fn from_cells(
        page: PageIndex,
        row_count: usize,
        col_count: usize,
        cells: Vec<TableCell>,
    ) -> Option<Self> {
        if row_count == 0 || col_count == 0 {
            return None;
        }
        let mut grid = vec![vec![None; col_count]; row_count];
        let mut bbox: Option<BBox> = None;
        for (idx, cell) in cells.iter().enumerate() {
            if cell.row_span == 0
                || cell.col_span == 0
                || cell.row + cell.row_span > row_count
                || cell.col + cell.col_span > col_count
            {
                return None;
            }
            bbox = Some(bbox.map_or(cell.bbox, |acc| acc.union(cell.bbox)));
            for grid_row in grid.iter_mut().skip(cell.row).take(cell.row_span) {
                for slot in grid_row.iter_mut().skip(cell.col).take(cell.col_span) {
                    if slot.is_some() {
                        return None;
                    }
                    *slot = Some(CellId::new(idx));
                }
            }
        }
        let table_bbox = bbox.unwrap_or_default();
        let mut rows = Vec::with_capacity(row_count);
        for (r, row_slots) in grid.into_iter().enumerate() {
            let cell_ids: Option<Vec<CellId>> = row_slots.into_iter().collect();
            let cell_ids = cell_ids?;
            let row_bbox = row_bbox_from_cells(table_bbox, r, &cell_ids, &cells);
            rows.push(TableRow {
                id: None,
                row_index: r,
                bbox: row_bbox,
                cell_ids,
                is_header_row: false,
            });
        }
        let mut table = Self {
            id: None,
            page,
            end_page: page,
            bbox: table_bbox,
            col_count,
            x_coords: Vec::new(),
            x_widths: Vec::new(),
            y_coords: Vec::new(),
            y_widths: Vec::new(),
            page_segments: Vec::new(),
            rows,
            cells,
            is_borderless: false,
            is_text_block: false,
            level: None,
            previous_table_id: None,
            next_table_id: None,
        };
        table.recalculate_coords_from_cells();
        Some(table)
    }

    pub fn text(&self) -> String {
        self.format_rows(|cell| cell.text())
    }

    pub fn text_with_policy(&self, policy: &dyn HyphenationPolicy) -> String {
        self.format_rows(|cell| cell.text_with_policy(policy))
    }

    fn format_rows<F>(&self, cell_text: F) -> String
    where
        F: Fn(&TableCell) -> String,
    {
        let mut row_lines = Vec::with_capacity(self.rows.len());
        for (r, row) in self.rows.iter().enumerate() {
            let mut cols = Vec::with_capacity(self.col_count);
            for (c, &cell_id) in row.cell_ids.iter().enumerate() {
                if let Some(cell) = self.cells.get(cell_id.index())
                    && cell.row == r
                    && cell.col == c
                {
                    cols.push(cell_text(cell).replace('\n', " "));
                }
            }
            if cols.iter().any(|s| !s.is_empty()) {
                row_lines.push(cols.join("\t"));
            }
        }
        row_lines.join("\n")
    }

    fn col_edge_left(&self, col: usize) -> f32 {
        let mut left = f32::INFINITY;
        for (r, row) in self.rows.iter().enumerate() {
            if let Some(cell) = row
                .cell_ids
                .get(col)
                .and_then(|id| self.cells.get(id.index()))
                && cell.row == r
                && cell.col == col
            {
                left = left.min(cell.bbox.left.0);
            }
        }
        if left.is_finite() {
            left
        } else {
            self.bbox.left.0
        }
    }

    fn col_edge_right(&self, col: usize) -> f32 {
        let mut right = f32::NEG_INFINITY;
        for (r, row) in self.rows.iter().enumerate() {
            if let Some(cell) = row
                .cell_ids
                .get(col)
                .and_then(|id| self.cells.get(id.index()))
                && cell.row == r
                && cell.col + cell.col_span == col + 1
            {
                right = right.max(cell.bbox.right.0);
            }
        }
        if right.is_finite() {
            right
        } else {
            self.bbox.right.0
        }
    }

    fn row_edge_top(&self, row_idx: usize) -> f32 {
        let mut top = f32::NEG_INFINITY;
        if let Some(row) = self.rows.get(row_idx) {
            for (c, &id) in row.cell_ids.iter().enumerate() {
                if let Some(cell) = self.cells.get(id.index())
                    && cell.row == row_idx
                    && cell.col == c
                {
                    top = top.max(cell.bbox.top.0);
                }
            }
        }
        if top.is_finite() {
            top
        } else {
            self.bbox.top.0
        }
    }

    fn row_edge_bottom(&self, row_idx: usize) -> f32 {
        let mut bottom = f32::INFINITY;
        if let Some(row) = self.rows.get(row_idx) {
            for (c, &id) in row.cell_ids.iter().enumerate() {
                if let Some(cell) = self.cells.get(id.index())
                    && cell.row + cell.row_span == row_idx + 1
                    && cell.col == c
                {
                    bottom = bottom.min(cell.bbox.bottom.0);
                }
            }
        }
        if bottom.is_finite() {
            bottom
        } else {
            self.bbox.bottom.0
        }
    }
}

fn row_bbox_from_cells(
    table_bbox: BBox,
    row_idx: usize,
    cell_ids: &[CellId],
    cells: &[TableCell],
) -> BBox {
    let mut merged: Option<BBox> = None;
    for (c, &id) in cell_ids.iter().enumerate() {
        if let Some(cell) = cells.get(id.index())
            && cell.row == row_idx
            && cell.col == c
        {
            merged = Some(merged.map_or(cell.bbox, |acc| acc.union(cell.bbox)));
        }
    }
    match merged {
        Some(b) => BBox::new(table_bbox.left.0, b.bottom.0, table_bbox.right.0, b.top.0),
        None => table_bbox,
    }
}

impl Bounded for Table {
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
            Self::HeaderFooter(_) | Self::LineArt(_) | Self::Image(_) | Self::Table(_) => None,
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
            Self::LineArt(_) | Self::Image(_) => String::new(),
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

#[derive(Clone, Debug, PartialEq)]
pub struct LayoutConfig {
    pub filter_tiny_text: bool,
    pub filter_out_of_page: bool,
    pub filter_hidden_text: bool,
    pub filter_watermarks: bool,
    pub filter_backgrounds: bool,
    pub detect_strikethrough: bool,
    pub include_links: bool,
    pub include_header_footer: bool,
    pub reading_order_xycut: bool,
    pub table_method: TableMethod,
    pub merge_continuation_tables: bool,
    pub detect_vector_figures: bool,
    pub filter_repeated_logos: bool,
    pub hyphenation_mode: HyphenationMode,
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
            filter_watermarks: true,
            filter_backgrounds: true,
            detect_strikethrough: true,
            include_links: true,
            include_header_footer: false,
            reading_order_xycut: true,
            table_method: TableMethod::Default,
            merge_continuation_tables: true,
            detect_vector_figures: false,
            filter_repeated_logos: true,
            hyphenation_mode: HyphenationMode::default(),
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

    #[test]
    fn sanitize_uri_allows_safe_schemes_and_rejects_dangerous_ones() {
        assert_eq!(
            sanitize_uri("  HTTPS://example.com/a?b=1  "),
            Some("HTTPS://example.com/a?b=1")
        );
        assert_eq!(
            sanitize_uri("mailto:user@example.com"),
            Some("mailto:user@example.com")
        );
        for bad in [
            "javascript:alert(1)",
            "file:///etc/passwd",
            "data:text/html,<script>alert(1)</script>",
            "vbscript:msgbox(1)",
            "https://",
            "https://example.com/\ninjected",
        ] {
            assert_eq!(sanitize_uri(bad), None, "{bad}");
        }
    }
}
