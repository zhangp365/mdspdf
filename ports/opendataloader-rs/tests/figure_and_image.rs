mod support;

use opendataloader_rs::{
    MarkdownConfig, layout,
    model::{
        BBox, ImageBox, ImageFingerprint, ImageSlot, LayoutConfig, LayoutNode, PaintOrder, Rgba,
    },
    render_document,
};
use support::mock_page::{
    make_filled_rect, make_horizontal_line, make_raw_document, make_raw_page, make_raw_span,
    make_vertical_line,
};

#[test]
fn sparse_checkmark_matrix_survives_header_and_footer_shading() {
    let mut spans = Vec::new();
    for (i, text) in ["Market", "Forward", "Swap", "Loan"].iter().enumerate() {
        let x = 90.0 + i as f32 * 100.0;
        spans.push(make_raw_span(text, x, 590.0, x + 70.0, 602.0, 10.0, 590.0));
    }
    for (i, text) in ["Beijing", "Shanghai", "Shenzhen", "EU-ETS"]
        .iter()
        .enumerate()
    {
        let y = 560.0 - i as f32 * 30.0;
        spans.push(make_raw_span(text, 90.0, y, 150.0, y + 12.0, 10.0, y));
        let x = 190.0 + (i % 3) as f32 * 100.0;
        spans.push(make_raw_span("√", x, y, x + 12.0, y + 12.0, 10.0, y));
    }
    let mut page = make_raw_page(0, 612.0, 792.0, spans);
    for y in [610.0, 580.0, 550.0, 520.0, 490.0, 460.0] {
        page.lines.push(make_horizontal_line(80.0, 490.0, y, 0.5));
    }
    for (left, bottom, right, top) in [
        (80.0, 580.0, 490.0, 610.0),
        (80.0, 460.0, 490.0, 490.0),
        (80.0, 620.0, 400.0, 640.0),
    ] {
        page.rects.push(make_filled_rect(
            left,
            bottom,
            right,
            top,
            Rgba::new(50, 80, 220, 255),
        ));
    }
    let doc = layout::analyze_document(
        &make_raw_document(vec![page]),
        &LayoutConfig {
            figure_detection: opendataloader_rs::model::FigureDetectionMode::DetectAndIsolate,
            ..Default::default()
        },
    );
    assert!(
        doc.pages[0]
            .nodes
            .iter()
            .any(|n| matches!(n, LayoutNode::Table(t) if t.row_count() >= 5)),
        "{:?}",
        doc.pages[0].nodes
    );
    let md = render_document(&doc, &MarkdownConfig::default()).combined_markdown();
    assert!(md.contains("Beijing") && md.contains("√"), "{md}");
}

#[test]
fn chinese_prose_inside_a_decorated_frame_stays_text() {
    let lines = [
        "中国碳衍生品创新实践分布在各地方试点交易所，市场仍在不断发展。",
        "各地已经分别推出不同类型的金融产品，为企业提供更多风险管理选择。",
        "相关服务尚未全面开展，未来仍需完善市场制度并加强基础设施建设。",
    ];
    let spans = lines
        .iter()
        .enumerate()
        .map(|(i, text)| {
            let y = 600.0 - i as f32 * 18.0;
            make_raw_span(text, 90.0, y, 510.0, y + 12.0, 11.0, y)
        })
        .collect();
    let mut page = make_raw_page(0, 612.0, 792.0, spans);
    page.lines = vec![
        make_horizontal_line(75.0, 530.0, 625.0, 1.0),
        make_horizontal_line(75.0, 530.0, 500.0, 1.0),
        make_vertical_line(75.0, 500.0, 625.0, 1.0),
        make_vertical_line(530.0, 500.0, 625.0, 1.0),
    ];
    page.line_arts = vec![
        BBox::new(90.0, 510.0, 170.0, 550.0),
        BBox::new(180.0, 510.0, 260.0, 550.0),
        BBox::new(270.0, 510.0, 350.0, 550.0),
    ];
    let doc = layout::analyze_document(
        &make_raw_document(vec![page]),
        &LayoutConfig {
            figure_detection: opendataloader_rs::model::FigureDetectionMode::DetectAndIsolate,
            ..Default::default()
        },
    );
    assert!(
        !doc.pages[0]
            .nodes
            .iter()
            .any(|n| matches!(n, LayoutNode::Figure(_)))
    );
    let md = render_document(&doc, &MarkdownConfig::default()).combined_markdown();
    for line in lines {
        assert!(md.contains(line), "{md}");
    }
}

