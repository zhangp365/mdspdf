#![cfg(feature = "pdfium")]

mod support;

use opendataloader_rs::{
    layout::analyze_document,
    model::{
        LayoutConfig, LayoutDocument, LayoutNode, ListBlock, ListItem, NodeId, PdfPrimitiveSource,
    },
    pdfium::PdfiumExtractor,
};
use support::pdf_builder::{PageSpec, PdfBuilder};

const SURVEY_WORDS: &[&str] = &[
    "the", "survey", "of", "the", "coast", "shows", "layers", "of", "sand", "and", "clay", "that",
    "formed", "in", "shallow", "water", "near", "the", "shore", "over", "a", "long", "time",
    "while", "the", "sea", "went", "up", "and", "down", "and", "the", "wind", "moved", "the",
    "dunes", "along", "the", "beach", "so", "that", "each", "layer", "keeps", "a", "record", "of",
    "the", "place", "where", "it", "formed",
];

fn run_pdf(pdf: PdfBuilder) -> LayoutDocument {
    run_pdf_with_config(pdf, &LayoutConfig::default())
}

fn run_pdf_with_config(pdf: PdfBuilder, config: &LayoutConfig) -> LayoutDocument {
    let raw = PdfiumExtractor.extract_bytes(&pdf.build(), None).unwrap();
    analyze_document(&raw, config)
}

fn all_nodes(doc: &LayoutDocument) -> Vec<&LayoutNode> {
    let mut out = Vec::new();
    for page in &doc.pages {
        collect_nodes(&page.nodes, &mut out);
    }
    out
}

fn collect_nodes<'a>(nodes: &'a [LayoutNode], out: &mut Vec<&'a LayoutNode>) {
    for node in nodes {
        out.push(node);
        match node {
            LayoutNode::List(list) => {
                for item in &list.items {
                    collect_nodes(&item.contents, out);
                }
            }
            LayoutNode::HeaderFooter(hf) => collect_nodes(&hf.contents, out),
            _ => {}
        }
    }
}

fn all_text(doc: &LayoutDocument) -> String {
    doc.pages
        .iter()
        .flat_map(|p| p.nodes.iter())
        .map(LayoutNode::text)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

fn assert_text_order(doc: &LayoutDocument, snippets: &[&str]) {
    let text = all_text(doc);
    let mut prev: Option<usize> = None;
    for &snippet in snippets {
        let pos = text
            .find(snippet)
            .unwrap_or_else(|| panic!("missing \"{snippet}\" in:\n{text}"));
        if let Some(p) = prev {
            assert!(pos > p, "out of order at \"{snippet}\" in:\n{text}");
        }
        prev = Some(pos);
    }
}

fn list_with_item<'a>(doc: &'a LayoutDocument, needle: &str) -> Option<&'a ListBlock> {
    let mut found = None;
    for node in all_nodes(doc) {
        if let LayoutNode::List(list) = node
            && list.items.iter().any(|item| item.text().contains(needle))
        {
            found = Some(list);
        }
    }
    found
}

fn list_item_with<'a>(doc: &'a LayoutDocument, needle: &str) -> Option<&'a ListItem> {
    let mut found = None;
    for node in all_nodes(doc) {
        if let LayoutNode::List(list) = node {
            for item in &list.items {
                if item.text().contains(needle) {
                    found = Some(item);
                }
            }
        }
    }
    found
}

fn is_text_inside_list(nodes: &[LayoutNode], needle: &str, in_list: bool) -> bool {
    for node in nodes {
        match node {
            LayoutNode::List(list) => {
                for item in &list.items {
                    if is_text_inside_list(&item.contents, needle, true) {
                        return true;
                    }
                    if item.text().contains(needle) {
                        return true;
                    }
                }
            }
            LayoutNode::HeaderFooter(hf) => {
                if is_text_inside_list(&hf.contents, needle, in_list) {
                    return true;
                }
            }
            other => {
                if other.text().contains(needle) {
                    return in_list;
                }
            }
        }
    }
    false
}

fn deepest_own_text(doc: &LayoutDocument, needle: &str) -> Option<(Option<NodeId>, String, bool)> {
    let mut found = None;
    for node in all_nodes(doc) {
        match node {
            LayoutNode::List(list) => {
                for item in &list.items {
                    if item.text().contains(needle) {
                        found = Some((item.id, item.text(), false));
                    }
                }
            }
            LayoutNode::Heading(h) if h.paragraph.text().contains(needle) => {
                found = Some((h.id, h.paragraph.text(), true));
            }
            other if other.text().contains(needle) => {
                found = Some((other.id(), other.text(), false));
            }
            _ => {}
        }
    }
    found
}

