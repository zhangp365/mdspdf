mod support;

use opendataloader_rs::{
    layout::{
        analyze_document, filter, line, paragraph,
        reading_order::{
            self, calculate_bounding_region, calculate_total_area, compute_density_ratio,
            has_minimum_overlaps, identify_cross_layout_indices, merge_cross_layout_elements,
            split_by_horizontal_cut, split_by_vertical_cut,
        },
    },
    model::{
        BBox, HeaderFooterKind, ImageBox, ImageNode, LayoutConfig, LayoutNode, LineArtNode,
        PageIndex, PageStats, PaintOrder, Rgba, TextAlignment, TextLine, TextRenderMode,
    },
};
use support::mock_page::{
    make_bold_span, make_filled_rect, make_header_footer_node, make_heading_node,
    make_horizontal_line, make_line_art_node, make_line_node, make_link, make_raw_document,
    make_raw_page, make_raw_span, make_styled_span, make_text_line, make_vertical_line,
};

fn sorted_texts(nodes: Vec<LayoutNode>) -> Vec<String> {
    reading_order::sort(nodes)
        .into_iter()
        .filter_map(|node| match node {
            LayoutNode::TextLine(line) => Some(line.text()),
            LayoutNode::Paragraph(p) => Some(p.text()),
            LayoutNode::Heading(h) => Some(h.paragraph.text()),
            LayoutNode::List(list) => Some(list.text()),
            LayoutNode::Caption(c) => Some(c.paragraph.text()),
            LayoutNode::HeaderFooter(hf) => Some(match hf.kind {
                HeaderFooterKind::Header => "HEADER".to_string(),
                HeaderFooterKind::Footer => "FOOTER".to_string(),
            }),
            LayoutNode::Table(t) => Some(t.text()),
            LayoutNode::LineArt(_) | LayoutNode::Figure(_) | LayoutNode::Image(_) => None,
        })
        .collect()
}

fn find_pos(nodes: &[LayoutNode], label: &str) -> usize {
    nodes
        .iter()
        .position(|n| n.text() == label)
        .unwrap_or_else(|| panic!("missing label {label}"))
}

fn issue294_reported_page(right_bottom: f32) -> Vec<LayoutNode> {
    vec![
        make_line_node("L1", 61.32, 476.727, 227.888, 488.25),
        make_line_node("L2", 48.18, 419.127, 365.686, 476.73),
        make_line_node("L3", 48.18, 189.627, 259.268, 406.372),
        make_line_node("R1", 398.819, 476.727, 459.552, 488.25),
        make_line_node("R2", 385.5, 453.687, 703.028, 476.73),
        make_line_node("R3", 385.5, 430.432, 526.903, 440.932),
        make_line_node("R4", 385.5, 369.507, 703.026, 427.11),
        make_line_node("R5", 385.5, 346.467, 702.968, 369.51),
        make_line_node("R6", 385.5, 300.387, 703.086, 346.47),
        make_line_node("R7", 385.5, 275.992, 535.783, 286.492),
        make_line_node("R8", 385.5, right_bottom, 702.998, 272.73),
        make_line_node("L4", 61.2, 145.912, 312.967, 161.032),
        make_line_node("L5", 48.18, 105.892, 143.565, 116.392),
        make_line_node("L6", 48.18, 59.487, 365.762, 105.57),
        make_line_node("PN", 366.3, 30.772, 384.87, 39.772),
    ]
}

fn without_pn(labels: Vec<String>) -> Vec<String> {
    labels.into_iter().filter(|l| l != "PN").collect()
}

#[test]
fn xycut_basic_empty_single_and_single_column() {
    assert!(reading_order::sort(Vec::new()).is_empty());

    let single = reading_order::sort(vec![make_line_node("A", 10.0, 80.0, 20.0, 90.0)]);
    assert_eq!(single.len(), 1);
    assert_eq!(single[0].text(), "A");

    let col = vec![
        make_line_node("C", 10.0, 60.0, 100.0, 70.0),
        make_line_node("A", 10.0, 80.0, 100.0, 90.0),
        make_line_node("B", 10.0, 70.0, 100.0, 80.0),
    ];
    assert_eq!(sorted_texts(col), vec!["A", "B", "C"]);
}

#[test]
fn xycut_cross_layout_detection_and_overlaps() {
    let wide_case = vec![
        make_line_node("Header", 10.0, 85.0, 190.0, 95.0),
        make_line_node("Col1-A", 10.0, 65.0, 50.0, 75.0),
        make_line_node("Col1-B", 10.0, 45.0, 50.0, 55.0),
        make_line_node("Col2-A", 100.0, 65.0, 140.0, 75.0),
        make_line_node("Col2-B", 100.0, 45.0, 140.0, 55.0),
    ];
    let cross = identify_cross_layout_indices(&wide_case, 0.7);
    assert_eq!(cross, vec![0]);
    assert!(has_minimum_overlaps(0, &wide_case, 2));

    let narrow_case = vec![
        make_line_node("A", 10.0, 80.0, 50.0, 90.0),
        make_line_node("B", 10.0, 60.0, 50.0, 70.0),
        make_line_node("C", 10.0, 40.0, 50.0, 50.0),
    ];
    assert!(identify_cross_layout_indices(&narrow_case, 1.3).is_empty());

    let disjoint = vec![
        make_line_node("Wide", 10.0, 85.0, 190.0, 95.0),
        make_line_node("A", 200.0, 60.0, 250.0, 70.0),
        make_line_node("B", 260.0, 60.0, 310.0, 70.0),
    ];
    assert!(identify_cross_layout_indices(&disjoint, 1.3).is_empty());
    assert!(!has_minimum_overlaps(0, &disjoint, 2));
}