#[test]
fn a_real_table_next_to_chart_ticks_and_a_figure_caption_is_preserved() {
    let mut spans = vec![make_raw_span(
        "Figure 17: Key indicators",
        140.0,
        610.0,
        400.0,
        622.0,
        11.0,
        610.0,
    )];
    for (row, (a, b)) in [
        ("Indicator", "Value"),
        ("GDP", "6.4"),
        ("Profit", "15.9"),
        ("Revenue", "5.5"),
    ]
    .iter()
    .enumerate()
    {
        let y = 575.0 - row as f32 * 30.0;
        spans.push(make_raw_span(a, 155.0, y, 225.0, y + 12.0, 10.0, y));
        spans.push(make_raw_span(b, 320.0, y, 370.0, y + 12.0, 10.0, y));
    }
    // These are the right-axis ticks of an adjacent chart, not table evidence.
    for (i, tick) in ["100", "50", "0"].iter().enumerate() {
        let y = 560.0 - i as f32 * 30.0;
        spans.push(make_raw_span(tick, 105.0, y, 125.0, y + 10.0, 9.0, y));
    }
    let mut page = make_raw_page(0, 612.0, 792.0, spans);
    for y in [600.0, 570.0, 540.0, 510.0, 480.0] {
        page.lines.push(make_horizontal_line(140.0, 440.0, y, 0.5));
    }
    for x in [140.0, 290.0, 440.0] {
        page.lines.push(make_vertical_line(x, 480.0, 600.0, 0.5));
    }
    let doc = layout::analyze_document(
        &make_raw_document(vec![page]),
        &LayoutConfig {
            figure_detection: opendataloader_rs::model::FigureDetectionMode::DetectAndIsolate,
            ..Default::default()
        },
    );
    assert!(
        doc.pages[0]
            .nodes
            .iter()
            .any(|n| matches!(n, LayoutNode::Table(t) if t.row_count() >= 4)),
        "{:?}",
        doc.pages[0].nodes
    );
    let md = render_document(&doc, &MarkdownConfig::default()).combined_markdown();
    assert!(md.contains("GDP") && md.contains("Profit"), "{md}");
}