fn add_bullets(mut page: PageSpec, x: f32, start_y: f32, texts: &[&str]) -> (PageSpec, f32) {
    let mut y = start_y;
    for (i, text) in texts.iter().enumerate() {
        y = start_y - i as f32 * 14.0;
        page = page.text("F1", 9.0, x, y, &format!("\u{2022} {text}"));
    }
    (page, y)
}

#[test]
fn issue354_bullets_across_section_titles_split_into_separate_lists() {
    let mut pdf1 = PdfBuilder::new();
    let p = PageSpec::new(595.0, 842.0).text("F2", 10.0, 72.0, 760.0, "Before you start");
    let (p, y) = add_bullets(
        p,
        72.0,
        742.0,
        &[
            "Read all the steps before you start.",
            "Put the parts on a clean table.",
            "Keep small parts away.",
        ],
    );
    let p = p.text("F2", 10.0, 72.0, y - 32.0, "While you work");
    let (p, _) = add_bullets(
        p,
        72.0,
        y - 50.0,
        &[
            "Turn off the power before opening.",
            "Use only the tools included.",
            "Do not use force.",
        ],
    );
    pdf1.add_page(p);
    let doc1 = run_pdf(pdf1);
    let l1 = list_with_item(&doc1, "Read all the steps").unwrap();
    let l2 = list_with_item(&doc1, "Turn off the power").unwrap();
    assert_ne!(l1.id, l2.id);
    assert!(!is_text_inside_list(
        &doc1.pages[0].nodes,
        "While you work",
        false
    ));
    assert_text_order(
        &doc1,
        &["Keep small parts", "While you work", "Turn off the power"],
    );
}

#[test]
fn issue354_two_column_bullets_across_section_titles_split() {
    let mut pdf2 = PdfBuilder::new();
    let p2 = PageSpec::new(595.0, 842.0)
        .text("F2", 10.0, 72.0, 760.0, "Before you start")
        .text("F2", 10.0, 72.0, 660.0, "While you work");
    let (p2, _) = add_bullets(
        p2,
        72.0,
        742.0,
        &[
            "Read all the steps.",
            "Put parts on table.",
            "Keep parts dry.",
        ],
    );
    let (p2, _) = add_bullets(
        p2,
        310.0,
        742.0,
        &["Check no part lost.", "Clean the table.", "Find the tools."],
    );
    let (p2, _) = add_bullets(
        p2,
        72.0,
        642.0,
        &["Turn off the power.", "Use box tools.", "Do not use force."],
    );
    let (p2, _) = add_bullets(
        p2,
        310.0,
        642.0,
        &["Work in dry room.", "Keep cover closed.", "Stop on smoke."],
    );
    pdf2.add_page(p2);
    let doc2 = run_pdf(pdf2);
    assert_ne!(
        list_with_item(&doc2, "Read all").unwrap().id,
        list_with_item(&doc2, "Turn off").unwrap().id
    );
    assert_ne!(
        list_with_item(&doc2, "Check no part").unwrap().id,
        list_with_item(&doc2, "Work in dry").unwrap().id
    );
    assert_text_order(
        &doc2,
        &["Keep parts dry", "While you work", "Turn off the power"],
    );
}

#[test]
fn issue354_guards_wrapped_lines_item_paragraph_and_next_page_connection() {
    let mut pdf_wrap = PdfBuilder::new();
    pdf_wrap.add_page(
        PageSpec::new(595.0, 842.0)
            .text("F2", 10.0, 72.0, 760.0, "Before you start")
            .text(
                "F1",
                9.0,
                72.0,
                742.0,
                "\u{2022} Read all the steps before you start, and keep",
            )
            .text("F1", 9.0, 80.0, 728.0, "this paper near you.")
            .text(
                "F1",
                9.0,
                72.0,
                714.0,
                "\u{2022} Put the parts on a clean table, in the order",
            )
            .text("F1", 9.0, 80.0, 700.0, "on the box.")
            .text(
                "F1",
                9.0,
                72.0,
                686.0,
                "\u{2022} Keep the small parts away from children.",
            ),
    );
    let doc_wrap = run_pdf(pdf_wrap);
    assert_eq!(
        list_with_item(&doc_wrap, "Read all").unwrap().id,
        list_with_item(&doc_wrap, "Keep the small").unwrap().id
    );

    let mut pdf_next = PdfBuilder::new();
    let (p1, _) = add_bullets(
        PageSpec::new(595.0, 842.0).text("F2", 10.0, 72.0, 760.0, "Before you start"),
        72.0,
        104.0,
        &[
            "Read all the steps first.",
            "Put the parts on a table.",
            "Keep the parts dry.",
        ],
    );
    let (p2, _) = add_bullets(
        PageSpec::new(595.0, 842.0),
        72.0,
        760.0,
        &[
            "Check that no part is lost.",
            "Clean the table.",
            "Find the tools.",
        ],
    );
    pdf_next.add_page(p1);
    pdf_next.add_page(p2);
    let doc_next = run_pdf(pdf_next);
    let first_list = list_with_item(&doc_next, "Read all the steps").unwrap();
    let second_list = list_with_item(&doc_next, "Find the tools").unwrap();
    assert_eq!(first_list.next_list_id, second_list.id);
    assert_eq!(second_list.previous_list_id, first_list.id);
}

