use opendataloader_rs::{
    layout,
    markdown::{MarkdownConfig, render_document},
    model::{
        BBox, FontFlags, FontSize, ImageBox, ImageSlot, LayoutConfig, LayoutNode, LineOrientation,
        PageIndex, PageStats, PaintOrder, Pt, RawDocument, RawPage, Rgba, RotationDeg,
        TextRenderMode, TextSpan, VectorLine,
    },
};

fn make_span(text: &str, bbox: BBox, font_size: f32, rotation: f32, fill_color: Rgba) -> TextSpan {
    TextSpan {
        text: text.to_owned(),
        bbox,
        loose_bbox: bbox,
        origin: (bbox.left, bbox.bottom),
        font_name: "Helvetica".to_owned(),
        raw_font_size: FontSize(font_size),
        font_size: FontSize(font_size),
        font_weight: Some(400),
        font_flags: FontFlags::from_raw(0),
        is_bold: false,
        is_italic: false,
        fill_color,
        stroke_color: None,
        render_mode: TextRenderMode::Fill,
        rotation: RotationDeg::normalized(rotation),
        paint_order: PaintOrder::new(1),
        has_unicode_map_error: false,
        is_generated: false,
        char_count: text.chars().count(),
        symbol_ends: Vec::new(),
        glyph_boxes: Vec::new(),
        followed_by_space: false,
        ends_with_pdf_hyphen: false,
    }
}

fn empty_page(
    index: u32,
    texts: Vec<TextSpan>,
    lines: Vec<VectorLine>,
    images: Vec<ImageBox>,
) -> RawPage {
    RawPage {
        index: PageIndex::from_zero_based(index),
        media_box: BBox::new(0.0, 0.0, 595.0, 842.0),
        crop_box: None,
        rotation: RotationDeg::normalized(0.0),
        texts,
        lines,
        rects: Vec::new(),
        line_arts: Vec::new(),
        images,
        raster_candidates: Vec::new(),
        links: Vec::new(),
        stats: PageStats::default(),
    }
}

fn table_grid_lines(xs: &[f32], ys: &[f32]) -> Vec<VectorLine> {
    let mut lines = Vec::new();
    let x0 = *xs.first().unwrap();
    let x1 = *xs.last().unwrap();
    let y0 = *ys.first().unwrap();
    let y1 = *ys.last().unwrap();
    for &y in ys {
        lines.push(VectorLine {
            start: (Pt(x0), Pt(y)),
            end: (Pt(x1), Pt(y)),
            thickness: Pt(1.0),
            orientation: LineOrientation::Horizontal,
            color: Rgba::BLACK,
            is_dashed: false,
            is_stroked: true,
        });
    }
    for &x in xs {
        lines.push(VectorLine {
            start: (Pt(x), Pt(y0)),
            end: (Pt(x), Pt(y1)),
            thickness: Pt(1.0),
            orientation: LineOrientation::Vertical,
            color: Rgba::BLACK,
            is_dashed: false,
            is_stroked: true,
        });
    }
    lines
}

#[test]
fn diagonal_low_alpha_watermark_is_filtered_and_opt_out_works() {
    let body = make_span(
        "Normal body text",
        BBox::new(72.0, 700.0, 220.0, 714.0),
        12.0,
        0.0,
        Rgba::BLACK,
    );
    let wm = make_span(
        "GOODISPLAY",
        BBox::new(120.0, 260.0, 480.0, 620.0),
        72.0,
        45.0,
        Rgba {
            r: 0,
            g: 0,
            b: 0,
            a: 23,
        },
    );
    let doc = RawDocument {
        page_count: 1,
        pages: vec![empty_page(0, vec![body, wm], Vec::new(), Vec::new())],
        has_encoding_issues: false,
    };

    let filtered = layout::analyze_document(&doc, &LayoutConfig::default());
    let text_filtered: String = filtered.pages[0]
        .nodes
        .iter()
        .map(LayoutNode::text)
        .collect();
    assert!(text_filtered.contains("Normal body text"));
    assert!(!text_filtered.contains("GOODISPLAY"));

    let kept_cfg = LayoutConfig {
        filter_watermarks: false,
        ..LayoutConfig::default()
    };
    let kept = layout::analyze_document(&doc, &kept_cfg);
    let text_kept: String = kept.pages[0].nodes.iter().map(LayoutNode::text).collect();
    assert!(text_kept.contains("GOODISPLAY"));
}

