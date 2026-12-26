mod support;

use opendataloader_rs::{
    layout::{
        analyze_document, heading,
        table::{
            self, TableBordersCollection,
            bordered::{
                self, TableInputItem, TableProcessContext, check_neighbor_tables,
                detect_header_rows, detect_special_tables, merge_neighbor_tables,
                normalize_table_structure, process_table_borders,
            },
            cluster, grid, render_gfm_table, render_html_table,
        },
    },
    model::{
        BBox, HeaderScope, Heading, HeadingLevel, ImageBox, ImageNode, LayoutConfig, LayoutNode,
        NodeId, PageIndex, PaintOrder, Paragraph, Rgba, RotationDeg, SemanticLevel, StyledSpan,
        Table, TableCell, TableCellKind, TableMethod, TextLine, VectorLine,
    },
};
use support::mock_page::{
    make_bold_span, make_filled_rect, make_horizontal_line, make_raw_document, make_raw_page,
    make_raw_span, make_styled_span, make_text_line, make_vertical_line,
};

#[allow(clippy::too_many_arguments)]
fn build_regular_table(
    page: u32,
    left: f32,
    bottom: f32,
    right: f32,
    top: f32,
    rows: usize,
    cols: usize,
    id: Option<usize>,
) -> Table {
    let page_idx = PageIndex::from_zero_based(page);
    let col_w = (right - left) / cols as f32;
    let row_h = (top - bottom) / rows as f32;
    let mut cells = Vec::with_capacity(rows * cols);
    for r in 0..rows {
        let rt = top - r as f32 * row_h;
        let rb = rt - row_h;
        for c in 0..cols {
            let cl = left + c as f32 * col_w;
            let cr = cl + col_w;
            cells.push(TableCell::new(
                page_idx,
                r,
                c,
                1,
                1,
                BBox::new(cl, rb, cr, rt),
            ));
        }
    }
    let mut table = Table::from_cells(page_idx, rows, cols, cells).unwrap();
    table.id = id.map(NodeId);
    table
}

fn cell_para(page: u32, text: &str) -> LayoutNode {
    LayoutNode::Paragraph(Paragraph::from_line(make_text_line(
        page, text, 0.0, 0.0, 100.0, 10.0, 10.0, 0.0,
    )))
}

fn make_ctx<'a>(
    page: u32,
    config: &'a LayoutConfig,
    demote_one_cell: bool,
) -> TableProcessContext<'a> {
    TableProcessContext {
        page: PageIndex::from_zero_based(page),
        rects: &[],
        links: &[],
        config,
        demote_one_cell,
    }
}

fn build_grid_lines(xs: &[f32], ys: &[f32]) -> Vec<VectorLine> {
    let mut lines = Vec::new();
    let x_min = *xs.first().unwrap();
    let x_max = *xs.last().unwrap();
    let y_max = *ys.first().unwrap();
    let y_min = *ys.last().unwrap();
    for &y in ys {
        lines.push(make_horizontal_line(x_min, x_max, y, 0.8));
    }
    for &x in xs {
        lines.push(make_vertical_line(x, y_min, y_max, 0.8));
    }
    lines
}

#[test]
fn table_border_processor_splits_text_across_cells_and_places_image() {
    let config = LayoutConfig {
        table_inline_images: opendataloader_rs::model::TableInlineImagePolicy::KeepAll,
        ..LayoutConfig::default()
    };
    let mut col = TableBordersCollection::new();
    col.push_table(build_regular_table(
        0,
        10.0,
        10.0,
        30.0,
        30.0,
        2,
        2,
        Some(1),
    ));

    let items = vec![
        TableInputItem::Span(make_styled_span("test", 11.0, 21.0, 29.0, 29.0, 10.0, 21.0)),
        TableInputItem::Image(ImageNode {
            id: None,
            page: PageIndex::from_zero_based(0),
            image: ImageBox {
                bbox: BBox::new(11.0, 11.0, 19.0, 19.0),
                pixel_width: 32,
                pixel_height: 32,
                area_ratio: 0.01,
                has_transparency: false,
                paint_order: PaintOrder::default(),
                object_slot: None,
                fingerprint: None,
                origin: opendataloader_rs::model::ImageOrigin::Embedded,
            },
            alt_text: None,
            asset_file: None,
        }),
    ];
    let out = process_table_borders(items, &mut col, &make_ctx(0, &config, false));
    assert_eq!(out.emitted_nodes.len(), 1);
    let LayoutNode::Table(tbl) = &out.emitted_nodes[0] else {
        panic!("expected Table");
    };
    assert_eq!(tbl.cell_at(0, 0).unwrap().text(), "te");
    assert_eq!(tbl.cell_at(0, 1).unwrap().text(), "st");
    assert!(matches!(
        tbl.cell_at(1, 0).unwrap().contents.as_slice(),
        [LayoutNode::Image(_)]
    ));
}

#[test]
fn table_inline_image_policy_filters_small_icons_and_keeps_meaningful_figures() {
    use opendataloader_rs::model::{ImageOrigin, TableInlineImagePolicy};

    let make_items = || {
        vec![
            TableInputItem::Span(make_styled_span(
                "Item", 10.0, 110.0, 60.0, 125.0, 10.0, 110.0,
            )),
            TableInputItem::Span(make_styled_span(
                "Diagram", 110.0, 110.0, 180.0, 125.0, 10.0, 110.0,
            )),
            TableInputItem::Image(ImageNode {
                id: None,
                page: PageIndex::from_zero_based(0),
                image: ImageBox {
                    bbox: BBox::new(10.0, 10.0, 24.0, 24.0),
                    pixel_width: 24,
                    pixel_height: 24,
                    area_ratio: 0.001,
                    has_transparency: false,
                    paint_order: PaintOrder::default(),
                    object_slot: None,
                    fingerprint: None,
                    origin: ImageOrigin::Embedded,
                },
                alt_text: None,
                asset_file: None,
            }),
            TableInputItem::Image(ImageNode {
                id: None,
                page: PageIndex::from_zero_based(0),
                image: ImageBox {
                    bbox: BBox::new(110.0, 10.0, 190.0, 70.0),
                    pixel_width: 160,
                    pixel_height: 120,
                    area_ratio: 0.02,
                    has_transparency: false,
                    paint_order: PaintOrder::default(),
                    object_slot: None,
                    fingerprint: None,
                    origin: ImageOrigin::Embedded,
                },
                alt_text: None,
                asset_file: None,
            }),
        ]
    };

    let run = |policy: TableInlineImagePolicy| -> (bool, bool) {
        let config = LayoutConfig {
            table_inline_images: policy,
            ..LayoutConfig::default()
        };
        let mut col = TableBordersCollection::new();
        col.push_table(build_regular_table(
            0,
            0.0,
            0.0,
            200.0,
            160.0,
            2,
            2,
            Some(1),
        ));
        let out = process_table_borders(make_items(), &mut col, &make_ctx(0, &config, false));
        let LayoutNode::Table(tbl) = &out.emitted_nodes[0] else {
            panic!("expected Table");
        };
        let has_icon = !tbl.cell_at(1, 0).unwrap().contents.is_empty();
        let has_diagram = !tbl.cell_at(1, 1).unwrap().contents.is_empty();
        (has_icon, has_diagram)
    };

    assert_eq!(
        run(TableInlineImagePolicy::KeepMeaningfulOnly),
        (false, true)
    );
    assert_eq!(run(TableInlineImagePolicy::KeepAll), (true, true));
    assert_eq!(run(TableInlineImagePolicy::OmitInCells), (false, false));
}

#[test]
fn table_border_processor_check_neighbor_tables_links_across_pages() {
    let t1 = build_regular_table(0, 10.0, 10.0, 30.0, 30.0, 2, 2, Some(1));
    let t2 = build_regular_table(1, 10.0, 10.0, 30.0, 30.0, 2, 2, Some(2));
    let mut pages = vec![vec![LayoutNode::Table(t1)], vec![LayoutNode::Table(t2)]];
    check_neighbor_tables(&mut pages);

    let LayoutNode::Table(first) = &pages[0][0] else {
        panic!("expected first table");
    };
    let LayoutNode::Table(second) = &pages[1][0] else {
        panic!("expected second table");
    };
    assert_eq!(first.next_table_id, Some(NodeId(2)));
    assert_eq!(second.previous_table_id, Some(NodeId(1)));
}

