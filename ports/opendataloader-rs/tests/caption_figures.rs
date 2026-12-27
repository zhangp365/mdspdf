mod support;

use opendataloader_rs::{
    layout,
    model::{
        BBox, ImageBox, LayoutConfig, LayoutNode, NodeId, PaintOrder, Paragraph, RawPage, Rgba,
    },
};
use support::mock_page::{
    make_filled_rect, make_horizontal_line, make_image_node, make_raw_document, make_raw_page,
    make_raw_span, make_text_line, make_vertical_line,
};

fn add_image(page: &mut RawPage, bbox: BBox) {
    page.images.push(ImageBox {
        bbox,
        pixel_width: 40,
        pixel_height: 40,
        area_ratio: bbox.area() / page.media_box.area(),
        has_transparency: false,
        paint_order: PaintOrder::default(),
        object_slot: None,
        fingerprint: None,
        origin: opendataloader_rs::model::ImageOrigin::Embedded,
    });
}

fn figure_boxes(page: &RawPage, enabled: bool) -> Vec<BBox> {
    let doc = layout::analyze_document(
        &make_raw_document(vec![page.clone()]),
        &LayoutConfig {
            figure_detection: if enabled {
                opendataloader_rs::model::FigureDetectionMode::DetectAndIsolate
            } else {
                opendataloader_rs::model::FigureDetectionMode::Disabled
            },
            ..Default::default()
        },
    );
    let mut boxes = Vec::new();
    collect_figure_boxes(&doc.pages[0].nodes, &mut boxes);
    boxes
}

fn collect_figure_boxes(nodes: &[LayoutNode], boxes: &mut Vec<BBox>) {
    for node in nodes {
        match node {
            LayoutNode::Figure(art) => boxes.push(art.bbox),
            LayoutNode::List(list) => {
                for item in &list.items {
                    collect_figure_boxes(&item.contents, boxes);
                }
            }
            LayoutNode::Table(table) => {
                for cell in &table.cells {
                    collect_figure_boxes(&cell.contents, boxes);
                }
            }
            _ => {}
        }
    }
}

#[test]
fn a_populated_grid_above_a_figure_caption_remains_a_table() {
    let mut page = make_raw_page(
        0,
        612.0,
        792.0,
        vec![make_raw_span(
            "Figure 3: Projection estimates.",
            70.0,
            460.0,
            350.0,
            470.0,
            10.0,
            460.0,
        )],
    );
    for row in 0..4 {
        let y = 680.0 - row as f32 * 40.0;
        for (col, value) in ["Period", "Forecast", "Observed"].into_iter().enumerate() {
            let x = 70.0 + col as f32 * 150.0;
            page.texts
                .push(make_raw_span(value, x, y, x + 70.0, y + 10.0, 10.0, y));
        }
    }
    for y in [540.0, 580.0, 620.0, 660.0, 700.0] {
        page.lines.push(make_horizontal_line(60.0, 510.0, y, 1.0));
    }
    for x in [60.0, 210.0, 360.0, 510.0] {
        page.lines.push(make_vertical_line(x, 540.0, 700.0, 1.0));
    }
    // The table was painted with several PDF paths; that does not make it a plot.
    page.line_arts = vec![
        BBox::new(60.0, 540.0, 280.0, 700.0),
        BBox::new(280.0, 540.0, 510.0, 700.0),
    ];
    add_image(&mut page, BBox::new(60.0, 240.0, 510.0, 420.0));
    let doc = layout::analyze_page(
        &page,
        &LayoutConfig {
            figure_detection: opendataloader_rs::model::FigureDetectionMode::DetectAndIsolate,
            ..Default::default()
        },
    );
    let table = doc
        .nodes
        .iter()
        .find_map(|node| match node {
            LayoutNode::Table(table) => Some(table),
            _ => None,
        })
        .expect("the populated grid must remain structured");
    assert_eq!((table.row_count(), table.col_count()), (4, 3));
    let mut figures = Vec::new();
    collect_figure_boxes(&doc.nodes, &mut figures);
    assert!(
        figures
            .iter()
            .all(|bbox| bbox.overlap_area(table.bbox) == 0.0),
        "{figures:?}"
    );
}

