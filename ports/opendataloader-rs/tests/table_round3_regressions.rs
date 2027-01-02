mod support;

use opendataloader_rs::{
    layout::{
        analyze_document,
        table::bordered::{check_neighbor_tables_with_page_boxes, merge_neighbor_tables},
    },
    model::*,
};
use support::mock_page::{
    make_horizontal_line, make_raw_document, make_raw_page, make_raw_span, make_text_line,
    make_vertical_line,
};

fn span(text: &str, x: f32, y: f32, width: f32) -> TextSpan {
    make_raw_span(text, x, y, x + width, y + 9.0, 9.0, y)
}

fn glossary_page(page: u32, start_y: f32, records: &[(&str, &str, f32)]) -> RawPage {
    let mut spans = Vec::new();
    for (row, &(key, definition, width)) in records.iter().enumerate() {
        let y = start_y - row as f32 * 13.0;
        let mut key = span(key, 72.0, y, 36.0);
        key.is_bold = true;
        spans.push(key);
        spans.push(span(definition, 144.0, y, width));
    }
    make_raw_page(page, 600.0, 800.0, spans)
}

#[test]
fn raised_trademark_symbols_do_not_drop_the_first_glossary_records() {
    for symbol in ["®", "™"] {
        let mut page = glossary_page(
            0,
            660.0,
            &[
                ("AAA", "Alpha Access Association", 130.0),
                ("BBB", "Beta Backup Bureau", 210.0),
                ("CERT", "Coordination Center", 125.0),
                ("CIO", "Chief Information Officer", 150.0),
                ("DNS", "Domain Name System", 120.0),
                ("HTTP", "Hypertext Transfer Protocol", 160.0),
            ],
        );
        page.texts.push(make_raw_span(
            symbol, 108.5, 638.0, 113.0, 644.0, 6.0, 639.0,
        ));
        page.texts.push(make_raw_span(
            symbol, 270.0, 638.0, 274.0, 644.0, 6.0, 639.0,
        ));
        page.texts.push(span(
            "Selected abbreviations used in this publication are defined below.",
            72.0,
            688.0,
            360.0,
        ));
        let doc = analyze_document(&make_raw_document(vec![page]), &LayoutConfig::default());
        let tables: Vec<_> = doc.pages[0]
            .nodes
            .iter()
            .filter_map(|node| match node {
                LayoutNode::Table(table) => Some(table),
                _ => None,
            })
            .collect();
        assert_eq!(tables.len(), 1, "{symbol}");
        let table = tables[0];
        assert_eq!((table.row_count(), table.col_count()), (6, 2));
        assert_eq!(table.cell_at(0, 0).unwrap().text(), "AAA");
        assert_eq!(table.cell_at(1, 0).unwrap().text(), "BBB");
        assert!(table.cell_at(2, 0).unwrap().text().contains(symbol));
        assert!(table.verify_topology());
        assert!(
            doc.pages[0]
                .nodes
                .iter()
                .any(|node| matches!(node, LayoutNode::Paragraph(p)
            if p.text().starts_with("Selected abbreviations")))
        );
    }
}

fn glossary_pair() -> Vec<Vec<LayoutNode>> {
    let before = glossary_page(
        0,
        115.0,
        &[
            ("AAA", "Alpha Access Association", 130.0),
            ("BBB", "Beta Backup Bureau", 150.0),
            ("CCC", "Central Coordination Center", 170.0),
        ],
    );
    let after = glossary_page(
        1,
        715.0,
        &[
            ("DDD", "Distributed Data Department", 310.0),
            ("EEE", "Enterprise Education Exchange", 340.0),
            ("FFF", "Federal Finance Foundation", 300.0),
        ],
    );
    let config = LayoutConfig {
        merge_continuation_tables: false,
        ..LayoutConfig::default()
    };
    let mut doc = analyze_document(&make_raw_document(vec![before, after]), &config);
    for page in &mut doc.pages {
        for node in &mut page.nodes {
            if let LayoutNode::Table(table) = node {
                table.previous_table_id = None;
                table.next_table_id = None;
            }
        }
    }
    doc.pages.into_iter().map(|page| page.nodes).collect()
}