#[test]
fn table_structure_normalizer_small_undersegmented_loss_and_text_block_guards() {
    let config = LayoutConfig::default();

    let mut small_col = TableBordersCollection::new();
    small_col.push_table(build_regular_table(
        0,
        10.0,
        10.0,
        110.0,
        70.0,
        2,
        2,
        Some(30),
    ));
    let small_items = vec![
        TableInputItem::Span(make_styled_span("r1c1", 15.0, 48.0, 45.0, 58.0, 10.0, 48.0)),
        TableInputItem::Span(make_styled_span("r1c2", 65.0, 48.0, 95.0, 58.0, 10.0, 48.0)),
        TableInputItem::Span(make_styled_span("r2c1", 15.0, 22.0, 45.0, 32.0, 10.0, 22.0)),
        TableInputItem::Span(make_styled_span("r2c2", 65.0, 22.0, 95.0, 32.0, 10.0, 22.0)),
    ];
    let small_out =
        process_table_borders(small_items, &mut small_col, &make_ctx(0, &config, false));
    let LayoutNode::Table(small_res) = &small_out.emitted_nodes[0] else {
        panic!("expected Table");
    };
    assert_eq!(small_res.row_count(), 2);
    assert_eq!(small_res.cell_at(0, 0).unwrap().text(), "r1c1");
    assert_eq!(small_res.cell_at(1, 1).unwrap().text(), "r2c2");

    let mut dense_col = TableBordersCollection::new();
    dense_col.push_table(build_regular_table(
        0,
        10.0,
        10.0,
        260.0,
        110.0,
        2,
        5,
        Some(40),
    ));
    let bottoms = [94.0, 84.0, 74.0, 64.0, 54.0, 44.0, 34.0, 24.0];
    let mut dense_items = Vec::new();
    for (r, &by) in bottoms.iter().enumerate() {
        for c in 0..5 {
            let lx = 15.0 + c as f32 * 50.0;
            dense_items.push(TableInputItem::Span(make_styled_span(
                &format!("r{}c{}", r + 1, c + 1),
                lx,
                by,
                lx + 25.0,
                by + 6.0,
                6.0,
                by,
            )));
        }
    }
    let dense_out =
        process_table_borders(dense_items, &mut dense_col, &make_ctx(0, &config, false));
    let LayoutNode::Table(dense_res) = &dense_out.emitted_nodes[0] else {
        panic!("expected rebuilt Table");
    };
    assert_eq!(dense_res.row_count(), 8);
    assert_eq!(dense_res.cell_at(0, 0).unwrap().text(), "r1c1");
    assert_eq!(dense_res.cell_at(2, 2).unwrap().text(), "r3c3");
    assert_eq!(dense_res.cell_at(7, 4).unwrap().text(), "r8c5");

    let mut orig_five = build_regular_table(0, 10.0, 10.0, 260.0, 110.0, 2, 5, Some(50));
    for r in 0..2 {
        for c in 0..5 {
            let cell = orig_five.cell_at_mut(r, c).unwrap();
            cell.contents.push(cell_para(0, &format!("orig-{r}-{c}")));
        }
    }
    let mut two_col_raw = Vec::new();
    for (r, &by) in bottoms.iter().enumerate() {
        two_col_raw.push(TableInputItem::Span(make_styled_span(
            &format!("left-{r}"),
            15.0,
            by,
            40.0,
            by + 6.0,
            6.0,
            by,
        )));
        two_col_raw.push(TableInputItem::Span(make_styled_span(
            &format!("mid-{r}"),
            65.0,
            by,
            90.0,
            by + 6.0,
            6.0,
            by,
        )));
    }
    let kept = normalize_table_structure(&two_col_raw, orig_five, &config);
    assert_eq!(kept.row_count(), 2);

    let mut one_cell = build_regular_table(0, 10.0, 10.0, 110.0, 50.0, 1, 1, Some(60));
    one_cell
        .cell_at_mut(0, 0)
        .unwrap()
        .contents
        .push(cell_para(0, "single cell text"));
    let raw_tb = vec![
        TableInputItem::Span(make_styled_span(
            "single cell text",
            15.0,
            20.0,
            90.0,
            30.0,
            10.0,
            20.0,
        )),
        TableInputItem::Span(make_styled_span(
            "more text",
            15.0,
            32.0,
            90.0,
            42.0,
            10.0,
            32.0,
        )),
    ];
    let norm_tb = normalize_table_structure(&raw_tb, one_cell, &config);
    assert!(norm_tb.is_text_block());
    assert_eq!(norm_tb.row_count(), 1);
}

#[test]
fn table_border_processor_depth_limit_and_nested_table() {
    let config = LayoutConfig::default();
    let mut col = TableBordersCollection::new();
    for depth in 0..14 {
        let inset = depth as f32 * 5.0;
        col.push_table(build_regular_table(
            0,
            10.0 + inset,
            10.0 + inset,
            300.0 - inset,
            300.0 - inset,
            2,
            2,
            Some(100 + depth),
        ));
    }
    let items = vec![TableInputItem::Span(make_styled_span(
        "deep content",
        100.0,
        100.0,
        140.0,
        110.0,
        10.0,
        100.0,
    ))];
    let out = process_table_borders(items, &mut col, &make_ctx(0, &config, false));
    assert_eq!(out.emitted_nodes.len(), 1);
    assert!(matches!(out.emitted_nodes[0], LayoutNode::Table(_)));
}

#[test]
fn table_header_scope_matches_upstream_rules() {
    let make_scope_table = |flags: &[&[bool]]| {
        let rows = flags.len();
        let cols = flags[0].len();
        let mut table = build_regular_table(
            0,
            0.0,
            400.0,
            cols as f32 * 50.0,
            520.0,
            rows,
            cols,
            Some(1),
        );
        for (r, row_flags) in flags.iter().enumerate() {
            for (c, &is_hdr) in row_flags.iter().enumerate() {
                table.cell_at_mut(r, c).unwrap().kind = if is_hdr {
                    TableCellKind::Header
                } else {
                    TableCellKind::Data
                };
            }
        }
        table
    };

    let t1 = make_scope_table(&[
        &[true, true, true],
        &[true, true, true],
        &[true, false, false],
    ]);
    assert_eq!(t1.header_scope(0, 0), HeaderScope::Both);
    assert_eq!(t1.header_scope(0, 1), HeaderScope::Column);
    assert_eq!(t1.header_scope(1, 0), HeaderScope::Column);
    assert_eq!(t1.header_scope(1, 2), HeaderScope::Column);
    assert_eq!(t1.header_scope(2, 0), HeaderScope::Row);

    let t2 = make_scope_table(&[&[true, false], &[true, false]]);
    assert_eq!(t2.header_scope(0, 0), HeaderScope::Row);
    assert_eq!(t2.header_scope(1, 0), HeaderScope::Row);

    let t3 = make_scope_table(&[&[true, true], &[false, true]]);
    assert_eq!(t3.header_scope(1, 1), HeaderScope::Both);
}