#[test]
fn card_framed_vector_chart_becomes_figure_with_title_only_and_absorbs_ticks_and_logo() {
    let mut title = make_raw_span(
        "WTI crude oil price and NYMEX futures",
        160.0,
        540.0,
        390.0,
        552.0,
        11.0,
        540.0,
    );
    title.is_bold = true;
    title.font_weight = Some(700);
    let spans = vec![
        make_raw_span(
            "Introductory prose above chart.",
            80.0,
            620.0,
            320.0,
            632.0,
            11.0,
            620.0,
        ),
        title,
        make_raw_span("dollars per barrel", 160.0, 526.0, 240.0, 534.0, 8.0, 526.0),
        make_raw_span("$120", 160.0, 505.0, 182.0, 513.0, 8.0, 505.0),
        make_raw_span("$80", 162.0, 470.0, 182.0, 478.0, 8.0, 470.0),
        make_raw_span("$40", 162.0, 435.0, 182.0, 443.0, 8.0, 435.0),
        make_raw_span("$0", 166.0, 400.0, 182.0, 408.0, 8.0, 400.0),
        make_raw_span("2024", 200.0, 386.0, 222.0, 394.0, 8.0, 386.0),
        make_raw_span("2025", 260.0, 386.0, 282.0, 394.0, 8.0, 386.0),
        make_raw_span("2026", 320.0, 386.0, 342.0, 394.0, 8.0, 386.0),
        make_raw_span(
            "Data source: U.S. Energy Information Administration",
            160.0,
            366.0,
            380.0,
            374.0,
            7.5,
            366.0,
        ),
        make_raw_span(
            "Closing prose below chart.",
            80.0,
            300.0,
            300.0,
            312.0,
            11.0,
            300.0,
        ),
    ];
    let mut page = make_raw_page(0, 612.0, 792.0, spans);
    page.lines = vec![
        make_horizontal_line(140.0, 460.0, 565.0, 0.75),
        make_horizontal_line(140.0, 460.0, 355.0, 0.75),
        make_vertical_line(140.0, 355.0, 565.0, 0.75),
        make_vertical_line(460.0, 355.0, 565.0, 0.75),
        make_horizontal_line(190.0, 400.0, 509.0, 0.5),
        make_horizontal_line(190.0, 400.0, 474.0, 0.5),
        make_horizontal_line(190.0, 400.0, 439.0, 0.5),
        make_horizontal_line(190.0, 400.0, 404.0, 0.5),
        make_vertical_line(211.0, 404.0, 509.0, 0.5),
        make_vertical_line(271.0, 404.0, 509.0, 0.5),
        make_vertical_line(331.0, 404.0, 509.0, 0.5),
    ];
    page.line_arts = vec![
        BBox::new(195.0, 440.0, 240.0, 495.0),
        BBox::new(240.0, 455.0, 290.0, 500.0),
        BBox::new(290.0, 430.0, 350.0, 480.0),
        BBox::new(350.0, 445.0, 395.0, 470.0),
    ];
    page.images = vec![ImageBox {
        bbox: BBox::new(425.0, 535.0, 445.0, 551.0),
        pixel_width: 117,
        pixel_height: 93,
        area_ratio: 0.001,
        has_transparency: true,
        paint_order: PaintOrder::new(10),
        object_slot: Some(ImageSlot::new(0)),
        fingerprint: Some(ImageFingerprint::new(0x1234)),
        origin: opendataloader_rs::model::ImageOrigin::Embedded,
    }];

    let layout_cfg = LayoutConfig {
        figure_detection: opendataloader_rs::model::FigureDetectionMode::DetectAndIsolate,
        ..LayoutConfig::default()
    };
    let mut layout_doc = layout::analyze_document(&make_raw_document(vec![page]), &layout_cfg);
    let mut figure_count = 0usize;
    let mut image_count = 0usize;
    for node in &mut layout_doc.pages[0].nodes {
        match node {
            LayoutNode::Figure(art) => {
                figure_count += 1;
                art.asset_file = Some("p0001-01.png".to_owned());
            }
            LayoutNode::Image(_) => image_count += 1,
            _ => {}
        }
    }
    assert_eq!(figure_count, 1);
    assert_eq!(image_count, 0);

    let md_cfg = MarkdownConfig {
        image_link_prefix: Some("report_assets".to_owned()),
        ..MarkdownConfig::default()
    };
    let md = render_document(&layout_doc, &md_cfg).combined_markdown();
    let intro = md.find("Introductory prose above chart.").expect(&md);
    let fig = md
        .find("![WTI crude oil price and NYMEX futures](report_assets/p0001-01.png)")
        .expect(&md);
    let closing = md.find("Closing prose below chart.").expect(&md);
    assert!(intro < fig && fig < closing, "{md}");
    assert!(!md.contains("$120"), "{md}");
    assert!(!md.contains("Data source:"), "{md}");
}