#[test]
fn xycut_density_bounds_area_splits_and_merge() {
    let dense = vec![
        make_line_node("A", 0.0, 50.0, 100.0, 100.0),
        make_line_node("B", 0.0, 0.0, 100.0, 50.0),
    ];
    assert!(compute_density_ratio(&dense) > 0.9);
    assert!((compute_density_ratio(&[]) - 1.0).abs() < 1e-4);

    let sparse = vec![
        make_line_node("A", 0.0, 90.0, 10.0, 100.0),
        make_line_node("B", 90.0, 0.0, 100.0, 10.0),
    ];
    assert!(compute_density_ratio(&sparse) < 0.5);

    let region_nodes = vec![
        make_line_node("A", 10.0, 80.0, 50.0, 90.0),
        make_line_node("B", 30.0, 60.0, 100.0, 70.0),
    ];
    let region = calculate_bounding_region(&region_nodes).unwrap();
    assert_eq!(region, BBox::new(10.0, 60.0, 100.0, 90.0));

    let area_nodes = vec![
        make_line_node("A", 0.0, 10.0, 10.0, 20.0),
        make_line_node("B", 0.0, 20.0, 20.0, 40.0),
    ];
    assert!((calculate_total_area(&area_nodes) - 500.0).abs() < 1e-3);

    let h_groups = split_by_horizontal_cut(
        vec![
            make_line_node("Top", 10.0, 80.0, 100.0, 90.0),
            make_line_node("Bottom", 10.0, 30.0, 100.0, 40.0),
        ],
        60.0,
    );
    assert_eq!(h_groups.len(), 2);
    assert_eq!(h_groups[0][0].text(), "Top");
    assert_eq!(h_groups[1][0].text(), "Bottom");

    let v_groups = split_by_vertical_cut(
        vec![
            make_line_node("Left", 10.0, 80.0, 40.0, 90.0),
            make_line_node("Right", 80.0, 80.0, 110.0, 90.0),
        ],
        60.0,
    );
    assert_eq!(v_groups.len(), 2);
    assert_eq!(v_groups[0][0].text(), "Left");
    assert_eq!(v_groups[1][0].text(), "Right");

    let merged = merge_cross_layout_elements(
        vec![make_line_node("Content", 10.0, 60.0, 50.0, 70.0)],
        vec![make_line_node("Header", 10.0, 80.0, 190.0, 90.0)],
    );
    assert_eq!(
        merged.iter().map(LayoutNode::text).collect::<Vec<_>>(),
        vec!["Header", "Content"]
    );
}

#[test]
fn xycut_two_columns_header_footer_and_horizontal_sections() {
    let two_cols = vec![
        make_line_node("A", 10.0, 80.0, 40.0, 90.0),
        make_line_node("B", 80.0, 80.0, 110.0, 90.0),
        make_line_node("C", 10.0, 60.0, 40.0, 70.0),
        make_line_node("D", 80.0, 60.0, 110.0, 70.0),
    ];
    assert_eq!(sorted_texts(two_cols), vec!["A", "C", "B", "D"]);

    let with_header = vec![
        make_line_node("Header", 10.0, 85.0, 190.0, 95.0),
        make_line_node("Col1-A", 10.0, 65.0, 50.0, 75.0),
        make_line_node("Col1-B", 10.0, 45.0, 50.0, 55.0),
        make_line_node("Col2-A", 100.0, 65.0, 140.0, 75.0),
        make_line_node("Col2-B", 100.0, 45.0, 140.0, 55.0),
    ];
    assert_eq!(
        sorted_texts(with_header),
        vec!["Header", "Col1-A", "Col1-B", "Col2-A", "Col2-B"]
    );

    let hf = vec![
        make_line_node("Header", 10.0, 85.0, 190.0, 95.0),
        make_line_node("Col1", 10.0, 65.0, 50.0, 75.0),
        make_line_node("Col2", 100.0, 65.0, 140.0, 75.0),
        make_line_node("Footer", 10.0, 5.0, 190.0, 15.0),
    ];
    let hf_order = sorted_texts(hf);
    assert_eq!(hf_order.first().map(String::as_str), Some("Header"));
    assert_eq!(hf_order.last().map(String::as_str), Some("Footer"));

    let h_sections = vec![
        make_line_node("A", 10.0, 80.0, 30.0, 90.0),
        make_line_node("B", 40.0, 80.0, 60.0, 90.0),
        make_line_node("C", 10.0, 30.0, 30.0, 40.0),
        make_line_node("D", 40.0, 30.0, 60.0, 40.0),
    ];
    assert_eq!(sorted_texts(h_sections), vec!["A", "B", "C", "D"]);

    let custom = reading_order::sort_with_params(
        vec![
            make_line_node("Header", 10.0, 85.0, 190.0, 95.0),
            make_line_node("A", 10.0, 65.0, 50.0, 75.0),
            make_line_node("B", 100.0, 65.0, 140.0, 75.0),
        ],
        10.0,
        0.9,
    );
    assert_eq!(custom.len(), 3);
}