#[test]
fn issue388_bold_step_headings_stay_separate_and_indented_first_lines_merge() {
    let mut pdf_steps = PdfBuilder::new();
    pdf_steps.add_page(
        PageSpec::new(595.0, 842.0)
            .text("F2", 8.0, 72.0, 700.0, "(1) Fill the tank")
            .text(
                "F1",
                8.0,
                84.0,
                684.5,
                "Open the cover of the tank and pour clean water",
            )
            .text("F1", 8.0, 84.0, 672.0, "up to the line on the side."),
    );
    let doc_steps = run_pdf(pdf_steps);
    let (_, heading_text, _) = deepest_own_text(&doc_steps, "(1) Fill the tank").unwrap();
    assert!(!heading_text.contains("Open the cover"));
    let (_, body_text, _) = deepest_own_text(&doc_steps, "Open the cover").unwrap();
    assert!(body_text.contains("up to the line on the side."));

    let mut pdf_bold_word = PdfBuilder::new();
    pdf_bold_word.add_page(
        PageSpec::new(595.0, 842.0)
            .text_runs(
                84.0,
                700.0,
                8.0,
                &[
                    ("F2", "Note:"),
                    ("F1", " use only clean water in the tank of the"),
                ],
            )
            .text(
                "F1",
                8.0,
                72.0,
                687.5,
                "machine, and change the water each day. Water that",
            )
            .text(
                "F1",
                8.0,
                72.0,
                675.0,
                "stays in the tank for a long time is not safe.",
            ),
    );
    let doc_bw = run_pdf(pdf_bold_word);
    let (id1, _, _) = deepest_own_text(&doc_bw, "Note:").unwrap();
    let (id2, _, _) = deepest_own_text(&doc_bw, "is not safe.").unwrap();
    assert_eq!(id1, id2);
}

#[test]
fn issue388_indented_bold_first_line_merges_with_body() {
    let mut pdf_indented_bold = PdfBuilder::new();
    pdf_indented_bold.add_page(
        PageSpec::new(595.0, 842.0)
            .text(
                "F2",
                8.0,
                84.0,
                700.0,
                "Keep the machine away from heat and from",
            )
            .text(
                "F1",
                8.0,
                72.0,
                687.5,
                "direct sun. Put it on a flat floor, at a short distance",
            )
            .text(
                "F1",
                8.0,
                72.0,
                675.0,
                "from the wall, so that air can move.",
            ),
    );
    let doc_ib = run_pdf(pdf_indented_bold);
    let (ib1, _, _) = deepest_own_text(&doc_ib, "Keep the machine").unwrap();
    let (ib2, _, _) = deepest_own_text(&doc_ib, "air can move.").unwrap();
    assert_eq!(ib1, ib2);
}

#[test]
fn issue626_title_and_quote_above_list_stay_outside_list_items() {
    let mut pdf = PdfBuilder::new();
    pdf.add_page(
        PageSpec::new(841.9, 595.3)
            .text("F1", 9.0, 45.4, 527.0, "1. Scope of the special terms")
            .text("F1", 9.0, 45.4, 490.0, "2. Benefits of the special terms")
            .text("F1", 10.0, 149.1, 545.0, "Special terms for dental care")
            .text(
                "F1",
                9.0,
                45.4,
                453.0,
                "3. Insured persons of the special terms",
            ),
    );
    let doc = run_pdf(pdf);
    assert!(!is_text_inside_list(
        &doc.pages[0].nodes,
        "Special terms for dental care",
        false
    ));
    assert_text_order(
        &doc,
        &[
            "Special terms for dental care",
            "1. Scope of the special terms",
        ],
    );

    let mut pdf_quote = PdfBuilder::new();
    pdf_quote.add_page(
        PageSpec::new(841.9, 595.3)
            .text("F1", 10.5, 28.3, 420.0, "1. Members meet to share")
            .text("F1", 13.0, 140.4, 507.0, "To meet others who are in")
            .text("F1", 13.0, 140.4, 491.0, "the same situation as the")
            .text("F1", 13.0, 140.4, 475.0, "one that you are in has an")
            .text("F1", 13.0, 140.4, 459.0, "effect on you that is truly")
            .text("F1", 13.0, 140.4, 443.0, "great and of an incredible")
            .text("F1", 13.0, 140.4, 427.0, "value.")
            .text("F1", 10.5, 28.3, 390.0, "2. Members build a network")
            .text("F1", 10.5, 28.3, 360.0, "3. Members join activities"),
    );
    let doc_q = run_pdf(pdf_quote);
    assert!(!is_text_inside_list(
        &doc_q.pages[0].nodes,
        "To meet others",
        false
    ));
    let (q1, _, _) = deepest_own_text(&doc_q, "To meet others").unwrap();
    let (q2, _, _) = deepest_own_text(&doc_q, "incredible value.").unwrap();
    assert_eq!(q1, q2);
}