#[test]
fn repeated_body_watermark_across_pages_is_filtered() {
    let faint = Rgba {
        r: 210,
        g: 210,
        b: 210,
        a: 255,
    };
    let paragraphs = [
        "Introduction to wireless electronic shelf labels.",
        "Hardware pin definitions and SPI timing overview.",
        "Communication protocol frames and error handling.",
    ];
    let pages: Vec<RawPage> = paragraphs
        .iter()
        .enumerate()
        .map(|(i, text)| {
            let body = make_span(
                text,
                BBox::new(72.0, 680.0, 420.0, 694.0),
                12.0,
                0.0,
                Rgba::BLACK,
            );
            let wm = make_span(
                "CONFIDENTIAL",
                BBox::new(200.0, 400.0, 390.0, 436.0),
                32.0,
                0.0,
                faint,
            );
            empty_page(i as u32, vec![body, wm], Vec::new(), Vec::new())
        })
        .collect();
    let doc = RawDocument {
        page_count: 3,
        pages,
        has_encoding_issues: false,
    };
    let analyzed = layout::analyze_document(&doc, &LayoutConfig::default());
    for (page, expected) in analyzed.pages.iter().zip(paragraphs) {
        let joined: String = page.nodes.iter().map(LayoutNode::text).collect();
        assert!(!joined.contains("CONFIDENTIAL"));
        assert!(joined.contains(expected));
    }
}

#[test]
fn fractional_page_number_footer_is_detected() {
    let paragraphs = [
        "First page body explains scope and terminology.",
        "Second page body describes electrical limits.",
        "Third page body details APDU command framing.",
    ];
    let pages: Vec<RawPage> = paragraphs
        .iter()
        .enumerate()
        .map(|(i, text)| {
            let body = make_span(
                text,
                BBox::new(72.0, 640.0, 420.0, 654.0),
                12.0,
                0.0,
                Rgba::BLACK,
            );
            let footer = make_span(
                &format!("www.example.com {}/53 Manual", i + 10),
                BBox::new(72.0, 36.0, 520.0, 48.0),
                10.0,
                0.0,
                Rgba::BLACK,
            );
            empty_page(i as u32, vec![body, footer], Vec::new(), Vec::new())
        })
        .collect();
    let doc = RawDocument {
        page_count: 3,
        pages,
        has_encoding_issues: false,
    };
    let analyzed = layout::analyze_document(&doc, &LayoutConfig::default());
    for (page, expected) in analyzed.pages.iter().zip(paragraphs) {
        let body_text: String = page.nodes.iter().map(LayoutNode::text).collect();
        assert!(!body_text.contains("/53"));
        assert!(body_text.contains(expected));
    }
}