#[test]
fn special_table_processor_and_markdown_html_rendering() {
    let config = LayoutConfig::default();
    let nodes = vec![
        LayoutNode::TextLine(make_text_line(
            1, "수신", 10.0, 30.0, 40.0, 40.0, 10.0, 30.0,
        )),
        LayoutNode::TextLine(make_text_line(
            1, "경유", 10.0, 20.0, 40.0, 30.0, 10.0, 20.0,
        )),
        LayoutNode::TextLine(make_text_line(
            1,
            "제목: 테스트",
            10.0,
            10.0,
            90.0,
            20.0,
            10.0,
            10.0,
        )),
    ];
    let detected = detect_special_tables(nodes, &config);
    assert_eq!(detected.len(), 1);
    let LayoutNode::Table(special) = &detected[0] else {
        panic!("expected special Table");
    };
    assert_eq!(special.row_count(), 3);
    assert_eq!(special.col_count(), 2);
    let md = render_gfm_table(special);
    let md_lines: Vec<&str> = md.lines().collect();
    assert_eq!(md_lines[0].matches("수신").count(), 1, "{md}");
    assert_eq!(md_lines[2].matches("경유").count(), 1, "{md}");
    assert!(md_lines[3].contains("제목") && md_lines[3].contains("테스트"));

    let p0 = PageIndex::from_zero_based(0);
    let mut c00 = TableCell::new(p0, 0, 0, 1, 2, BBox::new(0.0, 20.0, 100.0, 40.0));
    c00.kind = TableCellKind::Header;
    c00.contents.push(cell_para(0, "A"));
    let mut c02 = TableCell::new(p0, 0, 2, 1, 1, BBox::new(100.0, 20.0, 150.0, 40.0));
    c02.kind = TableCellKind::Header;
    c02.contents.push(cell_para(0, "B"));
    let mut c10 = TableCell::new(p0, 1, 0, 1, 1, BBox::new(0.0, 0.0, 50.0, 20.0));
    c10.contents.push(cell_para(0, "C"));
    let mut c11 = TableCell::new(p0, 1, 1, 1, 1, BBox::new(50.0, 0.0, 100.0, 20.0));
    c11.contents.push(cell_para(0, "D"));
    let mut c12 = TableCell::new(p0, 1, 2, 1, 1, BBox::new(100.0, 0.0, 150.0, 20.0));
    c12.contents.push(cell_para(0, "E"));
    let col_tbl = Table::from_cells(p0, 2, 3, vec![c00, c02, c10, c11, c12]).unwrap();
    let col_md = render_gfm_table(&col_tbl);
    let col_lines: Vec<&str> = col_md.lines().collect();
    assert_eq!(col_lines[0].matches('A').count(), 1);
    assert_eq!(col_lines[1].matches("---").count(), 3);
    assert!(col_lines[2].contains('C') && col_lines[2].contains('D') && col_lines[2].contains('E'));
    let col_html = render_html_table(&col_tbl);
    assert!(col_html.contains("<th colspan=\"2\">A</th>"), "{col_html}");

    let mut r00 = TableCell::new(p0, 0, 0, 2, 1, BBox::new(0.0, 20.0, 50.0, 60.0));
    r00.kind = TableCellKind::Header;
    r00.contents.push(cell_para(0, "A"));
    let mut r01 = TableCell::new(p0, 0, 1, 1, 1, BBox::new(50.0, 40.0, 100.0, 60.0));
    r01.kind = TableCellKind::Header;
    r01.contents.push(cell_para(0, "B"));
    let mut r11 = TableCell::new(p0, 1, 1, 1, 1, BBox::new(50.0, 20.0, 100.0, 40.0));
    r11.contents.push(cell_para(0, "C"));
    let mut r20 = TableCell::new(p0, 2, 0, 1, 1, BBox::new(0.0, 0.0, 50.0, 20.0));
    r20.contents.push(cell_para(0, "D"));
    let mut r21 = TableCell::new(p0, 2, 1, 1, 1, BBox::new(50.0, 0.0, 100.0, 20.0));
    r21.contents.push(cell_para(0, "E"));
    let row_tbl = Table::from_cells(p0, 3, 2, vec![r00, r01, r11, r20, r21]).unwrap();
    let row_md = render_gfm_table(&row_tbl);
    let row_lines: Vec<&str> = row_md.lines().collect();
    assert_eq!(row_lines[2].matches('A').count(), 0, "{row_md}");
    assert!(row_lines[2].contains('C'));
    let row_html = render_html_table(&row_tbl);
    assert!(row_html.contains("<th rowspan=\"2\">A</th>"), "{row_html}");

    let mut simple = build_regular_table(0, 0.0, 0.0, 100.0, 40.0, 2, 2, None);
    simple
        .cell_at_mut(0, 0)
        .unwrap()
        .contents
        .push(cell_para(0, "H1"));
    simple
        .cell_at_mut(0, 1)
        .unwrap()
        .contents
        .push(cell_para(0, "H2"));
    simple
        .cell_at_mut(1, 0)
        .unwrap()
        .contents
        .push(cell_para(0, "V1"));
    simple
        .cell_at_mut(1, 1)
        .unwrap()
        .contents
        .push(cell_para(0, "V2"));
    let simple_md = render_gfm_table(&simple);
    assert_eq!(simple_md.lines().count(), 3);
    assert!(simple.is_simple_table());
}

#[test]
fn grid_handles_open_sides_pruning_invalid_l_shape_and_page_frame() {
    let page = PageIndex::from_zero_based(0);
    let page_box = BBox::new(0.0, 0.0, 595.0, 842.0);

    let open_side_lines = vec![
        make_horizontal_line(50.0, 350.0, 700.0, 0.8),
        make_horizontal_line(50.0, 350.0, 670.0, 0.8),
        make_horizontal_line(50.0, 350.0, 640.0, 0.8),
        make_vertical_line(150.0, 640.0, 700.0, 0.8),
        make_vertical_line(250.0, 640.0, 700.0, 0.8),
    ];
    let open_res = grid::detect_page_grids(page, page_box, &open_side_lines, &[false; 5]);
    assert_eq!(open_res.grids.len(), 1);
    assert_eq!(open_res.grids[0].table.row_count(), 2);
    assert_eq!(open_res.grids[0].table.col_count(), 3);

    let l_shape = vec![
        make_horizontal_line(50.0, 250.0, 700.0, 0.8),
        make_horizontal_line(50.0, 150.0, 640.0, 0.8),
        make_vertical_line(50.0, 640.0, 700.0, 0.8),
        make_vertical_line(150.0, 640.0, 700.0, 0.8),
        make_vertical_line(250.0, 670.0, 700.0, 0.8),
        make_horizontal_line(150.0, 250.0, 670.0, 0.8),
    ];
    let l_res = grid::detect_page_grids(page, page_box, &l_shape, &[false; 6]);
    assert!(l_res.grids.is_empty(), "L-shape must be rejected");

    let page_frame = build_grid_lines(&[10.0, 585.0], &[830.0, 12.0]);
    let frame_res = grid::detect_page_grids(page, page_box, &page_frame, &[false; 4]);
    assert!(
        frame_res.grids.is_empty(),
        "full-page frame must be ignored"
    );
}