#[test]
fn titles_above_staggered_figures_keep_columns_and_body_separate() {
    let mut page = make_raw_page(
        0,
        612.0,
        792.0,
        vec![
            make_raw_span(
                "Figure 1: First result.",
                60.0,
                700.0,
                255.0,
                710.0,
                10.0,
                700.0,
            ),
            make_raw_span(
                "Figure 2: Second result.",
                340.0,
                610.0,
                535.0,
                620.0,
                10.0,
                610.0,
            ),
            make_raw_span(
                "A neighbouring quotation stays available as ordinary body text.",
                340.0,
                705.0,
                540.0,
                715.0,
                10.0,
                705.0,
            ),
            make_raw_span(
                "Body text after the first result is preserved in its original column.",
                60.0,
                465.0,
                260.0,
                475.0,
                10.0,
                465.0,
            ),
        ],
    );
    for bbox in [
        BBox::new(60.0, 580.0, 260.0, 680.0),
        BBox::new(60.0, 490.0, 260.0, 570.0),
        BBox::new(340.0, 490.0, 540.0, 590.0),
        BBox::new(340.0, 400.0, 540.0, 480.0),
    ] {
        add_image(&mut page, bbox);
    }
    let output = layout::analyze_page(
        &page,
        &LayoutConfig {
            figure_detection: opendataloader_rs::model::FigureDetectionMode::DetectAndIsolate,
            ..Default::default()
        },
    );
    let mut figures = Vec::new();
    collect_figure_boxes(&output.nodes, &mut figures);
    figures.sort_by(|a, b| a.left.0.total_cmp(&b.left.0));
    assert_eq!(
        figures,
        vec![
            BBox::new(60.0, 490.0, 260.0, 680.0),
            BBox::new(340.0, 400.0, 540.0, 590.0)
        ]
    );
    let text = layout::collect_page_text(&output.nodes);
    assert!(text.contains("A neighbouring quotation"), "{text}");
    assert!(text.contains("Body text after the first result"), "{text}");
    assert!(
        text.contains("Figure 1") && text.contains("Figure 2"),
        "{text}"
    );
}

#[test]
fn one_caption_unites_raster_tiles_and_a_disconnected_vector_panel() {
    let mut page = make_raw_page(
        0,
        612.0,
        792.0,
        vec![
            make_raw_span(
                "Figure 7: Filters and attention distances.",
                80.0,
                470.0,
                530.0,
                480.0,
                10.0,
                470.0,
            ),
            make_raw_span("Input patch column", 240.0, 490.0, 320.0, 498.0, 8.0, 490.0),
            make_raw_span(
                "Body text below the figure must remain available for extraction.",
                80.0,
                440.0,
                530.0,
                450.0,
                10.0,
                440.0,
            ),
        ],
    );
    for (left, bottom) in [(90.0, 505.0), (145.0, 505.0), (90.0, 550.0), (145.0, 550.0)] {
        add_image(
            &mut page,
            BBox::new(left, bottom, left + 40.0, bottom + 40.0),
        );
    }
    // Scatter points can be smaller than the minimum plot seed, and their
    // panel need not touch the raster grid on the left.
    page.line_arts = vec![
        BBox::new(475.0, 520.0, 476.0, 521.0),
        BBox::new(520.0, 580.0, 521.0, 581.0),
    ];
    let boxes = figure_boxes(&page, true);
    assert_eq!(boxes.len(), 1, "{boxes:?}");
    assert!(
        boxes[0].contains_box(BBox::new(90.0, 505.0, 521.0, 590.0)),
        "{boxes:?}"
    );
    assert!(
        boxes[0].bottom.0 >= 490.0,
        "caption must stay outside: {boxes:?}"
    );
    assert!(figure_boxes(&page, false).is_empty());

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
            .any(|node| matches!(node, LayoutNode::Image(_)))
    );
    let text = layout::collect_page_text(&doc.pages[0].nodes);
    assert!(
        text.contains("Figure 7") && text.contains("Body text below"),
        "{text}"
    );
    assert!(
        !text.contains("Input patch column"),
        "labels are rendered once: {text}"
    );
}