#[test]
fn issue626_guards_note_and_image_below_item_stay_in_item() {
    let mut pdf = PdfBuilder::new();
    let img_id = pdf.add_rgb_image(60, 40, [64, 64, 64]);
    pdf.add_page(
        PageSpec::new(841.9, 595.3)
            .text("F1", 9.0, 45.4, 527.0, "1. Scope of the special terms")
            .text("F1", 9.0, 45.4, 490.0, "2. Benefits of the special terms")
            .text(
                "F1",
                8.0,
                62.4,
                466.0,
                "Note on the benefits of the special terms",
            )
            .place_xobject("Im1", img_id, [60.0, 0.0, 0.0, 40.0, 62.4, 415.0])
            .text(
                "F1",
                9.0,
                45.4,
                385.0,
                "3. Insured persons of the special terms",
            ),
    );
    let doc = run_pdf(pdf);
    let item = list_item_with(&doc, "2. Benefits of the special terms").unwrap();
    assert!(
        item.contents
            .iter()
            .any(|n| n.text().contains("Note on the benefits"))
    );
    assert!(
        item.contents
            .iter()
            .any(|n| matches!(n, LayoutNode::Image(_)))
    );
}

fn courier_agenda(lines: &[(&str, f32, usize)]) -> PageSpec {
    let mut page = PageSpec::new(595.0, 842.0);
    let mut y = 702.9 + 12.3;
    let mut after_marker = false;
    for &(text, x, skip) in lines {
        if !after_marker {
            y -= 12.3 * skip as f32;
        }
        after_marker = matches!(text, "-" | "o" | "1." | "2.");
        if !text.is_empty() {
            page = page.text("F4", 10.73, x, y, text);
        }
    }
    page
}

#[test]
fn issue755_wrapped_dash_line_joins_full_item_and_short_item_keeps_nested_list() {
    let wrapped = "Choice of the members who speak for the town at the regional";
    let dash = "- (one member and one deputy)";
    let full = "Sale of a part of the public land of the town to a neighbour";
    let mut pdf1 = PdfBuilder::new();
    pdf1.add_page(courier_agenda(&[
        ("o", 121.5, 1),
        ("Approval of the minutes of the last meeting", 139.0, 1),
        ("o", 121.5, 1),
        ("Allowance of the mayor and of the deputies", 139.0, 1),
        ("o", 121.5, 1),
        (wrapped, 139.0, 1),
        (dash, 139.0, 1),
        ("o", 121.5, 1),
        ("Choice of one member for the land board", 139.0, 1),
        ("o", 121.5, 1),
        (full, 139.0, 1),
    ]));
    let doc1 = run_pdf(pdf1);
    let item1 = list_item_with(&doc1, wrapped).unwrap();
    assert!(item1.text().contains("(one member and one deputy)"));
    assert!(item1.contents.is_empty());
    assert_eq!(list_with_item(&doc1, wrapped).unwrap().items.len(), 5);

    let mut pdf2 = PdfBuilder::new();
    pdf2.add_page(courier_agenda(&[
        ("o", 121.5, 1),
        ("Approval of the minutes of the last meeting", 139.0, 1),
        ("o", 121.5, 1),
        ("Allowance of the mayor", 139.0, 1),
        ("- first part of the allowance", 139.0, 1),
        ("- second part of the allowance", 139.0, 1),
        ("o", 121.5, 1),
        ("Budget of the town for the year", 139.0, 1),
        ("o", 121.5, 1),
        (full, 139.0, 1),
    ]));
    let doc2 = run_pdf(pdf2);
    let item2 = list_item_with(&doc2, "Allowance of the mayor").unwrap();
    assert!(!item2.text().contains("first part of the allowance"));
    assert!(
        item2
            .contents
            .iter()
            .any(|n| matches!(n, LayoutNode::List(l) if l.items.len() == 2))
    );
}