#[test]
fn xycut_academic_paper_and_overlapping_columns_and_narrow_bridge() {
    let paper = vec![
        make_line_node("Title", 119.725, 679.722, 492.279, 697.936),
        make_line_node("Authors", 129.831, 609.655, 482.17, 653.915),
        make_line_node("Abstract", 53.397, 322.175, 298.579, 598.418),
        make_line_node("Introduction", 54.0, 295.283, 134.124, 310.895),
        make_line_node("IntroPara1", 53.75, 116.696, 298.663, 285.545),
        make_line_node("IntroPara2", 53.64, 71.733, 298.66, 117.383),
        make_line_node("RightPara1", 314.64, 474.932, 559.748, 598.982),
        make_line_node("RightPara2", 315.0, 323.607, 559.662, 470.417),
        make_line_node("RightPara3", 315.0, 223.058, 559.657, 324.708),
        make_line_node("RightPara4", 314.64, 71.733, 559.657, 218.543),
        make_line_node("ArXivSidebar", 14.04, 237.0, 36.36, 579.2),
    ];
    let sorted = reading_order::sort(paper);
    assert_eq!(sorted.len(), 11);
    assert!(find_pos(&sorted, "Title") < find_pos(&sorted, "Authors"));
    assert!(find_pos(&sorted, "Authors") < find_pos(&sorted, "Abstract"));
    assert!(find_pos(&sorted, "Abstract") < find_pos(&sorted, "Introduction"));
    assert!(find_pos(&sorted, "Introduction") < find_pos(&sorted, "IntroPara1"));
    assert!(find_pos(&sorted, "IntroPara1") < find_pos(&sorted, "IntroPara2"));
    assert!(find_pos(&sorted, "IntroPara2") < find_pos(&sorted, "RightPara1"));
    assert!(find_pos(&sorted, "RightPara1") < find_pos(&sorted, "RightPara2"));
    assert!(find_pos(&sorted, "RightPara2") < find_pos(&sorted, "RightPara3"));
    assert!(find_pos(&sorted, "RightPara3") < find_pos(&sorted, "RightPara4"));

    let bridge = vec![
        make_line_node("L1", 50.0, 570.0, 300.0, 600.0),
        make_line_node("L2", 50.0, 550.0, 300.0, 572.0),
        make_line_node("R1", 320.0, 570.0, 560.0, 600.0),
        make_line_node("R2", 320.0, 550.0, 560.0, 572.0),
        make_line_node("PageNum", 302.0, 575.0, 318.0, 585.0),
    ];
    let bridge_sorted = reading_order::sort(bridge);
    assert!(find_pos(&bridge_sorted, "L1") < find_pos(&bridge_sorted, "L2"));
    assert!(find_pos(&bridge_sorted, "L2") < find_pos(&bridge_sorted, "R1"));
    assert!(find_pos(&bridge_sorted, "R1") < find_pos(&bridge_sorted, "R2"));
}

#[test]
fn xycut_moran_paper_and_issue179_termination() {
    let moran = vec![
        make_line_node("667", 14.04, 232.0, 36.36, 577.52),
        make_line_node("646", 130.151, 652.242, 465.077, 688.839),
        make_line_node("647", 82.271, 567.65, 516.716, 630.323),
        make_line_node("648", 145.995, 528.628, 190.48, 544.182),
        make_line_node("649", 50.112, 173.942, 286.362, 512.148),
        make_line_node("650", 50.112, 129.636, 286.359, 156.766),
        make_line_node("653", 315.944, 496.162, 386.808, 538.682),
        make_line_node("654", 315.945, 452.648, 386.807, 495.167),
        make_line_node("655", 315.945, 409.132, 386.808, 451.652),
        make_line_node("657", 392.918, 496.162, 463.783, 538.682),
        make_line_node("658", 392.918, 452.646, 463.783, 495.166),
        make_line_node("659", 392.918, 409.13, 463.783, 451.65),
        make_line_node("660", 469.89, 496.163, 540.76, 538.683),
        make_line_node("661", 469.889, 452.647, 540.76, 495.167),
        make_line_node("662", 469.89, 409.131, 540.759, 451.652),
        make_line_node("656", 308.862, 360.946, 545.115, 410.306),
        make_line_node("663", 308.862, 328.315, 385.698, 343.869),
        make_line_node("664", 308.862, 200.233, 545.109, 321.771),
        make_line_node("665", 308.862, 105.211, 545.109, 199.651),
        make_line_node("666", 308.862, 77.935, 545.109, 104.629),
    ];
    let sorted = reading_order::sort(moran);
    let img_positions: Vec<usize> = [
        "653", "654", "655", "657", "658", "659", "660", "661", "662",
    ]
    .iter()
    .map(|id| find_pos(&sorted, id))
    .collect();
    let min_img = *img_positions.iter().min().unwrap();
    let max_img = *img_positions.iter().max().unwrap();
    assert_eq!(max_img - min_img, 8);
    assert!(find_pos(&sorted, "646") < find_pos(&sorted, "647"));
    assert!(find_pos(&sorted, "647") < find_pos(&sorted, "648"));
    assert!(find_pos(&sorted, "648") < find_pos(&sorted, "649"));
    assert!(find_pos(&sorted, "649") < find_pos(&sorted, "650"));
    assert!(find_pos(&sorted, "650") < min_img);
    assert!(max_img < find_pos(&sorted, "656"));
    assert!(find_pos(&sorted, "656") < find_pos(&sorted, "663"));
    assert!(find_pos(&sorted, "663") < find_pos(&sorted, "664"));
    assert!(find_pos(&sorted, "664") < find_pos(&sorted, "665"));
    assert!(find_pos(&sorted, "665") < find_pos(&sorted, "666"));

    let mut grid = Vec::new();
    for row in 0..5 {
        for col in 0..3 {
            let x = 50.0 + col as f32 * 180.0;
            let y = 700.0 - row as f32 * 100.0;
            let w = 50.0 + col as f32 * 30.0;
            grid.push(make_line_node(
                &format!("R{row}C{col}"),
                x,
                y - 20.0,
                x + w,
                y,
            ));
        }
    }
    grid.push(make_line_node("Header", 50.0, 730.0, 500.0, 750.0));
    grid.push(make_line_node("Footer", 50.0, 30.0, 500.0, 50.0));
    assert_eq!(reading_order::sort(grid).len(), 17);
}