#[test]
fn a_side_diagram_survives_a_narrow_gutter_and_false_borderless_cells() {
    let mut page = make_raw_page(
        0,
        612.0,
        792.0,
        vec![
            make_raw_span(
                "This paragraph describes the method and stays beside the diagram.",
                80.0,
                145.0,
                379.0,
                155.0,
                10.0,
                145.0,
            ),
            make_raw_span("Figure", 389.0, 145.0, 415.0, 155.0, 10.0, 145.0),
            make_raw_span(
                "1: Our reparametrization.",
                418.0,
                145.0,
                504.0,
                155.0,
                10.0,
                145.0,
            ),
            make_raw_span("Pretrained", 397.0, 225.0, 435.0, 234.0, 9.0, 225.0),
            make_raw_span("Weights", 400.0, 211.0, 433.0, 220.0, 9.0, 211.0),
            make_raw_span("B = 0", 460.0, 225.0, 491.0, 234.0, 9.0, 225.0),
            make_raw_span("A = N", 460.0, 190.0, 491.0, 199.0, 9.0, 190.0),
        ],
    );
    for bbox in [
        BBox::new(390.0, 185.0, 440.0, 242.0),
        BBox::new(450.0, 222.0, 504.0, 242.0),
        BBox::new(450.0, 185.0, 504.0, 205.0),
    ] {
        let mut rect = make_filled_rect(
            bbox.left.0,
            bbox.bottom.0,
            bbox.right.0,
            bbox.top.0,
            Rgba::new(220, 120, 40, 255),
        );
        rect.is_exact_rect = false;
        page.rects.push(rect);
    }
    page.line_arts = vec![
        BBox::new(420.0, 170.0, 470.0, 175.0),
        BBox::new(420.0, 260.0, 470.0, 265.0),
    ];
    let boxes = figure_boxes(&page, true);
    assert_eq!(boxes.len(), 1, "{boxes:?}");
    assert!(
        boxes[0].contains_box(BBox::new(390.0, 170.0, 504.0, 265.0)),
        "{boxes:?}"
    );
    assert!(
        boxes[0].left.0 > 379.0 && boxes[0].bottom.0 > 155.0,
        "{boxes:?}"
    );
}

#[test]
fn adjacent_captioned_figures_do_not_merge_vertically() {
    let mut page = make_raw_page(
        0,
        612.0,
        792.0,
        vec![
            make_raw_span(
                "Figure 1: First diagram.",
                100.0,
                500.0,
                450.0,
                510.0,
                10.0,
                500.0,
            ),
            make_raw_span(
                "Figure 2: Second diagram.",
                100.0,
                400.0,
                450.0,
                410.0,
                10.0,
                400.0,
            ),
        ],
    );
    for bottom in [420.0, 520.0] {
        add_image(&mut page, BBox::new(110.0, bottom, 230.0, bottom + 65.0));
        add_image(&mut page, BBox::new(270.0, bottom, 440.0, bottom + 65.0));
    }
    let boxes = figure_boxes(&page, true);
    assert_eq!(boxes.len(), 2, "{boxes:?}");
    assert!(boxes.iter().all(|bbox| bbox.height().0 < 80.0), "{boxes:?}");
}

#[test]
fn an_inline_figure_reference_does_not_combine_unrelated_images() {
    let mut page = make_raw_page(
        0,
        612.0,
        792.0,
        vec![make_raw_span(
            "Figure 2 shows how these experiments compare to previous work.",
            80.0,
            470.0,
            530.0,
            480.0,
            10.0,
            470.0,
        )],
    );
    add_image(&mut page, BBox::new(100.0, 500.0, 200.0, 600.0));
    add_image(&mut page, BBox::new(350.0, 500.0, 450.0, 600.0));
    assert!(figure_boxes(&page, true).is_empty());
}

#[test]
fn a_short_centered_caption_keeps_the_full_width_of_the_image_grid() {
    let mut page = make_raw_page(
        0,
        612.0,
        792.0,
        vec![make_raw_span(
            "Figure 8. Generated samples.",
            210.0,
            470.0,
            405.0,
            480.0,
            10.0,
            470.0,
        )],
    );
    for left in [55.0, 185.0, 315.0, 445.0] {
        add_image(&mut page, BBox::new(left, 490.0, left + 115.0, 610.0));
    }
    let boxes = figure_boxes(&page, true);
    assert_eq!(boxes.len(), 1, "{boxes:?}");
    assert!(
        boxes[0].contains_box(BBox::new(55.0, 490.0, 560.0, 610.0)),
        "{boxes:?}"
    );
}

#[test]
fn side_by_side_captions_keep_their_own_image_panels() {
    let mut page = make_raw_page(
        0,
        612.0,
        792.0,
        vec![
            make_raw_span("Figure 1: Left.", 90.0, 470.0, 220.0, 480.0, 10.0, 470.0),
            make_raw_span("Figure 2: Right.", 390.0, 470.0, 520.0, 480.0, 10.0, 470.0),
        ],
    );
    for left in [60.0, 170.0, 350.0, 460.0] {
        add_image(&mut page, BBox::new(left, 490.0, left + 90.0, 590.0));
    }
    let boxes = figure_boxes(&page, true);
    assert_eq!(boxes.len(), 2, "{boxes:?}");
    assert!(
        boxes.iter().all(|bbox| bbox.width().0 <= 210.0),
        "{boxes:?}"
    );
}