#[test]
fn repeated_small_logo_across_pages_is_filtered_while_inline_body_images_stay() {
    let logo_fp = ImageFingerprint::new(0xdead_beef);
    let body_fp = ImageFingerprint::new(0x1111_2222);
    let mut pages = Vec::new();
    let tops = [
        "Overview of crude oil benchmarks.",
        "Regional natural gas storage trends.",
        "Electricity generation mix forecast.",
        "Macroeconomic industrial outlook.",
    ];
    let bottoms = [
        "Concluding remarks for petroleum.",
        "Closing commentary for natural gas.",
        "Summary of renewable additions.",
        "Final assumptions and methodology.",
    ];
    for idx in 0..4usize {
        let mut page = make_raw_page(
            idx as u32,
            612.0,
            792.0,
            vec![
                make_raw_span(tops[idx], 72.0, 700.0, 310.0, 712.0, 12.0, 700.0),
                make_raw_span(bottoms[idx], 72.0, 300.0, 310.0, 312.0, 12.0, 300.0),
            ],
        );
        page.images.push(ImageBox {
            bbox: BBox::new(520.0, 740.0, 548.0, 760.0),
            pixel_width: 117,
            pixel_height: 93,
            area_ratio: 0.001,
            has_transparency: true,
            paint_order: PaintOrder::new(1),
            object_slot: Some(ImageSlot::new(0)),
            fingerprint: Some(logo_fp),
            origin: opendataloader_rs::model::ImageOrigin::Embedded,
        });
        if idx == 1 {
            page.images.push(ImageBox {
                bbox: BBox::new(72.0, 420.0, 480.0, 640.0),
                pixel_width: 900,
                pixel_height: 500,
                area_ratio: 0.18,
                has_transparency: false,
                paint_order: PaintOrder::new(2),
                object_slot: Some(ImageSlot::new(1)),
                fingerprint: Some(body_fp),
                origin: opendataloader_rs::model::ImageOrigin::Embedded,
            });
        }
        pages.push(page);
    }

    let layout_cfg = LayoutConfig {
        figure_detection: opendataloader_rs::model::FigureDetectionMode::DetectAndIsolate,
        filter_repeated_logos: true,
        ..LayoutConfig::default()
    };
    let mut doc = layout::analyze_document(&make_raw_document(pages), &layout_cfg);
    let remaining_images: Vec<(u32, Option<ImageFingerprint>)> = doc
        .pages
        .iter()
        .flat_map(|p| {
            p.nodes.iter().filter_map(move |n| match n {
                LayoutNode::Image(img) => Some((p.index.one_based(), img.image.fingerprint)),
                _ => None,
            })
        })
        .collect();
    assert_eq!(remaining_images, vec![(2, Some(body_fp))]);

    for node in &mut doc.pages[1].nodes {
        if let LayoutNode::Image(img) = node {
            img.asset_file = Some("p0002-01.png".to_owned());
        }
    }
    let md_cfg = MarkdownConfig {
        image_link_prefix: Some("assets".to_owned()),
        ..MarkdownConfig::default()
    };
    let md = render_document(&doc, &md_cfg).pages[1].markdown.clone();
    let top = md.find("Regional natural gas storage trends.").expect(&md);
    let img = md.find("![](assets/p0002-01.png)").expect(&md);
    let bottom = md.find("Closing commentary for natural gas.").expect(&md);
    assert!(top < img && img < bottom, "{md}");
}

