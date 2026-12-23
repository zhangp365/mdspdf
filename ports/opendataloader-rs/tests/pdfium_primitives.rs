#![cfg(feature = "pdfium")]

mod support;

use opendataloader_rs::{
    model::{ExtractError, LineOrientation, PageIndex, PdfPrimitiveSource, Rgba, TextRenderMode},
    pdfium::PdfiumExtractor,
};
use std::{path::PathBuf, thread, time::Instant};
use support::pdf_builder::{PageSpec, PdfBuilder};

#[test]
fn extracts_text_styles_colors_rotation_and_loose_boxes() {
    let mut pdf = PdfBuilder::new();
    pdf.add_page(
        PageSpec::new(600.0, 800.0)
            .text("F1", 12.0, 50.0, 720.0, "Regular body text")
            .text("F2", 18.0, 50.0, 680.0, "Bold Heading")
            .colored_text("F3", 14.0, 50.0, 640.0, [1.0, 0.0, 0.0], "Italic Red")
            .rotated_text_90("F1", 10.0, 300.0, 400.0, "Vertical"),
    );
    let doc = PdfiumExtractor.extract_bytes(&pdf.build(), None).unwrap();
    let page = &doc.pages[0];

    let regular = page
        .texts
        .iter()
        .find(|s| s.text.contains("Regular"))
        .expect("regular span");
    assert!(!regular.is_bold);
    assert!(!regular.is_italic);
    assert!((regular.font_size.value() - 12.0).abs() < 0.2);
    assert_eq!(regular.fill_color, Rgba::BLACK);
    assert!(regular.loose_bbox.height().value() >= regular.bbox.height().value());

    let bold = page
        .texts
        .iter()
        .find(|s| s.text.contains("Bold Heading"))
        .expect("bold span");
    assert!(bold.is_bold);
    assert!((bold.font_size.value() - 18.0).abs() < 0.2);

    let italic = page
        .texts
        .iter()
        .find(|s| s.text.contains("Italic Red"))
        .expect("italic span");
    assert!(italic.is_italic);
    assert_eq!(italic.fill_color, Rgba::new(255, 0, 0, 255));

    let rotated = page
        .texts
        .iter()
        .find(|s| s.text.contains("Vertical"))
        .unwrap_or_else(|| panic!("rotated span not found; texts={:?}", page.texts));
    assert!((rotated.rotation.value() - 90.0).abs() < 1.0);
}

#[test]
fn extracts_vector_lines_filters_backgrounds_and_transforms_form_xobjects() {
    let mut pdf = PdfBuilder::new();
    let nested_img = pdf.add_rgb_image(16, 16, [20, 40, 60]);
    let form_content = "\
        q 1 w 0 0 0 RG 0 10 m 100 10 l S Q\n\
        q 40 0 0 20 10 30 cm /ImNested Do Q\n";
    let form_id = pdf.add_form_xobject(
        [0.0, 0.0, 120.0, 80.0],
        form_content,
        &[("ImNested", nested_img)],
    );
    pdf.add_page(
        PageSpec::new(600.0, 800.0)
            .stroked_line(40.0, 700.0, 540.0, 700.0, 1.5, false)
            .stroked_line(40.0, 500.0, 40.0, 700.0, 1.0, true)
            .filled_rect(40.0, 650.0, 500.0, 1.2, [0.0, 0.0, 0.0])
            .filled_rect(40.0, 520.0, 500.0, 40.0, [0.9, 0.9, 0.9])
            .place_xobject("Fm1", form_id, [2.0, 0.0, 0.0, 2.0, 100.0, 200.0]),
    );
    let doc = PdfiumExtractor.extract_bytes(&pdf.build(), None).unwrap();
    let page = &doc.pages[0];

    assert!(page.lines.iter().any(|l| {
        l.orientation == LineOrientation::Horizontal
            && l.is_stroked
            && !l.is_dashed
            && (l.start.1.value() - 700.0).abs() < 0.5
            && (l.length().value() - 500.0).abs() < 0.5
    }));
    assert!(page.lines.iter().any(|l| {
        l.orientation == LineOrientation::Vertical
            && l.is_stroked
            && l.is_dashed
            && (l.start.0.value() - 40.0).abs() < 0.5
    }));
    assert!(page.lines.iter().any(|l| {
        l.orientation == LineOrientation::Horizontal
            && !l.is_stroked
            && (l.start.1.value() - 650.6).abs() < 1.0
    }));
    assert!(page.lines.iter().any(|l| {
        l.orientation == LineOrientation::Horizontal
            && (l.start.0.value() - 100.0).abs() < 1.0
            && (l.end.0.value() - 300.0).abs() < 1.0
            && (l.start.1.value() - 220.0).abs() < 1.0
    }));
    assert_eq!(page.rects.len(), 1);
    assert!((page.rects[0].bbox.height().value() - 40.0).abs() < 0.5);

    assert_eq!(page.images.len(), 1);
    let img = page.images[0];
    assert_eq!((img.pixel_width, img.pixel_height), (16, 16));
    assert!((img.bbox.left.value() - 120.0).abs() < 1.0);
    assert!((img.bbox.bottom.value() - 260.0).abs() < 1.0);
    assert!((img.bbox.width().value() - 80.0).abs() < 1.0);
    assert!((img.bbox.height().value() - 40.0).abs() < 1.0);
}

