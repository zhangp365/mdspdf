#![cfg(feature = "pdfium")]

mod support;

use opendataloader_rs::{
    layout::{
        analyze_document,
        table::{render_gfm_table, render_html_table},
    },
    model::{LayoutConfig, LayoutNode, PdfPrimitiveSource, Table},
    pdfium::PdfiumExtractor,
};
use support::pdf_builder::{PageSpec, PdfBuilder};

fn extract_nodes(pdf_bytes: &[u8], config: &LayoutConfig) -> Vec<LayoutNode> {
    let raw = PdfiumExtractor.extract_bytes(pdf_bytes, None).unwrap();
    let doc = analyze_document(&raw, config);
    doc.pages.into_iter().flat_map(|p| p.nodes).collect()
}

fn collect_leaf_contents(nodes: &[LayoutNode], out: &mut Vec<String>) {
    for node in nodes {
        match node {
            LayoutNode::Paragraph(p) => out.push(p.text()),
            LayoutNode::Heading(h) => out.push(h.paragraph.text()),
            LayoutNode::Caption(c) => out.push(c.paragraph.text()),
            LayoutNode::TextLine(l) => out.push(l.text()),
            LayoutNode::List(list) => {
                for item in &list.items {
                    if let Some(para) = item.as_paragraph() {
                        let own = para.text();
                        if !own.is_empty() {
                            out.push(own);
                        }
                    }
                    collect_leaf_contents(&item.contents, out);
                }
            }
            LayoutNode::Table(tbl) => {
                for cell in &tbl.cells {
                    collect_leaf_contents(&cell.contents, out);
                }
            }
            LayoutNode::HeaderFooter(hf) => collect_leaf_contents(&hf.contents, out),
            LayoutNode::Image(_) | LayoutNode::Figure(_) | LayoutNode::LineArt(_) => {}
        }
    }
}

fn collect_tables<'a>(nodes: &'a [LayoutNode], out: &mut Vec<&'a Table>) {
    for node in nodes {
        match node {
            LayoutNode::Table(t) => {
                out.push(t);
                for cell in &t.cells {
                    collect_tables(&cell.contents, out);
                }
            }
            LayoutNode::List(l) => {
                for item in &l.items {
                    collect_tables(&item.contents, out);
                }
            }
            LayoutNode::HeaderFooter(hf) => collect_tables(&hf.contents, out),
            _ => {}
        }
    }
}

#[test]
fn issue336_undersegmented_table_splits_to_twelve_rows_in_ast_md_and_html() {
    let x0 = 72.0_f32;
    let y_top = 700.0_f32;
    let col_w = 90.0_f32;
    let border_rows = 2usize;
    let cols = 5usize;
    let text_rows = 12usize;
    let border_row_h = 72.0_f32;
    let text_row_h = border_row_h * border_rows as f32 / text_rows as f32;
    let right = x0 + cols as f32 * col_w;
    let bottom = y_top - border_rows as f32 * border_row_h;

    let mut page = PageSpec::new(612.0, 792.0);
    for r in 0..=border_rows {
        let y = y_top - r as f32 * border_row_h;
        page = page.stroked_line(x0, y, right, y, 0.5, false);
    }
    for c in 0..=cols {
        let x = x0 + c as f32 * col_w;
        page = page.stroked_line(x, y_top, x, bottom, 0.5, false);
    }
    for r in 1..=text_rows {
        for c in 1..=cols {
            let x = x0 + (c - 1) as f32 * col_w + 8.0;
            let y = y_top - r as f32 * text_row_h + 2.0;
            page = page.text("F1", 8.0, x, y, &format!("R{r} C{c}"));
        }
    }
    let mut pdf = PdfBuilder::new();
    pdf.add_page(page);
    let nodes = extract_nodes(&pdf.build(), &LayoutConfig::default());
    let mut tables = Vec::new();
    collect_tables(&nodes, &mut tables);
    assert_eq!(tables.len(), 1);
    let tbl = tables[0];
    assert_eq!(tbl.row_count(), text_rows);
    assert_eq!(tbl.col_count(), cols);
    assert_eq!(tbl.cell_at(0, 0).unwrap().text(), "R1 C1");
    assert_eq!(tbl.cell_at(4, 2).unwrap().text(), "R5 C3");
    assert_eq!(tbl.cell_at(7, 4).unwrap().text(), "R8 C5");

    let md = render_gfm_table(tbl);
    let md_rows: Vec<&str> = md.lines().filter(|line| line.starts_with("|R")).collect();
    assert_eq!(md_rows.len(), text_rows);
    assert_eq!(md_rows[4], "|R5 C1|R5 C2|R5 C3|R5 C4|R5 C5|");

    let html = render_html_table(tbl);
    assert_eq!(html.matches("<tr>").count(), text_rows);
    assert!(html.contains("<td>R5 C1</td>"));
    assert!(html.contains("<td>R5 C5</td>"));
}

