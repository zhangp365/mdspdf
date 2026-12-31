mod support;

use opendataloader_rs::{
    layout::analyze_document,
    markdown::{MarkdownConfig, render_document},
    model::{
        BBox, FillGeometry, FilledRect, LayoutConfig, PaintOrder, Rgba, TextRenderMode, TextSpan,
    },
    pdfium::extract_file_with_config,
};
use std::path::PathBuf;
use support::mock_page::{make_raw_document, make_raw_page, make_raw_span};

fn span(text: &str, left: f32, y: f32, width: f32, size: f32, font: &str) -> TextSpan {
    let mut s = make_raw_span(text, left, y - 2.0, left + width, y + size, size, y);
    s.font_name = font.to_string();
    s
}

#[test]
fn visible_span_survives_invisible_duplicate_pass() {
    let mut visible = span("Country sourdough, 800 g", 40.0, 300.0, 140.0, 10.0, "Serif");
    visible.fill_color = Rgba::new(81, 44, 6, 255);
    visible.render_mode = TextRenderMode::Fill;
    visible.paint_order = PaintOrder(10);

    let mut invisible_dup = visible.clone();
    invisible_dup.render_mode = TextRenderMode::Invisible;
    invisible_dup.paint_order = PaintOrder(200);

    let page = make_raw_page(0, 420.0, 595.0, vec![visible, invisible_dup]);
    let analyzed = analyze_document(&make_raw_document(vec![page]), &LayoutConfig::default());
    let md = render_document(&analyzed, &MarkdownConfig::default()).combined_markdown();
    assert!(
        md.contains("Country sourdough, 800 g"),
        "visible text should not be dropped by an invisible duplicate pass: {md}"
    );
}

#[test]
fn page_wide_white_overprint_overlay_does_not_hide_body_text() {
    let mut s1 = span(
        "The varnish plate sits over the whole spread.",
        48.0,
        620.0,
        240.0,
        11.0,
        "Serif",
    );
    s1.paint_order = PaintOrder(10);
    let mut s2 = span(
        "Spot UV gloss highlights the photograph border.",
        48.0,
        600.0,
        250.0,
        11.0,
        "Serif",
    );
    s2.paint_order = PaintOrder(11);
    let mut s3 = span(
        "All visible text underneath must remain readable.",
        48.0,
        580.0,
        250.0,
        11.0,
        "Serif",
    );
    s3.paint_order = PaintOrder(12);
    let mut redacted = span("SECRET REDACTED LINE", 48.0, 500.0, 140.0, 11.0, "Serif");
    redacted.paint_order = PaintOrder(13);

    let mut page = make_raw_page(0, 595.0, 793.0, vec![s1, s2, s3, redacted]);
    page.rects.push(FilledRect {
        bbox: BBox::new(44.0, 495.0, 200.0, 515.0),
        fill_color: Rgba::WHITE,
        paint_order: PaintOrder(50),
        is_exact_rect: true,
        color_uncertain: false,
        geometry: FillGeometry::ExactRect,
        is_clipped_non_rect: false,
    });
    page.rects.push(FilledRect {
        bbox: BBox::new(0.0, 0.0, 595.0, 793.0),
        fill_color: Rgba::WHITE,
        paint_order: PaintOrder(100),
        is_exact_rect: true,
        color_uncertain: false,
        geometry: FillGeometry::ExactRect,
        is_clipped_non_rect: false,
    });

    let analyzed = analyze_document(&make_raw_document(vec![page]), &LayoutConfig::default());
    let md = render_document(&analyzed, &MarkdownConfig::default()).combined_markdown();
    assert!(
        md.contains("varnish plate"),
        "page-wide white overprint layer should not wipe body text: {md}"
    );
    assert!(
        !md.contains("SECRET REDACTED LINE"),
        "local white redaction box must still hide covered text: {md}"
    );
}