#[test]
fn extracts_uri_links_and_supports_page_selection_and_chinese_paths() {
    let mut pdf = PdfBuilder::new();
    pdf.add_page(
        PageSpec::new(600.0, 800.0)
            .text("F1", 12.0, 50.0, 700.0, "Page One Link")
            .uri_link([50.0, 695.0, 180.0, 715.0], "https://example.org/docs"),
    );
    pdf.add_page(PageSpec::new(600.0, 800.0).text("F1", 12.0, 50.0, 700.0, "Page Two"));
    pdf.add_page(PageSpec::new(600.0, 800.0).text("F1", 12.0, 50.0, 700.0, "Page Three"));
    let bytes = pdf.build();

    let dir = std::env::temp_dir().join(format!("mdspdf_中文路径_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file_path = dir.join("阶段1B_测试样本.pdf");
    std::fs::write(&file_path, &bytes).unwrap();

    let selection = [
        PageIndex::from_one_based(3).unwrap(),
        PageIndex::from_one_based(1).unwrap(),
    ];
    let from_mem = PdfiumExtractor
        .extract_bytes(&bytes, Some(&selection))
        .unwrap();
    let from_file = PdfiumExtractor
        .extract_path(&file_path, Some(&selection))
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);

    assert_eq!(from_mem, from_file);
    assert_eq!(from_mem.page_count, 3);
    assert_eq!(from_mem.pages.len(), 2);
    assert_eq!(from_mem.pages[0].index.one_based(), 3);
    assert!(from_mem.pages[0].texts[0].text.contains("Page Three"));
    assert_eq!(from_mem.pages[1].index.one_based(), 1);
    assert_eq!(from_mem.pages[1].links.len(), 1);
    assert_eq!(from_mem.pages[1].links[0].uri, "https://example.org/docs");

    let err = PdfiumExtractor
        .extract_bytes(&bytes, Some(&[PageIndex::from_one_based(4).unwrap()]))
        .unwrap_err();
    assert!(matches!(
        err,
        ExtractError::InvalidPageSelection { page_count: 3, .. }
    ));
}

#[test]
fn normalizes_rotated_page_coordinates() {
    let mut pdf = PdfBuilder::new();
    pdf.add_page(PageSpec::new(600.0, 800.0).with_rotate(90).text(
        "F1",
        12.0,
        100.0,
        200.0,
        "RotatedPage",
    ));
    let doc = PdfiumExtractor.extract_bytes(&pdf.build(), None).unwrap();
    let page = &doc.pages[0];
    assert!((page.rotation.value() - 90.0).abs() < 0.1);
    assert!((page.media_box.width().value() - 800.0).abs() < 0.5);
    assert!((page.media_box.height().value() - 600.0).abs() < 0.5);
    assert!(page.texts.iter().any(|s| s.text.contains("RotatedPage")));
}

#[test]
fn zh12_fullwidth_digits_normalized_and_pua_or_missing_tounicode() {
    let mut pdf = PdfBuilder::new();
    pdf.add_tounicode_font(
        "FGood",
        &[
            (b'A', 0xFF11),
            (b'B', 0xFF12),
            (b'C', 0x002E),
            (b'D', 0xFF15),
        ],
    );
    pdf.add_tounicode_font(
        "FPua",
        &[
            (b'A', 0x1001B0),
            (b'B', 0xE001),
            (b'C', 0xE002),
            (b'D', 0xE003),
        ],
    );
    pdf.add_unmapped_symbolic_font("FBad");

    pdf.add_page(PageSpec::new(600.0, 800.0).text("FGood", 12.0, 50.0, 700.0, "ABCDABCDABCD"));
    pdf.add_page(
        PageSpec::new(600.0, 800.0)
            .text(
                "F1",
                12.0,
                50.0,
                720.0,
                "Table Header Value 12.34 Normal Body Content",
            )
            .text("FPua", 12.0, 50.0, 680.0, "ABCDABCDABCD"),
    );
    pdf.add_page(PageSpec::new(600.0, 800.0).text("FBad", 12.0, 50.0, 700.0, "ABCDEABCDEABCDE"));

    let doc = PdfiumExtractor.extract_bytes(&pdf.build(), None).unwrap();
    let good = &doc.pages[0];
    // Fullwidth digits normalize to ASCII without losing decimal points or repetitions.
    let text: String = good.texts.iter().map(|span| span.text.as_str()).collect();
    assert_eq!(text, "12.512.512.5");
    assert!(!good.stats.has_encoding_issues);
    assert!(!good.stats.needs_ocr);

    let pua = &doc.pages[1];
    assert_eq!(pua.stats.pua_chars, 12);
    assert!(pua.stats.has_encoding_issues);
    assert!(!pua.stats.needs_ocr);

    let unmapped = &doc.pages[2];
    assert!(
        unmapped.stats.unicode_map_error_chars >= 10,
        "unmapped stats={:?} texts={:?}",
        unmapped.stats,
        unmapped.texts
    );
    assert!(unmapped.stats.has_encoding_issues);
    assert!(unmapped.stats.needs_ocr);
    assert!(doc.has_encoding_issues);
}

#[test]
fn zh13_image_caption_and_adjacent_body_do_not_misclassify_ocr() {
    let mut pdf = PdfBuilder::new();
    let img = pdf.add_rgb_image(32, 32, [80, 120, 160]);
    pdf.add_page(
        PageSpec::new(600.0, 800.0)
            .text("F2", 14.0, 50.0, 740.0, "Section 1 Overview")
            .place_xobject("Im1", img, [240.0, 0.0, 0.0, 180.0, 180.0, 500.0])
            .text("F1", 10.0, 210.0, 480.0, "Figure 1 System Architecture")
            .text(
                "F1",
                12.0,
                50.0,
                420.0,
                "Body paragraph below the figure describing the diagram details clearly.",
            ),
    );
    let doc = PdfiumExtractor.extract_bytes(&pdf.build(), None).unwrap();
    let page = &doc.pages[0];
    assert!(!page.stats.needs_ocr);
    assert_eq!(page.images.len(), 1);
    let img_box = page.images[0].bbox;
    let caption = page
        .texts
        .iter()
        .find(|s| s.text.contains("Figure 1"))
        .expect("caption span");
    assert!(caption.bbox.top.value() <= img_box.bottom.value());
    assert_eq!(img_box.overlap_area(caption.bbox), 0.0);
}

#[test]
fn zh14_distinguishes_pure_scan_pseudo_text_and_ocr_layer() {
    let mut pdf = PdfBuilder::new();
    let scan = pdf.add_rgb_image(64, 64, [240, 235, 220]);
    pdf.add_page(PageSpec::new(600.0, 800.0).place_xobject(
        "Im1",
        scan,
        [600.0, 0.0, 0.0, 800.0, 0.0, 0.0],
    ));
    pdf.add_page(
        PageSpec::new(600.0, 800.0)
            .place_xobject("Im1", scan, [600.0, 0.0, 0.0, 800.0, 0.0, 0.0])
            .text("F1", 9.0, 280.0, 20.0, "Page 1"),
    );
    pdf.add_page(
        PageSpec::new(600.0, 800.0)
            .place_xobject("Im1", scan, [600.0, 0.0, 0.0, 800.0, 0.0, 0.0])
            .invisible_text(
                "F1",
                12.0,
                50.0,
                700.0,
                "Recognized OCR layer line one with plenty of readable text.",
            )
            .invisible_text(
                "F1",
                12.0,
                50.0,
                680.0,
                "Second line confirming the page already has a usable text layer.",
            ),
    );
    let doc = PdfiumExtractor.extract_bytes(&pdf.build(), None).unwrap();
    assert!(doc.pages[0].stats.needs_ocr);
    assert!(doc.pages[1].stats.needs_ocr);
    assert!(!doc.pages[2].stats.needs_ocr);
    assert_eq!(doc.pages[2].stats.visible_non_whitespace_chars, 0);
    assert!(doc.pages[2].stats.invisible_non_whitespace_chars > 80);
    assert!(
        doc.pages[2]
            .texts
            .iter()
            .all(|s| s.render_mode == TextRenderMode::Invisible)
    );
}

#[test]
fn handles_corrupted_streams_invalid_fonts_empty_pages_huge_coords_and_concurrency() {
    let mut pdf = PdfBuilder::new();
    pdf.add_page(PageSpec::new(600.0, 800.0));
    pdf.add_page(
        PageSpec::new(600.0, 800.0)
            .raw_op("BT /FMissing 12 Tf 50 700 Td (Ghost) Tj ET")
            .raw_op("q 10000000 10000000 m 10000500 10000000 l S Q")
            .raw_op("@@@ broken operator stream !!! [ (unterminated")
            .text("F1", 12.0, 50.0, 650.0, "Recovered text"),
    );
    let valid_bytes = pdf.build();
    let doc = PdfiumExtractor.extract_bytes(&valid_bytes, None).unwrap();
    assert_eq!(doc.pages.len(), 2);
    assert!(!doc.pages[0].stats.needs_ocr);
    assert!(
        doc.pages[1]
            .texts
            .iter()
            .all(|s| s.bbox.left.value().is_finite())
    );

    let truncated = &valid_bytes[..valid_bytes.len() / 2];
    assert!(PdfiumExtractor.extract_bytes(truncated, None).is_err());
    assert!(PdfiumExtractor.extract_bytes(b"", None).is_err());

    let handles = (0..4)
        .map(|idx| {
            let bytes = valid_bytes.clone();
            thread::spawn(move || {
                if idx % 2 == 0 {
                    assert!(
                        PdfiumExtractor
                            .extract_bytes(b"%PDF-1.7\nbroken", None)
                            .is_err()
                    );
                }
                let extracted = PdfiumExtractor.extract_bytes(&bytes, None).unwrap();
                assert_eq!(extracted.page_count, 2);
            })
        })
        .collect::<Vec<_>>();
    for handle in handles {
        handle.join().unwrap();
    }
}

#[test]
#[ignore]
fn baseline_corpus_45_samples_extract_fast_and_classify_scans() {
    let _ = PdfiumExtractor.page_count_bytes(include_bytes!("fixtures/probe.pdf"));
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/pdf-baseline/inputs");
    let mut files = std::fs::read_dir(&dir)
        .expect("baseline inputs dir")
        .filter_map(|entry| entry.ok().map(|item| item.path()))
        .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("pdf"))
        .collect::<Vec<_>>();
    files.sort();
    assert_eq!(files.len(), 45);

    let pure_scans = [
        "25-image-handwritten-chinese.pdf",
        "26-image-textbook-chinese.pdf",
        "27-scan-handwritten-letter.pdf",
        "28-scan-archival-spread.pdf",
        "29-scan-formula-book.pdf",
    ];
    let mut per_page_ms = Vec::new();
    let mut total_ms = 0.0_f64;
    for path in &files {
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        let bytes = std::fs::read(path).unwrap();
        let started = Instant::now();
        let doc = PdfiumExtractor.extract_bytes(&bytes, None).unwrap();
        let elapsed = started.elapsed().as_secs_f64() * 1000.0;
        total_ms += elapsed;
        let amortized = elapsed / doc.pages.len().max(1) as f64;
        for page in &doc.pages {
            per_page_ms.push(amortized);
            let expected_scan = pure_scans.contains(&name.as_str());
            assert_eq!(
                page.stats.needs_ocr,
                expected_scan,
                "unexpected needs_ocr on {name} p{}",
                page.index.one_based()
            );
            if name == "30-scan-with-ocr-layer.pdf" {
                assert!(page.stats.invisible_non_whitespace_chars > 500);
            }
        }
    }
    per_page_ms.sort_by(f64::total_cmp);
    let median = per_page_ms[per_page_ms.len() / 2];
    let p90 = per_page_ms[(per_page_ms.len() * 9) / 10];
    let mean = total_ms / per_page_ms.len() as f64;
    println!(
        "CORPUS PASS: docs={} pages={} total_ms={total_ms:.2} median_ms={median:.2} mean_ms={mean:.2} p90_ms={p90:.2}",
        files.len(),
        per_page_ms.len()
    );
    assert!(
        median < 10.0,
        "median per-page extraction {median:.2}ms exceeded 10.0ms guardrail"
    );
}