const I906_SIZE: f32 = 8.0;
const I906_NUM_CENTER: f32 = 76.0;
const I906_NAME_X: f32 = 88.0;
const I906_DESC_X: f32 = 200.0;
const I906_ROW_DIST: f32 = 14.0;
const I906_LINE_DIST: f32 = 11.0;
const I906_TOP: f32 = 700.0;

const I906_NAMES: &[&str] = &[
    "Clock",
    "Mode button",
    "More button",
    "Rinse water",
    "Pure water",
    "Cold water",
    "Hot water",
    "Alkaline water",
    "Cold alkaline water",
    "Amount button",
];

const I906_DESCS: &[&str] = &[
    "Touch to set the clock.",
    "Touch to change the mode.",
    "Touch to set the functions.",
    "Touch to let rinse water out.",
    "Touch, then touch the out button.",
    "Touch, then touch the out button again.",
    "Touch again to change the heat.",
    "Touch again to change the pH.",
    "Touch again to change the pH level.",
    "Touch for two seconds to set the amount.",
];

struct LineItem<'a> {
    x: f32,
    y: f32,
    bold: bool,
    centered: bool,
    size: f32,
    text: &'a str,
}

impl<'a> LineItem<'a> {
    fn new(x: f32, y: f32, bold: bool, text: &'a str) -> Self {
        Self {
            x,
            y,
            bold,
            centered: false,
            size: I906_SIZE,
            text,
        }
    }

    fn sized(x: f32, y: f32, bold: bool, text: &'a str, size: f32) -> Self {
        Self {
            x,
            y,
            bold,
            centered: false,
            size,
            text,
        }
    }

    fn centered(x: f32, y: f32, bold: bool, text: &'a str, size: f32) -> Self {
        Self {
            x,
            y,
            bold,
            centered: true,
            size,
            text,
        }
    }
}