#[test]
fn an_image_grid_can_start_less_than_one_point_above_its_caption() {
    let mut page = make_raw_page(
        0,
        612.0,
        792.0,
        vec![make_raw_span(
            "Figure 8. Closely spaced samples.",
            130.0,
            500.0,
            465.0,
            508.7,
            9.0,
            500.0,
        )],
    );
    add_image(&mut page, BBox::new(50.0, 509.1, 290.0, 720.0));
    add_image(&mut page, BBox::new(300.0, 509.1, 542.0, 720.0));
    let boxes = figure_boxes(&page, true);
    assert_eq!(boxes.len(), 1, "{boxes:?}");
    assert!(
        boxes[0].contains_box(BBox::new(50.0, 509.1, 542.0, 720.0)),
        "{boxes:?}"
    );
}

#[test]
fn adjacent_caption_prefixes_stay_separate_across_a_narrow_gutter() {
    let mut page = make_raw_page(
        0,
        612.0,
        792.0,
        vec![
            make_raw_span("Figure", 60.0, 470.0, 90.0, 480.0, 10.0, 470.0),
            make_raw_span(
                "3: Transfer results for the left chart.",
                93.0,
                470.0,
                300.0,
                480.0,
                10.0,
                470.0,
            ),
            make_raw_span("Figure", 310.0, 470.0, 340.0, 480.0, 10.0, 470.0),
            make_raw_span(
                "4: Results for the right chart.",
                343.0,
                470.0,
                550.0,
                480.0,
                10.0,
                470.0,
            ),
        ],
    );
    for left in [60.0, 170.0, 320.0, 430.0] {
        add_image(&mut page, BBox::new(left, 500.0, left + 90.0, 620.0));
    }
    let boxes = figure_boxes(&page, true);
    assert_eq!(boxes.len(), 2, "{boxes:?}");
    assert!(
        boxes.iter().any(|b| b.left.0 == 60.0 && b.right.0 == 260.0),
        "{boxes:?}"
    );
    assert!(
        boxes
            .iter()
            .any(|b| b.left.0 == 320.0 && b.right.0 == 520.0),
        "{boxes:?}"
    );
}

#[test]
fn rotated_labels_do_not_split_stacked_attention_panels() {
    let mut page = make_raw_page(
        0,
        612.0,
        792.0,
        vec![make_raw_span(
            "Figure 5: Attention patterns from two heads.",
            70.0,
            200.0,
            540.0,
            210.0,
            10.0,
            200.0,
        )],
    );
    for bottom in [240.0, 440.0] {
        page.line_arts
            .push(BBox::new(90.0, bottom, 520.0, bottom + 100.0));
        for (i, word) in "The law will never be perfect but its application should be just"
            .split_whitespace()
            .enumerate()
        {
            let left = 90.0 + i as f32 * 30.0;
            let mut label = make_raw_span(
                word,
                left,
                bottom + 100.0,
                left + 9.0,
                bottom + 150.0,
                10.0,
                bottom + 100.0,
            );
            label.rotation = opendataloader_rs::model::RotationDeg::normalized(90.0);
            page.texts.push(label);
        }
    }
    let boxes = figure_boxes(&page, true);
    assert_eq!(boxes.len(), 1, "{boxes:?}");
    assert!(
        boxes[0].contains_box(BBox::new(90.0, 240.0, 520.0, 590.0)),
        "{boxes:?}"
    );
}

#[test]
fn small_scatter_markers_are_graphics_without_any_raster_images() {
    let mut page = make_raw_page(
        0,
        612.0,
        792.0,
        vec![make_raw_span(
            "Figure 11: Mean attention distances.",
            70.0,
            300.0,
            540.0,
            310.0,
            10.0,
            300.0,
        )],
    );
    for bottom in [330.0, 380.0, 430.0, 480.0] {
        for left in [100.0, 300.0, 500.0] {
            page.line_arts
                .push(BBox::new(left, bottom, left + 1.5, bottom + 1.5));
        }
    }
    let boxes = figure_boxes(&page, true);
    assert_eq!(boxes.len(), 1, "{boxes:?}");
    assert!(
        boxes[0].contains_box(BBox::new(100.0, 330.0, 501.5, 481.5)),
        "{boxes:?}"
    );
}

