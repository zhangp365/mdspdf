use super::geometry::{
    BBox, Bounded, FontSize, ImageFingerprint, ImageSlot, PageIndex, PaintOrder, Pt, Rgba,
    RotationDeg,
};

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
            "firacode",
            "fira code",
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ImageOrigin {
    #[default]
    Embedded,
    RasterSubCrop,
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
    pub origin: ImageOrigin,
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
pub struct RawRasterCandidate {
    pub source_slot: Option<ImageSlot>,
    pub bbox: BBox,
    pub is_white_background: bool,
    pub grid_lines: Vec<VectorLine>,
    pub residual_boxes: Vec<BBox>,
    pub should_strip_source: bool,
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
    pub raster_candidates: Vec<RawRasterCandidate>,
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