#[test]
fn cross_page_table_merges_with_width_drift_and_joins_split_row() {
    let xs1 = [52.0, 100.0, 148.0, 280.0, 546.0];
    let ys1 = [40.0, 110.0, 180.0, 250.0];
    let p1_texts = vec![
        make_span(
            "Tag",
            BBox::new(58.0, 210.0, 88.0, 224.0),
            11.0,
            0.0,
            Rgba::BLACK,
        ),
        make_span(
            "Len",
            BBox::new(106.0, 210.0, 134.0, 224.0),
            11.0,
            0.0,
            Rgba::BLACK,
        ),
        make_span(
            "Value",
            BBox::new(156.0, 210.0, 200.0, 224.0),
            11.0,
            0.0,
            Rgba::BLACK,
        ),
        make_span(
            "Description",
            BBox::new(290.0, 210.0, 380.0, 224.0),
            11.0,
            0.0,
            Rgba::BLACK,
        ),
        make_span(
            "0xA0",
            BBox::new(58.0, 140.0, 90.0, 154.0),
            11.0,
            0.0,
            Rgba::BLACK,
        ),
        make_span(
            "0x06",
            BBox::new(106.0, 140.0, 138.0, 154.0),
            11.0,
            0.0,
            Rgba::BLACK,
        ),
        make_span(
            "Init",
            BBox::new(156.0, 140.0, 180.0, 154.0),
            11.0,
            0.0,
            Rgba::BLACK,
        ),
        make_span(
            "Configure display parameters",
            BBox::new(290.0, 140.0, 480.0, 154.0),
            11.0,
            0.0,
            Rgba::BLACK,
        ),
        make_span(
            "0xA4",
            BBox::new(58.0, 70.0, 90.0, 84.0),
            11.0,
            0.0,
            Rgba::BLACK,
        ),
        make_span(
            "0x01",
            BBox::new(106.0, 70.0, 138.0, 84.0),
            11.0,
            0.0,
            Rgba::BLACK,
        ),
        make_span(
            "BUSY Wait",
            BBox::new(156.0, 70.0, 220.0, 84.0),
            11.0,
            0.0,
            Rgba::BLACK,
        ),
        make_span(
            "Hardware operations Note:",
            BBox::new(290.0, 70.0, 480.0, 84.0),
            11.0,
            0.0,
            Rgba::BLACK,
        ),
    ];

    let xs2 = [50.0, 96.0, 144.0, 280.0, 546.0];
    let ys2 = [640.0, 710.0, 780.0];
    let p2_texts = vec![
        make_span(
            "multiple operations should be encapsulated separately.",
            BBox::new(290.0, 740.0, 530.0, 754.0),
            11.0,
            0.0,
            Rgba::BLACK,
        ),
        make_span(
            "0xA5",
            BBox::new(58.0, 670.0, 90.0, 684.0),
            11.0,
            0.0,
            Rgba::BLACK,
        ),
        make_span(
            "0x02",
            BBox::new(106.0, 670.0, 138.0, 684.0),
            11.0,
            0.0,
            Rgba::BLACK,
        ),
        make_span(
            "Delay",
            BBox::new(156.0, 670.0, 200.0, 684.0),
            11.0,
            0.0,
            Rgba::BLACK,
        ),
        make_span(
            "Delay time in milliseconds",
            BBox::new(290.0, 670.0, 480.0, 684.0),
            11.0,
            0.0,
            Rgba::BLACK,
        ),
    ];

    let doc = RawDocument {
        page_count: 2,
        pages: vec![
            empty_page(0, p1_texts, table_grid_lines(&xs1, &ys1), Vec::new()),
            empty_page(1, p2_texts, table_grid_lines(&xs2, &ys2), Vec::new()),
        ],
        has_encoding_issues: false,
    };
    let analyzed = layout::analyze_document(&doc, &LayoutConfig::default());
    let tables: Vec<_> = analyzed
        .pages
        .iter()
        .flat_map(|p| &p.nodes)
        .filter_map(|n| match n {
            LayoutNode::Table(t) => Some(t),
            _ => None,
        })
        .collect();
    assert_eq!(tables.len(), 1);
    assert_eq!(tables[0].row_count(), 4);
    let row_a4_desc = tables[0].cell_at(2, 3).unwrap().text();
    assert!(row_a4_desc.contains("Hardware operations Note:"));
    assert!(row_a4_desc.contains("multiple operations should be encapsulated separately."));
}