#[test]
fn header_detection_handles_shading_zebra_guard_bold_and_double_rule() {
    let mut shaded_tbl = build_regular_table(0, 50.0, 500.0, 350.0, 600.0, 5, 3, Some(1));
    let gray = Rgba::new(220, 220, 220, 255);
    let rects = vec![
        make_filled_rect(50.0, 580.0, 350.0, 600.0, gray),
        make_filled_rect(50.0, 560.0, 350.0, 580.0, gray),
    ];
    detect_header_rows(&mut shaded_tbl, &[], &rects);
    assert!(shaded_tbl.rows[0].is_header_row && shaded_tbl.rows[1].is_header_row);
    assert!(!shaded_tbl.rows[2].is_header_row);

    let mut zebra_tbl = build_regular_table(0, 50.0, 500.0, 350.0, 600.0, 5, 3, Some(2));
    let zebra_rects = vec![
        make_filled_rect(50.0, 580.0, 350.0, 600.0, gray),
        make_filled_rect(50.0, 540.0, 350.0, 560.0, gray),
        make_filled_rect(50.0, 500.0, 350.0, 520.0, gray),
    ];
    detect_header_rows(&mut zebra_tbl, &[], &zebra_rects);
    assert!(!zebra_tbl.rows[0].is_header_row);
    for c in 0..3 {
        let span = make_bold_span(
            "Col",
            60.0 + c as f32 * 100.0,
            585.0,
            100.0 + c as f32 * 100.0,
            595.0,
            10.0,
            585.0,
        );
        zebra_tbl
            .cell_at_mut(0, c)
            .unwrap()
            .contents
            .push(LayoutNode::Paragraph(Paragraph::from_line(
                TextLine::from_span(PageIndex::from_zero_based(0), span),
            )));
    }
    for r in 1..5 {
        for c in 0..3 {
            let span = make_styled_span(
                "Val",
                60.0 + c as f32 * 100.0,
                585.0 - r as f32 * 20.0,
                100.0 + c as f32 * 100.0,
                595.0 - r as f32 * 20.0,
                10.0,
                585.0 - r as f32 * 20.0,
            );
            zebra_tbl
                .cell_at_mut(r, c)
                .unwrap()
                .contents
                .push(LayoutNode::Paragraph(Paragraph::from_line(
                    TextLine::from_span(PageIndex::from_zero_based(0), span),
                )));
        }
    }
    detect_header_rows(&mut zebra_tbl, &[], &zebra_rects);
    assert!(zebra_tbl.rows[0].is_header_row);
    assert!(!zebra_tbl.rows[1].is_header_row && !zebra_tbl.rows[2].is_header_row);

    let mut bold_tbl = build_regular_table(0, 50.0, 520.0, 350.0, 600.0, 4, 2, Some(3));
    for r in 0..4 {
        for c in 0..2 {
            let span = if r < 2 {
                make_bold_span(
                    "Header",
                    60.0,
                    585.0 - r as f32 * 20.0,
                    120.0,
                    595.0 - r as f32 * 20.0,
                    10.0,
                    585.0 - r as f32 * 20.0,
                )
            } else {
                make_styled_span(
                    "Value",
                    60.0,
                    585.0 - r as f32 * 20.0,
                    120.0,
                    595.0 - r as f32 * 20.0,
                    10.0,
                    585.0 - r as f32 * 20.0,
                )
            };
            bold_tbl
                .cell_at_mut(r, c)
                .unwrap()
                .contents
                .push(LayoutNode::Paragraph(Paragraph::from_line(
                    TextLine::from_span(PageIndex::from_zero_based(0), span),
                )));
        }
    }
    detect_header_rows(&mut bold_tbl, &[], &[]);
    assert!(bold_tbl.rows[0].is_header_row && bold_tbl.rows[1].is_header_row);
    assert!(!bold_tbl.rows[2].is_header_row);

    let mut dbl_tbl = build_regular_table(0, 50.0, 520.0, 350.0, 600.0, 4, 2, Some(4));
    detect_header_rows(&mut dbl_tbl, &[560.0], &[]);
    assert!(dbl_tbl.rows[0].is_header_row && dbl_tbl.rows[1].is_header_row);
    assert!(!dbl_tbl.rows[2].is_header_row);
}

#[test]
fn decorative_one_cell_box_is_demoted_to_body_paragraph() {
    let mut page = make_raw_page(
        0,
        595.0,
        842.0,
        vec![
            make_raw_span(
                "Intro paragraph above box.",
                72.0,
                740.0,
                260.0,
                751.0,
                11.0,
                740.0,
            ),
            make_raw_span(
                "Important callout note inside a border box.",
                84.0,
                680.0,
                340.0,
                691.0,
                11.0,
                680.0,
            ),
            make_raw_span(
                "Trailing paragraph below box.",
                72.0,
                620.0,
                260.0,
                631.0,
                11.0,
                620.0,
            ),
        ],
    );
    page.lines = build_grid_lines(&[72.0, 380.0], &[705.0, 665.0]);

    let doc = analyze_document(&make_raw_document(vec![page]), &LayoutConfig::default());
    let nodes = &doc.pages[0].nodes;
    assert!(!nodes.iter().any(|n| matches!(n, LayoutNode::Table(_))));
    assert!(
        nodes
            .iter()
            .any(|n| n.text().contains("Important callout note"))
    );
}

#[test]
fn three_line_table_and_borderless_cluster_table_and_negative_guardrails() {
    let page = PageIndex::from_zero_based(0);
    let page_box = BBox::new(0.0, 0.0, 595.0, 842.0);
    let empty_col = TableBordersCollection::new();

    let three_line_rules = vec![
        make_horizontal_line(60.0, 420.0, 700.0, 1.2),
        make_horizontal_line(180.0, 410.0, 678.0, 0.6),
        make_horizontal_line(60.0, 420.0, 658.0, 0.8),
        make_horizontal_line(60.0, 420.0, 610.0, 1.2),
    ];
    let three_line_spans = vec![
        make_bold_span("Metric", 70.0, 684.0, 110.0, 694.0, 10.0, 684.0),
        make_bold_span("FY2024", 265.0, 684.0, 315.0, 694.0, 10.0, 684.0),
        make_bold_span("Q1", 210.0, 664.0, 230.0, 674.0, 10.0, 664.0),
        make_bold_span("Q2", 340.0, 664.0, 360.0, 674.0, 10.0, 664.0),
        make_styled_span("Revenue", 70.0, 640.0, 120.0, 650.0, 10.0, 640.0),
        make_styled_span("120.5", 205.0, 640.0, 235.0, 650.0, 10.0, 640.0),
        make_styled_span("135.2", 335.0, 640.0, 365.0, 650.0, 10.0, 640.0),
        make_styled_span("Profit", 70.0, 620.0, 105.0, 630.0, 10.0, 620.0),
        make_styled_span("32.1", 210.0, 620.0, 235.0, 630.0, 10.0, 620.0),
        make_styled_span("38.4", 340.0, 620.0, 365.0, 630.0, 10.0, 620.0),
    ];
    let ruled = cluster::detect_horizontal_rule_tables(
        page,
        page_box,
        &three_line_spans,
        &three_line_rules,
        &[false; 4],
        &empty_col,
    );
    assert_eq!(ruled.len(), 1);
    assert_eq!(ruled[0].table.row_count(), 4);
    assert_eq!(ruled[0].table.col_count(), 3);
    assert_eq!(ruled[0].table.cell_at(0, 0).unwrap().row_span, 2);
    assert_eq!(ruled[0].table.cell_at(0, 1).unwrap().col_span, 2);

    let borderless_spans = vec![
        make_bold_span("Name", 60.0, 700.0, 95.0, 710.0, 10.0, 700.0),
        make_bold_span("Dept", 180.0, 700.0, 210.0, 710.0, 10.0, 700.0),
        make_bold_span("Score", 300.0, 700.0, 335.0, 710.0, 10.0, 700.0),
        make_styled_span("Alice", 60.0, 682.0, 90.0, 692.0, 10.0, 682.0),
        make_styled_span("Eng", 180.0, 682.0, 205.0, 692.0, 10.0, 682.0),
        make_styled_span("98.5", 305.0, 682.0, 330.0, 692.0, 10.0, 682.0),
        make_styled_span("Bob", 60.0, 664.0, 82.0, 674.0, 10.0, 664.0),
        make_styled_span("Ops", 180.0, 664.0, 205.0, 674.0, 10.0, 664.0),
        make_styled_span("91.0", 305.0, 664.0, 330.0, 674.0, 10.0, 664.0),
    ];
    let clustered = cluster::detect_cluster_tables(page, page_box, &borderless_spans, &empty_col);
    assert_eq!(clustered.len(), 1);
    assert_eq!(clustered[0].table.row_count(), 3);
    assert_eq!(clustered[0].table.col_count(), 3);

    let two_col_prose: Vec<StyledSpan> = (0..5)
        .flat_map(|i| {
            let y = 700.0 - i as f32 * 14.0;
            [
                make_styled_span(
                    "The coastal survey records deep layers of sand and clay over decades.",
                    50.0,
                    y,
                    270.0,
                    y + 10.0,
                    10.0,
                    y,
                ),
                make_styled_span(
                    "Meanwhile wind shaped the dunes along the eastern shoreline every winter.",
                    310.0,
                    y,
                    540.0,
                    y + 10.0,
                    10.0,
                    y,
                ),
            ]
        })
        .collect();
    assert!(
        cluster::detect_cluster_tables(page, page_box, &two_col_prose, &empty_col).is_empty(),
        "two-column prose must not be misclassified as a table"
    );

    let two_col_list: Vec<StyledSpan> = (1..=4)
        .flat_map(|i| {
            let y = 700.0 - i as f32 * 16.0;
            [
                make_styled_span(&format!("{i}."), 50.0, y, 62.0, y + 10.0, 10.0, y),
                make_styled_span(
                    "Verify every step carefully before continuing.",
                    82.0,
                    y,
                    290.0,
                    y + 10.0,
                    10.0,
                    y,
                ),
            ]
        })
        .collect();
    assert!(
        cluster::detect_cluster_tables(page, page_box, &two_col_list, &empty_col).is_empty(),
        "numbered list must not be misclassified as a 2-column table"
    );
}

