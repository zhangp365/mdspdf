#![no_main]

use arbitrary::{Arbitrary, Unstructured};
use libfuzzer_sys::fuzz_target;
use opendataloader_rs::{
    MarkdownConfig, analyze_and_render,
    model::{
        BBox, FillGeometry, FilledRect, FontFlags, FontSize, ImageBox, ImageOrigin, LayoutConfig,
        LineOrientation, LinkAnnot, PageIndex, PageStats, PaintOrder, Pt, RawDocument, RawPage,
        Rgba, RotationDeg, TextRenderMode, TextSpan, VectorLine,
    },
    scan,
};

#[derive(Arbitrary)]
struct FuzzBox {
    left: f32,
    bottom: f32,
    right: f32,
    top: f32,
}

impl FuzzBox {
    fn into_bbox(self) -> BBox {
        BBox::new(self.left, self.bottom, self.right, self.top)
    }
}

#[derive(Arbitrary)]
struct FuzzSpan {
    text: String,
    bbox: FuzzBox,
    font_size: f32,
    bold: bool,
    italic: bool,
    rotation: f32,
    invisible: bool,
    followed_by_space: bool,
}

#[derive(Arbitrary)]
struct FuzzLine {
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    thickness: f32,
    vertical: bool,
}

#[derive(Arbitrary)]
struct FuzzPage {
    width: f32,
    height: f32,
    rotation: f32,
    spans: Vec<FuzzSpan>,
    lines: Vec<FuzzLine>,
    rects: Vec<FuzzBox>,
    images: Vec<FuzzBox>,
    links: Vec<(FuzzBox, String)>,
}

fn clamp_finite(value: f32, min: f32, max: f32, fallback: f32) -> f32 {
    if value.is_finite() {
        value.abs().clamp(min, max)
    } else {
        fallback
    }
}

fn build_span(span: FuzzSpan, order: u32) -> TextSpan {
    let text: String = span.text.chars().take(64).collect();
    let count = text.chars().count();
    let bbox = span.bbox.into_bbox();
    let size = clamp_finite(span.font_size, 1.0, 144.0, 12.0);
    TextSpan {
        text,
        bbox,
        loose_bbox: bbox,
        origin: (bbox.left, bbox.bottom),
        font_name: "Helvetica".to_owned(),
        raw_font_size: FontSize(size),
        font_size: FontSize(size),
        font_weight: Some(if span.bold { 700 } else { 400 }),
        font_flags: FontFlags::from_raw(0),
        is_bold: span.bold,
        is_italic: span.italic,
        rotation: RotationDeg::normalized(span.rotation),
        fill_color: Rgba::BLACK,
        stroke_color: None,
        render_mode: if span.invisible {
            TextRenderMode::Invisible
        } else {
            TextRenderMode::Fill
        },
        paint_order: PaintOrder::new(order),
        has_unicode_map_error: false,
        is_generated: false,
        char_count: count,
        symbol_ends: Vec::new(),
        glyph_boxes: Vec::new(),
        followed_by_space: span.followed_by_space,
        ends_with_pdf_hyphen: false,
    }
}

fn build_lines(raw: Vec<FuzzLine>) -> Vec<VectorLine> {
    raw.into_iter()
        .take(48)
        .map(|line| VectorLine {
            start: (Pt(line.x0), Pt(line.y0)),
            end: (Pt(line.x1), Pt(line.y1)),
            thickness: Pt(clamp_finite(line.thickness, 0.0, 20.0, 1.0)),
            orientation: if line.vertical {
                LineOrientation::Vertical
            } else {
                LineOrientation::Horizontal
            },
            color: Rgba::BLACK,
            is_dashed: false,
            is_stroked: true,
        })
        .collect()
}

fn build_rects(raw: Vec<FuzzBox>) -> Vec<FilledRect> {
    raw.into_iter()
        .take(32)
        .enumerate()
        .map(|(i, rect)| FilledRect {
            bbox: rect.into_bbox(),
            fill_color: Rgba::WHITE,
            paint_order: PaintOrder::new(i as u32),
            is_exact_rect: true,
            color_uncertain: false,
            geometry: FillGeometry::ExactRect,
            is_clipped_non_rect: false,
        })
        .collect()
}

fn build_images(raw: Vec<FuzzBox>) -> Vec<ImageBox> {
    raw.into_iter()
        .take(16)
        .enumerate()
        .map(|(i, img)| ImageBox {
            bbox: img.into_bbox(),
            pixel_width: 100,
            pixel_height: 100,
            area_ratio: 0.1,
            has_transparency: false,
            paint_order: PaintOrder::new(i as u32),
            object_slot: None,
            fingerprint: None,
            origin: ImageOrigin::Embedded,
        })
        .collect()
}

fn build_links(raw: Vec<(FuzzBox, String)>) -> Vec<LinkAnnot> {
    raw.into_iter()
        .take(16)
        .map(|(rect, uri)| LinkAnnot {
            bbox: rect.into_bbox(),
            uri: uri.chars().take(128).collect(),
        })
        .collect()
}

fn build_page(page: FuzzPage, index: u32) -> RawPage {
    let width = clamp_finite(page.width, 1.0, 2000.0, 612.0);
    let height = clamp_finite(page.height, 1.0, 2000.0, 792.0);
    let texts = page
        .spans
        .into_iter()
        .take(64)
        .enumerate()
        .map(|(i, span)| build_span(span, i as u32))
        .collect();
    RawPage {
        index: PageIndex::from_zero_based(index),
        media_box: BBox::new(0.0, 0.0, width, height),
        crop_box: None,
        rotation: RotationDeg::normalized(page.rotation),
        texts,
        lines: build_lines(page.lines),
        rects: build_rects(page.rects),
        line_arts: Vec::new(),
        images: build_images(page.images),
        raster_candidates: Vec::new(),
        links: build_links(page.links),
        stats: PageStats::default(),
    }
}

fuzz_target!(|data: &[u8]| {
    let mut unstructured = Unstructured::new(data);
    let Ok(raw_pages) = Vec::<FuzzPage>::arbitrary(&mut unstructured) else {
        return;
    };
    let pages: Vec<RawPage> = raw_pages
        .into_iter()
        .take(4)
        .enumerate()
        .map(|(i, page)| build_page(page, i as u32))
        .collect();
    let mut doc = RawDocument {
        page_count: pages.len() as u32,
        pages,
        has_encoding_issues: false,
    };
    scan::reconcile_document_readability(&mut doc);
    let md_config = MarkdownConfig {
        collect_index: true,
        ..MarkdownConfig::default()
    };
    let _ = analyze_and_render(&doc, &LayoutConfig::default(), &md_config);
});