#[test]
fn issue294_column_continues_below_gap_core_variants() {
    let expected_col_first = vec![
        "L1", "L2", "L3", "L4", "L5", "L6", "R1", "R2", "R3", "R4", "R5", "R6", "R7", "R8",
    ];
    assert_eq!(
        without_pn(sorted_texts(issue294_reported_page(249.687))),
        expected_col_first
    );
    assert_eq!(
        without_pn(sorted_texts(issue294_reported_page(219.627))),
        expected_col_first
    );

    let full_order = sorted_texts(issue294_reported_page(249.687));
    assert_eq!(full_order.last().map(String::as_str), Some("PN"));

    let mut with_art = issue294_reported_page(249.687);
    with_art.push(make_line_art_node(48.06, 500.842, 703.14, 501.382));
    with_art.push(make_line_art_node(48.06, 27.592, 703.14, 43.402));
    with_art.push(make_line_art_node(48.0, 128.362, 366.6, 167.302));
    let mut expected_with_pn = expected_col_first.clone();
    expected_with_pn.push("PN");
    assert_eq!(sorted_texts(with_art), expected_with_pn);

    let mut side_pn = issue294_reported_page(249.687);
    side_pn.retain(|n| n.text() != "PN");
    side_pn.push(make_line_node("PN", 683.0, 30.772, 701.57, 39.772));
    side_pn.push(make_line_art_node(48.06, 500.842, 703.14, 501.382));
    side_pn.push(make_line_art_node(48.06, 27.592, 703.14, 43.402));
    side_pn.push(make_line_art_node(48.0, 128.362, 366.6, 167.302));
    assert_eq!(sorted_texts(side_pn), expected_with_pn);

    let mut with_rm = issue294_reported_page(249.687);
    with_rm.push(make_line_node("RM", 380.0, 476.727, 395.0, 488.25));
    assert_eq!(
        without_pn(sorted_texts(with_rm)),
        vec![
            "L1", "L2", "L3", "L4", "L5", "L6", "RM", "R1", "R2", "R3", "R4", "R5", "R6", "R7",
            "R8"
        ]
    );

    assert_eq!(
        without_pn(sorted_texts(issue294_reported_page(199.627))),
        vec![
            "L1", "L2", "L3", "R1", "R2", "R3", "R4", "R5", "R6", "R7", "R8", "L4", "L5", "L6"
        ]
    );
}

#[test]
fn issue294_stacked_sections_key_value_and_notes_guards() {
    let stacked = vec![
        make_line_node("A-L1", 48.18, 420.0, 365.69, 488.25),
        make_line_node("A-L2", 48.18, 300.0, 365.69, 410.0),
        make_line_node("A-R1", 385.5, 420.0, 703.03, 488.25),
        make_line_node("A-R2", 385.5, 300.0, 703.03, 410.0),
        make_line_node("B-L1", 48.18, 180.0, 365.69, 271.4),
        make_line_node("B-L2", 48.18, 60.0, 365.69, 170.0),
        make_line_node("B-R1", 385.5, 180.0, 703.03, 271.4),
        make_line_node("B-R2", 385.5, 60.0, 703.03, 170.0),
    ];
    assert_eq!(
        sorted_texts(stacked),
        vec![
            "A-L1", "A-L2", "A-R1", "A-R2", "B-L1", "B-L2", "B-R1", "B-R2"
        ]
    );

    let lower_short_right = vec![
        make_line_node("A-L1", 48.18, 420.0, 365.69, 488.25),
        make_line_node("A-L2", 48.18, 300.0, 365.69, 410.0),
        make_line_node("A-R1", 385.5, 420.0, 703.03, 488.25),
        make_line_node("A-R2", 385.5, 300.0, 703.03, 410.0),
        make_line_node("B-L1", 48.18, 180.0, 365.69, 271.4),
        make_line_node("B-L2", 48.18, 110.0, 365.69, 170.0),
        make_line_node("B-L3", 48.18, 60.0, 365.69, 80.0),
        make_line_node("B-R1", 385.5, 180.0, 703.03, 271.4),
        make_line_node("B-R2", 385.5, 150.0, 703.03, 170.0),
    ];
    assert_eq!(
        sorted_texts(lower_short_right),
        vec![
            "A-L1", "A-L2", "A-R1", "A-R2", "B-L1", "B-L2", "B-L3", "B-R1", "B-R2"
        ]
    );

    let kv = vec![
        make_line_node("K1", 48.18, 476.73, 200.0, 488.25),
        make_line_node("V1", 219.74, 476.73, 365.69, 488.25),
        make_line_node("K2", 48.18, 436.61, 200.0, 448.13),
        make_line_node("V2", 219.74, 436.61, 365.69, 448.13),
        make_line_node("K3", 48.18, 396.49, 200.0, 408.01),
        make_line_node("V3", 219.74, 396.49, 365.69, 408.01),
        make_line_node("K4", 48.18, 356.37, 200.0, 367.89),
    ];
    assert_eq!(
        sorted_texts(kv),
        vec!["K1", "V1", "K2", "V2", "K3", "V3", "K4"]
    );
}

#[test]
fn issue294_right_gap_and_notes_guards() {
    let right_gap = vec![
        make_line_node("L1", 48.18, 420.0, 365.69, 488.25),
        make_line_node("L2", 48.18, 300.0, 365.69, 410.0),
        make_line_node("R1", 385.5, 420.0, 703.03, 488.25),
        make_line_node("R2", 385.5, 200.0, 703.03, 410.0),
        make_line_node("R3", 385.5, 60.0, 703.03, 171.4),
    ];
    assert_eq!(sorted_texts(right_gap), vec!["L1", "L2", "R1", "R2", "R3"]);

    let notes = vec![
        make_line_node("L1", 48.18, 300.0, 365.69, 488.25),
        make_line_node("L2", 48.18, 150.0, 365.69, 290.0),
        make_line_node("R1", 385.5, 300.0, 703.03, 488.25),
        make_line_node("R2", 385.5, 145.0, 703.03, 290.0),
        make_line_node("N1", 48.18, 100.0, 365.69, 121.4),
        make_line_node("N2", 48.18, 40.0, 365.69, 70.0),
    ];
    assert_eq!(
        sorted_texts(notes),
        vec!["L1", "L2", "R1", "R2", "N1", "N2"]
    );
}