fn build_i906_nodes(items: &[LineItem<'_>], reading_order_xycut: bool) -> Vec<LayoutNode> {
    let mut page = PageSpec::new(595.0, 842.0);
    for item in items {
        let font = if item.bold { "F2" } else { "F1" };
        let x = if item.centered {
            item.x - item.text.len() as f32 * item.size * 0.28
        } else {
            item.x
        };
        page = page.text(font, item.size, x, item.y, item.text);
    }
    let mut pdf = PdfBuilder::new();
    pdf.add_page(page);
    let config = LayoutConfig {
        reading_order_xycut,
        ..LayoutConfig::default()
    };
    extract_nodes(&pdf.build(), &config)
}

fn assert_i906_rows(nodes: &[LayoutNode], count: usize) {
    let mut contents = Vec::new();
    collect_leaf_contents(nodes, &mut contents);
    let joined = contents.join("\n");
    let mut prev_pos = 0usize;
    for i in 0..count {
        let elem = contents
            .iter()
            .find(|c| c.contains(I906_NAMES[i]))
            .unwrap_or_else(|| panic!("missing row {} ({}) in {contents:?}", i + 1, I906_NAMES[i]));
        let prefix = format!("{} ", i + 1);
        assert!(
            elem.starts_with(&prefix) && elem.contains(I906_DESCS[i]),
            "row {} not merged cleanly: {elem:?}",
            i + 1
        );
        for (j, desc) in I906_DESCS.iter().enumerate().take(count) {
            if j != i {
                assert!(
                    !elem.contains(desc),
                    "row {} leaked row {}: {elem:?}",
                    i + 1,
                    j + 1
                );
            }
        }
        let pos = joined.find(I906_NAMES[i]).unwrap();
        if i > 0 {
            assert!(pos > prev_pos, "row {} out of order in:\n{joined}", i + 1);
        }
        prev_pos = pos;
    }
}

#[test]
fn issue906_numbered_table_rows_core_scenarios() {
    let nums: Vec<String> = (1..=10).map(|n| n.to_string()).collect();
    let mut legend = Vec::new();
    for (i, name) in I906_NAMES.iter().enumerate().take(10) {
        legend.push(LineItem::new(
            I906_NAME_X,
            I906_TOP - i as f32 * I906_ROW_DIST,
            true,
            name,
        ));
    }
    for (i, desc) in I906_DESCS.iter().enumerate().take(10) {
        legend.push(LineItem::new(
            I906_DESC_X,
            I906_TOP - i as f32 * I906_ROW_DIST,
            false,
            desc,
        ));
    }
    for (i, num) in nums.iter().enumerate().take(10) {
        legend.push(LineItem::centered(
            I906_NUM_CENTER,
            I906_TOP - i as f32 * I906_ROW_DIST,
            true,
            num,
            I906_SIZE,
        ));
    }
    assert_i906_rows(&build_i906_nodes(&legend, true), 10);

    let rows_y = [
        I906_TOP,
        I906_TOP - I906_ROW_DIST,
        I906_TOP - 2.0 * I906_ROW_DIST - I906_LINE_DIST,
    ];
    let mut wrapped = Vec::new();
    for (&y, &name) in rows_y.iter().zip(I906_NAMES.iter()) {
        wrapped.push(LineItem::new(I906_NAME_X, y, true, name));
    }
    for (&y, &desc) in rows_y.iter().zip(I906_DESCS.iter()) {
        wrapped.push(LineItem::new(I906_DESC_X, y, false, desc));
    }
    wrapped.push(LineItem::new(
        I906_DESC_X,
        rows_y[1] - I906_LINE_DIST,
        false,
        "The mode stays until you change it.",
    ));
    for (&y, num) in rows_y.iter().zip(nums.iter()) {
        wrapped.push(LineItem::centered(I906_NUM_CENTER, y, true, num, I906_SIZE));
    }
    let wrapped_nodes = build_i906_nodes(&wrapped, true);
    assert_i906_rows(&wrapped_nodes, 3);
    let mut wc = Vec::new();
    collect_leaf_contents(&wrapped_nodes, &mut wc);
    let wt = wc.join("\n");
    assert!(wt.find(I906_NAMES[1]).unwrap() < wt.find("The mode stays").unwrap());
    assert!(wt.find("The mode stays").unwrap() < wt.find(I906_NAMES[2]).unwrap());

    let mut bottom_up = Vec::new();
    for (i, &desc) in I906_DESCS.iter().enumerate().take(3).rev() {
        bottom_up.push(LineItem::new(
            I906_DESC_X,
            I906_TOP - i as f32 * I906_ROW_DIST,
            false,
            desc,
        ));
    }
    for (i, &name) in I906_NAMES.iter().enumerate().take(3).rev() {
        bottom_up.push(LineItem::new(
            I906_NAME_X,
            I906_TOP - i as f32 * I906_ROW_DIST,
            true,
            name,
        ));
    }
    for (i, num) in nums.iter().enumerate().take(3).rev() {
        bottom_up.push(LineItem::centered(
            I906_NUM_CENTER,
            I906_TOP - i as f32 * I906_ROW_DIST,
            true,
            num,
            I906_SIZE,
        ));
    }
    assert_i906_rows(&build_i906_nodes(&bottom_up, false), 3);

    let mut two_legends = Vec::new();
    for i in 0..6 {
        let y = I906_TOP - i as f32 * I906_ROW_DIST - if i < 3 { 0.0 } else { 200.0 };
        let shift = if i < 3 { 0.0 } else { 40.0 };
        two_legends.push(LineItem::new(I906_NAME_X + shift, y, true, I906_NAMES[i]));
        two_legends.push(LineItem::new(I906_DESC_X + shift, y, false, I906_DESCS[i]));
    }
    for (i, num) in nums.iter().enumerate().take(6) {
        let y = I906_TOP - i as f32 * I906_ROW_DIST - if i < 3 { 0.0 } else { 200.0 };
        two_legends.push(LineItem::centered(I906_NUM_CENTER, y, true, num, I906_SIZE));
    }
    assert_i906_rows(&build_i906_nodes(&two_legends, true), 6);

    let mut small_desc = Vec::new();
    for (i, &desc) in I906_DESCS.iter().enumerate().take(3) {
        let y = I906_TOP - i as f32 * 3.0 * I906_ROW_DIST;
        small_desc.push(LineItem::sized(I906_DESC_X, y, false, desc, 6.0));
        if i < 2 {
            small_desc.push(LineItem::sized(
                I906_DESC_X,
                y - 7.0,
                false,
                "Then wait for the sound.",
                6.0,
            ));
        }
    }
    for (i, num) in nums.iter().enumerate().take(3) {
        let y = I906_TOP - i as f32 * 3.0 * I906_ROW_DIST;
        small_desc.push(LineItem::centered(I906_NUM_CENTER, y, true, num, 16.0));
    }
    let small_nodes = build_i906_nodes(&small_desc, true);
    let mut sc = Vec::new();
    collect_leaf_contents(&small_nodes, &mut sc);
    for (i, &desc) in I906_DESCS.iter().enumerate().take(3) {
        let elem = sc.iter().find(|c| c.contains(desc)).unwrap();
        assert!(elem.starts_with(&format!("{} ", i + 1)), "{sc:?}");
    }
}

#[test]
fn issue906_numbered_table_rows_guards() {
    let nums = ["1", "2", "3"];
    let mut with_header = vec![LineItem::new(
        I906_DESC_X,
        I906_TOP + I906_ROW_DIST,
        true,
        "What it does",
    )];
    for (i, &name) in I906_NAMES.iter().enumerate().take(3) {
        with_header.push(LineItem::new(
            I906_NAME_X,
            I906_TOP - i as f32 * I906_ROW_DIST,
            true,
            name,
        ));
    }
    for (i, &desc) in I906_DESCS.iter().enumerate().take(3) {
        with_header.push(LineItem::new(
            I906_DESC_X,
            I906_TOP - i as f32 * I906_ROW_DIST,
            false,
            desc,
        ));
    }
    for (i, &num) in nums.iter().enumerate() {
        with_header.push(LineItem::centered(
            I906_NUM_CENTER,
            I906_TOP - i as f32 * I906_ROW_DIST,
            true,
            num,
            I906_SIZE,
        ));
    }
    let mut hc = Vec::new();
    collect_leaf_contents(&build_i906_nodes(&with_header, true), &mut hc);
    for i in 0..3 {
        let elem = hc.iter().find(|c| c.contains(I906_NAMES[i])).unwrap();
        assert!(
            !elem.starts_with(&format!("{} {}", i + 1, I906_NAMES[i]))
                || elem.contains(I906_DESCS[i]),
            "{hc:?}"
        );
    }

    let mut cell_two_cols = Vec::new();
    for (i, &name) in I906_NAMES.iter().enumerate().take(3).rev() {
        cell_two_cols.push(LineItem::new(
            I906_NAME_X,
            I906_TOP - i as f32 * I906_ROW_DIST,
            true,
            name,
        ));
    }
    for (i, &desc) in I906_DESCS.iter().enumerate().take(3) {
        cell_two_cols.push(LineItem::new(
            I906_DESC_X,
            I906_TOP - i as f32 * I906_ROW_DIST,
            false,
            desc,
        ));
    }
    for (i, &num) in nums.iter().enumerate() {
        cell_two_cols.push(LineItem::centered(
            I906_NUM_CENTER,
            I906_TOP - i as f32 * I906_ROW_DIST,
            true,
            num,
            I906_SIZE,
        ));
    }
    let mut c2 = Vec::new();
    collect_leaf_contents(&build_i906_nodes(&cell_two_cols, true), &mut c2);
    for i in 0..3 {
        let elem = c2.iter().find(|c| c.contains(I906_NAMES[i])).unwrap();
        assert!(
            !elem.starts_with(&format!("{} {}", i + 1, I906_NAMES[i]))
                || elem.contains(I906_DESCS[i]),
            "{c2:?}"
        );
    }

    let left_items = [
        "Read all the steps first.",
        "Put the parts on a table.",
        "Keep the parts dry.",
    ];
    let mut two_col = Vec::new();
    for (i, &item) in left_items.iter().enumerate() {
        two_col.push(LineItem::new(
            I906_NAME_X,
            I906_TOP - i as f32 * I906_ROW_DIST,
            false,
            item,
        ));
    }
    for i in -2..5_i32 {
        two_col.push(LineItem::new(
            310.0,
            I906_TOP - i as f32 * I906_ROW_DIST,
            false,
            "The right column has a text in this line.",
        ));
    }
    for (i, &num) in nums.iter().enumerate() {
        two_col.push(LineItem::centered(
            I906_NUM_CENTER,
            I906_TOP - i as f32 * I906_ROW_DIST,
            false,
            num,
            I906_SIZE,
        ));
    }
    let mut tc = Vec::new();
    collect_leaf_contents(&build_i906_nodes(&two_col, true), &mut tc);
    for item in left_items {
        let elem = tc.iter().find(|c| c.contains(item)).unwrap();
        assert!(!elem.contains("The right column"), "{tc:?}");
    }

    let list_items = [
        "1. Read all the steps first.",
        "2. Put the parts on a table.",
        "3. Keep the parts dry.",
    ];
    let num_list: Vec<LineItem<'_>> = list_items
        .iter()
        .enumerate()
        .map(|(i, text)| {
            LineItem::new(
                I906_NAME_X,
                I906_TOP - i as f32 * I906_ROW_DIST,
                false,
                text,
            )
        })
        .collect();
    let list_nodes = build_i906_nodes(&num_list, true);
    let single_list = list_nodes
        .iter()
        .find_map(|n| match n {
            LayoutNode::List(l) => Some(l),
            _ => None,
        })
        .expect("expected single ordered list");
    assert_eq!(single_list.items.len(), 3);
}

const I936_SIZE: f32 = 6.65;
const I936_NUM_X: f32 = 20.5;
const I936_TEXT_X: f32 = 92.0;
const I936_RES_X: f32 = 462.0;
const I936_ROW_DIST: f32 = 18.0;
const I936_LAST_TO_NEXT: f32 = 15.6;
const I936_LINE_DIST: f32 = 9.6;
const I936_FIRST_RISE: f32 = 0.1;
const I936_TOP: f32 = 700.0;

#[derive(Clone, Copy)]
enum I936Order {
    RightToLeft,
    ResultAfterFirstLine,
    LeftToRight,
}

struct I936Row<'a> {
    number: &'a str,
    result: &'a str,
    lines: &'a [&'a str],
}