#[test]
fn composite_tiled_images_cluster_into_single_figure_and_keep_distant_logo() {
    let make_img = |slot: u32, bbox: BBox| ImageBox {
        bbox,
        pixel_width: 200,
        pixel_height: 200,
        area_ratio: bbox.area() / (595.0 * 842.0),
        has_transparency: false,
        paint_order: PaintOrder::new(slot + 1),
        object_slot: Some(ImageSlot::new(slot)),
        fingerprint: None,
        origin: opendataloader_rs::model::ImageOrigin::Embedded,
    };
    let images = vec![
        make_img(0, BBox::new(10.0, 400.0, 300.0, 800.0)),
        make_img(1, BBox::new(301.0, 400.0, 580.0, 800.0)),
        make_img(2, BBox::new(50.0, 40.0, 150.0, 100.0)),
    ];
    let title = make_span(
        "Product Manual",
        BBox::new(80.0, 200.0, 320.0, 230.0),
        24.0,
        0.0,
        Rgba::BLACK,
    );
    let doc = RawDocument {
        page_count: 1,
        pages: vec![empty_page(0, vec![title], Vec::new(), images)],
        has_encoding_issues: false,
    };
    let cfg = LayoutConfig {
        figure_detection: opendataloader_rs::model::FigureDetectionMode::DetectAndIsolate,
        ..LayoutConfig::default()
    };
    let analyzed = layout::analyze_document(&doc, &cfg);
    let figures = analyzed.pages[0]
        .nodes
        .iter()
        .filter(|n| matches!(n, LayoutNode::Figure(_)))
        .count();
    let remaining_images = analyzed.pages[0]
        .nodes
        .iter()
        .filter(|n| matches!(n, LayoutNode::Image(_)))
        .count();
    assert_eq!(figures, 1);
    assert_eq!(remaining_images, 1);
}

#[test]
fn framed_pseudocode_renders_as_indented_fenced_code_and_merges_across_pages() {
    let p1_frame = table_grid_lines(&[120.0, 480.0], &[60.0, 320.0]);
    let p1_texts = vec![
        make_span(
            "START",
            BBox::new(130.0, 290.0, 165.0, 300.0),
            9.0,
            0.0,
            Rgba::BLACK,
        ),
        make_span(
            "step 1. hard reset",
            BBox::new(130.0, 270.0, 210.0, 280.0),
            9.0,
            0.0,
            Rgba::BLACK,
        ),
        make_span(
            "RST_1",
            BBox::new(152.0, 250.0, 182.0, 260.0),
            9.0,
            0.0,
            Rgba::BLACK,
        ),
        make_span(
            "DELAY_MS(10)",
            BBox::new(152.0, 230.0, 220.0, 240.0),
            9.0,
            0.0,
            Rgba::BLACK,
        ),
        make_span(
            "SEND(0x74, 0x54)",
            BBox::new(152.0, 210.0, 235.0, 220.0),
            9.0,
            0.0,
            Rgba::BLACK,
        ),
    ];
    let p2_frame = table_grid_lines(&[120.0, 480.0], &[700.0, 780.0]);
    let p2_texts = vec![
        make_span(
            "SEND(0x4E, 0x01)",
            BBox::new(152.0, 755.0, 235.0, 763.0),
            7.2,
            0.0,
            Rgba::BLACK,
        ),
        make_span(
            "SEND(0x4F, 0xF9, 0x00)",
            BBox::new(152.0, 738.0, 255.0, 746.0),
            7.2,
            0.0,
            Rgba::BLACK,
        ),
        make_span(
            "END",
            BBox::new(130.0, 720.0, 152.0, 728.0),
            7.2,
            0.0,
            Rgba::BLACK,
        ),
    ];
    let doc = RawDocument {
        page_count: 2,
        pages: vec![
            empty_page(0, p1_texts, p1_frame, Vec::new()),
            empty_page(1, p2_texts, p2_frame, Vec::new()),
        ],
        has_encoding_issues: false,
    };
    let analyzed = layout::analyze_document(&doc, &LayoutConfig::default());
    let md = render_document(&analyzed, &MarkdownConfig::default()).combined_markdown();
    assert_eq!(md.matches("```").count(), 2);
    assert!(md.contains("START\nstep 1. hard reset\n    RST_1\n    DELAY_MS(10)"));
    assert!(md.contains("    SEND(0x4E, 0x01)\n    SEND(0x4F, 0xF9, 0x00)\nEND"));
}