#[test]
fn long_small_prompts_belong_to_the_image_grid_and_are_not_duplicated() {
    let prompt =
        "A man sitting in front of the camera, with a beautiful purple sunset at the beach";
    let body = "The body paragraph below the caption must remain editable and outside the image.";
    let mut page = make_raw_page(
        0,
        612.0,
        792.0,
        vec![
            make_raw_span(
                "Figure 15: More visual examples.",
                60.0,
                300.0,
                550.0,
                310.0,
                10.0,
                300.0,
            ),
            make_raw_span(prompt, 100.0, 320.0, 510.0, 330.0, 8.0, 320.0),
            make_raw_span(body, 60.0, 260.0, 550.0, 270.0, 10.0, 260.0),
        ],
    );
    for left in [60.0, 310.0] {
        add_image(&mut page, BBox::new(left, 335.0, left + 240.0, 500.0));
    }
    let doc = layout::analyze_document(
        &make_raw_document(vec![page]),
        &LayoutConfig {
            figure_detection: opendataloader_rs::model::FigureDetectionMode::DetectAndIsolate,
            ..Default::default()
        },
    );
    let mut boxes = Vec::new();
    collect_figure_boxes(&doc.pages[0].nodes, &mut boxes);
    assert_eq!(boxes.len(), 1, "{boxes:?}");
    assert!(
        boxes[0].contains_box(BBox::new(60.0, 320.0, 550.0, 500.0)),
        "{boxes:?}"
    );
    let text = layout::collect_page_text(&doc.pages[0].nodes);
    assert!(!text.contains(prompt), "{text}");
    assert!(text.contains(body) && text.contains("Figure 15"), "{text}");
}

#[test]
fn a_captioned_heatmap_is_resolved_before_the_dense_cad_guard() {
    let body = "This paragraph explains the heatmap and must remain available as ordinary text.";
    let mut page = make_raw_page(
        0,
        612.0,
        792.0,
        vec![
            make_raw_span(
                "Figure 6: Normalized subspace similarity.",
                70.0,
                420.0,
                540.0,
                430.0,
                10.0,
                420.0,
            ),
            make_raw_span(body, 70.0, 380.0, 540.0, 390.0, 10.0, 380.0),
        ],
    );
    page.line_arts = vec![
        BBox::new(100.0, 450.0, 280.0, 700.0),
        BBox::new(320.0, 450.0, 500.0, 700.0),
    ];
    for index in 0..6000 {
        let y = 450.0 + (index % 200) as f32;
        page.lines.push(make_horizontal_line(100.0, 500.0, y, 0.2));
    }
    let doc = layout::analyze_document(
        &make_raw_document(vec![page]),
        &LayoutConfig {
            figure_detection: opendataloader_rs::model::FigureDetectionMode::DetectAndIsolate,
            ..Default::default()
        },
    );
    let mut boxes = Vec::new();
    collect_figure_boxes(&doc.pages[0].nodes, &mut boxes);
    assert_eq!(boxes.len(), 1, "{boxes:?}");
    assert!(
        boxes[0].contains_box(BBox::new(100.0, 450.0, 500.0, 700.0)),
        "{boxes:?}"
    );
    assert!(boxes[0].height().0 < 251.0, "{boxes:?}");
    assert!(layout::collect_page_text(&doc.pages[0].nodes).contains(body));
}

#[test]
fn the_previous_captions_last_line_stays_outside_the_next_figure() {
    let mut page = make_raw_page(
        0,
        612.0,
        792.0,
        vec![
            make_raw_span(
                "Figure 5: Comparison of methods.",
                100.0,
                560.0,
                500.0,
                570.0,
                10.0,
                560.0,
            ),
            make_raw_span(
                "SDXL. (Zoom-in for the best view)",
                100.0,
                550.0,
                500.0,
                558.0,
                10.0,
                550.0,
            ),
            make_raw_span(
                "Figure 6: Stylized examples.",
                100.0,
                380.0,
                500.0,
                390.0,
                10.0,
                380.0,
            ),
        ],
    );
    for left in [100.0, 320.0] {
        add_image(&mut page, BBox::new(left, 600.0, left + 180.0, 680.0));
        add_image(&mut page, BBox::new(left, 400.0, left + 180.0, 540.0));
    }
    let boxes = figure_boxes(&page, true);
    assert_eq!(boxes.len(), 2, "{boxes:?}");
    assert!(boxes.iter().any(|b| b.top.0 == 540.0), "{boxes:?}");
}