#[test]
fn cross_page_continuation_merge_deduplicates_header_across_three_pages() {
    let build_page_table = |page: u32, id: usize, rows_data: &[(&str, &str)]| {
        let mut tbl = build_regular_table(
            page,
            50.0,
            500.0,
            350.0,
            620.0,
            rows_data.len(),
            2,
            Some(id),
        );
        tbl.rows[0].is_header_row = true;
        tbl.cell_at_mut(0, 0).unwrap().kind = TableCellKind::Header;
        tbl.cell_at_mut(0, 1).unwrap().kind = TableCellKind::Header;
        for (r, &(c0, c1)) in rows_data.iter().enumerate() {
            tbl.cell_at_mut(r, 0)
                .unwrap()
                .contents
                .push(cell_para(page, c0));
            tbl.cell_at_mut(r, 1)
                .unwrap()
                .contents
                .push(cell_para(page, c1));
        }
        tbl
    };

    let mut pages = vec![
        vec![LayoutNode::Table(build_page_table(
            0,
            1,
            &[("Item", "Amount"), ("A", "10"), ("B", "20")],
        ))],
        vec![LayoutNode::Table(build_page_table(
            1,
            2,
            &[("Item", "Amount"), ("C", "30"), ("D", "40")],
        ))],
        vec![LayoutNode::Table(build_page_table(
            2,
            3,
            &[("Item", "Amount"), ("E", "50")],
        ))],
    ];
    check_neighbor_tables(&mut pages);
    heading::detect_levels(&mut pages);
    if let LayoutNode::Table(t1) = &pages[0][0] {
        assert_eq!(t1.level, Some(SemanticLevel::Depth(1)));
    }
    if let LayoutNode::Table(t2) = &pages[1][0] {
        assert_eq!(t2.level, Some(SemanticLevel::Depth(1)));
    }

    merge_neighbor_tables(&mut pages);
    assert_eq!(pages[0].len(), 1);
    assert!(pages[1].is_empty());
    assert!(pages[2].is_empty());
    let LayoutNode::Table(merged) = &pages[0][0] else {
        panic!("expected merged table");
    };
    assert_eq!(merged.page, PageIndex::from_zero_based(0));
    assert_eq!(merged.end_page, PageIndex::from_zero_based(2));
    assert_eq!(merged.row_count(), 6);
    assert_eq!(merged.cell_at(0, 0).unwrap().text(), "Item");
    assert_eq!(merged.cell_at(3, 0).unwrap().text(), "C");
    assert_eq!(merged.cell_at(5, 0).unwrap().text(), "E");
    assert_eq!(merged.text().matches("Item").count(), 1);

    let mut layout = opendataloader_rs::model::LayoutDocument {
        page_count: 3,
        has_encoding_issues: false,
        pages: pages
            .into_iter()
            .enumerate()
            .map(|(i, nodes)| opendataloader_rs::model::LayoutPage {
                index: PageIndex::from_zero_based(i as u32),
                nodes,
                media_box: BBox::new(0.0, 0.0, 595.0, 842.0),
                headers_footers: Vec::new(),
                stats: Default::default(),
                hidden_text: Default::default(),
                has_dense_math: false,
            })
            .collect(),
    };
    let LayoutNode::Paragraph(title) = cell_para(0, "Table III-A. Region summary") else {
        unreachable!("expected a title paragraph")
    };
    layout.pages[0].nodes.insert(
        0,
        LayoutNode::Heading(Heading::from_paragraph(
            title,
            HeadingLevel::new(2).unwrap(),
        )),
    );
    for table_mode in [
        opendataloader_rs::TableRenderMode::AlwaysGfm,
        opendataloader_rs::TableRenderMode::AlwaysHtml,
    ] {
        let config = opendataloader_rs::MarkdownConfig {
            table_mode,
            collect_index: true,
            ..Default::default()
        };
        let indexed = opendataloader_rs::render_document(&layout, &config);
        let original = opendataloader_rs::render_document(
            &layout,
            &opendataloader_rs::MarkdownConfig {
                collect_index: false,
                ..config
            },
        );
        assert_eq!(indexed.combined_markdown(), original.combined_markdown());
        let lines = indexed.pages[0].markdown.lines().collect::<Vec<_>>();
        let page_index = indexed.pages[0].index.as_ref().unwrap();
        let heading = &page_index.headings[0];
        assert_eq!(heading.level, 2);
        assert_eq!(heading.line, 1);
        assert_eq!(heading.text, "Table III-A. Region summary");
        let table = &page_index.tables[0];
        assert_eq!(
            table.caption.as_deref(),
            Some("Table III-A. Region summary")
        );
        assert_eq!(table.start_line, 3);
        assert_eq!(table.end_line, lines.len());
        assert_eq!(table.continuation.len(), 2);
        for (&(page, start, end), (page_num, first, last)) in table
            .continuation
            .iter()
            .zip([(2, "C", "D"), (3, "E", "E")])
        {
            assert_eq!(page.one_based(), page_num);
            assert!(lines[start - 1].contains(first));
            assert!(lines[end - 1].contains(last));
        }
    }

    let cluster_cfg = LayoutConfig {
        table_method: TableMethod::Cluster,
        ..LayoutConfig::default()
    };
    let raw_page = make_raw_page(
        0,
        595.0,
        842.0,
        vec![
            make_raw_span("ColA", 60.0, 700.0, 95.0, 710.0, 10.0, 700.0),
            make_raw_span("ColB", 180.0, 700.0, 215.0, 710.0, 10.0, 700.0),
            make_raw_span("ColC", 300.0, 700.0, 335.0, 710.0, 10.0, 700.0),
            make_raw_span("v1", 60.0, 682.0, 80.0, 692.0, 10.0, 682.0),
            make_raw_span("v2", 180.0, 682.0, 200.0, 692.0, 10.0, 682.0),
            make_raw_span("v3", 300.0, 682.0, 320.0, 692.0, 10.0, 682.0),
        ],
    );
    let analyzed = analyze_document(&make_raw_document(vec![raw_page]), &cluster_cfg);
    assert!(
        analyzed.pages[0]
            .nodes
            .iter()
            .any(|n| matches!(n, LayoutNode::Table(t) if t.is_borderless))
    );
    let _ = bordered::remap_table_ids;
    let _ = table::find_single_table_cell_for_bbox;
}

fn fill_two_col_rows(table: &mut Table, rows: &[(&str, &str)]) {
    let p = table.page.zero_based();
    for (r, &(a, b)) in rows.iter().enumerate() {
        table
            .cell_at_mut(r, 0)
            .unwrap()
            .contents
            .push(cell_para(p, a));
        table
            .cell_at_mut(r, 1)
            .unwrap()
            .contents
            .push(cell_para(p, b));
    }
}