#[test]
fn borderless_two_column_glossary_becomes_tables_without_merging_headings() {
    let texts = vec![
        make_span(
            "3.2 Notation",
            BBox::new(86.0, 510.0, 150.0, 522.0),
            11.2,
            0.0,
            Rgba::BLACK,
        ),
        make_span(
            "NVM",
            BBox::new(86.0, 474.0, 108.0, 485.0),
            10.4,
            0.0,
            Rgba::BLACK,
        ),
        make_span(
            "NonVolatile Memory",
            BBox::new(175.0, 473.0, 268.0, 484.0),
            10.4,
            0.0,
            Rgba::BLACK,
        ),
        make_span(
            "Byte",
            BBox::new(86.0, 456.0, 106.0, 468.0),
            10.4,
            0.0,
            Rgba::BLACK,
        ),
        make_span(
            "Byte, represents 1 byte",
            BBox::new(175.0, 456.0, 281.0, 468.0),
            10.4,
            0.0,
            Rgba::BLACK,
        ),
        make_span(
            "Word",
            BBox::new(86.0, 442.0, 110.0, 454.0),
            10.4,
            0.0,
            Rgba::BLACK,
        ),
        make_span(
            "Word, represents 4 bytes.",
            BBox::new(175.0, 442.0, 292.0, 454.0),
            10.4,
            0.0,
            Rgba::BLACK,
        ),
        make_span(
            "RND",
            BBox::new(86.0, 427.0, 108.0, 439.0),
            10.4,
            0.0,
            Rgba::BLACK,
        ),
        make_span(
            "Random",
            BBox::new(175.0, 426.0, 214.0, 437.0),
            10.4,
            0.0,
            Rgba::BLACK,
        ),
        make_span(
            "3.3 Abbreviations",
            BBox::new(86.0, 328.0, 173.0, 341.0),
            11.2,
            0.0,
            Rgba::BLACK,
        ),
        make_span(
            "APDU",
            BBox::new(85.0, 292.0, 113.0, 304.0),
            10.4,
            0.0,
            Rgba::BLACK,
        ),
        make_span(
            "Application Protocol Data Unit",
            BBox::new(163.0, 290.0, 301.0, 302.0),
            10.4,
            0.0,
            Rgba::BLACK,
        ),
        make_span(
            "API",
            BBox::new(85.0, 276.0, 101.0, 288.0),
            10.4,
            0.0,
            Rgba::BLACK,
        ),
        make_span(
            "Application Program Interface",
            BBox::new(163.0, 275.0, 299.0, 286.0),
            10.4,
            0.0,
            Rgba::BLACK,
        ),
        make_span(
            "PIN",
            BBox::new(86.0, 261.0, 103.0, 273.0),
            10.4,
            0.0,
            Rgba::BLACK,
        ),
        make_span(
            "Personal Identification Number",
            BBox::new(163.0, 259.0, 305.0, 271.0),
            10.4,
            0.0,
            Rgba::BLACK,
        ),
    ];
    let doc = RawDocument {
        page_count: 1,
        pages: vec![empty_page(0, texts, Vec::new(), Vec::new())],
        has_encoding_issues: false,
    };
    let analyzed = layout::analyze_document(&doc, &LayoutConfig::default());
    let tables = analyzed.pages[0]
        .nodes
        .iter()
        .filter(|n| matches!(n, LayoutNode::Table(_)))
        .count();
    let lists = analyzed.pages[0]
        .nodes
        .iter()
        .filter(|n| matches!(n, LayoutNode::List(_)))
        .count();
    assert_eq!(tables, 2);
    assert_eq!(lists, 0);
    let md = render_document(&analyzed, &MarkdownConfig::default()).combined_markdown();
    assert!(md.contains("|NVM|NonVolatile Memory|"));
    assert!(md.contains("|APDU|Application Protocol Data Unit|"));
}