#[test]
fn an_adjacent_table_with_an_offset_caption_is_not_absorbed_by_a_figure() {
    let mut page = make_raw_page(
        0,
        612.0,
        792.0,
        vec![
            make_raw_span(
                "Figure 9: User preferences.",
                340.0,
                500.0,
                550.0,
                510.0,
                10.0,
                500.0,
            ),
            make_raw_span(
                "Table 3: Evaluation identities.",
                60.0,
                450.0,
                280.0,
                460.0,
                10.0,
                450.0,
            ),
        ],
    );
    for (row, name) in ["Name", "Alice", "Bob", "Carol"].into_iter().enumerate() {
        let y = 630.0 - row as f32 * 35.0;
        page.texts
            .push(make_raw_span(name, 70.0, y, 150.0, y + 10.0, 10.0, y));
        page.texts
            .push(make_raw_span("Value", 190.0, y, 260.0, y + 10.0, 10.0, y));
    }
    for y in [515.0, 550.0, 585.0, 620.0, 655.0] {
        page.lines.push(make_horizontal_line(60.0, 280.0, y, 1.0));
    }
    for x in [60.0, 170.0, 280.0] {
        page.lines.push(make_vertical_line(x, 515.0, 655.0, 1.0));
    }
    for bottom in [530.0, 600.0] {
        add_image(&mut page, BBox::new(340.0, bottom, 550.0, bottom + 50.0));
    }
    let doc = layout::analyze_document(
        &make_raw_document(vec![page]),
        &LayoutConfig {
            figure_detection: opendataloader_rs::model::FigureDetectionMode::DetectAndIsolate,
            ..Default::default()
        },
    );
    let mut boxes = Vec::new();
    collect_figure_boxes(&doc.pages[0].nodes, &mut boxes);
    assert_eq!(boxes, vec![BBox::new(340.0, 530.0, 550.0, 650.0)]);
    assert!(
        doc.pages[0]
            .nodes
            .iter()
            .any(|node| matches!(node, LayoutNode::Table(table) if table.text().contains("Alice")))
    );
}

#[test]
fn a_single_bitmap_keeps_its_separately_drawn_column_headings() {
    let mut page = make_raw_page(
        0,
        612.0,
        792.0,
        vec![
            make_raw_span(
                "Figure 12: Stylization results.",
                60.0,
                300.0,
                550.0,
                310.0,
                10.0,
                300.0,
            ),
            make_raw_span("References", 80.0, 608.0, 180.0, 618.0, 9.7, 608.0),
            make_raw_span(
                "A sketch of a person in a comic book or in Ghibli animation style",
                250.0,
                610.0,
                550.0,
                620.0,
                6.8,
                610.0,
            ),
        ],
    );
    add_image(&mut page, BBox::new(60.0, 330.0, 550.0, 600.0));
    let boxes = figure_boxes(&page, true);
    assert_eq!(boxes, vec![BBox::new(60.0, 330.0, 550.0, 620.0)]);

    // Without external labels the original bitmap can still be exported directly.
    page.texts.truncate(1);
    assert!(figure_boxes(&page, true).is_empty());
}

#[test]
fn rendered_figure_labels_do_not_force_a_full_page_encoding_fallback() {
    use opendataloader_rs::model::PageTextStatus;
    let mut page = make_raw_page(
        0,
        612.0,
        792.0,
        vec![make_raw_span(
            "Figure 14: Further example attention maps.",
            60.0,
            300.0,
            550.0,
            310.0,
            10.0,
            300.0,
        )],
    );
    let mut label = make_raw_span("128", 100.0, 500.0, 120.0, 510.0, 8.0, 500.0);
    label.has_unicode_map_error = true;
    page.texts.push(label);
    page.stats.has_encoding_issues = true;
    page.stats.unicode_map_error_chars = 3;
    page.stats.needs_ocr = true;
    page.stats.text_status = PageTextStatus::EncodingCorrupted;
    for left in [60.0, 310.0] {
        add_image(&mut page, BBox::new(left, 330.0, left + 240.0, 600.0));
    }
    let config = LayoutConfig {
        figure_detection: opendataloader_rs::model::FigureDetectionMode::DetectAndIsolate,
        ..Default::default()
    };
    let output = layout::analyze_page(&page, &config);
    assert!(!output.stats.needs_ocr);
    assert!(output.stats.has_encoding_issues);
    assert_eq!(output.stats.unicode_map_error_chars, 3);
    assert_eq!(output.stats.text_status, PageTextStatus::ReadableText);
    assert!(layout::collect_page_text(&output.nodes).contains("Figure 14"));

    // An unmapped body span outside the figure must still require OCR.
    let mut body = make_raw_span("Unmapped body", 60.0, 200.0, 180.0, 210.0, 10.0, 200.0);
    body.has_unicode_map_error = true;
    page.texts.push(body);
    assert!(layout::analyze_page(&page, &config).stats.needs_ocr);
    page.texts.pop();
    for status in [
        PageTextStatus::RasterText,
        PageTextStatus::VectorOutlinedText,
    ] {
        page.stats.text_status = status;
        let output = layout::analyze_page(&page, &config);
        assert!(output.stats.needs_ocr);
        assert_eq!(output.stats.text_status, status);
    }
}