#[test]
fn drop_cap_handles_small_caps_and_duplicate_initial_letter() {
    let drop_h = make_raw_span("H", 40.0, 586.0, 62.0, 616.0, 28.0, 590.0);
    let line1 = span(
        "Half PAST SIX in the morning, and the roof still holds",
        66.0,
        604.0,
        240.0,
        10.0,
        "Serif",
    );
    let line2 = span(
        "the cold of the night. Carmen climbs the stairs.",
        66.0,
        590.0,
        220.0,
        10.0,
        "Serif",
    );

    let page = make_raw_page(0, 595.0, 793.0, vec![drop_h, line1, line2]);
    let analyzed = analyze_document(&make_raw_document(vec![page]), &LayoutConfig::default());
    let md = render_document(&analyzed, &MarkdownConfig::default()).combined_markdown();
    assert!(
        md.contains("Half PAST SIX"),
        "drop cap should keep single initial letter: {md}"
    );
    assert!(
        !md.contains("HHalf") && !md.contains("Hthe"),
        "drop cap must not double-prepend or attach to line 2: {md}"
    );
}

#[test]
fn narrow_column_monospace_prose_with_semicolon_is_not_code_block() {
    let lines = vec![
        span("magma Molten rock below the", 40.0, 500.0, 130.0, 8.5, "Courier"),
        span(
            "surface, with dissolved gases and",
            40.0,
            489.0,
            135.0,
            8.5,
            "Courier",
        ),
        span(
            "crystals; called lava once it erupts.",
            40.0,
            478.0,
            140.0,
            8.5,
            "Courier",
        ),
    ];
    let page = make_raw_page(0, 595.0, 793.0, lines);
    let analyzed = analyze_document(&make_raw_document(vec![page]), &LayoutConfig::default());
    let md = render_document(&analyzed, &MarkdownConfig::default()).combined_markdown();
    assert!(
        !md.contains("```"),
        "narrow-column monospace glossary prose should not be fenced as code: {md}"
    );
    assert!(md.contains("crystals; called lava once it erupts."));
}

#[test]
fn bottom_column_footnotes_defer_after_multi_column_body() {
    let col1_p1 = span(
        "My father had charge of a flour mill on the banks of the river",
        40.0,
        660.0,
        220.0,
        10.5,
        "Serif",
    );
    let col1_p2 = span(
        "where he worked for more than fifteen years until he was accused",
        40.0,
        645.0,
        220.0,
        10.5,
        "Serif",
    );
    let fn1_sup = make_raw_span("1", 40.0, 148.0, 44.0, 154.0, 6.0, 150.0);
    let fn1_txt = span(
        "Tejares is a small village on the left bank of the Tormes.",
        46.0,
        145.0,
        210.0,
        8.0,
        "Serif",
    );
    let col2_p1 = span(
        "of certain misdeeds done to the sacks of those who came to grind.",
        310.0,
        660.0,
        220.0,
        10.5,
        "Serif",
    );

    let page = make_raw_page(
        0,
        595.0,
        793.0,
        vec![col1_p1, col1_p2, fn1_sup, fn1_txt, col2_p1],
    );
    let analyzed = analyze_document(&make_raw_document(vec![page]), &LayoutConfig::default());
    let md = render_document(&analyzed, &MarkdownConfig::default()).combined_markdown();
    let idx_col1 = md.find("until he was accused").expect("col1 body missing");
    let idx_col2 = md
        .find("of certain misdeeds")
        .expect("col2 continuation missing");
    let idx_fn = md.find("Tejares is a small village").expect("fn missing");
    assert!(
        idx_col1 < idx_col2 && idx_col2 < idx_fn,
        "column-bottom footnote should appear after both body columns, got:\n{md}"
    );
}

fn postext_root() -> Option<PathBuf> {
    if let Ok(path) = std::env::var("MDSPDF_POSTEXT_ROOT") {
        let p = PathBuf::from(path);
        if p.exists() {
            return Some(p);
        }
    }
    let default = PathBuf::from("/tmp/postext");
    default.exists().then_some(default)
}