#[test]
fn review_s01_s02_s04_s05_continuation_stability_guards_geometry_and_zero_header() {
    let a = build_regular_table(0, 50.0, 500.0, 250.0, 560.0, 2, 2, Some(1));
    let b = build_regular_table(1, 50.0, 650.0, 250.0, 710.0, 2, 2, Some(2));
    let c = build_regular_table(1, 50.0, 100.0, 350.0, 160.0, 2, 2, Some(3));
    let d = build_regular_table(2, 50.0, 650.0, 350.0, 710.0, 2, 2, Some(4));
    let mut chain_pages = vec![
        vec![LayoutNode::Table(a)],
        vec![
            LayoutNode::Table(b),
            cell_para(1, "New section"),
            LayoutNode::Table(c),
        ],
        vec![LayoutNode::Table(d)],
    ];
    check_neighbor_tables(&mut chain_pages);
    merge_neighbor_tables(&mut chain_pages);
    let LayoutNode::Table(merged_b) = &chain_pages[1][1] else {
        panic!("expected merged second table chain");
    };
    assert_eq!(merged_b.row_count(), 4);
    assert!(merged_b.verify_topology());
    assert_eq!(merged_b.page_segments.len(), 2);
    assert_eq!(merged_b.y_coords.len(), merged_b.row_count() + 1);
    assert!((merged_b.row_bottom(3) - 650.0).abs() < 0.1);
    assert_eq!(merged_b.row_page(3), Some(PageIndex::from_zero_based(2)));

    let p0 = build_regular_table(0, 50.0, 500.0, 250.0, 560.0, 2, 2, Some(10));
    let p2 = build_regular_table(2, 50.0, 600.0, 250.0, 660.0, 2, 2, Some(11));
    let mut noncontig = vec![vec![LayoutNode::Table(p0)], vec![LayoutNode::Table(p2)]];
    check_neighbor_tables(&mut noncontig);
    let LayoutNode::Table(first_nc) = &noncontig[0][0] else {
        panic!("expected table");
    };
    assert_eq!(first_nc.next_table_id, None);

    let mut emp = build_regular_table(0, 50.0, 650.0, 250.0, 710.0, 2, 2, Some(20));
    let mut prod = build_regular_table(1, 50.0, 650.0, 250.0, 710.0, 2, 2, Some(21));
    fill_two_col_rows(&mut emp, &[("Employee", "Salary"), ("Alice", "100")]);
    fill_two_col_rows(&mut prod, &[("Product", "Stock"), ("Widget", "500")]);
    let mut unrelated = vec![vec![LayoutNode::Table(emp)], vec![LayoutNode::Table(prod)]];
    check_neighbor_tables(&mut unrelated);
    merge_neighbor_tables(&mut unrelated);
    assert_eq!(unrelated[1].len(), 1);

    let mut no_hdr = build_regular_table(0, 50.0, 500.0, 250.0, 560.0, 2, 2, Some(30));
    fill_two_col_rows(&mut no_hdr, &[("A", "10"), ("B", "20")]);
    detect_header_rows(&mut no_hdr, &[], &[]);
    assert!(!no_hdr.rows[0].is_header_row);

    let mut data_a = build_regular_table(0, 50.0, 500.0, 250.0, 560.0, 2, 2, Some(31));
    let mut data_b = build_regular_table(1, 50.0, 600.0, 250.0, 660.0, 2, 2, Some(32));
    fill_two_col_rows(&mut data_a, &[("A", "10"), ("B", "20")]);
    fill_two_col_rows(&mut data_b, &[("A", "10"), ("C", "30")]);
    let mut data_pages = vec![
        vec![LayoutNode::Table(data_a)],
        vec![LayoutNode::Table(data_b)],
    ];
    check_neighbor_tables(&mut data_pages);
    merge_neighbor_tables(&mut data_pages);
    let LayoutNode::Table(merged_data) = &data_pages[0][0] else {
        panic!("expected merged data table");
    };
    assert_eq!(merged_data.row_count(), 4);
}

#[test]
fn review_s03_s07_s08_cell_line_art_grouped_ruled_rows_and_chart_caption_exclusion() {
    let config = LayoutConfig::default();
    let mut col = TableBordersCollection::new();
    col.push_table(build_regular_table(
        0,
        50.0,
        500.0,
        250.0,
        560.0,
        2,
        2,
        Some(1),
    ));
    let out = process_table_borders(
        vec![
            TableInputItem::Span(make_styled_span(
                "Label", 55.0, 535.0, 80.0, 545.0, 10.0, 535.0,
            )),
            TableInputItem::LineArt(BBox::new(65.0, 506.0, 90.0, 521.0)),
        ],
        &mut col,
        &make_ctx(0, &config, true),
    );
    let LayoutNode::Table(vec_tbl) = &out.emitted_nodes[0] else {
        panic!("expected table");
    };
    assert!(
        vec_tbl
            .cells
            .iter()
            .flat_map(|c| &c.contents)
            .any(|n| matches!(n, LayoutNode::LineArt(_)))
    );

    let mut page = make_raw_page(
        0,
        595.0,
        842.0,
        vec![
            make_raw_span(
                "图表 9：年度汇总指标",
                50.0,
                742.0,
                220.0,
                752.0,
                10.0,
                742.0,
            ),
            make_raw_span("区域", 55.0, 718.0, 80.0, 728.0, 10.0, 718.0),
            make_raw_span("指标名称", 130.0, 718.0, 185.0, 728.0, 10.0, 718.0),
            make_raw_span("本期总额(万元)", 240.0, 718.0, 320.0, 728.0, 10.0, 718.0),
            make_raw_span("华东", 55.0, 686.0, 80.0, 696.0, 10.0, 686.0),
            make_raw_span("营业收入", 130.0, 694.0, 175.0, 704.0, 10.0, 694.0),
            make_raw_span("7,655", 268.0, 694.0, 298.0, 704.0, 10.0, 694.0),
            make_raw_span("YOY(%)", 130.0, 676.0, 172.0, 686.0, 10.0, 676.0),
            make_raw_span("16.3", 272.0, 676.0, 295.0, 686.0, 10.0, 676.0),
            make_raw_span("华北", 55.0, 650.0, 80.0, 660.0, 10.0, 650.0),
            make_raw_span("归母净利", 130.0, 650.0, 175.0, 660.0, 10.0, 650.0),
            make_raw_span("2,188", 268.0, 650.0, 298.0, 660.0, 10.0, 650.0),
        ],
    );
    page.lines = vec![
        make_horizontal_line(45.0, 340.0, 758.0, 0.8),
        make_horizontal_line(45.0, 340.0, 735.0, 0.8),
        make_horizontal_line(45.0, 340.0, 712.0, 0.8),
        make_horizontal_line(45.0, 340.0, 668.0, 0.8),
        make_horizontal_line(45.0, 340.0, 642.0, 0.8),
    ];
    let doc = analyze_document(&make_raw_document(vec![page]), &config);
    let tbl = doc.pages[0]
        .nodes
        .iter()
        .find_map(|n| match n {
            LayoutNode::Table(t) => Some(t),
            _ => None,
        })
        .expect("expected grouped ruled table");
    assert_eq!((tbl.row_count(), tbl.col_count()), (4, 3));
    assert!(!tbl.text().contains("图表 9"));
    assert_eq!(tbl.cell_at(0, 2).unwrap().text(), "本期总额(万元)");
    assert_eq!(tbl.cell_at(1, 0).unwrap().row_span, 2);
    assert_eq!(tbl.cell_at(1, 0).unwrap().text(), "华东");
    assert_eq!(tbl.cell_at(2, 1).unwrap().text(), "YOY(%)");
}

#[test]
fn review_s06_plot_grid_and_bar_chart_labels_are_not_tables() {
    let mut plot_page = make_raw_page(
        0,
        595.0,
        842.0,
        vec![
            make_raw_span("0", 79.0, 538.0, 82.0, 545.0, 6.0, 538.0),
            make_raw_span("1", 119.0, 538.0, 122.0, 545.0, 6.0, 538.0),
            make_raw_span("2", 159.0, 538.0, 162.0, 545.0, 6.0, 538.0),
            make_raw_span("3", 199.0, 538.0, 202.0, 545.0, 6.0, 538.0),
            make_raw_span("IRA K=128", 145.0, 695.0, 195.0, 702.0, 6.0, 695.0),
            make_raw_span(
                "Fig. 4. Simulation results.",
                80.0,
                515.0,
                210.0,
                524.0,
                8.0,
                515.0,
            ),
        ],
    );
    plot_page.lines = build_grid_lines(&[80.0, 120.0, 160.0, 200.0], &[710.0, 650.0, 590.0, 550.0]);
    let plot_doc = analyze_document(
        &make_raw_document(vec![plot_page]),
        &LayoutConfig::default(),
    );
    assert!(
        !plot_doc.pages[0]
            .nodes
            .iter()
            .any(|n| matches!(n, LayoutNode::Table(_)))
    );

    let mut bar_page = make_raw_page(
        0,
        595.0,
        842.0,
        vec![
            make_raw_span("图23：季度交易数量", 40.0, 610.0, 180.0, 620.0, 10.0, 610.0),
            make_raw_span("31", 140.0, 540.0, 152.0, 550.0, 10.0, 540.0),
            make_raw_span("33", 280.0, 540.0, 292.0, 550.0, 10.0, 540.0),
            make_raw_span("15", 210.0, 505.0, 222.0, 515.0, 10.0, 505.0),
            make_raw_span("22", 360.0, 505.0, 372.0, 515.0, 10.0, 505.0),
        ],
    );
    bar_page.lines = vec![
        make_horizontal_line(40.0, 480.0, 560.0, 0.5),
        make_horizontal_line(40.0, 480.0, 525.0, 0.5),
        make_horizontal_line(40.0, 480.0, 490.0, 0.5),
    ];
    let blue = Rgba::new(70, 130, 180, 255);
    bar_page.rects = vec![
        make_filled_rect(138.0, 460.0, 154.0, 580.0, blue),
        make_filled_rect(208.0, 460.0, 224.0, 580.0, blue),
        make_filled_rect(278.0, 460.0, 294.0, 580.0, blue),
        make_filled_rect(358.0, 460.0, 374.0, 580.0, blue),
    ];
    let bar_doc = analyze_document(&make_raw_document(vec![bar_page]), &LayoutConfig::default());
    assert!(
        !bar_doc.pages[0]
            .nodes
            .iter()
            .any(|n| matches!(n, LayoutNode::Table(_)))
    );
}