#[test]
fn issue396_header_footer_and_rules_painted_together_and_issue920_sections() {
    let footer_case = vec![
        make_line_node("L1", 51.0, 382.8, 292.0, 742.3),
        make_line_node("L2", 51.0, 81.8, 292.0, 369.3),
        make_line_node("R1", 303.0, 394.8, 544.0, 742.3),
        make_line_node("R2", 303.0, 57.8, 544.0, 381.3),
        make_line_node("R3", 303.0, 32.8, 414.2, 44.3),
        make_header_footer_node(HeaderFooterKind::Footer, 51.0, 40.0, 112.5, 50.4),
    ];
    assert_eq!(
        sorted_texts(footer_case),
        vec!["L1", "L2", "R1", "R2", "R3", "FOOTER"]
    );

    let header_case = vec![
        make_header_footer_node(HeaderFooterKind::Header, 400.0, 748.0, 544.0, 757.0),
        make_line_node("L1", 51.0, 382.8, 292.0, 742.3),
        make_line_node("L2", 51.0, 57.8, 292.0, 369.3),
        make_line_node("R1", 303.0, 394.8, 544.0, 742.3),
        make_line_node("R2", 303.0, 57.8, 544.0, 381.3),
    ];
    assert_eq!(
        sorted_texts(header_case),
        vec!["HEADER", "L1", "L2", "R1", "R2"]
    );

    let rule_top = make_horizontal_line(51.0, 544.0, 742.2, 1.0);
    let rule_left = make_horizontal_line(51.0, 292.0, 676.1, 1.0);
    let combined_art = LayoutNode::LineArt(LineArtNode {
        id: None,
        page: PageIndex::from_zero_based(0),
        bbox: rule_top.bbox().union(rule_left.bbox()),
        rules: vec![rule_top, rule_left],
    });
    let with_rules = vec![
        combined_art,
        make_line_node("L1", 51.0, 685.0, 292.0, 730.0),
        make_line_node("L2", 51.0, 600.0, 292.0, 665.0),
        make_line_node("R1", 303.0, 685.0, 544.0, 730.0),
        make_line_node("R2", 303.0, 600.0, 544.0, 665.0),
    ];
    assert_eq!(sorted_texts(with_rules), vec!["L1", "L2", "R1", "R2"]);
}

#[test]
fn issue920_left_new_section_and_grid_sections() {
    let left_new_section = vec![
        make_heading_node("S3", 48.0, 470.0, 260.0, 482.0, 11.0, 2),
        make_line_node("Alpha", 48.0, 402.0, 365.0, 460.0),
        make_heading_node("S4", 48.0, 362.0, 260.0, 374.0, 11.0, 2),
        make_line_node("Bravo", 48.0, 294.0, 365.0, 352.0),
        make_heading_node("S5", 396.0, 470.0, 620.0, 482.0, 11.0, 2),
        make_line_node("Charlie", 396.0, 402.0, 710.0, 460.0),
        make_line_node("Delta", 396.0, 294.0, 710.0, 360.0),
    ];
    assert_eq!(
        sorted_texts(left_new_section),
        vec!["S3", "Alpha", "S4", "Bravo", "S5", "Charlie", "Delta"]
    );

    let grid_sections = vec![
        make_heading_node("S1", 48.0, 470.0, 260.0, 482.0, 11.0, 2),
        make_line_node("Alpha", 48.0, 402.0, 374.0, 460.0),
        make_heading_node("S2", 396.0, 470.0, 620.0, 482.0, 11.0, 2),
        make_line_node("Bravo", 396.0, 402.0, 710.0, 460.0),
        make_heading_node("S3", 48.0, 362.0, 260.0, 374.0, 11.0, 2),
        make_line_node("Charlie", 48.0, 294.0, 374.0, 352.0),
        make_heading_node("S4", 396.0, 362.0, 620.0, 374.0, 11.0, 2),
        make_line_node("Delta", 396.0, 294.0, 710.0, 352.0),
    ];
    assert_eq!(
        sorted_texts(grid_sections),
        vec!["S1", "Alpha", "S2", "Bravo", "S3", "Charlie", "S4", "Delta"]
    );
}

#[test]
fn text_line_processor_merges_sorts_preserves_whitespace_and_spaces_distant_chunks() {
    let config = LayoutConfig::default();
    let page = PageIndex::from_zero_based(0);

    let lines = line::process_text_lines(
        page,
        vec![
            make_styled_span("test", 10.0, 30.0, 20.0, 40.0, 10.0, 30.0),
            make_styled_span("test", 20.0, 30.0, 30.0, 40.0, 10.0, 30.0),
            make_styled_span("test", 10.0, 20.0, 20.0, 30.0, 10.0, 20.0),
        ],
        &[],
        &[],
        &config,
    );
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0].text(), "testtest");
    assert_eq!(lines[1].text(), "test");

    let sorted_lines = line::process_text_lines(
        page,
        vec![
            make_styled_span("content", 100.0, 300.0, 200.0, 310.0, 10.0, 300.0),
            make_styled_span("Q:", 10.0, 300.0, 40.0, 310.0, 10.0, 300.0),
        ],
        &[],
        &[],
        &config,
    );
    assert_eq!(sorted_lines.len(), 1);
    assert!(sorted_lines[0].text().starts_with("Q:"));

    let ws_lines = line::process_text_lines(
        page,
        vec![
            make_styled_span("Evolution", 46.0, 300.0, 85.5, 310.0, 9.5, 300.0),
            make_styled_span(" ", 85.5, 300.0, 87.9, 310.0, 9.5, 300.0),
            make_styled_span("Of", 86.0, 300.0, 94.4, 310.0, 9.5, 300.0),
        ],
        &[],
        &[],
        &config,
    );
    assert_eq!(ws_lines.len(), 1);
    assert_eq!(ws_lines[0].text(), "Evolution Of");

    let distant = line::process_text_lines(
        page,
        vec![
            make_styled_span("A:", 10.0, 300.0, 30.0, 310.0, 10.0, 300.0),
            make_styled_span("answer text", 50.0, 300.0, 150.0, 310.0, 10.0, 300.0),
        ],
        &[],
        &[],
        &config,
    );
    assert_eq!(distant.len(), 1);
    assert_eq!(distant[0].text(), "A: answer text");
}