#[test]
fn narrow_wrapped_sidebar_beside_body_column_is_not_a_glossary_table() {
    let rows = [
        ("In this", "article or book) are correct. For"),
        ("context, we are", "example, they may contact a person"),
        ("talking about", "who is quoted in a proposed news"),
        ("fact-checking", "article and ask the person whether"),
        ("that is done", "this quotation is correct, or how to"),
        ("before a source", "spell the person's name. Fact-"),
        ("is published.", "checkers are primarily useful in"),
    ];
    let mut texts = Vec::new();
    for (idx, (left, right)) in rows.iter().enumerate() {
        let y = 650.0 - idx as f32 * 16.0;
        texts.push(make_span(
            left,
            BBox::new(60.0, y, 145.0, y + 10.0),
            10.0,
            0.0,
            Rgba::BLACK,
        ));
        texts.push(make_span(
            right,
            BBox::new(190.0, y, 470.0, y + 10.0),
            10.0,
            0.0,
            Rgba::BLACK,
        ));
    }
    let doc = RawDocument {
        page_count: 1,
        pages: vec![empty_page(0, texts, Vec::new(), Vec::new())],
        has_encoding_issues: false,
    };
    let analyzed = layout::analyze_document(&doc, &LayoutConfig::default());
    let tables = analyzed.pages[0]
        .nodes
        .iter()
        .filter(|n| matches!(n, LayoutNode::Table(_)))
        .count();
    assert_eq!(tables, 0);
}

#[test]
fn cropped_figure_absorbs_internal_overlay_labels_and_keeps_outer_prose() {
    let crop = ImageBox {
        bbox: BBox::new(120.0, 140.0, 480.0, 515.0),
        pixel_width: 720,
        pixel_height: 750,
        area_ratio: (360.0 * 375.0) / (595.0 * 842.0),
        has_transparency: false,
        paint_order: PaintOrder::new(1),
        object_slot: Some(ImageSlot::new(0)),
        fingerprint: None,
        origin: opendataloader_rs::model::ImageOrigin::RasterSubCrop,
    };
    let texts = vec![
        make_span(
            "The compression diagram is shown below.",
            BBox::new(86.0, 525.0, 340.0, 537.0),
            10.0,
            0.0,
            Rgba::BLACK,
        ),
        make_span(
            "Start",
            BBox::new(330.0, 500.0, 355.0, 510.0),
            10.0,
            0.0,
            Rgba::BLACK,
        ),
        make_span(
            "End",
            BBox::new(334.0, 148.0, 352.0, 158.0),
            10.0,
            0.0,
            Rgba::BLACK,
        ),
        make_span(
            "The host sends packets in chunks of 250 bytes.",
            BBox::new(86.0, 110.0, 390.0, 122.0),
            10.0,
            0.0,
            Rgba::BLACK,
        ),
    ];
    let doc = RawDocument {
        page_count: 1,
        pages: vec![empty_page(0, texts, Vec::new(), vec![crop])],
        has_encoding_issues: false,
    };
    let analyzed = layout::analyze_document(&doc, &LayoutConfig::default());
    let joined: String = analyzed.pages[0]
        .nodes
        .iter()
        .map(LayoutNode::text)
        .collect();
    assert!(joined.contains("The compression diagram is shown below."));
    assert!(joined.contains("The host sends packets in chunks of 250 bytes."));
    assert!(!joined.contains("Start"));
    assert!(!joined.contains("End"));
}