fn build_i936_nodes(placed: &[(f32, f32, &str)]) -> Vec<LayoutNode> {
    let mut page = PageSpec::new(612.0, 792.0);
    for &(x, y, text) in placed {
        page = page.text("F1", I936_SIZE, x, y, text);
    }
    let mut pdf = PdfBuilder::new();
    pdf.add_page(page);
    extract_nodes(&pdf.build(), &LayoutConfig::default())
}

fn make_i936_row_lines<'a>(rows: &[I936Row<'a>], order: I936Order) -> Vec<(f32, f32, &'a str)> {
    let mut out = Vec::new();
    let mut y = I936_TOP;
    for r in rows {
        let num = (I936_NUM_X, y, r.number);
        let res = (I936_RES_X, y, r.result);
        let texts: Vec<(f32, f32, &str)> = r
            .lines
            .iter()
            .enumerate()
            .map(|(i, &t)| {
                (
                    I936_TEXT_X,
                    y + I936_FIRST_RISE - i as f32 * I936_LINE_DIST,
                    t,
                )
            })
            .collect();
        match order {
            I936Order::RightToLeft => {
                out.push(res);
                out.extend(texts);
                out.push(num);
            }
            I936Order::ResultAfterFirstLine => {
                out.push(num);
                out.push(texts[0]);
                out.push(res);
                out.extend_from_slice(&texts[1..]);
            }
            I936Order::LeftToRight => {
                out.push(num);
                out.extend(texts);
                out.push(res);
            }
        }
        y -= if r.lines.len() == 1 {
            I936_ROW_DIST
        } else {
            (r.lines.len() - 1) as f32 * I936_LINE_DIST + I936_LAST_TO_NEXT
        };
    }
    out
}

