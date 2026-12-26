use super::{materialize::consume_figures_and_build_nodes, *};
use crate::layout::{filter::FilteredPage, table::TableExtractionHints};
use crate::model::{
    FigureNode, FilledRect, LayoutConfig, LayoutNode, LineOrientation, StyledSpan, VisualPageKind,
};
use crate::model::{
    FillGeometry, FontSize, ImageBox, ImageNode, ImageOrigin, LooseBBox, PageIndex, PageStats,
    PageTextStatus, PaintOrder, Pt, Rgba, RotationDeg, TextFormat, TextRenderMode, VectorLine,
};

fn make_span(left: f32, bottom: f32, right: f32, top: f32, size: f32, text: &str) -> StyledSpan {
    let bbox = BBox::new(left, bottom, right, top);
    StyledSpan {
        text: text.to_string(),
        bbox,
        loose_bbox: LooseBBox::new(bbox),
        origin_x: Pt(left),
        baseline: Pt(bottom + 2.0),
        font_name: "Arial-BoldMT".to_string(),
        font_size: FontSize(size),
        font_weight: 700.0,
        is_bold: true,
        is_italic: false,
        is_monospace: false,
        rotation: RotationDeg(0.0),
        fill_color: Rgba::new(0, 0, 0, 255),
        stroke_color: None,
        render_mode: TextRenderMode::Fill,
        paint_order: PaintOrder::new(0),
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

fn make_hgrid(x0: f32, x1: f32, y: f32, is_dashed: bool) -> VectorLine {
    VectorLine {
        start: (Pt(x0), Pt(y)),
        end: (Pt(x1), Pt(y)),
        thickness: Pt(1.0),
        orientation: LineOrientation::Horizontal,
        color: Rgba::new(120, 120, 120, 255),
        is_dashed,
        is_stroked: true,
    }
}

fn push_panel_grid(lines: &mut Vec<VectorLine>, x0: f32, x1: f32) {
    lines.push(make_hgrid(x0, x1, 217.0, false));
    for y in [264.0, 312.0, 360.0, 408.0] {
        lines.push(make_hgrid(x0, x1, y, true));
    }
}

fn three_panel_chart_spans() -> Vec<StyledSpan> {
    vec![
        make_span(
            57.0,
            497.0,
            750.0,
            512.0,
            16.0,
            "Europe outpaced the United States",
        ),
        make_span(
            57.0,
            478.0,
            420.0,
            493.0,
            16.0,
            "in 2022, with rising momentum",
        ),
        make_span(
            161.0,
            451.0,
            682.0,
            463.0,
            12.0,
            "Early- and growth-stage energy deals",
        ),
        make_span(
            202.0,
            437.0,
            641.0,
            449.0,
            12.0,
            "and expected first growth deal value, 2010-2024",
        ),
        make_span(130.0, 415.0, 260.0, 426.0, 11.0, "Early-stage deal share"),
        make_span(72.0, 260.0, 96.0, 270.0, 11.0, "20%"),
        make_span(72.0, 308.0, 96.0, 318.0, 11.0, "40%"),
        make_span(72.0, 356.0, 96.0, 366.0, 11.0, "60%"),
        make_span(72.0, 404.0, 96.0, 414.0, 11.0, "80%"),
        make_span(100.0, 200.0, 128.0, 210.0, 11.0, "2010"),
        make_span(160.0, 200.0, 188.0, 210.0, 11.0, "2015"),
        make_span(220.0, 200.0, 248.0, 210.0, 11.0, "2020"),
        make_span(265.0, 200.0, 293.0, 210.0, 11.0, "2024"),
    ]
}

fn make_three_panel_line_chart_page() -> FilteredPage {
    let mut lines = Vec::new();
    push_panel_grid(&mut lines, 103.0, 293.0);
    push_panel_grid(&mut lines, 328.0, 518.0);
    push_panel_grid(&mut lines, 579.0, 747.0);
    let chart_line_arts = vec![
        BBox::new(103.0, 278.0, 293.0, 322.0),
        BBox::new(103.0, 285.0, 293.0, 364.0),
        BBox::new(328.0, 264.0, 518.0, 300.0),
        BBox::new(328.0, 305.0, 518.0, 381.0),
        BBox::new(579.0, 230.0, 747.0, 404.0),
        BBox::new(579.0, 233.0, 747.0, 354.0),
    ];
    FilteredPage {
        page: PageIndex::from_zero_based(0),
        page_box: BBox::new(0.0, 0.0, 842.0, 595.0),
        spans: three_panel_chart_spans(),
        lines,
        rects: Vec::new(),
        line_arts: Vec::new(),
        chart_line_arts,
        images: Vec::new(),
        raster_candidates: Vec::new(),
        links: Vec::new(),
        replacement_char_ratio: 0.0,
        hidden_text: crate::model::HiddenTextAudit::default(),
        has_dense_math: false,
    }
}

#[test]
fn a_chart_below_chinese_body_keeps_its_caption_without_absorbing_the_body() {
    let mut filtered = make_three_panel_line_chart_page();
    filtered.spans.drain(..5);
    filtered.spans.push(make_span(
        100.0,
        420.0,
        500.0,
        432.0,
        10.0,
        "图23：中国企业投资交易数量",
    ));
    for (i, text) in [
        "受全球疫情及市场变化影响，企业投资数量相比往年明显下降，",
        "随着市场逐步恢复，企业投资热度回升，交易数量再次增加。",
    ]
    .iter()
    .enumerate()
    {
        let y = 446.0 + i as f32 * 14.0;
        let mut span = make_span(100.0, y, 390.0, y + 10.0, 9.0, text);
        span.is_bold = false;
        filtered.spans.push(span);
    }
    let mut used = vec![false; filtered.lines.len()];
    let config = LayoutConfig::default();
    let figures = extract_page_vector_figures(
        &mut filtered,
        &mut used,
        &mut Vec::new(),
        &[],
        &TableExtractionHints::default(),
        &config,
    );
    assert!(figures.iter().any(|n| matches!(n, LayoutNode::Figure(_))));
    assert!(
        figures
            .iter()
            .any(|n| matches!(n, LayoutNode::Caption(c) if c.paragraph.text().contains("图23")))
    );
    assert_eq!(
        filtered
            .spans
            .iter()
            .filter(|s| s.text.contains("企业投资"))
            .count(),
        2
    );
}

fn build_prose_barrier_chart_page(numeric_axes: bool) -> FilteredPage {
    let mut filtered = make_three_panel_line_chart_page();
    filtered.lines.clear();
    filtered.chart_line_arts.clear();
    filtered.spans.clear();
    for (i, text) in [
        "Quantum dots can be designed with much higher prescribed",
        "diffusion coefficients by adjusting their hydrodynamic radius",
        "through modification of their surface layer and particle size.",
        "Different particle colours identify their diffusion coefficients.",
    ]
    .iter()
    .enumerate()
    {
        let y = 380.0 - i as f32 * 14.0;
        let mut span = make_span(80.0, y, 220.0, y + 10.0, 9.0, text);
        span.is_bold = false;
        filtered.spans.push(span);
    }
    let rect = |bbox| FilledRect {
        bbox,
        fill_color: Rgba::new(180, 40, 130, 255),
        paint_order: PaintOrder::default(),
        is_exact_rect: true,
        color_uncertain: false,
        is_clipped_non_rect: false,
        geometry: FillGeometry::ExactRect,
    };
    if numeric_axes {
        for (i, text) in ["10", "20", "30"].iter().enumerate() {
            let x = 250.0 + i as f32 * 40.0;
            filtered
                .spans
                .push(make_span(x, 405.0, x + 12.0, 415.0, 8.0, text));
            filtered
                .rects
                .push(rect(BBox::new(x, 300.0, x + 20.0, 390.0)));
        }
    } else {
        filtered
            .rects
            .push(rect(BBox::new(250.0, 260.0, 390.0, 380.0)));
        for i in 0..=6 {
            filtered
                .lines
                .push(make_hgrid(250.0, 390.0, 260.0 + i as f32 * 20.0, false));
        }
        filtered
            .spans
            .push(make_span(250.0, 240.0, 390.0, 250.0, 9.0, "图2：棋盘位置"));
    }
    filtered
}

#[test]
fn prose_barriers_preserve_a_neighbouring_histogram_and_an_unticked_grid_diagram() {
    for numeric_axes in [true, false] {
        let mut filtered = build_prose_barrier_chart_page(numeric_axes);
        let hints = TableExtractionHints {
            rejected_chart_boxes: vec![BBox::new(60.0, 230.0, 410.0, 430.0)],
            ..Default::default()
        };
        let config = LayoutConfig::default();
        let mut used = vec![false; filtered.lines.len()];
        let figures = extract_page_vector_figures(
            &mut filtered,
            &mut used,
            &mut Vec::new(),
            &[],
            &hints,
            &config,
        );
        assert!(
            figures
                .iter()
                .any(|n| matches!(n, LayoutNode::Figure(f) if f.bbox.left.0 >= 220.0)),
            "numeric_axes={numeric_axes}"
        );
        assert!(
            filtered
                .spans
                .iter()
                .any(|s| s.text.starts_with("through modification"))
        );
    }
}

#[test]
fn a_plot_beside_wrapped_prose_survives_a_coarse_grid_bridge() {
    let mut filtered = make_three_panel_line_chart_page();
    filtered.lines.clear();
    filtered.chart_line_arts.clear();
    filtered.spans = [
        "荷花种类繁多，花色",
        "丰富且形态各异，可",
        "应用于园林水景中，",
        "并营造自然景观效果。",
    ]
    .iter()
    .enumerate()
    .map(|(i, text)| {
        let y = 380.0 - i as f32 * 14.0;
        let mut span = make_span(100.0, y, 190.0, y + 10.0, 9.0, text);
        span.is_bold = false;
        span
    })
    .collect();
    for (i, text) in ["10", "20", "30"].iter().enumerate() {
        let x = 244.0 + i as f32 * 40.0;
        filtered
            .spans
            .push(make_span(x, 405.0, x + 12.0, 415.0, 8.0, text));
        filtered.rects.push(FilledRect {
            bbox: BBox::new(x - 4.0, 320.0, x + 20.0, 380.0 + i as f32 * 10.0),
            fill_color: Rgba::new(30, 120, 200, 255),
            paint_order: PaintOrder::default(),
            is_exact_rect: true,
            color_uncertain: false,
            is_clipped_non_rect: false,
            geometry: FillGeometry::ExactRect,
        });
    }
    let hints = TableExtractionHints {
        rejected_chart_boxes: vec![BBox::new(80.0, 300.0, 400.0, 430.0)],
        ..Default::default()
    };
    let cfg = LayoutConfig::default();
    let figures =
        extract_page_vector_figures(&mut filtered, &mut [], &mut Vec::new(), &[], &hints, &cfg);
    assert!(
        figures
            .iter()
            .any(|n| matches!(n, LayoutNode::Figure(f) if f.bbox.left.0 >= 190.0))
    );
    assert!(
        filtered
            .spans
            .iter()
            .any(|s| s.text == "应用于园林水景中，")
    );
}

#[test]
fn wrapped_chinese_sidebar_is_not_a_plot_even_when_each_line_is_short() {
    let mut filtered = make_three_panel_line_chart_page();
    filtered.lines.clear();
    filtered.chart_line_arts.clear();
    filtered.spans = [
        "荷花种类繁多，花色",
        "丰富且形态各异，可",
        "应用于园林水景中，",
        "并营造自然景观效果。",
    ]
    .iter()
    .enumerate()
    .map(|(i, text)| {
        let y = 380.0 - i as f32 * 14.0;
        let mut span = make_span(100.0, y, 190.0, y + 10.0, 9.0, text);
        span.is_bold = false;
        span
    })
    .collect();
    let hints = TableExtractionHints {
        rejected_chart_boxes: vec![BBox::new(80.0, 300.0, 220.0, 410.0)],
        ..Default::default()
    };
    let cfg = LayoutConfig::default();
    let figures =
        extract_page_vector_figures(&mut filtered, &mut [], &mut Vec::new(), &[], &hints, &cfg);
    assert!(figures.is_empty());
    assert_eq!(filtered.spans.len(), 4);
}

#[test]
fn wrapped_caption_stays_in_order_beside_a_same_baseline_quote() {
    let mut filtered = make_three_panel_line_chart_page();
    filtered.spans = vec![
        make_span(
            70.0,
            700.0,
            290.0,
            710.0,
            10.0,
            "Figure 7: Respondents' reaction to",
        ),
        make_span(
            350.0,
            699.7,
            550.0,
            709.7,
            10.0,
            "An independent quotation in the right column.",
        ),
        make_span(
            70.0,
            685.0,
            290.0,
            695.0,
            10.0,
            "the statement about the ongoing experiment.",
        ),
        make_span(70.0, 670.0, 250.0, 680.0, 10.0, "The final caption line."),
    ];
    filtered.page_box = BBox::new(0.0, 0.0, 612.0, 792.0);
    let nodes = consume_figures_and_build_nodes(
        &mut filtered,
        &mut [],
        &mut Vec::new(),
        vec![AcceptedFigureRegion {
            bbox: BBox::new(60.0, 400.0, 300.0, 675.0),
            origin: FigureOrigin::VectorPlot,
            alt_text: None,
            caption_anchored: false,
            is_framed_card: false,
        }],
        &LayoutConfig::default(),
    );
    let caption = nodes
        .iter()
        .find_map(|node| match node {
            LayoutNode::Caption(caption) => Some(caption.paragraph.text()),
            _ => None,
        })
        .unwrap();
    assert_eq!(
        caption,
        "Figure 7: Respondents' reaction to the statement about the ongoing experiment. The final caption line."
    );
    assert_eq!(filtered.spans.len(), 1);
    assert!(
        filtered.spans[0]
            .text
            .starts_with("An independent quotation")
    );
}

#[test]
fn extracted_caption_preserves_spaces_between_pdf_spans() {
    let mut filtered = make_three_panel_line_chart_page();
    filtered.spans = vec![
        make_span(100.0, 420.0, 135.0, 432.0, 10.0, "Figure"),
        make_span(143.0, 420.0, 153.0, 432.0, 10.0, "1:"),
        make_span(161.0, 420.0, 240.0, 432.0, 10.0, "Energy demand"),
    ];
    let mut used = vec![false; filtered.lines.len()];
    let nodes = consume_figures_and_build_nodes(
        &mut filtered,
        &mut used,
        &mut Vec::new(),
        vec![AcceptedFigureRegion {
            bbox: BBox::new(70.0, 200.0, 400.0, 450.0),
            origin: FigureOrigin::VectorPlot,
            alt_text: None,
            caption_anchored: false,
            is_framed_card: false,
        }],
        &LayoutConfig::default(),
    );
    let text = nodes
        .iter()
        .find_map(|n| {
            if let LayoutNode::Caption(_) = n {
                Some(n.text())
            } else {
                None
            }
        })
        .unwrap();
    assert_eq!(text, "Figure 1: Energy demand");
}

#[test]
fn figure_caption_and_chinese_source_are_kept_as_text() {
    let mut filtered = make_three_panel_line_chart_page();
    filtered.spans = vec![
        make_span(100.0, 420.0, 350.0, 432.0, 10.0, "图1：区域能源需求"),
        make_span(100.0, 210.0, 350.0, 222.0, 8.0, "资料来源：统计年鉴"),
        make_span(100.0, 300.0, 125.0, 312.0, 8.0, "100"),
    ];
    let bbox = BBox::new(70.0, 200.0, 400.0, 450.0);
    let alt_text = extract_figure_title(bbox, &filtered.spans);
    assert!(alt_text.is_none());
    let mut used = vec![false; filtered.lines.len()];
    let nodes = consume_figures_and_build_nodes(
        &mut filtered,
        &mut used,
        &mut Vec::new(),
        vec![AcceptedFigureRegion {
            bbox,
            origin: FigureOrigin::VectorPlot,
            alt_text,
            caption_anchored: false,
            is_framed_card: false,
        }],
        &LayoutConfig::default(),
    );
    assert_eq!(
        nodes
            .iter()
            .filter(|n| matches!(n, LayoutNode::Caption(_)))
            .map(LayoutNode::text)
            .collect::<Vec<_>>(),
        vec!["图1：区域能源需求", "资料来源：统计年鉴"]
    );
    let mut pages = vec![nodes];
    crate::layout::assign_document_node_ids(&mut pages);
    caption::process_captions(&mut pages[0]);
    let figure_id = pages[0].iter().find_map(|n| {
        if let LayoutNode::Figure(f) = n {
            f.id
        } else {
            None
        }
    });
    assert!(
        pages[0]
            .iter()
            .all(|n| !matches!(n, LayoutNode::Caption(c) if c.linked_content_id != figure_id))
    );
}

#[test]
fn a_long_bold_chart_title_is_not_a_body_paragraph() {
    let mut filtered = make_three_panel_line_chart_page();
    filtered.spans[2].text = "Organization for Economic Cooperation and Development (OECD)".into();
    filtered.spans[3].text = "commercial inventories of crude oil and other liquids".into();
    let mut used = vec![false; filtered.lines.len()];
    let config = LayoutConfig::default();
    let figures = extract_page_vector_figures(
        &mut filtered,
        &mut used,
        &mut Vec::new(),
        &[],
        &TableExtractionHints::default(),
        &config,
    );
    assert_eq!(figures.len(), 1);
}

#[test]
fn side_by_side_line_charts_merge_and_keep_page_heading_outside() {
    let mut filtered = make_three_panel_line_chart_page();
    let mut used_lines = vec![false; filtered.lines.len()];
    let mut table_nodes = Vec::new();
    let config = LayoutConfig::default();
    let figures = extract_page_vector_figures(
        &mut filtered,
        &mut used_lines,
        &mut table_nodes,
        &[],
        &TableExtractionHints::default(),
        &config,
    );
    assert_eq!(figures.len(), 1);
    let LayoutNode::Figure(fig) = &figures[0] else {
        panic!("expected Figure node");
    };
    assert!(fig.bbox.left.0 <= 105.0 && fig.bbox.right.0 >= 745.0);
    assert!(fig.bbox.top.0 >= 460.0 && fig.bbox.top.0 < 475.0);
    assert!(
        filtered
            .spans
            .iter()
            .any(|s| s.text.contains("in 2022, with rising momentum"))
    );
}

fn make_raw_page_with_stats(index: u32, stats: PageStats) -> RawPage {
    RawPage {
        index: PageIndex::from_zero_based(index),
        media_box: BBox::new(0.0, 0.0, 600.0, 800.0),
        crop_box: None,
        rotation: crate::model::RotationDeg::ZERO,
        texts: Vec::new(),
        lines: Vec::new(),
        rects: Vec::new(),
        line_arts: Vec::new(),
        images: Vec::new(),
        raster_candidates: Vec::new(),
        links: Vec::new(),
        stats,
    }
}

fn make_visual_stats(kind: VisualPageKind) -> PageStats {
    PageStats {
        text_status: PageTextStatus::VisualOnly(kind),
        needs_ocr: true,
        is_visual_only: true,
        ..PageStats::default()
    }
}

fn make_readable_stats(chars: usize) -> PageStats {
    PageStats {
        text_status: PageTextStatus::ReadableText,
        valid_chars: crate::model::ValidCharCount(chars),
        non_whitespace_chars: chars,
        visible_non_whitespace_chars: chars,
        ..PageStats::default()
    }
}

fn make_full_page_image(bottom: f32, top: f32) -> ImageBox {
    ImageBox {
        bbox: BBox::new(0.0, bottom, 600.0, top),
        pixel_width: 64,
        pixel_height: 64,
        area_ratio: (top - bottom) / 800.0,
        has_transparency: false,
        paint_order: PaintOrder::default(),
        object_slot: None,
        fingerprint: None,
        origin: ImageOrigin::Embedded,
    }
}

#[test]
fn visual_only_pages_get_figure_fallback_nodes() {
    let mut pages: Vec<RawPage> = (0..3)
        .map(|idx| make_raw_page_with_stats(idx, make_readable_stats(300)))
        .collect();
    let mut map_page =
        make_raw_page_with_stats(3, make_visual_stats(VisualPageKind::VectorGraphic));
    // 全页矢量图：220 条散布图元，覆盖超过 90% 页面且无坐标轴特征。
    map_page.line_arts = (0..220)
        .map(|i| {
            let x = 8.0 + ((i * 29) % 576) as f32;
            let y = 8.0 + ((i * 53) % 776) as f32;
            BBox::new(x, y, x + 8.0, y + 7.0)
        })
        .collect();
    pages.push(map_page);
    let mut doc = crate::model::RawDocument {
        page_count: 4,
        pages,
        has_encoding_issues: false,
    };
    assert_eq!(
        crate::scan::reconcile_document_readability(&mut doc),
        crate::model::DocumentReadabilityKind::BornDigital
    );
    let cfg = LayoutConfig::default();
    let layout = crate::layout::analyze_document(&doc, &cfg);
    let visual = &layout.pages[3];
    assert!(visual.stats.is_visual_only);
    assert!(!visual.stats.needs_ocr);
    let figures: Vec<&FigureNode> = visual
        .nodes
        .iter()
        .filter_map(|n| match n {
            LayoutNode::Figure(fig) => Some(fig),
            _ => None,
        })
        .collect();
    assert_eq!(figures.len(), 1, "视觉页应恰好兜底一个全页切图节点");
    assert!(figures[0].bbox.area() / visual.media_box.area() > 0.90);
    for idx in 0..3 {
        assert!(
            !layout.pages[idx]
                .nodes
                .iter()
                .any(|n| matches!(n, LayoutNode::Figure(_))),
            "正文页不应被兜底切图"
        );
    }
}

#[test]
fn visual_figure_fallback_respects_needs_ocr_and_existing_images() {
    let mut blocked =
        make_raw_page_with_stats(0, make_visual_stats(VisualPageKind::FullPageRaster));
    blocked.stats.needs_ocr = true;
    blocked.images = vec![make_full_page_image(0.0, 800.0)];
    let pages = vec![blocked];
    let mut nodes = vec![Vec::new()];
    let mut next_id = 100usize;
    ensure_visual_page_figures(&pages, &[None::<BBox>], &mut nodes, &mut next_id);
    assert!(nodes[0].is_empty(), "needs_ocr 视觉页不得生成兜底切图节点");

    // 常规单图视觉页：已有 Image 节点时直接复用，不再叠加整页合成节点。
    let mut single_image =
        make_raw_page_with_stats(0, make_visual_stats(VisualPageKind::FullPageRaster));
    single_image.stats.needs_ocr = false;
    single_image.images = vec![make_full_page_image(0.0, 800.0)];
    let image_node = |id: usize, image: ImageBox| {
        LayoutNode::Image(ImageNode {
            id: Some(crate::model::NodeId(id)),
            page: PageIndex::from_zero_based(0),
            image,
            alt_text: None,
            asset_file: None,
        })
    };
    let pages = vec![single_image];
    let mut nodes = vec![vec![image_node(1, make_full_page_image(0.0, 800.0))]];
    let mut next_id = 100usize;
    ensure_visual_page_figures(&pages, &[None::<BBox>], &mut nodes, &mut next_id);
    assert_eq!(nodes[0].len(), 1, "已有可导出位图时不得叠加兜底节点");
    assert!(matches!(nodes[0][0], LayoutNode::Image(_)));

    // 多图拼接封面：移除碎图并合成单个整页 LineArt(is_figure)。
    let mut composite =
        make_raw_page_with_stats(0, make_visual_stats(VisualPageKind::FullPageRaster));
    composite.stats.needs_ocr = false;
    composite.images = vec![
        make_full_page_image(400.0, 800.0),
        make_full_page_image(0.0, 400.0),
    ];
    let pages = vec![composite];
    let mut nodes = vec![vec![
        image_node(1, make_full_page_image(400.0, 800.0)),
        image_node(2, make_full_page_image(0.0, 400.0)),
    ]];
    let mut next_id = 100usize;
    ensure_visual_page_figures(&pages, &[None::<BBox>], &mut nodes, &mut next_id);
    assert_eq!(nodes[0].len(), 1, "多图拼接封面应合并为单个合成切图");
    let LayoutNode::Figure(fig) = &nodes[0][0] else {
        panic!("expected composite Figure");
    };
    assert_eq!(fig.origin, FigureOrigin::FullPageVisual);
    assert!((fig.bbox.area() / (600.0 * 800.0) - 1.0).abs() < 1e-3);
}