#[test]
fn large_display_chapter_headings_in_top_margin_are_never_stripped_as_headers() {
    let mut pages = Vec::new();
    for idx in 0..4u32 {
        let mut texts = vec![
            make_span(
                &format!("Strategic priority {}", idx + 1),
                BBox::new(42.0, 728.0, 390.0, 784.0),
                46.0,
                0.0,
                Rgba::BLACK,
            ),
            make_span(
                "Annual Report 2025",
                BBox::new(42.0, 810.0, 180.0, 820.0),
                9.0,
                0.0,
                Rgba::BLACK,
            ),
        ];
        for row in 0..6 {
            let y = 620.0 - row as f32 * 16.0;
            texts.push(make_span(
                &format!(
                    "Body paragraph line {row} on chapter page {} with normal prose.",
                    idx + 1
                ),
                BBox::new(42.0, y, 520.0, y + 11.0),
                10.5,
                0.0,
                Rgba::BLACK,
            ));
        }
        pages.push(empty_page(idx, texts, Vec::new(), Vec::new()));
    }
    let doc = RawDocument {
        page_count: 4,
        pages,
        has_encoding_issues: false,
    };
    let analyzed = layout::analyze_document(&doc, &LayoutConfig::default());
    for (idx, page) in analyzed.pages.iter().enumerate() {
        let body: String = page.nodes.iter().map(LayoutNode::text).collect();
        assert!(
            body.contains(&format!("Strategic priority {}", idx + 1)),
            "chapter heading dropped on page {}: {body:?}",
            idx + 1
        );
        assert!(
            !body.contains("Annual Report 2025"),
            "small running header should still be stripped on page {}",
            idx + 1
        );
    }
}

#[test]
fn consecutive_cover_title_banners_are_not_stripped_as_running_headers() {
    let mut pages = Vec::new();
    for idx in 0..3u32 {
        let mut texts = vec![
            make_span(
                "NIST Special Publication 800",
                BBox::new(72.0, 750.0, 360.0, 772.0),
                20.0,
                0.0,
                Rgba::BLACK,
            ),
            make_span(
                "High-Performance Computing Security Overlay document body sentence.",
                BBox::new(72.0, 520.0, 480.0, 532.0),
                11.0,
                0.0,
                Rgba::BLACK,
            ),
            make_span(
                "Additional body content line for median font calculation.",
                BBox::new(72.0, 500.0, 460.0, 512.0),
                11.0,
                0.0,
                Rgba::BLACK,
            ),
        ];
        if idx == 2 {
            texts.remove(0);
        }
        pages.push(empty_page(idx, texts, Vec::new(), Vec::new()));
    }
    let doc = RawDocument {
        page_count: 3,
        pages,
        has_encoding_issues: false,
    };
    let analyzed = layout::analyze_document(&doc, &LayoutConfig::default());
    for idx in 0..2 {
        let body: String = analyzed.pages[idx]
            .nodes
            .iter()
            .map(LayoutNode::text)
            .collect();
        assert!(
            body.contains("NIST Special Publication 800"),
            "cover title banner dropped on page {}",
            idx + 1
        );
    }
}