#[test]
fn issue755_nested_list_below_bullet_line_and_guards() {
    let mut pdf = PdfBuilder::new();
    let page = courier_agenda(&[
        ("Agenda of the meeting:", 69.1, 1),
        ("-", 86.5, 1),
        ("Public part", 104.0, 1),
        ("o", 121.5, 1),
        ("Approval of the minutes of the last meeting", 139.0, 1),
        ("o", 121.5, 1),
        ("Allowance of the mayor and of the deputies", 139.0, 1),
        ("1.", 121.5, 1),
        ("Budget of the town for the year", 139.0, 1),
        ("2.", 121.5, 1),
        ("Sale of a part of the public land", 139.0, 1),
        ("The secretary of the meeting signs the minutes.", 69.1, 1),
    ]);
    pdf.add_page(page);
    let doc = run_pdf(pdf);
    let parent = list_item_with(&doc, "Public part").expect("dash line should become parent item");
    assert!(
        parent
            .contents
            .iter()
            .any(|n| n.text().contains("Approval of the minutes"))
    );
    assert!(
        parent
            .contents
            .iter()
            .any(|n| n.text().contains("Sale of a part"))
    );

    let mut pdf_cross = PdfBuilder::new();
    pdf_cross.add_page(courier_agenda(&[
        ("Agenda of the meeting:", 69.1, 1),
        ("-", 86.5, 1),
        ("Public part", 104.0, 1),
        ("o", 121.5, 1),
        ("Approval of the minutes of the last meeting", 139.0, 1),
        ("o", 121.5, 1),
        ("Allowance of the mayor and of the deputies", 139.0, 1),
    ]));
    pdf_cross.add_page(courier_agenda(&[
        ("o", 121.5, 1),
        ("Budget of the town for the year", 139.0, 1),
        ("o", 121.5, 1),
        ("Sale of a part of the public land", 139.0, 1),
        ("The secretary of the meeting signs the minutes.", 69.1, 1),
    ]));
    let doc_cross = run_pdf(pdf_cross);
    let l1 = list_with_item(&doc_cross, "Approval of the minutes").unwrap();
    let l2 = list_with_item(&doc_cross, "Budget of the town").unwrap();
    assert_eq!(l1.next_list_id, l2.id);
    assert_eq!(l2.previous_list_id, l1.id);

    let mut pdf_guard = PdfBuilder::new();
    pdf_guard.add_page(courier_agenda(&[
        ("Agenda of the meeting:", 69.1, 1),
        ("1. Public part", 86.5, 1),
        ("o", 121.5, 1),
        ("Approval of the minutes of the last meeting", 139.0, 1),
        ("o", 121.5, 1),
        ("Budget of the town for the year", 139.0, 1),
    ]));
    let doc_guard = run_pdf(pdf_guard);
    assert!(list_item_with(&doc_guard, "Public part").is_none());
}

fn build_876_page(entries: &[(&str, f32, bool)]) -> PageSpec {
    let mut page = PageSpec::new(595.0, 842.0);
    let mut y = 700.0 + 24.6;
    for &(text, step, is_title) in entries {
        y -= step;
        let font = if is_title { "F2" } else { "F1" };
        page = page.text(font, 10.73, 69.1, y, text);
        if is_title {
            let width = text.len() as f32 * 5.6;
            page = page.filled_rect(69.1, y - 1.4, width, 1.2, [0.0, 0.0, 0.0]);
        }
    }
    page
}

