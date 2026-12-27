use opendataloader_rs::{
    layout,
    markdown::{MarkdownConfig, render_document},
    model::{
        BBox, FontFlags, FontSize, ImageBox, LayoutConfig, LayoutNode, LineOrientation, PageIndex,
        PageStats, PaintOrder, Pt, RawDocument, RawPage, Rgba, RotationDeg, TextRenderMode,
        TextSpan, VectorLine,
    },
};

fn make_span(text: &str, bbox: BBox, font_size: f32, rotation: f32, fill_color: Rgba) -> TextSpan {
    TextSpan {
        text: text.to_owned(),
        bbox,
        loose_bbox: bbox,
        origin: (bbox.left, Pt(bbox.bottom.0 + 2.0)),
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

fn make_doc(pages: Vec<RawPage>) -> RawDocument {
    RawDocument {
        page_count: pages.len() as u32,
        pages,
        has_encoding_issues: false,
    }
}

#[test]
fn vertical_arxiv_margin_stamp_and_margin_line_numbers_are_filtered() {
    let mut texts = vec![
        make_span(
            "arXiv:1810.04805v2 [cs.CL] 24 May 2019",
            BBox::new(11.0, 250.0, 38.0, 610.0),
            20.0,
            90.0,
            Rgba::new(127, 128, 127, 255),
        ),
        make_span(
            "BERT: Pre-training of Deep Bidirectional Transformers",
            BBox::new(72.0, 740.0, 480.0, 756.0),
            15.0,
            0.0,
            Rgba::BLACK,
        ),
    ];
    for idx in 0..8 {
        let y = 680.0 - idx as f32 * 18.0;
        let line_num = 166 + idx;
        let prefix = (line_num / 10).to_string();
        let last = (line_num % 10).to_string();
        texts.push(make_span(
            &prefix,
            BBox::new(35.0, y, 47.0, y + 12.0),
            11.0,
            0.0,
            Rgba::BLACK,
        ));
        texts.push(make_span(
            &last,
            BBox::new(47.5, y, 56.0, y + 12.0),
            11.0,
            0.0,
            Rgba::BLACK,
        ));
        texts.push(make_span(
            "This body line sits beside the left review line numbers.",
            BBox::new(72.0, y, 460.0, y + 12.0),
            11.0,
            0.0,
            Rgba::BLACK,
        ));
    }
    let doc = make_doc(vec![empty_page(0, texts, Vec::new(), Vec::new())]);
    let layout_doc = layout::analyze_document(&doc, &LayoutConfig::default());
    let md = render_document(&layout_doc, &MarkdownConfig::default()).combined_markdown();
    assert!(!md.contains("arXiv:"), "vertical stamp leaked: {md}");
    assert!(!md.contains("- 166"), "margin line numbers leaked: {md}");
    assert!(md.contains("BERT: Pre-training"));
}

#[test]
fn mirrored_and_dated_repeated_headers_and_body_watermarks_are_filtered_before_tables() {
    let mut pages = Vec::new();
    for p in 0..4u32 {
        let header_box = if p % 2 == 0 {
            BBox::new(37.0, 792.0, 135.0, 808.0)
        } else {
            BBox::new(460.0, 792.0, 558.0, 808.0)
        };
        let footer_text = format!("{} Submit Document Feedback Product Folder Links", p + 1);
        let texts = vec![
            make_span("ISO 9001:2015(E)", header_box, 12.0, 0.0, Rgba::BLACK),
            make_span(
                "iTeh STANDARD PREVIEW",
                BBox::new(175.0, 420.0, 419.0, 442.0),
                21.6,
                0.0,
                Rgba::new(224, 26, 89, 255),
            ),
            make_span(
                &format!(
                    "Body content paragraph on page {} with sufficient words.",
                    p + 1
                ),
                BBox::new(72.0, 422.0, 480.0, 434.0),
                11.0,
                0.0,
                Rgba::BLACK,
            ),
            make_span(
                &footer_text,
                BBox::new(72.0, 36.0, 420.0, 46.0),
                8.0,
                0.0,
                Rgba::BLACK,
            ),
        ];
        pages.push(empty_page(p, texts, Vec::new(), Vec::new()));
    }
    let layout_doc = layout::analyze_document(&make_doc(pages), &LayoutConfig::default());
    let md = render_document(&layout_doc, &MarkdownConfig::default()).combined_markdown();
    assert!(
        !md.contains("ISO 9001:2015(E)"),
        "mirrored header leaked: {md}"
    );
    assert!(
        !md.contains("iTeh STANDARD PREVIEW"),
        "body watermark leaked: {md}"
    );
    assert!(
        !md.contains("Submit Document Feedback"),
        "numbered footer leaked: {md}"
    );
    assert!(md.contains("Body content paragraph on page 1"));
}

#[test]
fn drop_cap_merges_and_percentage_line_does_not_become_list_item() {
    let texts = vec![
        make_span(
            "N",
            BBox::new(48.0, 620.0, 102.0, 700.0),
            72.0,
            0.0,
            Rgba::BLACK,
        ),
        make_span(
            "amibia participated in the regional children conference.",
            BBox::new(105.0, 680.0, 520.0, 692.0),
            10.0,
            0.0,
            Rgba::BLACK,
        ),
        make_span(
            "Both models outperform all baselines by a wide margin, obtaining",
            BBox::new(72.0, 560.0, 480.0, 572.0),
            10.0,
            0.0,
            Rgba::BLACK,
        ),
        make_span(
            "4.5% and 7.0% respective average accuracy improvement.",
            BBox::new(72.0, 545.0, 460.0, 557.0),
            10.0,
            0.0,
            Rgba::BLACK,
        ),
        make_span(
            "5.5% gain on the second benchmark split.",
            BBox::new(72.0, 510.0, 460.0, 522.0),
            10.0,
            0.0,
            Rgba::BLACK,
        ),
    ];
    let layout_doc = layout::analyze_document(
        &make_doc(vec![empty_page(0, texts, Vec::new(), Vec::new())]),
        &LayoutConfig::default(),
    );
    let md = render_document(&layout_doc, &MarkdownConfig::default()).combined_markdown();
    assert!(
        md.contains("Namibia participated"),
        "drop cap not merged: {md}"
    );
    assert!(!md.contains("# N\n"), "drop cap became heading: {md}");
    assert!(
        !md.contains("- 4.5%"),
        "decimal percentage became list: {md}"
    );
}

#[test]
fn toc_dot_leaders_are_not_detected_as_table() {
    let entries = [
        (
            "1",
            "Scope ........................................................",
            "1",
        ),
        (
            "2",
            "Normative references .........................................",
            "1",
        ),
        (
            "3",
            "Terms and definitions ........................................",
            "1",
        ),
        (
            "4",
            "Context of the organization ..................................",
            "2",
        ),
    ];
    let mut texts = Vec::new();
    for (idx, (num, title, page)) in entries.iter().enumerate() {
        let y = 700.0 - idx as f32 * 18.0;
        texts.push(make_span(
            num,
            BBox::new(72.0, y, 86.0, y + 11.0),
            11.0,
            0.0,
            Rgba::BLACK,
        ));
        texts.push(make_span(
            title,
            BBox::new(105.0, y, 520.0, y + 11.0),
            11.0,
            0.0,
            Rgba::BLACK,
        ));
        texts.push(make_span(
            page,
            BBox::new(540.0, y, 556.0, y + 11.0),
            11.0,
            0.0,
            Rgba::BLACK,
        ));
    }
    let layout_doc = layout::analyze_document(
        &make_doc(vec![empty_page(0, texts, Vec::new(), Vec::new())]),
        &LayoutConfig::default(),
    );
    assert!(
        !layout_doc.pages[0]
            .nodes
            .iter()
            .any(|n| matches!(n, LayoutNode::Table(_))),
        "TOC dot-leader block should not become a table"
    );
}

#[test]
fn cjk_bold_flicker_is_smoothed_and_compound_hyphens_are_preserved() {
    let mut texts = Vec::new();
    let chars: Vec<char> =
        "作为一位经验丰富的评审您被邀请对助手在处理涉及大语言模型安全性的问题时的表现进行评估"
            .chars()
            .collect();
    for (idx, ch) in chars.iter().enumerate() {
        let x = 72.0 + idx as f32 * 10.2;
        let mut s = make_span(
            &ch.to_string(),
            BBox::new(x, 700.0, x + 10.0, 710.0),
            10.0,
            0.0,
            Rgba::BLACK,
        );
        s.is_bold = idx % 3 == 0;
        s.font_weight = Some(if s.is_bold { 700 } else { 400 });
        texts.push(s);
    }
    let mut h1 = make_span(
        "The left-to-",
        BBox::new(72.0, 620.0, 200.0, 631.0),
        10.0,
        0.0,
        Rgba::BLACK,
    );
    h1.ends_with_pdf_hyphen = true;
    let h2 = make_span(
        "right and task-",
        BBox::new(72.0, 606.0, 200.0, 617.0),
        10.0,
        0.0,
        Rgba::BLACK,
    );
    let mut h2 = h2;
    h2.ends_with_pdf_hyphen = true;
    let h3 = make_span(
        "specific fine-",
        BBox::new(72.0, 592.0, 200.0, 603.0),
        10.0,
        0.0,
        Rgba::BLACK,
    );
    let mut h3 = h3;
    h3.ends_with_pdf_hyphen = true;
    let h4 = make_span(
        "tuning model.",
        BBox::new(72.0, 578.0, 200.0, 589.0),
        10.0,
        0.0,
        Rgba::BLACK,
    );
    texts.extend([h1, h2, h3, h4]);

    let layout_doc = layout::analyze_document(
        &make_doc(vec![empty_page(0, texts, Vec::new(), Vec::new())]),
        &LayoutConfig::default(),
    );
    let md = render_document(&layout_doc, &MarkdownConfig::default()).combined_markdown();
    assert!(
        !md.contains("**"),
        "CJK flicker bold should be suppressed: {md}"
    );
    assert!(md.contains("left-to-right"), "compound hyphen lost: {md}");
    assert!(md.contains("task-specific"), "compound hyphen lost: {md}");
    assert!(md.contains("fine-tuning"), "compound hyphen lost: {md}");
}

#[test]
fn large_ascender_body_does_not_invert_below_heading() {
    let mut heading = make_span(
        "0.3.2 Plan-Do-Check-Act cycle",
        BBox::new(37.0, 504.0, 192.0, 519.0),
        11.0,
        0.0,
        Rgba::BLACK,
    );
    heading.origin = (Pt(37.0), Pt(508.0));
    heading.is_bold = true;
    heading.font_weight = Some(700);
    let mut body = make_span(
        "The PDCA cycle can be applied to all processes and to the quality management system.",
        BBox::new(37.0, 459.0, 526.0, 520.5),
        11.0,
        0.0,
        Rgba::BLACK,
    );
    body.origin = (Pt(37.0), Pt(492.0));

    let layout_doc = layout::analyze_document(
        &make_doc(vec![empty_page(
            0,
            vec![body, heading],
            Vec::new(),
            Vec::new(),
        )]),
        &LayoutConfig::default(),
    );
    let md = render_document(&layout_doc, &MarkdownConfig::default()).combined_markdown();
    let h_pos = md.find("0.3.2 Plan-Do-Check-Act cycle").unwrap();
    let b_pos = md.find("The PDCA cycle can be applied").unwrap();
    assert!(h_pos < b_pos, "heading should precede body paragraph: {md}");
}

fn make_rowspan_ratings_grid(xs: &[f32], ys: &[f32]) -> Vec<VectorLine> {
    let mut lines = Vec::new();
    for &y in [ys[0], ys[1], *ys.last().unwrap()].iter() {
        lines.push(VectorLine {
            start: (Pt(xs[0]), Pt(y)),
            end: (Pt(*xs.last().unwrap()), Pt(y)),
            thickness: Pt(0.8),
            orientation: LineOrientation::Horizontal,
            color: Rgba::BLACK,
            is_dashed: false,
            is_stroked: true,
        });
    }
    for &y in &ys[2..ys.len() - 1] {
        lines.push(VectorLine {
            start: (Pt(xs[1]), Pt(y)),
            end: (Pt(xs[4]), Pt(y)),
            thickness: Pt(0.8),
            orientation: LineOrientation::Horizontal,
            color: Rgba::BLACK,
            is_dashed: false,
            is_stroked: true,
        });
    }
    for (col_idx, &x) in xs.iter().enumerate() {
        let top = if col_idx == 1 { ys[1] } else { ys[0] };
        lines.push(VectorLine {
            start: (Pt(x), Pt(*ys.last().unwrap())),
            end: (Pt(x), Pt(top)),
            thickness: Pt(0.8),
            orientation: LineOrientation::Vertical,
            color: Rgba::BLACK,
            is_dashed: false,
            is_stroked: true,
        });
    }
    lines
}

#[test]
fn bordered_table_header_does_not_absorb_rowspan_numeric_data_rows() {
    let xs = [50.0, 140.0, 220.0, 290.0, 360.0, 420.0];
    let ys = [700.0, 680.0, 660.0, 640.0, 620.0, 600.0];
    let lines = make_rowspan_ratings_grid(&xs, &ys);
    let texts = vec![
        make_span(
            "MIN",
            BBox::new(230.0, 684.0, 260.0, 695.0),
            9.0,
            0.0,
            Rgba::BLACK,
        ),
        make_span(
            "MAX",
            BBox::new(300.0, 684.0, 330.0, 695.0),
            9.0,
            0.0,
            Rgba::BLACK,
        ),
        make_span(
            "UNIT",
            BBox::new(370.0, 684.0, 405.0, 695.0),
            9.0,
            0.0,
            Rgba::BLACK,
        ),
        make_span(
            "Input voltage",
            BBox::new(56.0, 640.0, 128.0, 652.0),
            9.0,
            0.0,
            Rgba::BLACK,
        ),
        make_span(
            "VIN",
            BBox::new(150.0, 664.0, 175.0, 675.0),
            9.0,
            0.0,
            Rgba::BLACK,
        ),
        make_span(
            "–0.3",
            BBox::new(230.0, 664.0, 255.0, 675.0),
            9.0,
            0.0,
            Rgba::BLACK,
        ),
        make_span(
            "30",
            BBox::new(300.0, 664.0, 315.0, 675.0),
            9.0,
            0.0,
            Rgba::BLACK,
        ),
        make_span(
            "V",
            BBox::new(375.0, 640.0, 385.0, 652.0),
            9.0,
            0.0,
            Rgba::BLACK,
        ),
        make_span(
            "EN",
            BBox::new(150.0, 644.0, 170.0, 655.0),
            9.0,
            0.0,
            Rgba::BLACK,
        ),
        make_span(
            "–0.3",
            BBox::new(230.0, 644.0, 255.0, 655.0),
            9.0,
            0.0,
            Rgba::BLACK,
        ),
        make_span(
            "6",
            BBox::new(300.0, 644.0, 310.0, 655.0),
            9.0,
            0.0,
            Rgba::BLACK,
        ),
        make_span(
            "BOOT",
            BBox::new(150.0, 624.0, 180.0, 635.0),
            9.0,
            0.0,
            Rgba::BLACK,
        ),
        make_span(
            "–0.3",
            BBox::new(230.0, 624.0, 255.0, 635.0),
            9.0,
            0.0,
            Rgba::BLACK,
        ),
        make_span(
            "38",
            BBox::new(300.0, 624.0, 315.0, 635.0),
            9.0,
            0.0,
            Rgba::BLACK,
        ),
        make_span(
            "PH",
            BBox::new(150.0, 604.0, 170.0, 615.0),
            9.0,
            0.0,
            Rgba::BLACK,
        ),
        make_span(
            "–0.6",
            BBox::new(230.0, 604.0, 255.0, 615.0),
            9.0,
            0.0,
            Rgba::BLACK,
        ),
        make_span(
            "30",
            BBox::new(300.0, 604.0, 315.0, 615.0),
            9.0,
            0.0,
            Rgba::BLACK,
        ),
    ];
    let layout_doc = layout::analyze_document(
        &make_doc(vec![empty_page(0, texts, lines, Vec::new())]),
        &LayoutConfig::default(),
    );
    let md = render_document(&layout_doc, &MarkdownConfig::default()).combined_markdown();
    let thead_end = md.find("</thead>").expect("expected html table with thead");
    let thead = &md[..thead_end];
    assert!(
        !thead.contains("VIN"),
        "data row leaked into thead: {thead}"
    );
    assert!(
        !thead.contains("rowspan"),
        "body rowspan leaked into thead: {thead}"
    );
}