#[test]
fn figure_caption_does_not_swallow_large_numbered_page_heading() {
    let mut heading = make_raw_span(
        "1. Shipping as a vector for marine IAS",
        72.0,
        710.0,
        420.0,
        728.0,
        16.0,
        710.0,
    );
    heading.is_bold = true;
    let body_a = make_raw_span(
        "Shipping remains the documented pathway for marine biological invasion in the region.",
        72.0,
        680.0,
        520.0,
        691.0,
        10.0,
        680.0,
    );
    let body_b = make_raw_span(
        "This species was first recorded from Manila Bay in 2014 and spread rapidly afterwards.",
        72.0,
        665.0,
        520.0,
        676.0,
        10.0,
        665.0,
    );
    let caption = make_raw_span(
        "Figure 2. Foulers from the South Harbor of Manila Bay.",
        72.0,
        460.0,
        360.0,
        470.0,
        10.0,
        460.0,
    );
    let mut page = make_raw_page(0, 612.0, 792.0, vec![heading, body_a, body_b, caption]);
    add_image(&mut page, BBox::new(72.0, 480.0, 520.0, 650.0));
    page.rects.push(make_filled_rect(
        72.0,
        480.0,
        520.0,
        732.0,
        Rgba::new(230, 240, 248, 255),
    ));
    let doc = layout::analyze_document(
        &make_raw_document(vec![page]),
        &LayoutConfig {
            figure_detection: opendataloader_rs::model::FigureDetectionMode::DetectAndIsolate,
            ..Default::default()
        },
    );
    let text = layout::collect_page_text(&doc.pages[0].nodes);
    assert!(
        text.contains("1. Shipping as a vector for marine IAS"),
        "{text}"
    );
    assert!(text.contains("Shipping remains the documented"), "{text}");
}

#[test]
fn inline_prose_figure_reference_does_not_split_paragraph_or_become_caption() {
    let mut page = make_raw_page(
        0,
        612.0,
        792.0,
        vec![
            make_raw_span("As shown in", 72.0, 620.0, 128.0, 630.0, 10.0, 620.0),
            make_raw_span(
                "Figure 3.1.1, the number of MSMEs gradually increased over the",
                131.0,
                620.0,
                460.0,
                630.0,
                10.0,
                620.0,
            ),
            make_raw_span(
                "course of the research period across all surveyed provinces.",
                72.0,
                605.0,
                420.0,
                615.0,
                10.0,
                605.0,
            ),
        ],
    );
    add_image(&mut page, BBox::new(72.0, 640.0, 260.0, 740.0));
    add_image(&mut page, BBox::new(280.0, 640.0, 460.0, 740.0));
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
            .any(|n| matches!(n, LayoutNode::Caption(_))),
        "{:?}",
        doc.pages[0].nodes
    );
    let text = layout::collect_page_text(&doc.pages[0].nodes);
    assert!(
        text.contains("As shown in Figure 3.1.1, the number of MSMEs"),
        "{text}"
    );
}