#[test]
fn issue876_empty_lines_split_paragraphs_last_list_item_and_item_content() {
    let mut pdf_titles = PdfBuilder::new();
    pdf_titles.add_page(build_876_page(&[
        (
            "The town council meets on the first day of each month, and the",
            24.6,
            false,
        ),
        (
            "secretary of the board writes the minutes of the meeting.",
            12.3,
            false,
        ),
        ("Adopted by all the votes.", 24.6, false),
        ("2026-04-A-Allowances of the mayor", 24.6, true),
        ("The town council of the town,", 24.6, false),
        (
            "Considering the general code of the local authorities, and in",
            24.6,
            false,
        ),
        (
            "particular its articles on the allowances of the members,",
            12.3,
            false,
        ),
        (
            "Considering the minutes of the first meeting of the council,",
            24.6,
            false,
        ),
        (
            "Considering that the maximum of the allowances is set by the",
            24.6,
            false,
        ),
        (
            "index of the public service, and the board votes the rates.",
            12.3,
            false,
        ),
    ]));
    pdf_titles.add_page(build_876_page(&[
        ("2026-04-B-Vote of the tax rates", 24.6, true),
        (
            "The mayor recalls that the council votes the rates of the local",
            24.6,
            false,
        ),
        (
            "taxes each year, as the law of the year 1980 sets them.",
            12.3,
            false,
        ),
        ("Considering the general code of the taxes,", 24.6, false),
        ("Adopted by all the votes.", 24.6, false),
    ]));
    let doc_t = run_pdf(pdf_titles);
    let (_, title_a, is_h_a) = deepest_own_text(&doc_t, "2026-04-A-Allowances").unwrap();
    assert!(is_h_a && !title_a.contains("The town council of the town,"));
    let (_, title_b, is_h_b) = deepest_own_text(&doc_t, "2026-04-B-Vote").unwrap();
    assert!(is_h_b && !title_b.contains("The mayor recalls"));
}

#[test]
fn issue876_empty_lines_split_list_item_content() {
    let mut pdf_item = PdfBuilder::new();
    pdf_item.add_page(build_876_page(&[
        (
            "The members of the board meet in the town hall on the first day",
            24.6,
            false,
        ),
        (
            "of each month, and the agenda of the day has two points:",
            12.3,
            false,
        ),
        ("- The first point of the agenda of the day", 24.6, false),
        ("The first paragraph of the first point, which", 24.6, false),
        ("goes on in a second line of the paragraph.", 12.3, false),
        ("The second paragraph of the first point.", 24.6, false),
        ("The third paragraph of the first point.", 24.6, false),
        ("- The second point of the agenda of the day", 24.6, false),
        (
            "The mayor opens the meeting and gives the agenda of the day to",
            24.6,
            false,
        ),
        ("the members of the board of the town.", 12.3, false),
    ]));
    let doc_i = run_pdf(pdf_item);
    let (s_id, _, _) = deepest_own_text(&doc_i, "The second paragraph").unwrap();
    let (t_id, _, _) = deepest_own_text(&doc_i, "The third paragraph").unwrap();
    assert_ne!(s_id, t_id);
    let (_, first_p, _) = deepest_own_text(&doc_i, "The first paragraph").unwrap();
    assert!(first_p.contains("goes on in a second line"));
}

const ISSUE888_UNION_LINES: &[(&str, f32, bool)] = &[
    (
        "After this report, the council decides by all the votes or by the",
        24.6,
        false,
    ),
    ("majority of the votes:", 12.3, false),
    (
        "- To elect one member and one deputy member of the board",
        24.6,
        false,
    ),
    (
        "This decision replaces the decision of the last meeting of the",
        24.6,
        false,
    ),
    ("council, which elected two members.", 12.3, false),
    ("Vote :", 24.6, false),
    ("Adopted by all the votes.", 24.6, false),
    ("2026-04-F-Members of the water union", 24.6, true),
    (
        "The mayor recalls that the town is a member of the water union, and",
        24.6,
        false,
    ),
    (
        "that the union asks each town for one member and one deputy member.",
        12.3,
        false,
    ),
    (
        "- To elect one other member and one other deputy member",
        24.6,
        false,
    ),
    ("Vote :", 24.6, false),
    ("Adopted by all the votes.", 24.6, false),
    ("2026-04-G-Members of the energy union", 24.6, true),
    (
        "Considering the elections of the town council of this year,",
        24.6,
        false,
    ),
    (
        "Considering that the town is a member of the energy union, and that",
        24.6,
        false,
    ),
    ("the union asks each town for one member.", 12.3, false),
];

#[test]
fn issue888_list_between_items_of_another_list_stays_separate() {
    let mut pdf = PdfBuilder::new();
    pdf.add_page(build_876_page(ISSUE888_UNION_LINES));
    let doc = run_pdf(pdf);
    for title in ["2026-04-F-Members", "2026-04-G-Members"] {
        assert!(
            doc.pages[0]
                .nodes
                .iter()
                .any(|n| matches!(n, LayoutNode::Heading(h) if h.paragraph.text().contains(title))),
            "missing top-level heading {title}"
        );
    }
    assert_text_order(
        &doc,
        &[
            "To elect one member",
            "2026-04-F-Members",
            "To elect one other",
            "2026-04-G-Members",
        ],
    );
}

