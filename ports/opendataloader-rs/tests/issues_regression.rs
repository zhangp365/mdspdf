#![cfg(feature = "pdfium")]

mod support;

use opendataloader_rs::{
    layout::{analyze_document, collect_page_text},
    model::{LayoutConfig, LayoutNode, PdfPrimitiveSource},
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

fn extract_and_analyze(bytes: &[u8]) -> Vec<LayoutNode> {
    let raw = PdfiumExtractor.extract_bytes(bytes, None).unwrap();
    let doc = analyze_document(&raw, &LayoutConfig::default());
    doc.pages.into_iter().flat_map(|p| p.nodes).collect()
}

fn assert_word_order(text: &str, words: &[&str]) {
    let mut prev: Option<usize> = None;
    for &word in words {
        let pos = text
            .find(word)
            .unwrap_or_else(|| panic!("missing \"{word}\" in:\n{text}"));
        if let Some(p) = prev {
            assert!(pos > p, "\"{word}\" out of order in:\n{text}");
        }
        prev = Some(pos);
    }
}

fn helvetica_char_width(ch: char) -> f32 {
    match ch {
        ' ' | 'i' | 'l' | 't' | 'f' | 'j' | 'r' | 'I' | '.' | ',' | ':' => 0.28,
        'm' | 'w' | 'M' | 'W' => 0.80,
        'A'..='Z' => 0.67,
        _ => 0.52,
    }
}

fn approx_width(text: &str, font_size: f32) -> f32 {
    text.chars().map(helvetica_char_width).sum::<f32>() * font_size
}

#[allow(clippy::too_many_arguments)]
fn build_column(
    mut spec: PageSpec,
    x: f32,
    top: f32,
    font_size: f32,
    line_dist: f32,
    para_dist: f32,
    paragraphs: &[(&str, usize)],
    seed: &mut usize,
) -> (PageSpec, f32) {
    let mut baseline = top;
    let col_width = 236.0;
    for (p_idx, &(name, line_count)) in paragraphs.iter().enumerate() {
        for l_idx in 0..line_count {
            if p_idx > 0 || l_idx > 0 {
                baseline -= if l_idx == 0 { para_dist } else { line_dist };
            }
            let target = if l_idx + 1 == line_count {
                col_width * 0.55
            } else {
                col_width
            };
            let mut line = if l_idx == 0 {
                name.to_string()
            } else {
                let w = SURVEY_WORDS[*seed % SURVEY_WORDS.len()];
                *seed += 1;
                w.to_string()
            };
            loop {
                let w = SURVEY_WORDS[*seed % SURVEY_WORDS.len()];
                let candidate = format!("{line} {w}");
                if approx_width(&candidate, font_size) > target {
                    break;
                }
                line = candidate;
                *seed += 1;
            }
            let spaces = line.bytes().filter(|&b| b == b' ').count();
            let gap = col_width - approx_width(&line, font_size);
            let word_spacing = if l_idx + 1 < line_count && spaces > 0 && gap > 0.0 {
                (gap / spaces as f32).min(font_size * 0.3)
            } else {
                0.0
            };
            spec = spec.word_spaced_text("F1", font_size, x, baseline, word_spacing, &line);
        }
    }
    (spec, baseline)
}

#[test]
fn issue396_columns_with_level_paragraph_gaps_read_column_by_column() {
    let mut seed = 0;
    let spec = PageSpec::new(595.0, 842.0);
    let (spec, _) = build_column(
        spec,
        51.0,
        733.0,
        10.0,
        12.0,
        25.0,
        &[("Amber", 4), ("Basil", 5), ("Coral", 3)],
        &mut seed,
    );
    let (spec, _) = build_column(
        spec,
        303.0,
        733.0,
        10.0,
        12.0,
        25.0,
        &[("Delta", 4), ("Ember", 3), ("Flint", 5)],
        &mut seed,
    );
    let mut pdf = PdfBuilder::new();
    pdf.add_page(spec);
    let text = collect_page_text(&extract_and_analyze(&pdf.build()));
    assert_word_order(
        &text,
        &["Amber", "Basil", "Coral", "Delta", "Ember", "Flint"],
    );
}

#[test]
fn issue396_different_text_sizes_read_column_by_column() {
    let mut seed = 0;
    let spec = PageSpec::new(595.0, 842.0);
    let (spec, _) = build_column(
        spec,
        51.0,
        733.0,
        9.0,
        11.0,
        26.4,
        &[("Amber", 5), ("Basil", 6)],
        &mut seed,
    );
    let (spec, _) = build_column(
        spec,
        303.0,
        733.0,
        16.0,
        19.0,
        42.4,
        &[("Delta", 3), ("Ember", 3)],
        &mut seed,
    );
    let mut pdf = PdfBuilder::new();
    pdf.add_page(spec);
    let diff_sizes = collect_page_text(&extract_and_analyze(&pdf.build()));
    assert_word_order(&diff_sizes, &["Amber", "Basil", "Delta", "Ember"]);
}

#[test]
fn issue396_wide_gap_sections_and_form_read_row_by_row() {
    let mut seed2 = 0;
    let spec2 = PageSpec::new(595.0, 842.0);
    let (spec2, end) = build_column(
        spec2,
        51.0,
        733.0,
        10.0,
        12.0,
        25.0,
        &[("Amber", 3), ("Basil", 4)],
        &mut seed2,
    );
    let (spec2, _) = build_column(
        spec2,
        303.0,
        733.0,
        10.0,
        12.0,
        25.0,
        &[("Delta", 4), ("Ember", 3)],
        &mut seed2,
    );
    let below = end - 38.0;
    let (spec2, _) = build_column(
        spec2,
        51.0,
        below,
        10.0,
        12.0,
        25.0,
        &[("Grove", 3), ("Haven", 4)],
        &mut seed2,
    );
    let (spec2, _) = build_column(
        spec2,
        303.0,
        below,
        10.0,
        12.0,
        25.0,
        &[("Ivory", 4), ("Jewel", 3)],
        &mut seed2,
    );
    let mut pdf2 = PdfBuilder::new();
    pdf2.add_page(spec2);
    let sections = collect_page_text(&extract_and_analyze(&pdf2.build()));
    assert_word_order(
        &sections,
        &[
            "Amber", "Basil", "Delta", "Ember", "Grove", "Haven", "Ivory", "Jewel",
        ],
    );
}

#[test]
fn issue396_form_rows_read_row_by_row() {
    let mut form_spec = PageSpec::new(595.0, 842.0);
    let rows = [
        ("Station", "Weather"),
        ("Leader", "Vessel"),
        ("Sample", "Remark"),
    ];
    for (idx, (left, right)) in rows.iter().enumerate() {
        let y = 733.0 - idx as f32 * 30.0;
        form_spec = form_spec
            .text(
                "F1",
                10.0,
                51.0,
                y,
                &format!("{left}: ____________________________________"),
            )
            .text(
                "F1",
                10.0,
                305.0,
                y,
                &format!("{right}: ____________________________________"),
            );
    }
    let mut pdf3 = PdfBuilder::new();
    pdf3.add_page(form_spec);
    let form_text = collect_page_text(&extract_and_analyze(&pdf3.build()));
    assert_word_order(
        &form_text,
        &["Station", "Weather", "Leader", "Vessel", "Sample", "Remark"],
    );
}

#[test]
fn issue396_rules_painted_together_do_not_hide_gutter() {
    let mut seed = 0;
    let spec = PageSpec::new(595.0, 842.0)
        .filled_rect(51.0, 741.7, 493.0, 1.02, [0.0, 0.0, 0.0])
        .filled_rect(51.0, 675.6, 241.0, 1.02, [0.0, 0.0, 0.0]);
    let (spec, _) = build_column(
        spec,
        51.0,
        726.0,
        10.0,
        12.0,
        18.0,
        &[("Apple", 4)],
        &mut seed,
    );
    let spec = spec.text("F2", 12.0, 51.0, 660.0, "Section Two");
    let (spec, _) = build_column(
        spec,
        51.0,
        638.0,
        10.0,
        12.0,
        18.0,
        &[("Birch", 4), ("Cedar", 4)],
        &mut seed,
    );
    let (spec, _) = build_column(
        spec,
        303.0,
        726.0,
        10.0,
        12.0,
        18.0,
        &[("Maple", 5), ("Nettle", 5)],
        &mut seed,
    );
    let mut pdf = PdfBuilder::new();
    pdf.add_page(spec);
    let text = collect_page_text(&extract_and_analyze(&pdf.build()));
    assert_word_order(
        &text,
        &["Apple", "Section Two", "Birch", "Cedar", "Maple", "Nettle"],
    );
}

#[test]
fn issue878_signature_block_columns_split_and_keep_guards() {
    let sig_spec = PageSpec::new(595.0, 842.0)
        .text(
            "F1",
            10.73,
            69.1,
            658.0,
            "The members of the board meet in the town hall on the first day of each",
        )
        .text(
            "F1",
            10.73,
            69.1,
            632.0,
            "month. All the points of the agenda are done, and the meeting closes.",
        )
        .text("F1", 10.73, 103.4, 606.0, "The Mayor")
        .text("F1", 10.73, 310.2, 606.0, "The Secretary of the meeting")
        .text("F1", 10.73, 95.9, 568.0, "First Member")
        .text("F1", 10.73, 310.2, 568.0, "Second Member");
    let mut pdf = PdfBuilder::new();
    pdf.add_page(sig_spec);
    let nodes = extract_and_analyze(&pdf.build());
    let text = collect_page_text(&nodes);
    assert_word_order(
        &text,
        &[
            "The Mayor",
            "First Member",
            "The Secretary of the meeting",
            "Second Member",
        ],
    );
    let mayor_para = nodes
        .iter()
        .find(|n| n.text().contains("The Mayor"))
        .unwrap();
    assert!(!mayor_para.text().contains("The Secretary"));
    assert!(mayor_para.text().contains("First Member"));
}

#[test]
fn issue878_toc_and_form_rows_keep_guards() {
    let toc_spec = PageSpec::new(595.0, 842.0)
        .text("F1", 10.73, 72.0, 700.0, "Preface of the book")
        .text("F1", 10.73, 500.0, 700.0, "iv")
        .text("F1", 10.73, 72.0, 674.0, "Introduction to the plan")
        .text("F1", 10.73, 500.0, 674.0, "ix")
        .text("F1", 10.73, 72.0, 648.0, "Appendix of the tables")
        .text("F1", 10.73, 500.0, 648.0, "A-12");
    let mut pdf_toc = PdfBuilder::new();
    pdf_toc.add_page(toc_spec);
    let toc_nodes = extract_and_analyze(&pdf_toc.build());
    let intro_node = toc_nodes
        .iter()
        .find(|n| n.text().contains("Introduction to the plan"))
        .unwrap();
    assert!(intro_node.text().contains("ix"));

    let form_spec = PageSpec::new(595.0, 842.0)
        .text("F1", 10.73, 72.0, 700.0, "Name of the town")
        .text("F1", 10.73, 300.0, 700.0, "Old Mill")
        .text("F1", 10.73, 72.0, 687.0, "Number of members")
        .text("F1", 10.73, 300.0, 687.0, "Fifteen")
        .text("F1", 10.73, 72.0, 674.0, "Day of the meeting")
        .text("F1", 10.73, 300.0, 674.0, "First Monday");
    let mut pdf_form = PdfBuilder::new();
    pdf_form.add_page(form_spec);
    let form_nodes = extract_and_analyze(&pdf_form.build());
    assert!(
        form_nodes
            .iter()
            .any(|n| n.text().contains("Number of members") && n.text().contains("Fifteen"))
    );
}

#[test]
fn issue878_image_between_rows_and_drawn_bullets_guards() {
    let mut pdf = PdfBuilder::new();
    let img_id = pdf.add_rgb_image(20, 10, [180, 180, 180]);
    pdf.add_page(
        PageSpec::new(595.0, 842.0)
            .text("F1", 10.73, 103.4, 606.0, "The Mayor")
            .text("F1", 10.73, 310.2, 606.0, "The Secretary of the meeting")
            .place_xobject("Im1", img_id, [100.0, 0.0, 0.0, 20.0, 103.4, 582.0])
            .text("F1", 10.73, 95.9, 568.0, "First Member")
            .text("F1", 10.73, 310.2, 568.0, "Second Member"),
    );
    let nodes = extract_and_analyze(&pdf.build());
    let role_pos = nodes
        .iter()
        .position(|n| n.text().contains("The Mayor"))
        .unwrap();
    let img_pos = nodes
        .iter()
        .position(|n| matches!(n, LayoutNode::Image(_)))
        .unwrap();
    let name_pos = nodes
        .iter()
        .position(|n| n.text().contains("First Member"))
        .unwrap();
    assert!(role_pos < img_pos && img_pos < name_pos);

    let mut pdf_bullets = PdfBuilder::new();
    pdf_bullets.add_page(
        PageSpec::new(595.0, 842.0)
            .filled_rect(72.0, 608.0, 4.0, 4.0, [0.0, 0.0, 0.0])
            .text("F1", 10.73, 84.0, 606.0, "First point of the vote")
            .text("F1", 10.73, 310.2, 606.0, "Adopted by the board")
            .filled_rect(72.0, 582.0, 4.0, 4.0, [0.0, 0.0, 0.0])
            .text("F1", 10.73, 84.0, 580.0, "Second point of the vote")
            .text("F1", 10.73, 310.2, 580.0, "Rejected by the board"),
    );
    let bullet_nodes = extract_and_analyze(&pdf_bullets.build());
    let first = bullet_nodes
        .iter()
        .find(|n| n.text().contains("First point of the vote"))
        .unwrap();
    assert!(first.text().contains("Adopted by the board"));
    if let LayoutNode::Paragraph(p) = first {
        assert!(p.lines[0].connected_bullet.is_some());
    }
}

#[test]
fn issue676_uri_links_bind_exact_substring_via_pdfium() {
    let mut pdf = PdfBuilder::new();
    pdf.add_page(
        PageSpec::new(595.0, 842.0)
            .text(
                "F1",
                12.0,
                72.0,
                700.0,
                "Read the release notes before installing.",
            )
            .uri_link([120.0, 696.0, 195.0, 714.0], "https://example.com/notes"),
    );
    let nodes = extract_and_analyze(&pdf.build());
    let linked_text: String = nodes
        .iter()
        .filter_map(|n| match n {
            LayoutNode::Paragraph(p) => Some(p),
            LayoutNode::Heading(h) => Some(&h.paragraph),
            _ => None,
        })
        .flat_map(|p| p.lines.iter())
        .flat_map(|l| l.spans.iter())
        .filter(|s| s.uri.as_deref() == Some("https://example.com/notes"))
        .map(|s| s.text.as_str())
        .collect();
    assert!(
        linked_text.contains("release"),
        "linked_text={linked_text:?}"
    );
    assert!(!linked_text.contains("Read"));
}
