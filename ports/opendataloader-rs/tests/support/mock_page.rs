use opendataloader_rs::model::{
    BBox, FillGeometry, FilledRect, FontFlags, FontSize, HeaderFooter, HeaderFooterKind, Heading,
    HeadingLevel, ImageBox, ImageNode, LayoutNode, LineArtNode, LineOrientation, LinkAnnot,
    LooseBBox, PageIndex, PageStats, PaintOrder, Paragraph, Pt, RawDocument, RawPage, Rgba,
    RotationDeg, StyledSpan, TextFormat, TextLine, TextRenderMode, TextSpan, VectorLine,
};

pub fn make_styled_span(
    text: &str,
    left: f32,
    bottom: f32,
    right: f32,
    top: f32,
    font_size: f32,
    baseline: f32,
) -> StyledSpan {
    let bbox = BBox::new(left, bottom, right, top);
    StyledSpan {
        text: text.to_string(),
        bbox,
        loose_bbox: LooseBBox::new(bbox),
        origin_x: Pt(left),
        baseline: Pt(baseline),
        font_name: "Helvetica".to_string(),
        font_size: FontSize::new(font_size),
        font_weight: 400.0,
        is_bold: false,
        is_italic: false,
        is_monospace: false,
        rotation: RotationDeg::ZERO,
        fill_color: Rgba::BLACK,
        stroke_color: None,
        render_mode: TextRenderMode::Fill,
        paint_order: PaintOrder::default(),
        format: TextFormat::Normal,
        is_strikethrough: false,
        is_underlined: false,
        is_hidden: false,
        uri: None,
        symbol_ends: Vec::new(),
        glyph_boxes: Vec::new(),
        preceded_by_space: false,
        followed_by_space: false,
        ends_with_pdf_hyphen: false,
    }
}

pub fn make_bold_span(
    text: &str,
    left: f32,
    bottom: f32,
    right: f32,
    top: f32,
    font_size: f32,
    baseline: f32,
) -> StyledSpan {
    let mut span = make_styled_span(text, left, bottom, right, top, font_size, baseline);
    span.font_name = "Helvetica-Bold".to_string();
    span.font_weight = 700.0;
    span.is_bold = true;
    span
}

#[allow(clippy::too_many_arguments)]
pub fn make_text_line(
    page: u32,
    text: &str,
    left: f32,
    bottom: f32,
    right: f32,
    top: f32,
    font_size: f32,
    baseline: f32,
) -> TextLine {
    TextLine::from_span(
        PageIndex::from_zero_based(page),
        make_styled_span(text, left, bottom, right, top, font_size, baseline),
    )
}

pub fn make_line_node(text: &str, left: f32, bottom: f32, right: f32, top: f32) -> LayoutNode {
    LayoutNode::TextLine(make_text_line(
        0, text, left, bottom, right, top, 10.0, bottom,
    ))
}

pub fn make_line_node_sized(
    text: &str,
    left: f32,
    bottom: f32,
    right: f32,
    top: f32,
    font_size: f32,
) -> LayoutNode {
    LayoutNode::TextLine(make_text_line(
        0, text, left, bottom, right, top, font_size, bottom,
    ))
}

pub fn make_heading_node(
    text: &str,
    left: f32,
    bottom: f32,
    right: f32,
    top: f32,
    font_size: f32,
    level: u8,
) -> LayoutNode {
    let span = make_bold_span(text, left, bottom, right, top, font_size, bottom);
    let line = TextLine::from_span(PageIndex::from_zero_based(0), span);
    LayoutNode::Heading(Heading {
        id: None,
        page: PageIndex::from_zero_based(0),
        level: HeadingLevel::new(level).unwrap(),
        semantic_level: None,
        paragraph: Paragraph::from_line(line),
    })
}

pub fn make_header_footer_node(
    kind: HeaderFooterKind,
    left: f32,
    bottom: f32,
    right: f32,
    top: f32,
) -> LayoutNode {
    LayoutNode::HeaderFooter(HeaderFooter {
        id: None,
        page: PageIndex::from_zero_based(0),
        kind,
        bbox: BBox::new(left, bottom, right, top),
        contents: Vec::new(),
    })
}