#[test]
fn label_dominated_figure_does_not_swallow_page_prose_split_into_short_spans() {
    let mut texts = Vec::new();
    // Simulate a standards page with short spans (< 45 chars each) that assemble into full prose lines.
    let lines_data = [
        (
            720.0,
            18.0,
            vec!["Coated abrasives — ", "Plain sheets with holes"],
        ),
        (670.0, 13.0, vec!["1 ", "Scope"]),
        (
            640.0,
            10.5,
            vec![
                "This document specifies ",
                "the nominal dimensions, ",
                "tolerances and designation.",
            ],
        ),
        (
            622.0,
            10.5,
            vec![
                "Plain sheets with holes ",
                "are intended for use ",
                "on sanders with dust extraction.",
            ],
        ),
        (580.0, 13.0, vec!["2 ", "Normative references"]),
        (
            550.0,
            10.5,
            vec![
                "The following documents ",
                "are referred to in the text ",
                "in such a way that content applies.",
            ],
        ),
        (510.0, 13.0, vec!["3 ", "Terms and definitions"]),
        (
            480.0,
            10.5,
            vec![
                "No terms and definitions ",
                "are listed in this ",
                "document for this clause.",
            ],
        ),
        (440.0, 13.0, vec!["4 ", "Requirements"]),
        (
            410.0,
            10.5,
            vec![
                "See Figures 1 to 8 ",
                "and Table 1 for ",
                "all required dimensions.",
            ],
        ),
        // Extra short fragments to cross the 30-span threshold
        (
            370.0,
            10.5,
            vec![
                "Extra ",
                "short ",
                "prose ",
                "spans ",
                "describing ",
                "the ",
                "abrasive ",
                "sheet.",
            ],
        ),
        (
            350.0,
            10.5,
            vec![
                "More ",
                "short ",
                "prose ",
                "spans ",
                "covering ",
                "hole ",
                "spacing ",
                "rules.",
            ],
        ),
        (110.0, 10.0, vec!["Figure 1 — Type A sheet"]),
    ];
    for (y, fs, parts) in lines_data {
        let mut x = 42.0_f32;
        for part in parts {
            let w = (part.len() as f32) * fs * 0.5;
            texts.push(make_span(
                part,
                BBox::new(x, y, x + w, y + fs),
                fs,
                0.0,
                Rgba::BLACK,
            ));
            x += w + 1.0;
        }
    }
    // Add >= 16 vector lines for the small diagram at the bottom (y=140..290)
    let xs: Vec<f32> = (0..10).map(|i| 210.0 + i as f32 * 20.0).collect();
    let ys: Vec<f32> = (0..10).map(|i| 140.0 + i as f32 * 15.0).collect();
    let lines = table_grid_lines(&xs, &ys);
    let doc = RawDocument {
        page_count: 1,
        pages: vec![empty_page(0, texts, lines, Vec::new())],
        has_encoding_issues: false,
    };
    let analyzed = layout::analyze_document(&doc, &LayoutConfig::default());
    let body: String = analyzed.pages[0]
        .nodes
        .iter()
        .map(LayoutNode::text)
        .collect();
    assert!(body.contains("Scope"), "Scope heading swallowed: {body:?}");
    assert!(
        body.contains("nominal dimensions"),
        "Scope prose swallowed: {body:?}"
    );
    assert!(
        body.contains("Normative references"),
        "Normative references swallowed: {body:?}"
    );
    assert!(
        body.contains("Requirements"),
        "Requirements swallowed: {body:?}"
    );
}

#[test]
fn stacked_raster_text_strips_merge_into_figure_and_filter_adjacent_margin_line_numbers() {
    let mut images = Vec::new();
    let mut texts = Vec::new();
    for idx in 0..8u32 {
        let y = 640.0 - idx as f32 * 18.5;
        images.push(ImageBox {
            bbox: BBox::new(83.0, y, 539.5, y + 9.0),
            pixel_width: 1900,
            pixel_height: 36,
            area_ratio: (456.5 * 9.0) / (595.0 * 842.0),
            has_transparency: false,
            paint_order: PaintOrder::new(idx + 1),
            object_slot: Some(ImageSlot::new(idx)),
            fingerprint: None,
            origin: opendataloader_rs::model::ImageOrigin::Embedded,
        });
        texts.push(make_span(
            &format!("{}", 59 + idx),
            BBox::new(42.0, y, 56.0, y + 10.0),
            10.0,
            0.0,
            Rgba::BLACK,
        ));
    }
    // Add one heading above the stacked strips
    texts.push(make_span(
        "Table of Contents",
        BBox::new(83.0, 680.0, 220.0, 694.0),
        12.0,
        0.0,
        Rgba::BLACK,
    ));
    let doc = RawDocument {
        page_count: 1,
        pages: vec![empty_page(0, texts, Vec::new(), images)],
        has_encoding_issues: false,
    };
    let analyzed = layout::analyze_document(&doc, &LayoutConfig::default());
    let figure_count = analyzed.pages[0]
        .nodes
        .iter()
        .filter(|n| matches!(n, LayoutNode::Figure(_)))
        .count();
    let body: String = analyzed.pages[0]
        .nodes
        .iter()
        .map(LayoutNode::text)
        .collect();
    assert_eq!(
        figure_count, 1,
        "stacked raster text strips should merge into one Figure"
    );
    assert!(body.contains("Table of Contents"));
    assert!(
        !body.contains("60") && !body.contains("61") && !body.contains("62"),
        "margin line numbers aligned with raster strips should be filtered: {body:?}"
    );
}