#[test]
fn review_e01_coarse_data_row_splits_while_preserving_merged_headers() {
    let mut page = make_raw_page(
        0,
        612.0,
        792.0,
        vec![
            make_raw_span("Period", 58.0, 680.0, 95.0, 690.0, 8.0, 682.0),
            make_raw_span("Employment", 170.0, 702.0, 240.0, 712.0, 8.0, 704.0),
            make_raw_span("Total", 145.0, 672.0, 175.0, 682.0, 8.0, 674.0),
            make_raw_span("Men", 225.0, 672.0, 250.0, 682.0, 8.0, 674.0),
            make_raw_span("1996", 58.0, 646.0, 85.0, 654.0, 7.0, 648.0),
            make_raw_span("200,591", 145.0, 646.0, 185.0, 654.0, 7.0, 648.0),
            make_raw_span("64,897", 225.0, 646.0, 260.0, 654.0, 7.0, 648.0),
            make_raw_span("1997", 58.0, 636.0, 85.0, 644.0, 7.0, 638.0),
            make_raw_span("203,133", 145.0, 636.0, 185.0, 644.0, 7.0, 638.0),
            make_raw_span("66,284", 225.0, 636.0, 260.0, 644.0, 7.0, 638.0),
            make_raw_span("1998", 58.0, 626.0, 85.0, 634.0, 7.0, 628.0),
            make_raw_span("205,220", 145.0, 626.0, 185.0, 634.0, 7.0, 628.0),
            make_raw_span("67,135", 225.0, 626.0, 260.0, 634.0, 7.0, 628.0),
            make_raw_span("1999", 58.0, 616.0, 85.0, 624.0, 7.0, 618.0),
            make_raw_span("207,753", 145.0, 616.0, 185.0, 624.0, 7.0, 618.0),
            make_raw_span("67,761", 225.0, 616.0, 260.0, 624.0, 7.0, 618.0),
        ],
    );
    page.lines = vec![
        make_horizontal_line(50.0, 290.0, 720.0, 0.8),
        make_horizontal_line(130.0, 290.0, 696.0, 0.8),
        make_horizontal_line(50.0, 290.0, 662.0, 2.2),
        make_horizontal_line(50.0, 290.0, 608.0, 0.8),
        make_vertical_line(50.0, 608.0, 720.0, 0.8),
        make_vertical_line(130.0, 608.0, 720.0, 0.8),
        make_vertical_line(210.0, 608.0, 696.0, 0.8),
        make_vertical_line(290.0, 608.0, 720.0, 0.8),
    ];
    let doc = analyze_document(&make_raw_document(vec![page]), &LayoutConfig::default());
    let tbl = doc.pages[0]
        .nodes
        .iter()
        .find_map(|n| match n {
            LayoutNode::Table(t) => Some(t),
            _ => None,
        })
        .expect("expected split statistical table");
    assert_eq!((tbl.row_count(), tbl.col_count()), (6, 3));
    assert!(tbl.verify_topology());
    assert_eq!(tbl.cell_at(0, 0).unwrap().row_span, 2);
    assert_eq!(tbl.cell_at(0, 1).unwrap().col_span, 2);
    assert_eq!(tbl.cell_at(2, 1).unwrap().text(), "200,591");
    assert_eq!(tbl.cell_at(3, 1).unwrap().text(), "203,133");
}

#[test]
fn review_e02_diagonal_watermark_and_inverted_geometry_guards() {
    let mut bad = build_regular_table(0, 50.0, 500.0, 250.0, 560.0, 2, 2, Some(1));
    bad.y_coords = vec![560.0, 510.0, 530.0];
    assert!(!bad.verify_geometry());
    assert!(!bad.verify_topology());

    let mut watermark = make_raw_span("Sample", 120.0, 380.0, 320.0, 720.0, 120.0, 420.0);
    watermark.rotation = RotationDeg::normalized(45.0);
    let mut page = make_raw_page(
        0,
        792.0,
        612.0,
        vec![
            make_raw_span("Action", 40.0, 540.0, 85.0, 550.0, 9.0, 542.0),
            make_raw_span("Qty", 200.0, 540.0, 225.0, 550.0, 9.0, 542.0),
            make_raw_span("Amount", 360.0, 540.0, 405.0, 550.0, 9.0, 542.0),
            make_raw_span("SELL", 40.0, 515.0, 70.0, 525.0, 9.0, 517.0),
            make_raw_span("100.0", 200.0, 515.0, 232.0, 525.0, 9.0, 517.0),
            make_raw_span("1,000.00", 360.0, 515.0, 408.0, 525.0, 9.0, 517.0),
            make_raw_span("SELL", 40.0, 495.0, 70.0, 505.0, 9.0, 497.0),
            make_raw_span("200.0", 200.0, 495.0, 232.0, 505.0, 9.0, 497.0),
            make_raw_span("2,000.00", 360.0, 495.0, 408.0, 505.0, 9.0, 497.0),
            watermark,
        ],
    );
    page.lines = vec![
        make_horizontal_line(35.0, 420.0, 555.0, 0.8),
        make_horizontal_line(35.0, 420.0, 533.0, 0.8),
        make_horizontal_line(35.0, 420.0, 488.0, 0.8),
    ];
    let doc = analyze_document(&make_raw_document(vec![page]), &LayoutConfig::default());
    let tbl = doc.pages[0]
        .nodes
        .iter()
        .find_map(|n| match n {
            LayoutNode::Table(t) => Some(t),
            _ => None,
        })
        .expect("expected statement table");
    assert!(tbl.verify_topology());
    for r in 0..tbl.row_count() {
        assert!(tbl.row_top(r) >= tbl.row_bottom(r));
    }
    assert!(!tbl.text().contains("Sample"));
}

fn spans_from_tuples(items: &[(&str, f32, f32, f32, f32, f32, f32)]) -> Vec<StyledSpan> {
    items
        .iter()
        .map(|&(t, l, b, r, top, fs, base)| make_styled_span(t, l, b, r, top, fs, base))
        .collect()
}

#[test]
fn review_e04_numbered_code_listing_is_rejected() {
    let page = PageIndex::from_zero_based(0);
    let empty_col = TableBordersCollection::new();
    let code_lines = vec![
        make_horizontal_line(70.0, 520.0, 750.0, 0.5),
        make_horizontal_line(70.0, 520.0, 690.0, 0.5),
        make_horizontal_line(70.0, 520.0, 630.0, 0.5),
    ];
    let rows = [
        (715.0_f32, 1, "erl -sync log all"),
        (700.0, 2, "erl -sync log none"),
        (665.0, 1, "sync:log(all);"),
        (650.0, 2, "sync:log(none);"),
        (635.0, 3, "sync:log([errors, warnings]);"),
    ];
    let mut spans = Vec::new();
    for (y, num, code) in rows {
        spans.push(make_styled_span(
            &num.to_string(),
            82.0,
            y,
            88.0,
            y + 10.0,
            10.0,
            y,
        ));
        let mut s = make_styled_span(code, 102.0, y, 250.0, y + 10.0, 10.0, y);
        s.is_monospace = true;
        spans.push(s);
    }
    let page_box = BBox::new(0.0, 0.0, 595.0, 842.0);
    assert!(
        cluster::detect_horizontal_rule_tables(
            page,
            page_box,
            &spans,
            &code_lines,
            &[false; 3],
            &empty_col,
        )
        .is_empty()
    );
}