fn convert_postext_pdf(root: &std::path::Path, slug: &str, lang: &str) -> String {
    let pdf = root
        .join("apps/web/public/cookbook")
        .join(slug)
        .join(lang)
        .join(format!("{slug}.pdf"));
    assert!(pdf.exists(), "missing Postext fixture: {}", pdf.display());
    extract_file_with_config(
        &pdf,
        None,
        &LayoutConfig::default(),
        &MarkdownConfig::default(),
    )
    .expect("pdfium extract failed")
    .combined_markdown()
}

#[test]
fn postext_cookbook_minimal_8_regression_suite() {
    let Some(root) = postext_root() else {
        eprintln!(
            "Skipping Postext Cookbook 8-case regression suite (set MDSPDF_POSTEXT_ROOT to enable)"
        );
        return;
    };

    // 1. CJK horizontal novel (/ActualText recovery)
    let md = convert_postext_pdf(&root, "chinese-novel-horizontal", "en");
    assert!(
        md.chars().count() >= 2500,
        "chinese-novel-horizontal too short"
    );
    assert!(
        md.contains("我冒了严寒"),
        "missing ActualText body in chinese-novel-horizontal"
    );
    assert!(md.contains("故乡"));

    // 2. GB/T 7714 Chinese academic paper (/ActualText recovery)
    let md = convert_postext_pdf(&root, "gbt7714-chinese-paper", "en");
    assert!(
        md.chars().count() >= 3000,
        "gbt7714-chinese-paper too short"
    );

    // 3. Chinese official document (/ActualText recovery)
    let md = convert_postext_pdf(&root, "chinese-official-document", "en");
    assert!(
        md.chars().count() >= 900,
        "chinese-official-document too short"
    );

    // 4. Spot UV photo magazine (page-wide white overprint varnish overlay)
    let md = convert_postext_pdf(&root, "spot-uv-photo-magazine", "en");
    assert!(
        md.chars().count() >= 3500,
        "spot-uv-photo-magazine text wiped by varnish overlay: len={}",
        md.chars().count()
    );

    // 5. White-ink kraft menu (visible text surviving invisible duplicate pass)
    let md = convert_postext_pdf(&root, "white-ink-kraft-menu", "en");
    assert!(
        md.contains("Country sourdough"),
        "white-ink-kraft-menu missing menu items"
    );

    // 6. Multi-column novel with column-foot footnotes
    let md = convert_postext_pdf(&root, "novel-footnotes-column-foot", "en");
    assert!(md.contains("Tejares is a small village"));
    assert!(md.contains("Comendadores were knights"));
    let idx_accused = md.find("accused my father").expect("body missing");
    let idx_widowed = md.find("My widowed mother").expect("col2 missing");
    let idx_tejares = md.find("Tejares is a small village").expect("fn1 missing");
    assert!(
        idx_accused < idx_widowed && idx_widowed < idx_tejares,
        "column-foot footnotes should not splice between columns on page 2"
    );

    // 7. Margin glossary definitions (must not be misclassified as fenced code blocks)
    let md = convert_postext_pdf(&root, "glossary-definitions-in-margin", "en");
    assert!(
        !md.contains("```"),
        "glossary-definitions-in-margin should not emit fake code fences"
    );
    assert!(md.contains("crystals; called lava once it erupts."));

    // 8. Magazine threaded frames (drop cap attachment without Hthe / HHalf)
    let md = convert_postext_pdf(&root, "magazine-threaded-frames", "en");
    assert!(
        md.contains("Half PAST SIX in the morning, and the roof still holds the cold"),
        "drop cap should attach cleanly without Hthe/HHalf"
    );
    assert!(!md.contains("HHalf") && !md.contains("Hthe"));

    // 9. Variable font axes (smoke check in minimal suite)
    let md = convert_postext_pdf(&root, "variable-font-axes", "en");
    assert!(md.contains("Cut to size") && md.chars().count() >= 4500);
}