#[test]
fn text_decoration_processor_strikethrough_and_underline_cases() {
    let apple = || make_styled_span("apple", 10.0, 100.0, 60.0, 120.0, 12.0, 100.0);

    let mut spans = vec![apple()];
    line::apply_text_decorations(
        &mut spans,
        &[make_horizontal_line(10.0, 60.0, 110.0, 1.0)],
        true,
    );
    assert!(spans[0].is_strikethrough);

    assert!(line::is_strikethrough_line(
        &make_horizontal_line(10.0, 60.0, 110.0, 0.6),
        &apple()
    ));
    assert!(!line::is_strikethrough_line(
        &make_horizontal_line(10.0, 60.0, 101.0, 1.0),
        &apple()
    ));
    assert!(!line::is_strikethrough_line(
        &make_horizontal_line(10.0, 60.0, 130.0, 1.0),
        &apple()
    ));
    assert!(!line::is_strikethrough_line(
        &make_horizontal_line(10.0, 30.0, 110.0, 1.0),
        &apple()
    ));
    assert!(!line::is_strikethrough_line(
        &make_vertical_line(35.0, 100.0, 120.0, 1.0),
        &apple()
    ));
    assert!(!line::is_strikethrough_line(
        &make_horizontal_line(10.0, 60.0, 110.0, 30.0),
        &apple()
    ));
    assert!(!line::is_strikethrough_line(
        &make_horizontal_line(10.0, 60.0, 110.0, 10.0),
        &apple()
    ));

    let hi = make_styled_span("hi", 50.0, 100.0, 80.0, 120.0, 12.0, 100.0);
    assert!(!line::is_strikethrough_line(
        &make_horizontal_line(10.0, 200.0, 110.0, 1.0),
        &hi
    ));

    let mut multi = vec![
        make_styled_span("apple", 10.0, 100.0, 60.0, 120.0, 12.0, 100.0),
        make_styled_span("orange", 70.0, 100.0, 130.0, 120.0, 12.0, 100.0),
    ];
    line::apply_text_decorations(
        &mut multi,
        &[make_horizontal_line(10.0, 130.0, 110.0, 1.0)],
        true,
    );
    assert!(multi[0].is_strikethrough);
    assert!(multi[1].is_strikethrough);
}

#[test]
fn text_decoration_processor_underline_cases() {
    let apple = || make_styled_span("apple", 10.0, 100.0, 60.0, 120.0, 12.0, 100.0);
    assert!(line::is_underline_line(
        &make_horizontal_line(12.0, 58.0, 97.0, 1.0),
        &apple()
    ));
    assert!(!line::is_underline_line(
        &make_horizontal_line(12.0, 58.0, 97.0, 8.0),
        &apple()
    ));
    assert!(!line::is_underline_line(
        &make_horizontal_line(12.0, 58.0, 105.0, 1.0),
        &apple()
    ));
    assert!(!line::is_underline_line(
        &make_horizontal_line(12.0, 58.0, 92.0, 1.0),
        &apple()
    ));
    assert!(!line::is_underline_line(
        &make_horizontal_line(10.0, 13.0, 97.0, 1.0),
        &apple()
    ));

    let mut no_strike = vec![apple()];
    line::apply_text_decorations(
        &mut no_strike,
        &[
            make_horizontal_line(10.0, 60.0, 110.0, 1.0),
            make_horizontal_line(12.0, 58.0, 97.0, 1.0),
        ],
        false,
    );
    assert!(!no_strike[0].is_strikethrough);
    assert!(no_strike[0].is_underlined);
}

#[test]
fn paragraph_processor_merges_lines_and_prioritizes_right_alignment() {
    let three = vec![
        LayoutNode::TextLine(make_text_line(
            0, "test", 10.0, 30.0, 20.0, 40.0, 10.0, 30.0,
        )),
        LayoutNode::TextLine(make_text_line(
            0, "test", 10.0, 20.0, 20.0, 30.0, 10.0, 20.0,
        )),
        LayoutNode::TextLine(make_text_line(
            0, "test", 10.0, 10.0, 20.0, 20.0, 10.0, 10.0,
        )),
    ];
    let merged = paragraph::process_paragraphs(three);
    assert_eq!(merged.len(), 1);
    assert!(matches!(merged[0], LayoutNode::Paragraph(_)));

    let right_aligned = vec![
        LayoutNode::TextLine(make_text_line(
            0, "short", 15.0, 20.0, 20.0, 30.0, 10.0, 20.0,
        )),
        LayoutNode::TextLine(make_text_line(
            0,
            "longer line",
            10.0,
            10.0,
            20.0,
            20.0,
            10.0,
            10.0,
        )),
    ];
    let out = paragraph::process_paragraphs(right_aligned);
    assert_eq!(out.len(), 1);
    match &out[0] {
        LayoutNode::Paragraph(p) => assert_eq!(p.alignment, Some(TextAlignment::Right)),
        other => panic!("expected Paragraph, got {other:?}"),
    }

    let heading_above = vec![
        LayoutNode::TextLine(TextLine::from_span(
            PageIndex::from_zero_based(0),
            make_bold_span("Section Heading", 44.0, 700.0, 180.0, 712.0, 10.0, 700.0),
        )),
        LayoutNode::TextLine(make_text_line(
            0,
            "First body line here",
            50.0,
            686.0,
            260.0,
            696.0,
            10.0,
            686.0,
        )),
        LayoutNode::TextLine(make_text_line(
            0,
            "Second body line here",
            50.0,
            674.0,
            240.0,
            684.0,
            10.0,
            674.0,
        )),
    ];
    let split = paragraph::process_paragraphs(heading_above);
    assert_eq!(split.len(), 2);
}