#[test]
fn review_e04_wide_newspaper_and_formula_fragment_are_rejected() {
    let page = PageIndex::from_zero_based(0);
    let empty_col = TableBordersCollection::new();
    let wide_news: Vec<StyledSpan> = (0..5)
        .flat_map(|i| {
            let y = 650.0 - i as f32 * 14.0;
            spans_from_tuples(&[
                (
                    "My husband and I enjoy sharing",
                    50.0,
                    y,
                    210.0,
                    y + 10.0,
                    10.0,
                    y,
                ),
                (
                    "Sports betting taxation quadrupled across states.",
                    255.0,
                    y,
                    710.0,
                    y + 10.0,
                    10.0,
                    y,
                ),
                (
                    "Developers of medical therapies stay hopeful.",
                    755.0,
                    y,
                    916.0,
                    y + 10.0,
                    10.0,
                    y,
                ),
            ])
        })
        .collect();
    let news_box = BBox::new(0.0, 0.0, 960.0, 1650.0);
    assert!(cluster::detect_cluster_tables(page, news_box, &wide_news, &empty_col).is_empty());

    let mut n_var = make_styled_span("n", 159.0, 403.0, 162.5, 409.5, 7.0, 404.5);
    n_var.is_italic = true;
    let mut m_var = make_styled_span("m", 180.0, 403.0, 184.5, 409.5, 7.0, 404.5);
    m_var.is_italic = true;
    let mut minus = make_styled_span("\u{f02d}", 170.0, 407.0, 176.0, 418.0, 12.0, 409.5);
    minus.font_name = "Symbol".to_string();
    let mut formula = spans_from_tuples(&[
        ("1", 141.0, 405.0, 143.5, 411.5, 7.0, 406.5),
        ("2", 163.0, 406.5, 165.5, 411.2, 5.0, 407.5),
        ("2", 185.0, 406.5, 187.5, 411.2, 5.0, 407.5),
    ]);
    formula.extend([n_var, m_var, minus]);
    let a4 = BBox::new(0.0, 0.0, 595.0, 842.0);
    assert!(cluster::detect_cluster_tables(page, a4, &formula, &empty_col).is_empty());
}

#[test]
fn review_e05_invoice_cluster_recovers_spanning_groups_and_sublines() {
    let page = PageIndex::from_zero_based(0);
    let page_box = BBox::new(0.0, 0.0, 612.0, 792.0);
    let cyc = "Cycle: Start: 01/Nov/2024, End: 31/Oct/2025";
    let mobile = "Mobile Service Orders Subscription Fees";
    let group = "Community Development Pro Annual Fees";
    let spans = spans_from_tuples(&[
        ("01/Nov/2020", 20.6, 480.6, 60.4, 488.6, 7.2, 482.1),
        (mobile, 113.3, 480.6, 242.4, 488.6, 7.2, 482.1),
        ("1", 408.5, 480.6, 410.4, 488.6, 7.2, 482.1),
        ("759.69", 463.8, 480.6, 485.0, 488.6, 7.2, 482.1),
        ("759.69", 568.8, 480.6, 590.0, 488.6, 7.2, 482.1),
        (cyc, 111.4, 467.8, 253.8, 475.8, 7.2, 469.4),
        ("01/Mar/2022", 20.6, 454.3, 60.0, 462.3, 7.2, 455.9),
        (
            "Host Reporting Services",
            113.3,
            454.3,
            189.6,
            462.3,
            7.2,
            455.9,
        ),
        ("1", 408.5, 454.3, 410.4, 462.3, 7.2, 455.9),
        ("3,150.00", 457.8, 454.3, 485.0, 462.3, 7.2, 455.9),
        ("3,150.00", 562.8, 454.3, 590.0, 462.3, 7.2, 455.9),
        (cyc, 111.4, 441.6, 253.8, 449.6, 7.2, 443.1),
        (group, 21.4, 424.3, 156.2, 432.3, 7.2, 425.9),
        ("1", 407.5, 424.3, 409.4, 432.3, 7.2, 425.9),
        ("$1,907.85", 558.8, 424.3, 590.0, 432.3, 7.2, 425.9),
        ("01/Sep/2020", 20.6, 413.8, 60.0, 421.8, 7.2, 415.4),
        ("Cemetery Records", 113.3, 413.8, 172.0, 421.8, 7.2, 415.4),
        (cyc, 111.4, 401.0, 253.8, 409.0, 7.2, 402.6),
    ]);
    let tables =
        cluster::detect_cluster_tables(page, page_box, &spans, &TableBordersCollection::new());
    assert_eq!(tables.len(), 1);
    assert_eq!(
        (tables[0].table.row_count(), tables[0].table.col_count()),
        (4, 5)
    );
    assert_eq!(tables[0].table.cell_at(2, 0).unwrap().col_span, 2);
}

#[test]
fn review_e06_compact_five_column_table_avoids_early_merge() {
    let page = PageIndex::from_zero_based(0);
    let page_box = BBox::new(0.0, 0.0, 612.0, 792.0);
    let spans = spans_from_tuples(&[
        ("Type", 169.5, 626.0, 189.7, 634.9, 9.0, 628.2),
        ("Questions", 234.1, 626.0, 272.8, 634.9, 9.0, 628.2),
        ("Tours", 276.2, 626.0, 298.4, 634.9, 9.0, 628.2),
        ("Average", 301.9, 626.0, 333.8, 634.9, 9.0, 628.2),
        ("Q", 337.7, 626.0, 343.9, 634.9, 9.0, 628.2),
        ("length", 347.7, 626.0, 372.2, 634.9, 9.0, 628.2),
        ("Average", 375.7, 626.0, 407.6, 634.9, 9.0, 628.2),
        ("Q", 411.4, 626.0, 417.6, 634.9, 9.0, 628.2),
        ("length", 421.5, 626.0, 446.0, 634.9, 9.0, 628.2),
        ("Jeopardy!", 169.6, 603.6, 207.7, 612.6, 9.0, 605.9),
        ("29,375", 234.1, 603.6, 258.5, 612.6, 9.0, 605.9),
        ("452", 276.1, 603.6, 289.1, 612.6, 9.0, 605.9),
        ("14.28", 302.4, 603.6, 322.0, 612.6, 9.0, 605.9),
        ("98.37", 375.8, 603.6, 396.0, 612.6, 9.0, 605.9),
        ("Chgk", 169.7, 592.7, 190.2, 601.7, 9.0, 595.0),
        ("Synchron", 194.0, 592.7, 230.7, 601.7, 9.0, 595.0),
        ("48,065", 233.9, 592.7, 258.5, 601.7, 9.0, 595.0),
        ("1,821", 276.7, 592.7, 296.0, 601.7, 9.0, 595.0),
        ("32", 302.0, 592.7, 310.3, 601.7, 9.0, 595.0),
        ("234", 375.8, 592.7, 388.8, 601.7, 9.0, 595.0),
        ("All", 169.5, 570.4, 181.0, 579.4, 9.0, 572.6),
        ("379,284", 234.0, 570.4, 263.3, 579.4, 9.0, 572.6),
        ("4,816", 276.1, 570.4, 296.3, 579.4, 9.0, 572.6),
        ("34", 302.0, 570.4, 310.5, 579.4, 9.0, 572.6),
        ("244.9", 375.8, 570.4, 395.8, 579.4, 9.0, 572.6),
    ]);
    let tables =
        cluster::detect_cluster_tables(page, page_box, &spans, &TableBordersCollection::new());
    assert_eq!(tables.len(), 1);
    assert_eq!(tables[0].table.col_count(), 5);
}