#[test]
fn issue888_toc_list_between_parts_preserves_order() {
    let mut pdf_toc = PdfBuilder::new();
    pdf_toc.add_page(build_876_page(&[
        ("Introduction 7", 24.6, false),
        ("1. Changing practices of the town 7", 12.3, false),
        ("2. Core and periphery of the town 12", 12.3, false),
        ("Part I: New streets, different houses 21", 12.3, false),
        ("3. The street as a market 26", 12.3, false),
        ("4. The houses of the street 30", 12.3, false),
        (
            "Part II: From one town to a network of towns 45",
            12.3,
            false,
        ),
        ("5. The bridges of the town 50", 12.3, false),
        ("6. The roads between the towns 58", 12.3, false),
        ("Notes 137", 12.3, false),
    ]));
    let doc_toc = run_pdf(pdf_toc);
    assert_text_order(
        &doc_toc,
        &[
            "2. Core and periphery",
            "Part I: New streets",
            "3. The street as a market",
            "Part II: From one town",
            "5. The bridges",
        ],
    );
}

#[test]
fn issue904_steps_drawn_out_of_order_become_single_ordered_list() {
    let steps: &[&[&str]] = &[
        &[
            "(1) Connect the power cable when",
            "the setup of the product is done.",
        ],
        &[
            "(2) Read the message on the screen,",
            "and touch the button below it.",
            "- Keep 10 cm free at each side.",
        ],
        &["(3) Touch the start button to fill", "the tank with water."],
        &["(4) The main screen comes up."],
    ];
    let mut page = PageSpec::new(595.0, 842.0);
    for &step_idx in &[0usize, 2, 1, 3] {
        let base = 700.0 - step_idx as f32 * 48.0;
        for (i, &text) in steps[step_idx].iter().enumerate() {
            let x = if i == 0 { 300.0 } else { 314.0 };
            page = page.text("F1", 9.0, x, base - i as f32 * 12.0, text);
        }
    }
    let mut pdf = PdfBuilder::new();
    pdf.add_page(page);
    let doc = run_pdf(pdf);
    let list = list_with_item(&doc, "(1) Connect").expect("missing merged step list");
    assert_eq!(list.items.len(), 4);
    assert!(list.items[0].text().starts_with("(1) Connect"));
    assert!(list.items[1].text().starts_with("(2) Read"));
    assert!(list.items[2].text().starts_with("(3) Touch"));
    assert!(list.items[3].text().starts_with("(4) The main"));
    assert_text_order(&doc, &["(2) Read", "Keep 10 cm free", "(3) Touch"]);

    let mut pdf_guard = PdfBuilder::new();
    pdf_guard.add_page(
        PageSpec::new(595.0, 842.0)
            .text("F1", 9.0, 300.0, 700.0, "(1) Open the box of the product.")
            .text("F1", 9.0, 314.0, 688.0, "(1) Cut the tape on the top.")
            .text("F1", 9.0, 314.0, 676.0, "(2) Lift the cover of the box.")
            .text("F1", 9.0, 300.0, 660.0, "(2) Take out the product."),
    );
    let doc_g = run_pdf(pdf_guard);
    let inner = list_with_item(&doc_g, "(1) Cut the tape").unwrap();
    assert_eq!(inner.items.len(), 2);
    assert_text_order(
        &doc_g,
        &[
            "(1) Open the box",
            "(1) Cut the tape",
            "(2) Lift the cover",
            "(2) Take out",
        ],
    );
}

#[test]
fn issue905_numbered_section_titles_stay_before_their_text_and_caption_guard() {
    let mut pdf = PdfBuilder::new();
    pdf.add_page(
        PageSpec::new(595.0, 842.0)
            .text("F2", 10.0, 72.0, 760.0, "1) Daily checks")
            .text("F2", 10.0, 72.0, 620.0, "2) Cleaning")
            .text(
                "F2",
                9.0,
                72.0,
                730.0,
                "Q1. Did you use the product in the last week?",
            )
            .text(
                "F1",
                9.0,
                72.0,
                716.0,
                "If not, let the water run for one minute first.",
            )
            .text(
                "F2",
                9.0,
                72.0,
                690.0,
                "Q2. Is the tray of the product empty?",
            )
            .text(
                "F1",
                9.0,
                72.0,
                676.0,
                "Empty the tray each day, so that it does not run over.",
            )
            .text(
                "F1",
                9.0,
                72.0,
                590.0,
                "Clean the body of the product with a soft and dry cloth.",
            )
            .text(
                "F1",
                9.0,
                72.0,
                576.0,
                "Do not use water or soap on the body of the product.",
            ),
    );
    let doc = run_pdf(pdf);
    assert_text_order(
        &doc,
        &[
            "1) Daily checks",
            "Q1. Did you use",
            "Empty the tray",
            "2) Cleaning",
            "Clean the body",
        ],
    );
    if let Some(l1) = list_with_item(&doc, "1) Daily checks") {
        assert!(!l1.text().contains("2) Cleaning"));
    }
}