#[test]
fn content_filter_dedup_faux_bold_tiny_hidden_and_replacement_chars() {
    let mut dup = vec![
        make_styled_span("test", 10.0, 10.0, 20.0, 20.0, 10.0, 10.0),
        make_styled_span("test", 10.0, 10.0, 20.0, 20.0, 10.0, 10.0),
    ];
    filter::remove_same_spans(&mut dup);
    assert_eq!(dup.len(), 1);
    assert!(!dup[0].is_bold);

    let mut faux = vec![
        make_styled_span("Title", 10.0, 100.0, 50.0, 112.0, 12.0, 100.0),
        make_styled_span("Title", 10.3, 100.0, 50.3, 112.0, 12.0, 100.0),
    ];
    filter::remove_same_spans(&mut faux);
    assert_eq!(faux.len(), 1);
    assert!(faux[0].is_bold);

    let mut tiny = vec![
        make_styled_span(" ", 10.0, 10.0, 20.0, 10.0, 12.0, 10.0),
        make_styled_span("-", 20.0, 10.0, 30.0, 11.0, 12.0, 10.0),
        make_styled_span("ignore", 10.0, 10.0, 100.0, 10.05, 0.05, 10.0),
        make_styled_span("scaled", 10.0, 10.0, 100.0, 10.12, 0.12, 10.0),
        make_styled_span("Normal", 10.0, 10.0, 100.0, 22.0, 12.0, 10.0),
    ];
    filter::filter_tiny_text(&mut tiny);
    assert_eq!(tiny.len(), 3);

    let mut dec_images = vec![ImageBox {
        bbox: BBox::new(10.0, 10.0, 20.0, 20.0),
        pixel_width: 10,
        pixel_height: 10,
        area_ratio: 0.01,
        has_transparency: false,
        paint_order: Default::default(),
        object_slot: None,
        fingerprint: None,
        origin: opendataloader_rs::model::ImageOrigin::Embedded,
    }];
    filter::remove_text_decoration_images(
        &[make_styled_span("test", 10.0, 10.0, 20.0, 20.0, 10.0, 10.0)],
        &mut dec_images,
    );
    assert!(dec_images.is_empty());

    let mut rep = vec![make_styled_span(
        "\u{FFFD}\u{FFFD}\u{FFFD}Abcdefg",
        10.0,
        10.0,
        100.0,
        20.0,
        10.0,
        10.0,
    )];
    assert!((filter::measure_replacement_char_ratio(&rep) - 0.3).abs() < 1e-3);
    filter::replace_undefined_characters(&mut rep, "?");
    assert_eq!(rep[0].text, "???Abcdefg");

    let mut close = vec![
        make_styled_span("Hel", 10.0, 100.0, 30.0, 110.0, 10.0, 100.0),
        make_styled_span("lo", 30.0, 100.0, 45.0, 110.0, 10.0, 100.0),
        make_styled_span("far", 200.0, 100.0, 220.0, 110.0, 10.0, 100.0),
    ];
    filter::merge_close_spans(&mut close);
    assert_eq!(close.len(), 2);
    assert_eq!(close[0].text, "Hello");
    assert_eq!(close[1].text, "far");
}

#[test]
fn primitive_hidden_text_filters_low_contrast_and_preserves_ocr_and_dark_banner() {
    let mut white_on_white = make_raw_span("Secret", 50.0, 700.0, 100.0, 712.0, 12.0, 700.0);
    white_on_white.fill_color = Rgba::WHITE;
    white_on_white.paint_order = PaintOrder::new(3);
    let mut white_on_blue = make_raw_span("Banner", 50.0, 600.0, 120.0, 612.0, 12.0, 600.0);
    white_on_blue.fill_color = Rgba::WHITE;
    white_on_blue.paint_order = PaintOrder::new(3);
    let mut white_no_bg = make_raw_span("UnknownBg", 50.0, 200.0, 120.0, 212.0, 12.0, 200.0);
    white_no_bg.fill_color = Rgba::WHITE;
    white_no_bg.paint_order = PaintOrder::new(3);
    let mut transparent = make_raw_span("Ghost", 50.0, 500.0, 100.0, 512.0, 12.0, 500.0);
    transparent.fill_color = Rgba::TRANSPARENT;
    let visible = make_raw_span("Visible", 50.0, 400.0, 110.0, 412.0, 12.0, 400.0);
    let outside = make_raw_span("OutOfPage", 700.0, 400.0, 760.0, 412.0, 12.0, 400.0);

    let mut page = make_raw_page(
        0,
        600.0,
        800.0,
        vec![
            white_on_white,
            white_on_blue,
            white_no_bg,
            transparent,
            visible,
            outside,
        ],
    );
    let mut white_bg = make_filled_rect(40.0, 690.0, 200.0, 730.0, Rgba::WHITE);
    white_bg.paint_order = PaintOrder::new(1);
    let mut blue_bg = make_filled_rect(40.0, 590.0, 200.0, 630.0, Rgba::new(0, 40, 120, 255));
    blue_bg.paint_order = PaintOrder::new(2);
    page.rects.push(white_bg);
    page.rects.push(blue_bg);
    page.stats.visible_non_whitespace_chars = 20;

    let filtered = filter::filter_page(&page, &LayoutConfig::default());
    let texts: Vec<&str> = filtered.spans.iter().map(|s| s.text.as_str()).collect();
    assert_eq!(texts, vec!["Banner", "UnknownBg", "Visible"]);

    let mut ocr_span = make_raw_span(
        "Recognized OCR content line",
        50.0,
        700.0,
        300.0,
        712.0,
        12.0,
        700.0,
    );
    ocr_span.render_mode = TextRenderMode::Invisible;
    let mut ocr_page = make_raw_page(1, 600.0, 800.0, vec![ocr_span]);
    ocr_page.stats = PageStats {
        visible_non_whitespace_chars: 0,
        invisible_non_whitespace_chars: 60,
        ..PageStats::default()
    };
    let ocr_filtered = filter::filter_page(&ocr_page, &LayoutConfig::default());
    assert_eq!(ocr_filtered.spans.len(), 1);
    assert_eq!(ocr_filtered.spans[0].text, "Recognized OCR content line");
}