pub fn make_line_art_node(left: f32, bottom: f32, right: f32, top: f32) -> LayoutNode {
    LayoutNode::LineArt(LineArtNode {
        id: None,
        page: PageIndex::from_zero_based(0),
        bbox: BBox::new(left, bottom, right, top),
        rules: Vec::new(),
    })
}

pub fn make_image_node(left: f32, bottom: f32, right: f32, top: f32) -> LayoutNode {
    LayoutNode::Image(ImageNode {
        id: None,
        page: PageIndex::from_zero_based(0),
        image: ImageBox {
            bbox: BBox::new(left, bottom, right, top),
            pixel_width: 100,
            pixel_height: 100,
            area_ratio: 0.05,
            has_transparency: false,
            paint_order: PaintOrder::default(),
            object_slot: None,
            fingerprint: None,
            origin: opendataloader_rs::model::ImageOrigin::Embedded,
        },
        alt_text: None,
        asset_file: None,
    })
}

pub fn make_horizontal_line(x0: f32, x1: f32, y: f32, thickness: f32) -> VectorLine {
    VectorLine {
        start: (Pt(x0), Pt(y)),
        end: (Pt(x1), Pt(y)),
        thickness: Pt(thickness),
        orientation: LineOrientation::Horizontal,
        color: Rgba::BLACK,
        is_dashed: false,
        is_stroked: true,
    }
}

pub fn make_vertical_line(x: f32, y0: f32, y1: f32, thickness: f32) -> VectorLine {
    VectorLine {
        start: (Pt(x), Pt(y0)),
        end: (Pt(x), Pt(y1)),
        thickness: Pt(thickness),
        orientation: LineOrientation::Vertical,
        color: Rgba::BLACK,
        is_dashed: false,
        is_stroked: true,
    }
}

pub fn make_raw_span(
    text: &str,
    left: f32,
    bottom: f32,
    right: f32,
    top: f32,
    font_size: f32,
    baseline: f32,
) -> TextSpan {
    let bbox = BBox::new(left, bottom, right, top);
    TextSpan {
        text: text.to_string(),
        bbox,
        loose_bbox: bbox,
        origin: (Pt(left), Pt(baseline)),
        font_name: "Helvetica".to_string(),
        raw_font_size: FontSize::new(font_size),
        font_size: FontSize::new(font_size),
        font_weight: Some(400),
        font_flags: FontFlags::default(),
        is_bold: false,
        is_italic: false,
        rotation: RotationDeg::ZERO,
        fill_color: Rgba::BLACK,
        stroke_color: None,
        render_mode: TextRenderMode::Fill,
        paint_order: PaintOrder::default(),
        has_unicode_map_error: false,
        is_generated: false,
        char_count: text.chars().count(),
        symbol_ends: Vec::new(),
        glyph_boxes: Vec::new(),
        followed_by_space: false,
        ends_with_pdf_hyphen: false,
    }
}

pub fn make_raw_page(page: u32, width: f32, height: f32, texts: Vec<TextSpan>) -> RawPage {
    RawPage {
        index: PageIndex::from_zero_based(page),
        media_box: BBox::new(0.0, 0.0, width, height),
        crop_box: None,
        rotation: RotationDeg::ZERO,
        texts,
        lines: Vec::new(),
        rects: Vec::new(),
        line_arts: Vec::new(),
        images: Vec::new(),
        raster_candidates: Vec::new(),
        links: Vec::new(),
        stats: PageStats::default(),
    }
}

pub fn make_raw_document(pages: Vec<RawPage>) -> RawDocument {
    RawDocument {
        page_count: pages.len() as u32,
        pages,
        has_encoding_issues: false,
    }
}

pub fn make_filled_rect(
    left: f32,
    bottom: f32,
    right: f32,
    top: f32,
    fill_color: Rgba,
) -> FilledRect {
    FilledRect {
        bbox: BBox::new(left, bottom, right, top),
        fill_color,
        paint_order: PaintOrder::default(),
        is_exact_rect: true,
        color_uncertain: fill_color.a < 255,
        geometry: FillGeometry::ExactRect,
        is_clipped_non_rect: false,
    }
}

pub fn make_link(left: f32, bottom: f32, right: f32, top: f32, uri: &str) -> LinkAnnot {
    LinkAnnot {
        bbox: BBox::new(left, bottom, right, top),
        uri: uri.to_string(),
    }
}