#[test]
fn repeated_margin_logo_is_pruned_before_reading_order_sort() {
    let page_words = ["alpha", "bravo", "charlie"];
    let make_col_page = |idx: u32| {
        let tag = page_words[idx as usize];
        let mut page = make_raw_page(
            idx,
            612.0,
            792.0,
            vec![
                make_raw_span(
                    &format!("Left top {tag} discussion on marine routes."),
                    60.0,
                    500.0,
                    280.0,
                    512.0,
                    10.0,
                    500.0,
                ),
                make_raw_span(
                    &format!("Left bottom {tag} continuation in column one."),
                    60.0,
                    470.0,
                    280.0,
                    482.0,
                    10.0,
                    470.0,
                ),
                make_raw_span(
                    &format!("Right top {tag} analysis for secondary port."),
                    320.0,
                    500.0,
                    540.0,
                    512.0,
                    10.0,
                    500.0,
                ),
                make_raw_span(
                    &format!("Right bottom {tag} summary in column two."),
                    320.0,
                    470.0,
                    540.0,
                    482.0,
                    10.0,
                    470.0,
                ),
            ],
        );
        add_image(&mut page, BBox::new(260.0, 465.0, 340.0, 515.0));
        page.images[0].fingerprint = Some(opendataloader_rs::model::ImageFingerprint::new(0xBEEF));
        page.images[0].area_ratio = 0.01;
        page
    };
    let doc = layout::analyze_document(
        &make_raw_document(vec![make_col_page(0), make_col_page(1), make_col_page(2)]),
        &LayoutConfig {
            figure_detection: opendataloader_rs::model::FigureDetectionMode::DetectAndIsolate,
            filter_repeated_logos: true,
            ..Default::default()
        },
    );
    for page in &doc.pages {
        assert!(
            !page.nodes.iter().any(|n| matches!(n, LayoutNode::Image(_))),
            "{:?}",
            page.nodes
        );
    }
    let text = layout::collect_page_text(&doc.pages[0].nodes);
    let lt = text.find("Left top alpha").expect(&text);
    let lb = text.find("Left bottom alpha").expect(&text);
    let rt = text.find("Right top alpha").expect(&text);
    let rb = text.find("Right bottom alpha").expect(&text);
    assert!(lt < lb && lb < rt && rt < rb, "{text}");
}

#[test]
fn ordered_toc_list_does_not_absorb_following_unnumbered_toc_entries() {
    let spans = vec![
        make_raw_span(
            "1. Introduction.......................1",
            72.0,
            680.0,
            500.0,
            692.0,
            10.0,
            682.0,
        ),
        make_raw_span(
            "2. Scope..............................4",
            72.0,
            662.0,
            500.0,
            674.0,
            10.0,
            664.0,
        ),
        make_raw_span(
            "3. Profile............................6",
            72.0,
            644.0,
            500.0,
            656.0,
            10.0,
            646.0,
        ),
        make_raw_span(
            "References...........................18",
            72.0,
            626.0,
            500.0,
            638.0,
            10.0,
            628.0,
        ),
        make_raw_span(
            "Appendix A. Glossary.................20",
            72.0,
            608.0,
            500.0,
            620.0,
            10.0,
            610.0,
        ),
    ];
    let page = make_raw_page(0, 612.0, 792.0, spans);
    let doc = layout::analyze_document(&make_raw_document(vec![page]), &LayoutConfig::default());
    let md =
        opendataloader_rs::render_document(&doc, &opendataloader_rs::MarkdownConfig::default())
            .combined_markdown();
    let profile_line = md
        .lines()
        .find(|l| l.contains("Profile"))
        .expect("Profile line");
    assert!(!profile_line.contains("References"), "{md}");
    assert!(!profile_line.contains("Glossary"), "{md}");
    assert!(
        md.lines()
            .any(|l| l.contains("References") && !l.contains("Glossary")),
        "{md}"
    );
}

#[test]
fn stacked_images_with_stream_order_separated_captions_bind_one_to_one() {
    let mut img9 = make_image_node(172.0, 376.0, 439.0, 665.0);
    let mut img10 = make_image_node(112.0, 166.0, 500.0, 344.0);
    img9.set_id(NodeId(1));
    img10.set_id(NodeId(2));
    let cap9 = LayoutNode::Paragraph(Paragraph::from_line(make_text_line(
        0,
        "Fig. 9. Decentralized API gateway pattern",
        221.0,
        353.0,
        391.0,
        367.0,
        10.0,
        356.0,
    )));
    let cap10 = LayoutNode::Paragraph(Paragraph::from_line(make_text_line(
        0,
        "Fig. 10. Service-to-service traffic flows",
        150.0,
        143.0,
        462.0,
        157.0,
        10.0,
        146.0,
    )));
    let mut nodes = vec![img9, img10, cap9, cap10];
    layout::caption::process_captions(&mut nodes);
    let linked: Vec<(Option<NodeId>, String)> = nodes
        .iter()
        .filter_map(|n| match n {
            LayoutNode::Caption(c) => Some((c.linked_content_id, c.paragraph.text())),
            _ => None,
        })
        .collect();
    assert_eq!(linked.len(), 2, "{linked:?}");
    assert!(
        linked
            .iter()
            .any(|(id, t)| *id == Some(NodeId(1)) && t.contains("Fig. 9."))
    );
    assert!(
        linked
            .iter()
            .any(|(id, t)| *id == Some(NodeId(2)) && t.contains("Fig. 10."))
    );
}