#[test]
fn prose_callout_box_is_not_misclassified_as_vector_figure() {
    let spans = vec![
        make_raw_span(
            "This callout explains the methodology used for seasonal fuel price adjustments across regions.",
            90.0,
            600.0,
            510.0,
            612.0,
            11.0,
            600.0,
        ),
        make_raw_span(
            "Additional commentary clarifies that refinery outages can create temporary regional volatility.",
            90.0,
            582.0,
            510.0,
            594.0,
            11.0,
            582.0,
        ),
        make_raw_span(
            "Readers should consult the appendix tables for full historical baseline figures and revisions.",
            90.0,
            564.0,
            510.0,
            576.0,
            11.0,
            564.0,
        ),
    ];
    let mut page = make_raw_page(0, 612.0, 792.0, spans);
    page.lines = vec![
        make_horizontal_line(75.0, 530.0, 625.0, 1.0),
        make_horizontal_line(75.0, 530.0, 550.0, 1.0),
        make_vertical_line(75.0, 550.0, 625.0, 1.0),
        make_vertical_line(530.0, 550.0, 625.0, 1.0),
    ];
    page.rects = vec![make_filled_rect(
        75.0,
        550.0,
        530.0,
        625.0,
        Rgba::new(235, 244, 252, 255),
    )];

    let layout_cfg = LayoutConfig {
        figure_detection: opendataloader_rs::model::FigureDetectionMode::DetectAndIsolate,
        ..LayoutConfig::default()
    };
    let doc = layout::analyze_document(&make_raw_document(vec![page]), &layout_cfg);
    assert!(
        !doc.pages[0]
            .nodes
            .iter()
            .any(|n| matches!(n, LayoutNode::Figure(_)))
    );
    let md = render_document(&doc, &MarkdownConfig::default()).combined_markdown();
    assert!(md.contains("seasonal fuel price adjustments"), "{md}");
}

#[test]
fn frameless_bordered_plot_expands_to_include_outside_axis_ticks_and_title() {
    let mut title = make_raw_span(
        "Benchmark Spot Price",
        168.0,
        470.0,
        320.0,
        482.0,
        11.0,
        470.0,
    );
    title.is_bold = true;
    title.font_weight = Some(700);
    let spans = vec![
        title,
        make_raw_span("$120", 170.0, 452.0, 184.0, 459.0, 8.0, 452.0),
        make_raw_span("$80", 173.0, 420.0, 184.0, 427.0, 8.0, 420.0),
        make_raw_span("$40", 173.0, 388.0, 184.0, 395.0, 8.0, 388.0),
        make_raw_span("$0", 177.0, 353.0, 184.0, 360.0, 8.0, 353.0),
        make_raw_span("2024", 192.0, 345.0, 210.0, 351.0, 8.0, 345.0),
        make_raw_span("2025", 252.0, 345.0, 270.0, 351.0, 8.0, 345.0),
        make_raw_span("2026", 312.0, 345.0, 330.0, 351.0, 8.0, 345.0),
    ];
    let mut page = make_raw_page(0, 612.0, 792.0, spans);
    page.lines = vec![
        make_horizontal_line(190.0, 390.0, 456.0, 0.5),
        make_horizontal_line(190.0, 390.0, 423.0, 0.5),
        make_horizontal_line(190.0, 390.0, 390.0, 0.5),
        make_horizontal_line(190.0, 390.0, 356.0, 0.5),
        make_vertical_line(190.0, 356.0, 456.0, 0.5),
        make_vertical_line(260.0, 356.0, 456.0, 0.5),
        make_vertical_line(330.0, 356.0, 456.0, 0.5),
        make_vertical_line(390.0, 356.0, 456.0, 0.5),
    ];
    page.line_arts = vec![
        BBox::new(195.0, 380.0, 240.0, 430.0),
        BBox::new(240.0, 390.0, 300.0, 440.0),
        BBox::new(300.0, 375.0, 385.0, 425.0),
    ];

    let layout_cfg = LayoutConfig {
        figure_detection: opendataloader_rs::model::FigureDetectionMode::DetectAndIsolate,
        ..LayoutConfig::default()
    };
    let doc = layout::analyze_document(&make_raw_document(vec![page]), &layout_cfg);
    let fig = doc.pages[0]
        .nodes
        .iter()
        .find_map(|n| match n {
            LayoutNode::Figure(art) => Some(art),
            _ => None,
        })
        .expect("expected expanded vector figure");
    assert!(fig.bbox.left.0 <= 172.0, "{:?}", fig.bbox);
    assert!(fig.bbox.bottom.0 <= 346.0, "{:?}", fig.bbox);
    assert!(fig.bbox.top.0 >= 480.0, "{:?}", fig.bbox);
    assert_eq!(fig.alt_text.as_deref(), Some("Benchmark Spot Price"));
}