fn assert_i936_cells_keep_lines(nodes: &[LayoutNode], rows: &[I936Row<'_>]) {
    let mut contents = Vec::new();
    collect_leaf_contents(nodes, &mut contents);
    let text = contents.join("\n");
    let mut starts = vec![0usize; rows.len() + 1];
    let mut prev: Option<usize> = None;
    for (i, r) in rows.iter().enumerate() {
        let cell = r.lines.join(" ");
        assert!(
            contents.iter().any(|c| c.contains(&cell)),
            "row {} lines split (expected {cell:?}) in:\n{text}",
            r.number
        );
        let search_from = prev.map_or(0, |p| p + 1);
        let pos = text[search_from..]
            .find(&cell)
            .map(|rel| search_from + rel)
            .unwrap();
        starts[i] = pos;
        prev = Some(pos);
    }
    starts[rows.len()] = text.len();
    for (i, r) in rows.iter().enumerate() {
        let cell_len = r.lines.join(" ").len();
        let after_cell = starts[i] + cell_len;
        let res_pos = text[after_cell..]
            .find(r.result)
            .map(|rel| after_cell + rel);
        assert!(
            res_pos.is_some_and(|p| p < starts[i + 1]),
            "result {:?} of row {} misplaced in:\n{text}",
            r.result,
            r.number
        );
    }
}

#[test]
fn issue936_wrapped_cell_column_word_orders_and_multiline_cases() {
    let rows = [
        I936Row {
            number: "1",
            result: "Accepted",
            lines: &["Approve the plan of", "Pat Doe"],
        },
        I936Row {
            number: "2",
            result: "Rejected",
            lines: &["Approve the budget"],
        },
        I936Row {
            number: "3",
            result: "Deferred",
            lines: &["Ratify the auditor for", "the next year"],
        },
        I936Row {
            number: "4",
            result: "Withdrawn",
            lines: &["Elect the members"],
        },
        I936Row {
            number: "5",
            result: "Accepted in full",
            lines: &["Amend the rules of", "the committee"],
        },
    ];
    for order in [
        I936Order::RightToLeft,
        I936Order::ResultAfterFirstLine,
        I936Order::LeftToRight,
    ] {
        let nodes = build_i936_nodes(&make_i936_row_lines(&rows, order));
        assert_i936_cells_keep_lines(&nodes, &rows);
    }

    let three_lines = [
        I936Row {
            number: "1",
            result: "Accepted",
            lines: &["Approve the plan of", "Pat Doe and of", "Sam Roe"],
        },
        I936Row {
            number: "2",
            result: "Rejected",
            lines: &["Approve the budget"],
        },
        I936Row {
            number: "3",
            result: "Deferred",
            lines: &["Elect the members"],
        },
    ];
    assert_i936_cells_keep_lines(
        &build_i936_nodes(&make_i936_row_lines(&three_lines, I936Order::RightToLeft)),
        &three_lines,
    );

    let y0 = I936_TOP;
    let y1 = y0 - 2.0 * I936_LINE_DIST - I936_LAST_TO_NEXT;
    let two_wrapped = build_i936_nodes(&[
        (I936_NUM_X, y0, "Item"),
        (I936_TEXT_X, y0 + I936_FIRST_RISE, "Approve the plan of"),
        (I936_RES_X, y0, "Accepted"),
        (I936_NUM_X, y0 - I936_LINE_DIST, "number"),
        (I936_NUM_X, y0 - 2.0 * I936_LINE_DIST, "one"),
        (
            I936_TEXT_X,
            y0 + I936_FIRST_RISE - I936_LINE_DIST,
            "Pat Doe",
        ),
        (I936_NUM_X, y1, "Next"),
        (I936_TEXT_X, y1 + I936_FIRST_RISE, "Approve the budget"),
        (I936_RES_X, y1, "Rejected"),
    ]);
    let mut c_two = Vec::new();
    collect_leaf_contents(&two_wrapped, &mut c_two);
    let t_two = c_two.join("\n");
    assert!(
        c_two.iter().any(|c| c.contains("Item number one")),
        "{t_two}"
    );
    assert!(
        c_two
            .iter()
            .any(|c| c.contains("Approve the plan of Pat Doe")),
        "{t_two}"
    );
    let res = t_two.find("Accepted").unwrap();
    assert!(
        res > t_two.find("Pat Doe").unwrap() && res < t_two.find("Approve the budget").unwrap()
    );

    let y1_long = y0 - 3.0 * I936_LINE_DIST - I936_LAST_TO_NEXT;
    let longer_wrapped = build_i936_nodes(&[
        (I936_NUM_X, y0, "Item"),
        (I936_TEXT_X, y0 + I936_FIRST_RISE, "Approve the plan of"),
        (I936_RES_X, y0, "Accepted"),
        (I936_NUM_X, y0 - I936_LINE_DIST, "one"),
        (I936_NUM_X, y0 - 2.0 * I936_LINE_DIST, "of"),
        (I936_NUM_X, y0 - 3.0 * I936_LINE_DIST, "four"),
        (
            I936_TEXT_X,
            y0 + I936_FIRST_RISE - I936_LINE_DIST,
            "Pat Doe",
        ),
        (I936_NUM_X, y1_long, "Next"),
        (I936_TEXT_X, y1_long + I936_FIRST_RISE, "Approve the budget"),
        (I936_RES_X, y1_long, "Rejected"),
    ]);
    let mut c_long = Vec::new();
    collect_leaf_contents(&longer_wrapped, &mut c_long);
    let t_long = c_long.join("\n");
    assert!(
        c_long
            .iter()
            .any(|c| c.contains("Approve the plan of Pat Doe")),
        "{t_long}"
    );
    let res_long = t_long.find("Accepted").unwrap();
    assert!(
        res_long > t_long.find("Pat Doe").unwrap()
            && res_long < t_long.find("Approve the budget").unwrap()
    );
}

#[test]
fn issue936_wrapped_cell_guards() {
    let y0 = I936_TOP;
    let y1 = y0 - I936_LINE_DIST - I936_LAST_TO_NEXT;
    let wrapped_res = build_i936_nodes(&[
        (I936_NUM_X, y0, "1"),
        (I936_TEXT_X, y0 + I936_FIRST_RISE, "Approve the plan"),
        (I936_RES_X, y0, "Accepted in"),
        (I936_RES_X, y0 - I936_LINE_DIST, "full"),
        (I936_NUM_X, y1, "2"),
        (I936_TEXT_X, y1 + I936_FIRST_RISE, "Approve the budget"),
        (I936_RES_X, y1, "Rejected"),
    ]);
    let mut wr = Vec::new();
    collect_leaf_contents(&wrapped_res, &mut wr);
    let wrt = wr.join("\n");
    let first = wrt.find("Accepted in").unwrap();
    let second = wrt[first..].find("full").map(|r| first + r).unwrap();
    assert!(second > first && wrt.find("Approve the budget").unwrap() > second);

    let no_wrap = [
        I936Row {
            number: "1",
            result: "Accepted",
            lines: &["Approve the plan"],
        },
        I936Row {
            number: "2",
            result: "Rejected",
            lines: &["Approve the budget"],
        },
        I936Row {
            number: "3",
            result: "Deferred",
            lines: &["Elect the members"],
        },
    ];
    for order in [
        I936Order::RightToLeft,
        I936Order::ResultAfterFirstLine,
        I936Order::LeftToRight,
    ] {
        let mut contents = Vec::new();
        collect_leaf_contents(
            &build_i936_nodes(&make_i936_row_lines(&no_wrap, order)),
            &mut contents,
        );
        for row in &no_wrap {
            let expected = format!("{} {} {}", row.number, row.lines[0], row.result);
            assert!(
                contents.contains(&expected),
                "missing {expected:?} in {contents:?}"
            );
        }
    }

    let form_row = build_i936_nodes(&[
        (I936_TEXT_X, I936_TOP, "Name: Pat Doe"),
        (I936_RES_X, I936_TOP, "Date: 01/02/2025"),
        (
            I936_TEXT_X,
            I936_TOP - I936_LINE_DIST,
            "Address: 1 Main Street",
        ),
    ]);
    let mut fc = Vec::new();
    collect_leaf_contents(&form_row, &mut fc);
    let ft = fc.join("\n");
    assert!(ft.find("Address: 1 Main Street").unwrap() > ft.find("Date: 01/02/2025").unwrap());
}

#[test]
fn pdfium_end_to_end_three_line_merged_continuation_and_callout_box() {
    let mut three_line = PageSpec::new(595.0, 842.0)
        .text("F2", 11.0, 140.0, 725.0, "Table 1. Benchmark Latency")
        .stroked_line(60.0, 710.0, 460.0, 710.0, 1.2, false)
        .text("F2", 10.0, 75.0, 695.0, "Engine")
        .text("F2", 10.0, 220.0, 695.0, "P50 (ms)")
        .text("F2", 10.0, 355.0, 695.0, "P99 (ms)")
        .stroked_line(60.0, 686.0, 460.0, 686.0, 0.7, false)
        .text("F1", 10.0, 75.0, 670.0, "Alpha")
        .text("F1", 10.0, 225.0, 670.0, "12.4")
        .text("F1", 10.0, 360.0, 670.0, "28.9")
        .text("F1", 10.0, 75.0, 652.0, "Beta")
        .text("F1", 10.0, 225.0, 652.0, "9.1")
        .text("F1", 10.0, 360.0, 652.0, "19.5")
        .stroked_line(60.0, 642.0, 460.0, 642.0, 1.2, false);
    three_line = three_line
        .stroked_line(60.0, 560.0, 360.0, 560.0, 0.8, false)
        .stroked_line(60.0, 520.0, 360.0, 520.0, 0.8, false)
        .stroked_line(60.0, 520.0, 60.0, 560.0, 0.8, false)
        .stroked_line(360.0, 520.0, 360.0, 560.0, 0.8, false)
        .text(
            "F1",
            10.0,
            75.0,
            536.0,
            "Boxed callout quote stays a paragraph.",
        );

    let mut pdf1 = PdfBuilder::new();
    pdf1.add_page(three_line);
    let nodes1 = extract_nodes(&pdf1.build(), &LayoutConfig::default());
    let mut tables1 = Vec::new();
    collect_tables(&nodes1, &mut tables1);
    assert_eq!(tables1.len(), 1);
    assert_eq!(tables1[0].row_count(), 3);
    assert_eq!(tables1[0].col_count(), 3);
    assert!(tables1[0].rows[0].is_header_row);
    assert_eq!(tables1[0].cell_at(2, 2).unwrap().text(), "19.5");
    assert!(nodes1.iter().any(
        |n| matches!(n, LayoutNode::Paragraph(p) if p.text().contains("Boxed callout quote"))
    ));

    let draw_2col_table = |mut spec: PageSpec, top: f32, rows: &[(&str, &str)]| {
        let row_h = 24.0_f32;
        let bot = top - rows.len() as f32 * row_h;
        for r in 0..=rows.len() {
            let y = top - r as f32 * row_h;
            spec = spec.stroked_line(60.0, y, 360.0, y, 0.8, false);
        }
        for x in [60.0, 210.0, 360.0] {
            spec = spec.stroked_line(x, bot, x, top, 0.8, false);
        }
        for (r, &(c0, c1)) in rows.iter().enumerate() {
            let y = top - r as f32 * row_h - 16.0;
            let font = if r == 0 { "F2" } else { "F1" };
            spec = spec
                .text(font, 10.0, 70.0, y, c0)
                .text(font, 10.0, 220.0, y, c1);
        }
        spec
    };
    let p1 = draw_2col_table(
        PageSpec::new(595.0, 842.0)
            .text("F1", 9.0, 240.0, 800.0, "Annual Report")
            .text("F1", 9.0, 270.0, 40.0, "Page 1"),
        220.0,
        &[("Code", "Amount"), ("A1", "100"), ("A2", "200")],
    );
    let p2 = draw_2col_table(
        PageSpec::new(595.0, 842.0)
            .text("F1", 9.0, 240.0, 800.0, "Annual Report")
            .text("F1", 9.0, 270.0, 40.0, "Page 2"),
        700.0,
        &[("Code", "Amount"), ("A3", "300"), ("A4", "400")],
    );
    let mut pdf2 = PdfBuilder::new();
    pdf2.add_page(p1);
    pdf2.add_page(p2);
    let nodes2 = extract_nodes(&pdf2.build(), &LayoutConfig::default());
    let mut tables2 = Vec::new();
    collect_tables(&nodes2, &mut tables2);
    assert_eq!(tables2.len(), 1);
    assert_eq!(tables2[0].page.zero_based(), 0);
    assert_eq!(tables2[0].end_page.zero_based(), 1);
    assert_eq!(tables2[0].row_count(), 5);
    assert_eq!(tables2[0].cell_at(4, 0).unwrap().text(), "A4");
    assert_eq!(tables2[0].text().matches("Code").count(), 1);
}

#[test]
fn review_two_table_chains_across_three_pages_pdf_keeps_geometry_and_does_not_panic() {
    let draw_grid = |mut spec: PageSpec, x: f32, y: f32, width: f32, label: &str| {
        for r in 0..=2 {
            let yy = y - r as f32 * 25.0;
            spec = spec.stroked_line(x, yy, x + width, yy, 0.5, false);
        }
        for c in 0..=2 {
            let xx = x + c as f32 * width / 2.0;
            spec = spec.stroked_line(xx, y, xx, y - 50.0, 0.5, false);
        }
        for r in 0..2 {
            for c in 0..2 {
                spec = spec.text(
                    "F1",
                    10.0,
                    x + 5.0 + c as f32 * width / 2.0,
                    y - 18.0 - r as f32 * 25.0,
                    &format!("{label}{r}{c}"),
                );
            }
        }
        spec
    };
    let mut pdf = PdfBuilder::new();
    pdf.add_page(draw_grid(
        PageSpec::new(600.0, 800.0),
        50.0,
        180.0,
        200.0,
        "A",
    ));
    let p2 = draw_grid(PageSpec::new(600.0, 800.0), 50.0, 720.0, 200.0, "A").text(
        "F1",
        12.0,
        50.0,
        450.0,
        "New section",
    );
    pdf.add_page(draw_grid(p2, 50.0, 180.0, 300.0, "B"));
    pdf.add_page(draw_grid(
        PageSpec::new(600.0, 800.0),
        50.0,
        720.0,
        300.0,
        "B",
    ));

    let bytes = pdf.build();
    let raw = PdfiumExtractor.extract_bytes(&bytes, None).unwrap();
    let doc = analyze_document(&raw, &LayoutConfig::default());
    assert_eq!(doc.pages.len(), 3);
    let mut tables = Vec::new();
    for page in &doc.pages {
        collect_tables(&page.nodes, &mut tables);
    }
    assert_eq!(tables.len(), 2);
    for tbl in tables {
        assert!(tbl.verify_topology());
        assert_eq!(tbl.y_coords.len(), tbl.row_count() + 1);
        let _ = tbl.row_bottom(tbl.row_count() - 1);
    }
}

#[test]
fn review_e03_same_header_tables_at_page_tops_remain_separate() {
    let build_top_grid = |label: &str, value: &str| {
        let mut p = PageSpec::new(600.0, 800.0);
        for r in 0..=2 {
            let y = 720.0 - r as f32 * 30.0;
            p = p.stroked_line(50.0, y, 350.0, y, 0.5, false);
        }
        for c in 0..=2 {
            let x = 50.0 + c as f32 * 150.0;
            p = p.stroked_line(x, 720.0, x, 660.0, 0.5, false);
        }
        p.text("F1", 10.0, 60.0, 700.0, "Item")
            .text("F1", 10.0, 210.0, 700.0, "Value")
            .text("F1", 10.0, 60.0, 670.0, label)
            .text("F1", 10.0, 210.0, 670.0, value)
    };
    let mut pdf = PdfBuilder::new();
    pdf.add_page(build_top_grid("Alice", "100"));
    pdf.add_page(build_top_grid("Widget", "500"));
    let raw = PdfiumExtractor.extract_bytes(&pdf.build(), None).unwrap();
    let doc = analyze_document(&raw, &LayoutConfig::default());
    let mut p0_tables = Vec::new();
    let mut p1_tables = Vec::new();
    collect_tables(&doc.pages[0].nodes, &mut p0_tables);
    collect_tables(&doc.pages[1].nodes, &mut p1_tables);
    assert_eq!(p0_tables.len(), 1);
    assert_eq!(p1_tables.len(), 1);
}