#[test]
fn link_binding_splits_spans_and_trims_outer_punctuation() {
    let mut line_node = make_text_line(
        0,
        "Open (https://example.com/iam).",
        50.0,
        700.0,
        205.0,
        712.0,
        11.0,
        700.0,
    );
    let link = make_link(77.0, 696.0, 198.0, 714.0, "https://example.com/iam");
    let mut lines = vec![line_node.clone()];
    line::bind_uri_links(&mut lines, &[link]);

    let linked: Vec<&str> = lines[0]
        .spans
        .iter()
        .filter(|s| s.uri.as_deref() == Some("https://example.com/iam"))
        .map(|s| s.text.as_str())
        .collect();
    assert_eq!(linked.concat(), "https://example.com/iam");

    line_node.spans[0].uri = None;
    let bad_scheme = make_link(50.0, 696.0, 205.0, 714.0, "javascript:alert(1)");
    let mut bad_lines = vec![line_node];
    line::bind_uri_links(&mut bad_lines, &[bad_scheme]);
    assert!(bad_lines[0].spans.iter().all(|s| s.uri.is_none()));
}

#[test]
fn parallel_analyze_document_preserves_page_order_and_determinism() {
    let span = |text: String, x0: f32, y0: f32| {
        make_raw_span(&text, x0, y0, x0 + 200.0, y0 + 12.0, 12.0, y0)
    };
    let pages = (0..6)
        .map(|i| {
            make_raw_page(
                i,
                600.0,
                800.0,
                vec![
                    span(format!("Page{i}-Left1"), 50.0, 480.0),
                    span(format!("Page{i}-Left2"), 50.0, 460.0),
                    span(format!("Page{i}-Right1"), 320.0, 480.0),
                    span(format!("Page{i}-Right2"), 320.0, 460.0),
                ],
            )
        })
        .collect();
    let doc = make_raw_document(pages);
    let seq_cfg = LayoutConfig {
        threads: 1,
        ..LayoutConfig::default()
    };
    let par_cfg = LayoutConfig {
        threads: 4,
        ..LayoutConfig::default()
    };

    let seq = analyze_document(&doc, &seq_cfg);
    let par = analyze_document(&doc, &par_cfg);
    assert_eq!(seq, par);
    for (idx, page) in par.pages.iter().enumerate() {
        assert_eq!(page.index.zero_based(), idx as u32);
        let joined: String = page
            .nodes
            .iter()
            .map(LayoutNode::text)
            .collect::<Vec<_>>()
            .join(" | ");
        assert!(
            joined.find(&format!("Page{idx}-Left2")).unwrap()
                < joined.find(&format!("Page{idx}-Right1")).unwrap()
        );
    }
}

#[test]
fn review_e07_background_image_and_tight_byline_preserve_local_two_column_order() {
    let page = PageIndex::from_zero_based(0);
    let bg_image = LayoutNode::Image(ImageNode {
        id: None,
        page,
        image: ImageBox {
            bbox: BBox::new(226.0, 90.0, 741.0, 772.0),
            pixel_width: 100,
            pixel_height: 100,
            area_ratio: 0.4,
            has_transparency: false,
            paint_order: PaintOrder(0),
            object_slot: None,
            fingerprint: None,
            origin: opendataloader_rs::model::ImageOrigin::Embedded,
        },
        alt_text: None,
        asset_file: None,
    });
    let lines = [
        ("BY ANDREW VAN DAM", 435.0, 699.1, 533.0, 710.3),
        ("In 2018 court ruled", 255.0, 650.0, 477.0, 698.6),
        ("Since then taxation grew", 255.0, 570.0, 477.0, 640.0),
        ("We first looked in NY", 255.0, 520.0, 477.0, 560.0),
        ("the rankings somehow", 491.0, 660.0, 713.0, 690.0),
        ("It is not that NY eager", 491.0, 580.0, 713.0, 650.0),
        ("In short NY required", 491.0, 520.0, 713.0, 570.0),
    ];
    let mut nodes = vec![
        bg_image,
        make_heading_node("Sports betting lead", 15.0, 257.0, 728.0, 710.0, 760.0, 1),
    ];
    for (t, l, b, r, top) in lines {
        nodes.push(make_line_node(t, l, b, r, top));
    }
    let ordered = sorted_texts(nodes);
    let left_end = ordered
        .iter()
        .position(|s| s.contains("We first looked in NY"))
        .unwrap();
    let right_start = ordered
        .iter()
        .position(|s| s.contains("the rankings somehow"))
        .unwrap();
    assert!(left_end < right_start, "order={ordered:?}");
}