fn join_glossary(mut pages: Vec<Vec<LayoutNode>>) -> Vec<Table> {
    let boxes = [Some(BBox::new(0.0, 0.0, 600.0, 800.0)); 2];
    check_neighbor_tables_with_page_boxes(&mut pages, &boxes);
    merge_neighbor_tables(&mut pages);
    pages
        .into_iter()
        .flatten()
        .filter_map(|node| match node {
            LayoutNode::Table(table) => Some(table),
            _ => None,
        })
        .collect()
}

#[test]
fn borderless_acronym_continuation_uses_text_starts_instead_of_definition_widths() {
    let tables = join_glossary(glossary_pair());
    assert_eq!(tables.len(), 1);
    let table = &tables[0];
    assert_eq!((table.row_count(), table.col_count()), (6, 2));
    assert_eq!(table.end_page.one_based(), 2);
    assert_eq!(table.cell_at(3, 0).unwrap().text(), "DDD");
    assert_eq!(
        table.cell_at(5, 1).unwrap().text(),
        "Federal Finance Foundation"
    );
    assert!(table.verify_topology());
    assert_eq!(table.page_segments.len(), 2);
    assert_ne!(
        table.page_segments[0].x_coords,
        table.page_segments[1].x_coords
    );
}

#[test]
fn acronym_continuation_does_not_join_a_restarted_alphabet() {
    let mut pages = glossary_pair();
    let LayoutNode::Table(table) = pages[1]
        .iter_mut()
        .find(|n| matches!(n, LayoutNode::Table(_)))
        .unwrap()
    else {
        unreachable!()
    };
    let LayoutNode::Paragraph(p) = &mut table.cell_at_mut(0, 0).unwrap().contents[0] else {
        unreachable!()
    };
    p.lines[0].spans[0].text = "AAA".to_owned();
    assert_eq!(join_glossary(pages).len(), 2);
}

#[test]
fn acronym_continuation_does_not_join_shifted_columns() {
    let mut pages = glossary_pair();
    let LayoutNode::Table(table) = pages[1]
        .iter_mut()
        .find(|n| matches!(n, LayoutNode::Table(_)))
        .unwrap()
    else {
        unreachable!()
    };
    for cell in &mut table.cells {
        if cell.col == 1 {
            for content in &mut cell.contents {
                let LayoutNode::Paragraph(p) = content else {
                    unreachable!()
                };
                p.bbox.left.0 += 20.0;
            }
        }
    }
    assert_eq!(join_glossary(pages).len(), 2);
}

#[test]
fn intervening_body_still_blocks_acronym_continuation() {
    let mut pages = glossary_pair();
    pages[0].push(note(0, 50.0));
    assert_eq!(join_glossary(pages).len(), 2);
}

#[test]
fn table_intro_sentence_remains_prose_while_explicit_long_caption_still_binds() {
    use opendataloader_rs::layout::caption;
    let page = PageIndex::from_zero_based(0);
    let bbox = BBox::new(70.0, 72.0, 471.0, 665.0);
    for (text, explicit) in [
        (
            "Selected acronyms used in the publication are defined below.",
            false,
        ),
        (
            "Table 4. Selected acronyms used in the publication are defined below.",
            true,
        ),
        (
            "Selected acronyms and abbreviations used in the publication",
            true,
        ),
    ] {
        let paragraph = Paragraph::from_line(make_text_line(
            0, text, 72.0, 679.0, 341.0, 689.0, 11.0, 681.0,
        ));
        let probability = caption::table_caption_probability(&paragraph, page, bbox);
        if explicit {
            assert!(probability >= caption::CAPTION_PROBABILITY);
        } else {
            assert_eq!(probability, 0.0);
        }
    }
}