#[test]
fn issue905_caption_inside_numbered_exercises_keeps_list_intact() {
    let mut pdf_cap = PdfBuilder::new();
    pdf_cap.add_page(
        PageSpec::new(595.0, 842.0)
            .text("F2", 10.0, 72.0, 760.0, "Exercises")
            .text(
                "F1",
                9.0,
                72.0,
                742.0,
                "1. Find the length of the side of the box.",
            )
            .text(
                "F1",
                9.0,
                72.0,
                728.0,
                "2. Find the area of the top of the box.",
            )
            .text(
                "F1",
                9.0,
                72.0,
                714.0,
                "3. Find the volume of the box in the figure.",
            )
            .text("F1", 9.0, 72.0, 688.0, "Figure 2 for exercise 3.")
            .text(
                "F1",
                9.0,
                72.0,
                662.0,
                "4. Find the mass of the box when it is full.",
            ),
    );
    let doc_cap = run_pdf(pdf_cap);
    assert_eq!(
        list_with_item(&doc_cap, "1. Find the length").unwrap().id,
        list_with_item(&doc_cap, "4. Find the mass").unwrap().id
    );
}

fn add_justified_para(
    mut page: PageSpec,
    x: f32,
    width: f32,
    top: f32,
    lines_count: usize,
    name: &str,
    seed: &mut usize,
) -> (PageSpec, f32) {
    let mut y = top;
    for l in 0..lines_count {
        let target = if l + 1 == lines_count {
            width * 0.55
        } else {
            width
        };
        let mut line = if l == 0 {
            name.to_string()
        } else {
            let w = SURVEY_WORDS[*seed % SURVEY_WORDS.len()];
            *seed += 1;
            w.to_string()
        };
        while (line.len() as f32 + 6.0) * 5.0 < target {
            let w = SURVEY_WORDS[*seed % SURVEY_WORDS.len()];
            *seed += 1;
            line.push(' ');
            line.push_str(w);
        }
        page = page.text("F1", 9.96, x, y, &line);
        if l + 1 < lines_count {
            y -= 12.0;
        }
    }
    (page, y)
}

#[test]
fn issue913_list_label_painted_before_right_column_heading_stays_with_item() {
    let mut seed = 0;
    let mut page = PageSpec::new(595.0, 842.0);
    let mut y = 722.0;
    for (i, &(item_name, para_name, count)) in [
        ("Apple notes:", "Alder", 8usize),
        ("Birch notes:", "Beech", 8),
        ("Cedar notes:", "Cherry", 16),
    ]
    .iter()
    .enumerate()
    {
        page = page
            .text("F1", 9.96, 51.0, y, &format!("{}.", i + 1))
            .text("F3", 9.96, 70.2, y, item_name);
        let (next_page, end_y) =
            add_justified_para(page, 51.0, 241.0, y - 16.0, count, para_name, &mut seed);
        page = next_page;
        y = end_y - 20.0;
    }
    page = page.text("F2", 10.96, 303.3, 724.0, "2.1 Upper Plain");
    let (p, _) = add_justified_para(page, 303.3, 241.0, 704.0, 35, "Maple", &mut seed);
    let p = p
        .text("F1", 9.96, 51.0, 266.0, "4.")
        .text("F2", 10.96, 303.3, 268.03, "2.1.1 Survey Methods and Their")
        .text("F2", 10.96, 337.8, 255.62, "Results");
    let (p, _) = add_justified_para(p, 303.3, 241.0, 237.62, 10, "Nettle", &mut seed);
    let p = p.text("F3", 9.96, 70.2, 266.0, "Willow notes:");
    let (p, _) = add_justified_para(p, 51.0, 241.0, 250.0, 12, "Daisy", &mut seed);

    let mut pdf = PdfBuilder::new();
    pdf.add_page(p);
    let doc = run_pdf(pdf);
    let text = all_text(&doc);
    assert!(
        text.contains("4. Willow notes:"),
        "missing merged label:\n{text}"
    );
    assert_eq!(
        list_with_item(&doc, "3. Cedar notes:").unwrap().id,
        list_with_item(&doc, "4. Willow notes:").unwrap().id
    );
    assert_text_order(
        &doc,
        &[
            "Apple",
            "Alder",
            "Birch",
            "Beech",
            "Cedar",
            "Cherry",
            "Willow",
            "Daisy",
            "Upper Plain",
            "Maple",
            "Survey Methods",
            "Nettle",
        ],
    );
}