#[test]
fn wrapped_prose_with_aligned_short_fragments_keeps_its_physical_column() {
    assert_wrapped_prose_columns(false);
}

#[test]
fn wrapped_prose_split_into_pdf_words_keeps_its_physical_column() {
    assert_wrapped_prose_columns(true);
}

fn assert_wrapped_prose_columns(fragmented: bool) {
    let mut spans = vec![
        span("Task", 60.0, 710.0, 30.0),
        span("Description", 300.0, 710.0, 70.0),
    ];
    for (row, top) in [680.0, 580.0, 480.0].into_iter().enumerate() {
        spans.push(span(&format!("Task {}", row + 1), 60.0, top, 40.0));
        for (line, (left, right)) in [
            ("Define:", "supporting tools for secure development"),
            ("project", "roles and development responsibilities"),
            ("related", "requirements across all project phases"),
        ]
        .into_iter()
        .enumerate()
        {
            let y = top - line as f32 * 13.0;
            spans.push(span(left, 250.0, y, 31.0));
            spans.push(span(right, 290.0, y, 200.0));
        }
        for (offset, text) in [
            (
                39.0,
                "Obtain management commitment and maintain the process",
            ),
            (
                52.0,
                "Follow recommended practices for all development tools.",
            ),
        ] {
            if fragmented {
                let mut x = 250.0;
                for word in text.split_whitespace() {
                    let width = word.len() as f32 * 3.5;
                    spans.push(span(word, x, top - offset, width));
                    x += width + 3.5;
                }
            } else {
                spans.push(span(text, 250.0, top - offset, 245.0));
            }
        }
    }
    let mut page = make_raw_page(0, 600.0, 800.0, spans);
    for y in [730.0, 700.0, 600.0, 500.0, 400.0] {
        page.lines.push(make_horizontal_line(50.0, 520.0, y, 0.8));
    }
    for x in [50.0, 240.0, 520.0] {
        page.lines.push(make_vertical_line(x, 400.0, 730.0, 0.8));
    }
    let doc = analyze_document(&make_raw_document(vec![page]), &LayoutConfig::default());
    let tables: Vec<_> = doc.pages[0]
        .nodes
        .iter()
        .filter_map(|node| {
            if let LayoutNode::Table(table) = node {
                Some(table)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(tables.len(), 1);
    assert_eq!(tables[0].col_count(), 2);
    assert!(
        tables[0]
            .cell_at(1, 1)
            .unwrap()
            .text()
            .contains("Define: supporting tools")
    );
}

fn table(page: u32, header: &str) -> Table {
    let mut cells = Vec::new();
    for row in 0..3 {
        for col in 0..2 {
            let top = [720.0, 690.0, 410.0][row];
            let bottom = [690.0, 410.0, 130.0][row];
            let left = 50.0 + col as f32 * 240.0;
            let text = if row == 0 {
                if col == 0 {
                    header.to_owned()
                } else {
                    "Description".to_owned()
                }
            } else {
                format!("Record {page}-{row}-{col}")
            };
            let mut cell = TableCell::new(
                PageIndex::from_zero_based(page),
                row,
                col,
                1,
                1,
                BBox::new(left, bottom, left + 240.0, top),
            );
            cell.contents.push(LayoutNode::TextLine(make_text_line(
                page,
                &text,
                left + 4.0,
                top - 20.0,
                left + 140.0,
                top - 10.0,
                10.0,
                top - 20.0,
            )));
            if row == 0 {
                cell.kind = TableCellKind::Header;
            }
            cells.push(cell);
        }
    }
    let mut t = Table::from_cells(PageIndex::from_zero_based(page), 3, 2, cells).unwrap();
    t.rows[0].is_header_row = true;
    t.id = Some(NodeId(page as usize + 1));
    t
}

fn note(page: u32, y: f32) -> LayoutNode {
    LayoutNode::TextLine(make_text_line(
        page,
        "7 Additional information is available in the cited publication.",
        54.0,
        y,
        500.0,
        y + 9.0,
        9.0,
        y,
    ))
}

fn separator(page: u32, y: f32, right: f32) -> LayoutNode {
    LayoutNode::LineArt(LineArtNode {
        id: None,
        page: PageIndex::from_zero_based(page),
        bbox: BBox::new(50.0, y - 0.3, right, y + 0.3),
        rules: vec![make_horizontal_line(50.0, right, y, 0.6)],
    })
}

fn merged_tables(mut pages: Vec<Vec<LayoutNode>>) -> Vec<Table> {
    let boxes = vec![Some(BBox::new(0.0, 0.0, 600.0, 800.0)); pages.len()];
    check_neighbor_tables_with_page_boxes(&mut pages, &boxes);
    merge_neighbor_tables(&mut pages);
    let text = pages
        .iter()
        .flatten()
        .any(|n| n.text().contains("Additional information"));
    assert!(text, "footnote text must remain outside the merged table");
    pages
        .into_iter()
        .flatten()
        .filter_map(|n| {
            if let LayoutNode::Table(t) = n {
                Some(t)
            } else {
                None
            }
        })
        .collect()
}

#[test]
fn bottom_notes_below_a_short_rule_do_not_interrupt_repeated_header_tables() {
    let ts = merged_tables(vec![
        vec![
            LayoutNode::Table(table(0, "Parameter")),
            separator(0, 110.0, 190.0),
            note(0, 90.0),
        ],
        vec![LayoutNode::Table(table(1, "Parameter"))],
    ]);
    assert_eq!(ts.len(), 1);
    assert_eq!(ts[0].end_page.one_based(), 2);
    assert!(ts[0].verify_topology());
    assert!(!ts[0].text().contains("Additional information"));
}

#[test]
fn ordinary_bottom_body_without_a_separator_still_interrupts_tables() {
    let ts = merged_tables(vec![
        vec![LayoutNode::Table(table(0, "Parameter")), note(0, 90.0)],
        vec![LayoutNode::Table(table(1, "Parameter"))],
    ]);
    assert_eq!(ts.len(), 2);
}

#[test]
fn notes_do_not_join_different_table_headers() {
    let ts = merged_tables(vec![
        vec![
            LayoutNode::Table(table(0, "Parameter")),
            separator(0, 110.0, 190.0),
            note(0, 90.0),
        ],
        vec![LayoutNode::Table(table(1, "Category"))],
    ]);
    assert_eq!(ts.len(), 2);
}

#[test]
fn a_full_width_rule_does_not_turn_body_text_into_a_note() {
    let ts = merged_tables(vec![
        vec![
            LayoutNode::Table(table(0, "Parameter")),
            separator(0, 110.0, 530.0),
            note(0, 90.0),
        ],
        vec![LayoutNode::Table(table(1, "Parameter"))],
    ]);
    assert_eq!(ts.len(), 2);
}

fn open_group_header(with_labels: bool) -> Vec<Table> {
    use opendataloader_rs::layout::table::grid::detect_page_grids_with_spans;
    let mut rules = Vec::new();
    for y in [720.0, 680.0, 660.0, 640.0, 620.0] {
        rules.push(make_horizontal_line(50.0, 450.0, y, 0.5));
    }
    rules.push(make_horizontal_line(150.0, 250.0, 700.0, 0.5));
    for x in [50.0, 150.0, 250.0, 450.0] {
        rules.push(make_vertical_line(x, 620.0, 720.0, 0.5));
    }
    rules.push(make_vertical_line(350.0, 620.0, 700.0, 0.5));
    let mut texts = vec![
        span("Item", 65.0, 695.0, 30.0),
        span("Mode", 165.0, 706.0, 30.0),
    ];
    if with_labels {
        texts.extend([
            span("Alternate functions", 290.0, 706.0, 95.0),
            span("F0", 265.0, 686.0, 15.0),
            span("F1", 365.0, 686.0, 15.0),
        ]);
    }
    let spans: Vec<_> = texts.iter().map(StyledSpan::from_raw).collect();
    detect_page_grids_with_spans(
        PageIndex::from_zero_based(0),
        BBox::new(0.0, 0.0, 600.0, 800.0),
        &rules,
        &[],
        &spans,
    )
    .grids
    .into_iter()
    .map(|g| g.table)
    .collect()
}

#[test]
fn grouped_header_without_horizontal_child_rule_preserves_leaf_columns() {
    let tables = open_group_header(true);
    assert_eq!(tables.len(), 1);
    let table = &tables[0];
    assert_eq!((table.row_count(), table.col_count()), (5, 4));
    assert_eq!(table.cell_at(0, 2).unwrap().col_span, 2);
    assert_eq!(table.cell_at(0, 2).unwrap().row_span, 1);
    assert_eq!(table.cell_at(1, 2).unwrap().col_span, 1);
    assert_eq!(table.cell_at(1, 3).unwrap().col_span, 1);
    assert!(table.verify_topology());
}

#[test]
fn irregular_unlabelled_grid_is_not_repaired_as_a_grouped_header() {
    assert!(open_group_header(false).is_empty());
}

#[test]
fn footnotes_parsed_as_lists_also_allow_repeated_header_continuation() {
    let line = make_text_line(
        0,
        "7 Additional information is available in the cited publication.",
        54.0,
        90.0,
        500.0,
        99.0,
        9.0,
        90.0,
    );
    let mut list = ListBlock::new(PageIndex::from_zero_based(0), NumberingStyle::Arabic);
    list.push_item(ListItem::from_line(line));
    let ts = merged_tables(vec![
        vec![
            LayoutNode::Table(table(0, "Parameter")),
            separator(0, 110.0, 190.0),
            LayoutNode::List(list),
        ],
        vec![LayoutNode::Table(table(1, "Parameter"))],
    ]);
    assert_eq!(ts.len(), 1);
}

#[test]
fn section_band_below_schema_does_not_prevent_partial_header_deduplication() {
    let mut before = table(0, "Parameter");
    let mut cells = before.cells.clone();
    for cell in &mut cells {
        if cell.row > 0 {
            cell.row += 1;
        }
    }
    let mut section = TableCell::new(
        before.page,
        1,
        0,
        1,
        2,
        BBox::new(50.0, 680.0, 530.0, 690.0),
    );
    section.kind = TableCellKind::Header;
    section.contents.push(LayoutNode::TextLine(make_text_line(
        0,
        "Preparation",
        60.0,
        681.0,
        140.0,
        689.0,
        9.0,
        681.0,
    )));
    cells.push(section);
    let id = before.id;
    before = Table::from_cells(before.page, 4, 2, cells).unwrap();
    before.id = id;
    before.rows[0].is_header_row = true;
    before.rows[1].is_header_row = true;
    let mut pages = vec![
        vec![LayoutNode::Table(before)],
        vec![LayoutNode::Table(table(1, "Parameter"))],
    ];
    check_neighbor_tables_with_page_boxes(
        &mut pages,
        &[Some(BBox::new(0.0, 0.0, 600.0, 800.0)); 2],
    );
    merge_neighbor_tables(&mut pages);
    let LayoutNode::Table(t) = &pages[0][0] else {
        panic!("expected table")
    };
    assert_eq!(t.row_count(), 6);
    assert_eq!(
        t.cells.iter().filter(|c| c.text() == "Parameter").count(),
        1
    );
    assert!(t.verify_topology());
}

fn split_record_tables(new_key: bool) -> Vec<Vec<LayoutNode>> {
    (0..2)
        .map(|page| {
            let mut cells = Vec::new();
            for row in 0..3 {
                for col in 0..4 {
                    let text = if row == 0 {
                        ["Key", "Task", "Description", "Reference"][col]
                    } else if page == 1 && row == 1 {
                        [
                            if new_key { "Next" } else { "" },
                            "",
                            "on the next page without losing the original record.",
                            "and additional references from the same source.",
                        ][col]
                    } else {
                        [
                            "Record",
                            "Action",
                            "This unfinished description continues",
                            "Published guidance for this practice",
                        ][col]
                    };
                    let top = [720.0, 690.0, 410.0][row];
                    let bottom = [690.0, 410.0, 130.0][row];
                    let left = 50.0 + col as f32 * 120.0;
                    let mut cell = TableCell::new(
                        PageIndex::from_zero_based(page),
                        row,
                        col,
                        1,
                        1,
                        BBox::new(left, bottom, left + 120.0, top),
                    );
                    cell.contents.push(LayoutNode::TextLine(make_text_line(
                        page,
                        text,
                        left + 2.0,
                        top - 20.0,
                        left + 118.0,
                        top - 10.0,
                        9.0,
                        top - 20.0,
                    )));
                    if row == 0 {
                        cell.kind = TableCellKind::Header;
                    }
                    cells.push(cell);
                }
            }
            let mut t = Table::from_cells(PageIndex::from_zero_based(page), 3, 4, cells).unwrap();
            t.id = Some(NodeId(page as usize + 1));
            t.rows[0].is_header_row = true;
            vec![LayoutNode::Table(t)]
        })
        .collect()
}

fn merge_record_tables(new_key: bool) -> Table {
    let mut pages = split_record_tables(new_key);
    check_neighbor_tables_with_page_boxes(
        &mut pages,
        &[Some(BBox::new(0.0, 0.0, 600.0, 800.0)); 2],
    );
    merge_neighbor_tables(&mut pages);
    let LayoutNode::Table(table) = pages[0].remove(0) else {
        panic!("expected table")
    };
    assert!(table.verify_topology());
    table
}

#[test]
fn repeated_header_does_not_turn_a_split_record_into_a_new_row() {
    let table = merge_record_tables(false);
    assert_eq!(table.row_count(), 4);
    let description = table.cell_at(2, 2).unwrap().text();
    assert!(description.contains("unfinished description"));
    assert!(description.contains("next page"));
    assert_eq!(table.end_page.one_based(), 2);
}

#[test]
fn repeated_header_with_a_new_record_key_keeps_both_records() {
    let table = merge_record_tables(true);
    assert_eq!(table.row_count(), 5);
    assert_eq!(table.cell_at(3, 0).unwrap().text(), "Next");
}

#[test]
fn plot_panels_with_split_figure_prefixes_are_not_materialized_as_tables() {
    let mut spans = Vec::new();
    for (index, (x, bottom)) in [(50.0, 300.0), (300.0, 300.0), (50.0, 500.0), (300.0, 500.0)]
        .into_iter()
        .enumerate()
    {
        spans.push(span("Figure", x + 40.0, bottom + 10.0, 26.0));
        spans.push(span(
            &format!("{}. Response curve", index + 1),
            x + 70.0,
            bottom + 10.0,
            120.0,
        ));
        for tick in 0..5 {
            spans.push(span(
                &format!("{}", tick * 10),
                x + 10.0,
                bottom + 50.0 + tick as f32 * 25.0,
                15.0,
            ));
        }
    }
    let mut page = make_raw_page(0, 600.0, 800.0, spans);
    for y in [300.0, 500.0, 700.0] {
        page.lines.push(make_horizontal_line(50.0, 550.0, y, 0.5));
    }
    for x in [50.0, 300.0, 550.0] {
        page.lines.push(make_vertical_line(x, 300.0, 700.0, 0.5));
    }
    let config = LayoutConfig {
        figure_detection: FigureDetectionMode::DetectAndIsolate,
        ..LayoutConfig::default()
    };
    let doc = analyze_document(&make_raw_document(vec![page]), &config);
    assert!(
        !doc.pages[0]
            .nodes
            .iter()
            .any(|n| matches!(n, LayoutNode::Table(_)))
    );
    assert!(
        doc.pages[0]
            .nodes
            .iter()
            .any(|n| matches!(n, LayoutNode::Figure(_)))
    );
}
