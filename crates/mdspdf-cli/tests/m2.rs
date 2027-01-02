mod common;
use common::*;
use mdspdf_core::{PageNumber, Password, PdfEngine, PdfSource, TextExtractor, versions};
use std::fs;
use std::io::Read;
#[cfg(feature = "test-hooks")]
use std::process::Command;

#[cfg(feature = "test-hooks")]
#[test]
fn cancellation_preserves_destination_and_other_instance() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("in.pdf");
    let output = dir.path().join("existing.pdf");
    pdf(&input, 3, false);
    fs::write(&output, b"keep me").unwrap();
    let mut slow = Command::new(env!("CARGO_BIN_EXE_mdspdf"))
        .args(["rotate", "--degrees", "90", "--force", "--json"])
        .arg(&input)
        .arg("-o")
        .arg(&output)
        .env("MDSPDF_TEST_CANCEL_AFTER_MS", "200")
        .env("MDSPDF_TEST_WORKER_SLEEP_MS", "30000")
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let info = report(&[input.as_os_str()], 0);
    assert_eq!(info["pages"], 3);
    assert_eq!(slow.wait().unwrap().code(), Some(130));
    let mut stdout = String::new();
    slow.stdout
        .take()
        .unwrap()
        .read_to_string(&mut stdout)
        .unwrap();
    let json: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(json["error"]["code"], "interrupted");
    assert_eq!(fs::read(output).unwrap(), b"keep me");
    assert!(fs::read_dir(dir.path()).unwrap().all(|e| {
        !e.unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".mdspdf-")
    }));
}

#[cfg(feature = "test-hooks")]
#[test]
fn cancellation_during_pandoc() {
    let dir = tempfile::tempdir().unwrap();
    let fake = dir.path().join(if cfg!(windows) {
        "pandoc.exe"
    } else {
        "pandoc"
    });
    fs::copy(env!("CARGO_BIN_EXE_mdspdf"), fake).unwrap();
    let input = dir.path().join("in.md");
    let output = dir.path().join("out.docx");
    fs::write(&input, "# Test").unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_mdspdf"))
        .arg(&input)
        .arg("-o")
        .arg(&output)
        .arg("--json")
        .env("PATH", dir.path())
        .env("MDSPDF_TEST_PANDOC_VERSION", "3.10")
        .env("MDSPDF_TEST_PANDOC_SLEEP_MS", "30000")
        .env("MDSPDF_TEST_CANCEL_AFTER_MS", "500")
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(130));
    assert!(!output.exists());
}

#[test]
fn directory_quota_is_checked_before_publish() {
    let dir = tempfile::tempdir().unwrap();
    let destination = dir.path().join("out");
    let staged = mdspdf_core::DirectoryOutput::prepare(&destination).unwrap();
    let file = fs::File::create(staged.path().join("large")).unwrap();
    file.set_len(mdspdf_core::MAX_OUTPUT_BYTES + 1).unwrap();
    drop(file);
    assert!(matches!(
        staged.commit(),
        Err(mdspdf_core::OutputError::OutputTooLarge(_))
    ));
    assert!(!destination.exists());
}

#[test]
fn passwords_rewrites_and_selected_rotation() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("in.pdf");
    pdf(&input, 5, false);
    let user = dir.path().join("user.txt");
    let owner = dir.path().join("owner.txt");
    fs::write(&user, " open secret  \r\n").unwrap();
    fs::write(&owner, "owner secret\n").unwrap();
    let encrypted = dir.path().join("encrypted.pdf");
    let result = report(
        &[
            "encrypt".as_ref(),
            input.as_os_str(),
            "--password-file".as_ref(),
            user.as_os_str(),
            "--owner-password-file".as_ref(),
            owner.as_os_str(),
            "-o".as_ref(),
            encrypted.as_os_str(),
        ],
        0,
    );
    assert_eq!(result["output_encrypted"], true);
    assert_eq!(result["encryption"]["algorithm"], "AES-256");
    assert_eq!(
        report(&[encrypted.as_os_str()], 3)["error"]["code"],
        "password_required"
    );
    let wrong = dir.path().join("wrong.txt");
    fs::write(&wrong, "wrong").unwrap();
    assert_eq!(
        report(
            &[
                encrypted.as_os_str(),
                "--password-file".as_ref(),
                wrong.as_os_str()
            ],
            3
        )["error"]["code"],
        "invalid_password"
    );
    let info = report(
        &[
            encrypted.as_os_str(),
            "--password-file".as_ref(),
            user.as_os_str(),
        ],
        0,
    );
    assert_eq!(info["encrypted"], true);
    assert_eq!(info["pages_needing_ocr"], serde_json::json!([]));
    for (n, password) in [&user, &owner].into_iter().enumerate() {
        let output = dir.path().join(format!("decrypted-{n}.pdf"));
        let result = report(
            &[
                "decrypt".as_ref(),
                encrypted.as_os_str(),
                "--password-file".as_ref(),
                password.as_os_str(),
                "-o".as_ref(),
                output.as_os_str(),
            ],
            0,
        );
        assert_eq!(result["output_encrypted"], false);
        assert_eq!(result["was_encrypted"], true);
    }
    let rotated = dir.path().join("rotated.pdf");
    let result = report(
        &[
            "rotate".as_ref(),
            encrypted.as_os_str(),
            "--password-file".as_ref(),
            user.as_os_str(),
            "--degrees".as_ref(),
            "90".as_ref(),
            "--pages".as_ref(),
            "4,2-3,2".as_ref(),
            "-o".as_ref(),
            rotated.as_os_str(),
        ],
        0,
    );
    assert_eq!(result["rotated_pages"], serde_json::json!([2, 3, 4]));
    assert_eq!(result["output_encrypted"], true);
    let plain = dir.path().join("rotation-plain.pdf");
    report(
        &[
            "decrypt".as_ref(),
            rotated.as_os_str(),
            "--password-file".as_ref(),
            user.as_os_str(),
            "-o".as_ref(),
            plain.as_os_str(),
        ],
        0,
    );
    let doc = lopdf::Document::load(plain).unwrap();
    for (number, id) in doc.get_pages() {
        let rotation = doc
            .get_dictionary(id)
            .unwrap()
            .get(b"Rotate")
            .ok()
            .and_then(|o| o.as_i64().ok())
            .unwrap_or(0);
        assert_eq!(rotation, if (2..=4).contains(&number) { 90 } else { 0 });
    }
    let optimized = dir.path().join("optimized.pdf");
    let result = report(
        &[
            "optimize".as_ref(),
            input.as_os_str(),
            "-o".as_ref(),
            optimized.as_os_str(),
        ],
        0,
    );
    assert!(result["input_bytes"].as_u64().unwrap() > 0);
    assert!(result["saved_bytes"].is_number());
    assert!(!result.to_string().contains("secret"));
}

#[test]
fn new_rewrites_share_signature_preflight_and_password_rules() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("signed.pdf");
    let password = dir.path().join("password.txt");
    fs::write(&password, "secret").unwrap();
    pdf(&input, 1, false);
    signature(&input, "certification");
    for operation in ["optimize", "encrypt", "decrypt"] {
        let output = dir.path().join(format!("{operation}.pdf"));
        let mut args = vec![
            operation.as_ref(),
            input.as_os_str(),
            "-o".as_ref(),
            output.as_os_str(),
        ];
        if operation == "encrypt" {
            args.extend(["--password-file".as_ref(), password.as_os_str()]);
        }
        assert_eq!(report(&args, 2)["error"]["code"], "signed_pdf");
        assert!(!output.exists());
    }
    for bytes in [vec![255], vec![b'x'; 1025], vec![0]] {
        fs::write(&password, bytes).unwrap();
        assert_eq!(
            report(
                &[
                    input.as_os_str(),
                    "--password-file".as_ref(),
                    password.as_os_str()
                ],
                2
            )["error"]["code"],
            "invalid_arguments"
        );
    }
}

#[test]
fn text_selection_stdout_partial_and_pdf_txt_match() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("in.pdf");
    let text = dir.path().join("text.txt");
    let converted = dir.path().join("converted.txt");
    pdf(&input, 5, false);
    let args = [
        "extract-text".as_ref(),
        input.as_os_str(),
        "--pages".as_ref(),
        "5,1-3,1".as_ref(),
        "-o".as_ref(),
        text.as_os_str(),
    ];
    let result = report(&args, 0);
    assert_eq!(result["processed_pages"], serde_json::json!([1, 2, 3, 5]));
    let contents = fs::read_to_string(&text).unwrap();
    assert_eq!(contents.matches('\x0c').count(), 3);
    let stdout = run(&[
        "extract-text".as_ref(),
        input.as_os_str(),
        "--pages".as_ref(),
        "5,1-3,1".as_ref(),
    ]);
    assert!(stdout.status.success());
    assert_eq!(String::from_utf8(stdout.stdout).unwrap(), contents);
    report(
        &[
            input.as_os_str(),
            "--pages".as_ref(),
            "5,1-3,1".as_ref(),
            "-o".as_ref(),
            converted.as_os_str(),
        ],
        0,
    );
    assert_eq!(fs::read(converted).unwrap(), contents.as_bytes());
    let mixed = dir.path().join("mixed.pdf");
    pdf(&mixed, 2, true);
    let partial = dir.path().join("partial.txt");
    let args = [
        "extract-text".as_ref(),
        mixed.as_os_str(),
        "-o".as_ref(),
        partial.as_os_str(),
    ];
    report(&args, 4);
    assert!(!partial.exists());
    let mut args = args.to_vec();
    args.push("--allow-partial".as_ref());
    let result = report(&args, 0);
    assert_eq!(result["status"], "partial");
    assert_eq!(result["skipped_pages"], serde_json::json!([2]));
    assert!(
        result["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|warning| {
                warning["code"] == "partial_extraction"
                    && warning["skipped_pages"] == serde_json::json!([2])
            })
    );
}

#[test]
fn mixed_pdf_embeds_ocr_pages_without_a_native_text_majority() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("mixed.pdf");
    let out = dir.path().join("mixed.md");
    pdf(&input, 2, true);

    let result = report(&[input.as_os_str(), "-o".as_ref(), out.as_os_str()], 0);
    assert_eq!(result["processed_pages"], serde_json::json!([1, 2]));
    assert_eq!(result["skipped_pages"], serde_json::json!([]));
    assert_eq!(result["pages_needing_ocr"], serde_json::json!([2]));
    assert!(
        result["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| { w["code"] == "ocr_pages_embedded" && w["pages"] == serde_json::json!([2]) })
    );
    let markdown = fs::read_to_string(&out).unwrap();
    assert!(markdown.find("Unique source page 1").unwrap() < markdown.find("![").unwrap());

    let scan_only = dir.path().join("scan-only.md");
    report(
        &[
            input.as_os_str(),
            "--pages".as_ref(),
            "2".as_ref(),
            "--allow-partial".as_ref(),
            "-o".as_ref(),
            scan_only.as_os_str(),
        ],
        4,
    );
    assert!(!scan_only.exists());
}

#[test]
fn born_digital_visual_pages_convert_and_report_without_allow_partial() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("report.pdf");
    born_digital_pdf(&input);

    // info：视觉页透明报告，不触发 OCR 拦截
    let info = report(&["info".as_ref(), input.as_os_str()], 0);
    assert_eq!(info["pages_needing_ocr"], serde_json::json!([]));
    assert_eq!(info["visual_only_pages"], serde_json::json!([6]));

    // convert -> GFM 文件：不加 --allow-partial 即 exit 0，视觉页切图落盘并内联
    let md_out = dir.path().join("report.md");
    let assets_dir = dir.path().join("report_assets");
    let result = report(&[input.as_os_str(), "-o".as_ref(), md_out.as_os_str()], 0);
    assert!(
        result["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w["code"] == "visual_only_pages" && w["pages"] == serde_json::json!([6]))
    );
    assert!(assets_dir.is_dir(), "视觉页切图目录应落盘");
    assert_eq!(
        fs::read_dir(&assets_dir).unwrap().count(),
        1,
        "视觉页应恰好产出一张切图"
    );
    let md_text = fs::read_to_string(&md_out).unwrap();
    assert!(
        md_text.contains("](report_assets/"),
        "视觉页切图应内联引用：{md_text}"
    );
    assert!(md_text.contains("Born digital report body paragraph"));

    // extract-text：纯文本模式省略视觉页，仍 exit 0
    let txt_out = dir.path().join("report.txt");
    let result = report(
        &[
            "extract-text".as_ref(),
            input.as_os_str(),
            "-o".as_ref(),
            txt_out.as_os_str(),
        ],
        0,
    );
    assert!(
        result["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w["code"] == "visual_only_pages_omitted"
                && w["pages"] == serde_json::json!([6]))
    );
    let text = fs::read_to_string(&txt_out).unwrap();
    assert!(text.contains("Born digital report body paragraph"));
    assert_eq!(text.matches('\x0c').count(), 4, "5 页正文间应为 4 个分页符");

    // 仅选中纯图页：选中范围 100% 无正文，拦截合理，保持 exit 4
    report(
        &[
            "extract-text".as_ref(),
            input.as_os_str(),
            "--pages".as_ref(),
            "6".as_ref(),
            "-o".as_ref(),
            dir.path().join("cover-only.txt").as_os_str(),
        ],
        4,
    );
}

#[test]
fn born_digital_embeds_scanned_page_and_reports_ocr() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("report-with-scan.pdf");
    // Match the page box inherited from the probe fixture.
    let (width, height) = (595, 842);
    let pixels = (0..width * height)
        .flat_map(|i| {
            let (x, y) = (i % width, i / width);
            let ink = (60..540).contains(&x) && (60..700).contains(&y) && x % 13 < 7 && y % 26 < 9;
            [if ink { 0 } else { 255 }; 3]
        })
        .collect();
    born_digital_with_visual_page(
        &input,
        &format!("q {width} 0 0 {height} 0 0 cm /CoverArt Do Q"),
        (width, height),
        pixels,
    );

    let info = report(&["info".as_ref(), input.as_os_str()], 0);
    assert_eq!(info["pages_needing_ocr"], serde_json::json!([6]));

    let markdown_path = dir.path().join("report.md");
    let result = report(
        &[input.as_os_str(), "-o".as_ref(), markdown_path.as_os_str()],
        0,
    );
    assert_eq!(
        result["processed_pages"],
        serde_json::json!([1, 2, 3, 4, 5, 6])
    );
    assert_eq!(result["skipped_pages"], serde_json::json!([]));
    assert_eq!(result["pages_needing_ocr"], serde_json::json!([6]));
    assert!(
        result["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|warning| warning["code"] == "ocr_pages_embedded"
                && warning["pages"] == serde_json::json!([6]))
    );
    let markdown = fs::read_to_string(markdown_path).unwrap();
    let image = fs::read_dir(dir.path().join("report_assets"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap();
    let image_link = format!("![](report_assets/{})", image.file_name().to_str().unwrap());
    assert!(markdown.trim_end().ends_with(&image_link));
    let png = png::Decoder::new(std::io::BufReader::new(
        fs::File::open(image.path()).unwrap(),
    ))
    .read_info()
    .unwrap();
    assert_eq!((png.info().width, png.info().height), (width, height));

    let output = dir.path().join("report.txt");
    report(&[input.as_os_str(), "-o".as_ref(), output.as_os_str()], 4);
    assert!(!output.exists());
}

#[test]
fn born_digital_writes_visuals_before_reporting_inline_images() {
    use std::fmt::Write as _;

    let dir = tempfile::tempdir().unwrap();
    let mut markers = String::new();
    for y in (40..750).step_by(100) {
        for x in (35..585).step_by(18) {
            writeln!(
                markers,
                "{x} {y} m {} {} l {} {y} l h f",
                x + 3,
                y + 7,
                x + 6
            )
            .unwrap();
        }
    }
    for (name, drawing, expected_inline) in [
        (
            "overlay",
            "q 612 0 0 792 0 0 cm /CoverArt Do Q 1 0 0 rg 50 500 m 540 500 l 295 740 l h f",
            true,
        ),
        ("blank", "q 612 0 0 792 0 0 cm /CoverArt Do Q", false),
        (
            "single-shape",
            "0 0.3 0.9 rg 60 75 m 580 130 l 270 710 l h f",
            true,
        ),
        ("marker-grid", markers.as_str(), true),
    ] {
        let input = dir.path().join(format!("{name}.pdf"));
        let output = dir.path().join(format!("{name}.md"));
        born_digital_with_visual_page(&input, drawing, (32, 32), vec![255; 32 * 32 * 3]);
        let result = report(&[input.as_os_str(), "-o".as_ref(), output.as_os_str()], 0);
        assert_eq!(
            result["visual_only_pages"],
            serde_json::json!([6]),
            "{name}"
        );
        let warning_code = if expected_inline {
            "visual_only_pages"
        } else {
            "visual_only_pages_not_exported"
        };
        let warnings = result["warnings"].as_array().unwrap();
        assert!(
            warnings
                .iter()
                .any(|warning| warning["code"] == warning_code
                    && warning["pages"] == serde_json::json!([6])),
            "{name}"
        );
        let markdown = fs::read_to_string(output).unwrap();
        assert_eq!(
            markdown.contains(&format!("]({name}_assets/")),
            expected_inline,
            "{name}"
        );
        assert!(
            markdown.contains("Born digital report body paragraph"),
            "{name}"
        );
    }
}

#[test]
fn images_decode_and_report_skips_reuse_and_nested_forms() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("images.pdf");
    let output = dir.path().join("images");
    images::fixture(&input);
    let result = report(
        &[
            "extract-images".as_ref(),
            input.as_os_str(),
            "-o".as_ref(),
            output.as_os_str(),
        ],
        0,
    );
    let images = result["images"].as_array().unwrap();
    assert_eq!(images.len(), 6, "{result}");
    assert!(
        images
            .iter()
            .any(|i| i["pages"] == serde_json::json!([1, 2]))
    );
    assert!(images.iter().any(|i| i["pages"] == serde_json::json!([2])));
    let reasons = result["skipped_images"].to_string();
    for reason in ["JPXDecode", "ImageMask", "Lab", "pixel_limit"] {
        assert!(reasons.contains(reason), "{result}");
    }
    let mut has_alpha = false;
    for image in images {
        let path = output.join(image["file"].as_str().unwrap());
        if image["format"] == "jpg" {
            let mut decoder = jpeg_decoder::Decoder::new(fs::File::open(path).unwrap());
            decoder.decode().unwrap();
            assert_eq!(decoder.info().unwrap().width, 16);
        } else {
            let decoder = png::Decoder::new(std::io::BufReader::new(fs::File::open(path).unwrap()));
            let mut reader = decoder.read_info().unwrap();
            let mut buffer = vec![0; reader.output_buffer_size().unwrap()];
            let info = reader.next_frame(&mut buffer).unwrap();
            assert_eq!((info.width, info.height), (16, 16));
            if info.color_type == png::ColorType::Rgba {
                has_alpha = true;
                assert_eq!(buffer[3], 128);
            }
        }
    }
    assert!(has_alpha);
    let selected = dir.path().join("selected");
    let result = report(
        &[
            "extract-images".as_ref(),
            input.as_os_str(),
            "--pages".as_ref(),
            "2,2".as_ref(),
            "-o".as_ref(),
            selected.as_os_str(),
        ],
        0,
    );
    assert_eq!(result["images"].as_array().unwrap().len(), 2);
    assert_eq!(fs::read_dir(selected).unwrap().count(), 2);
}

#[cfg(feature = "test-hooks")]
#[test]
fn image_cpp_exception_does_not_poison_next_call() {
    assert!(engine_qpdf::inject_image_exception().is_err());
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("in.pdf");
    pdf(&input, 1, false);
    assert_eq!(engine_qpdf::page_count(&input).unwrap(), 1);
}

#[test]
fn document_matrix_uses_real_pandoc_and_rejects_same_format() {
    let dir = tempfile::tempdir().unwrap();
    let md = dir.path().join("notes.md");
    let html = dir.path().join("page.html");
    let docx = dir.path().join("notes.docx");
    fs::write(&md, "# Heading\n\nEditable body\n").unwrap();
    fs::write(
        &html,
        "<html><body><h1>Heading</h1><p>Editable body</p></body></html>",
    )
    .unwrap();
    report(&[md.as_os_str(), "-o".as_ref(), docx.as_os_str()], 0);
    for (source, input) in [
        ("gfm", &md),
        ("markdown", &md),
        ("html", &html),
        ("docx", &docx),
    ] {
        for (target, suffix) in [
            ("gfm", "md"),
            ("markdown", "md"),
            ("html", "html"),
            ("docx", "docx"),
            ("plain", "txt"),
        ] {
            let output = dir.path().join(format!("{source}-{target}.{suffix}"));
            let args = [
                input.as_os_str(),
                "-f".as_ref(),
                source.as_ref(),
                "-t".as_ref(),
                target.as_ref(),
                "-o".as_ref(),
                output.as_os_str(),
            ];
            if source == target {
                assert_eq!(report(&args, 2)["error"]["code"], "unsupported_format");
                assert!(!output.exists());
            } else {
                report(&args, 0);
                if target == "docx" {
                    assert!(
                        zip::ZipArchive::new(fs::File::open(output).unwrap())
                            .unwrap()
                            .by_name("word/document.xml")
                            .unwrap()
                            .size()
                            > 0
                    );
                } else {
                    let text = fs::read_to_string(output).unwrap();
                    assert!(text.contains("Editable body"));
                    if target == "html" {
                        assert!(text.contains("<html"));
                    }
                }
            }
        }
    }
    let image_html = dir.path().join("image.html");
    fs::write(
        &image_html,
        "<p>Text<img src='missing.png' alt='Picture description'></p>",
    )
    .unwrap();
    let output = dir.path().join("image.md");
    let result = report(
        &[image_html.as_os_str(), "-o".as_ref(), output.as_os_str()],
        0,
    );
    assert_eq!(result["warnings"][0]["code"], "images_not_extracted");
    assert_eq!(result["warnings"][0]["count"], 1);
    let text = fs::read_to_string(output).unwrap();
    assert!(text.contains("Picture description") && !text.contains("missing.png"));
}

#[test]
fn pdf_docx_templates_media_and_partial_delivery() {
    let dir = tempfile::tempdir().unwrap();
    let chinese = dir.path().join("chinese.pdf");
    chinese_pdf(&chinese);
    let output = dir.path().join("chinese.docx");
    let result = report(&[chinese.as_os_str(), "-o".as_ref(), output.as_os_str()], 0);
    assert_eq!(result["template"], "builtin:zh");
    let mut package = zip::ZipArchive::new(fs::File::open(&output).unwrap()).unwrap();
    let mut styles = String::new();
    package
        .by_name("word/styles.xml")
        .unwrap()
        .read_to_string(&mut styles)
        .unwrap();
    assert!(styles.contains("宋体") && styles.contains("黑体"));
    let mut document = String::new();
    package
        .by_name("word/document.xml")
        .unwrap()
        .read_to_string(&mut document)
        .unwrap();
    assert!(document.contains("中文合同正"));
    assert!(document.contains("11906") && document.contains("16838"));
    drop(package);
    let custom = dir.path().join("custom.docx");
    fs::write(
        &custom,
        include_bytes!("../../../assets/templates/reference-default.docx"),
    )
    .unwrap();
    let output2 = dir.path().join("custom-output.docx");
    let result = report(
        &[
            chinese.as_os_str(),
            "-o".as_ref(),
            output2.as_os_str(),
            "--reference-doc".as_ref(),
            custom.as_os_str(),
            "--docx-template".as_ref(),
            "zh".as_ref(),
        ],
        0,
    );
    assert_eq!(result["template"], custom.to_string_lossy().as_ref());
    let image_pdf = dir.path().join("images.pdf");
    images::readable_fixture(&image_pdf);
    let image_docx = dir.path().join("images.docx");
    let result = report(
        &[image_pdf.as_os_str(), "-o".as_ref(), image_docx.as_os_str()],
        0,
    );
    assert_eq!(result["images"]["embedded"], 6);
    assert_eq!(result["images"]["occurrences"], 7);
    assert!(
        !result["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w["code"] == "image_position_approximate")
    );
    let mut package = zip::ZipArchive::new(fs::File::open(image_docx).unwrap()).unwrap();
    assert_eq!(
        (0..package.len())
            .filter(|i| package
                .by_index(*i)
                .unwrap()
                .name()
                .starts_with("word/media/"))
            .count(),
        6
    );
    let mixed = dir.path().join("mixed.pdf");
    pdf(&mixed, 2, true);
    let mixed_docx = dir.path().join("mixed.docx");
    let args = [mixed.as_os_str(), "-o".as_ref(), mixed_docx.as_os_str()];
    let result = report(&args, 0);
    assert_eq!(result["processed_pages"], serde_json::json!([1, 2]));
    assert_eq!(result["pages_needing_ocr"], serde_json::json!([2]));
    let mut package = zip::ZipArchive::new(fs::File::open(mixed_docx).unwrap()).unwrap();
    assert!((0..package.len()).any(|i| {
        package
            .by_index(i)
            .unwrap()
            .name()
            .starts_with("word/media/")
    }));
}

#[test]
fn pdf_docx_checks_pandoc_before_extraction() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("broken.pdf");
    fs::write(&input, "invalid PDF").unwrap();
    let output = dir.path().join("out.docx");
    let result = std::process::Command::new(env!("CARGO_BIN_EXE_mdspdf"))
        .arg(&input)
        .arg("-o")
        .arg(&output)
        .arg("--json")
        .env("PATH", dir.path())
        .env("MDSPDF_TEST_WORKER_SLEEP_MS", "30000")
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(8));
    assert!(!output.exists());
}

#[test]
fn pdf_to_markdown_extracts_images_to_assets_and_respects_overwrite() {
    let dir = tempfile::tempdir().unwrap();
    let image_pdf = dir.path().join("images.pdf");
    images::readable_fixture(&image_pdf);
    let md_out = dir.path().join("report.md");
    let assets_dir = dir.path().join("report_assets");

    let result = report(
        &[image_pdf.as_os_str(), "-o".as_ref(), md_out.as_os_str()],
        0,
    );
    assert_eq!(result["images"]["embedded"], 6);
    assert_eq!(result["images"]["occurrences"], 7);
    assert!(result["images"]["directory"].as_str().is_some());
    assert!(
        !result["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w["code"] == "image_position_approximate")
    );
    assert!(assets_dir.is_dir());
    let md_text = fs::read_to_string(&md_out).unwrap();
    let head_pos = md_text
        .find("Introductory paragraph above embedded images")
        .unwrap();
    let img_pos = md_text.find("![](report_assets/").unwrap();
    let tail_pos = md_text
        .find("Concluding paragraph below embedded images")
        .unwrap();
    assert!(
        head_pos < img_pos && img_pos < tail_pos,
        "expected inline image between paragraphs, got:\n{md_text}"
    );
    let asset_count = fs::read_dir(&assets_dir).unwrap().count();
    assert_eq!(asset_count, 6);

    let conflict = report(
        &[image_pdf.as_os_str(), "-o".as_ref(), md_out.as_os_str()],
        2,
    );
    assert_eq!(conflict["error"]["code"], "output_exists");
    fs::remove_file(&md_out).unwrap();
    let dir_conflict = report(
        &[image_pdf.as_os_str(), "-o".as_ref(), md_out.as_os_str()],
        2,
    );
    assert_eq!(dir_conflict["error"]["code"], "output_exists");
    assert!(!md_out.exists());
    fs::write(assets_dir.join("stale.png"), b"old").unwrap();
    report(
        &[
            image_pdf.as_os_str(),
            "-o".as_ref(),
            md_out.as_os_str(),
            "--force".as_ref(),
        ],
        0,
    );
    assert!(!assets_dir.join("stale.png").exists());
    assert_eq!(fs::read_dir(&assets_dir).unwrap().count(), 6);

    let text_only = dir.path().join("text.pdf");
    pdf(&text_only, 1, false);
    let text_md = dir.path().join("text.md");
    report(
        &[text_only.as_os_str(), "-o".as_ref(), text_md.as_os_str()],
        0,
    );
    assert!(!dir.path().join("text_assets").exists());

    let no_img_md = dir.path().join("no_img.md");
    let no_img_report = report(
        &[
            image_pdf.as_os_str(),
            "-o".as_ref(),
            no_img_md.as_os_str(),
            "--no-images".as_ref(),
        ],
        0,
    );
    assert!(no_img_report["images"].is_null(), "{no_img_report}");
    assert!(!dir.path().join("no_img_assets").exists());
    let no_img_text = fs::read_to_string(&no_img_md).unwrap();
    assert!(no_img_text.contains("Introductory paragraph above embedded images"));
    assert!(no_img_text.contains("Concluding paragraph below embedded images"));
    assert!(!no_img_text.contains("!["), "{no_img_text}");

    let rejected_non_pdf = report(
        &[
            "convert".as_ref(),
            no_img_md.as_os_str(),
            "-o".as_ref(),
            dir.path().join("out.html").as_os_str(),
            "--no-images".as_ref(),
        ],
        2,
    );
    assert_eq!(rejected_non_pdf["error"]["code"], "invalid_arguments");

    let rejected_non_convert = report(
        &[
            "info".as_ref(),
            image_pdf.as_os_str(),
            "--no-images".as_ref(),
        ],
        2,
    );
    assert_eq!(rejected_non_convert["error"]["code"], "invalid_arguments");
}

#[cfg(feature = "test-hooks")]
#[test]
fn real_terminal_signal_cancels_transaction() {
    let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../xtask/m2_signals.py");
    let python = if cfg!(windows) { "python" } else { "python3" };
    let result = Command::new(python)
        .arg(script)
        .arg("--binary")
        .arg(env!("CARGO_BIN_EXE_mdspdf"))
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{} {}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
}

#[cfg(feature = "test-hooks")]
#[test]
fn password_plaintext_never_enters_request_or_diagnostics() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("in.pdf");
    pdf(&input, 1, false);
    let password = dir.path().join("password.txt");
    let secret = r#"unique secret " \ 中文  "#;
    fs::write(&password, format!("{secret}\r\n")).unwrap();
    let capture = dir.path().join("request-copy.json");
    let encrypted = dir.path().join("encrypted.pdf");
    let result = Command::new(env!("CARGO_BIN_EXE_mdspdf"))
        .arg("encrypt")
        .arg(&input)
        .arg("--password-file")
        .arg(&password)
        .arg("-o")
        .arg(&encrypted)
        .arg("--json")
        .env("MDSPDF_TEST_REQUEST_COPY", &capture)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    for bytes in [&result.stdout, &result.stderr, &fs::read(&capture).unwrap()] {
        let text = String::from_utf8_lossy(bytes);
        assert!(!text.contains(secret));
        assert!(!text.contains("unique secret"));
    }
    assert_eq!(
        report(
            &[
                "validate".as_ref(),
                encrypted.as_os_str(),
                "--password-file".as_ref(),
                password.as_os_str()
            ],
            0
        )["pages"],
        1
    );
    let text = dir.path().join("out.txt");
    report(
        &[
            encrypted.as_os_str(),
            "--password-file".as_ref(),
            password.as_os_str(),
            "-o".as_ref(),
            text.as_os_str(),
        ],
        0,
    );
    assert!(fs::read_to_string(text).unwrap().contains("source page 1"));
}

#[test]
fn baseline_path_and_decrypted_memory_agree() {
    let Some(directory) = std::env::var_os("MDSPDF_BASELINE_DIR") else {
        return;
    };
    let mut count = 0;
    for entry in fs::read_dir(directory).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|e| e != "pdf") {
            continue;
        }
        let info = engine_qpdf::inspect(&path, false).unwrap();
        let pages = (1..=info.pages)
            .map(|p| p.try_into().unwrap())
            .collect::<Vec<_>>();
        let direct = engine_pdfium::PdfiumEngine.extract(&path, &pages).unwrap();
        let bytes = engine_qpdf::QpdfEngine
            .decrypt_to_memory(path.as_path().into())
            .unwrap();
        let memory = engine_pdfium::PdfiumEngine
            .extract_memory(bytes.as_ref(), &pages)
            .unwrap();
        assert_eq!(
            serde_json::to_value(direct).unwrap(),
            serde_json::to_value(memory).unwrap(),
            "{}",
            path.display()
        );
        count += 1;
    }
    assert_eq!(count, 45);
}

#[test]
fn directory_file_count_quota_and_password_paths_are_protected() {
    let dir = tempfile::tempdir().unwrap();
    let destination = dir.path().join("too-many");
    let staged = mdspdf_core::DirectoryOutput::prepare(&destination).unwrap();
    for number in 0..=mdspdf_core::MAX_OUTPUT_FILES {
        fs::File::create(staged.path().join(number.to_string())).unwrap();
    }
    assert!(matches!(
        staged.commit(),
        Err(mdspdf_core::OutputError::TooManyFiles(_))
    ));
    assert!(!destination.exists());
    let input = dir.path().join("in.pdf");
    pdf(&input, 1, false);
    let password = dir.path().join("password");
    fs::write(&password, "secret").unwrap();
    let result = report(
        &[
            "encrypt".as_ref(),
            input.as_os_str(),
            "--password-file".as_ref(),
            password.as_os_str(),
            "--force".as_ref(),
            "-o".as_ref(),
            password.as_os_str(),
        ],
        2,
    );
    assert_eq!(result["error"]["code"], "invalid_arguments");
    assert_eq!(fs::read_to_string(password).unwrap(), "secret");
}

#[test]
fn decrypt_is_idempotent_and_encrypted_merge_reports_loss() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("in.pdf");
    pdf(&input, 2, false);
    let plain = dir.path().join("copy.pdf");
    let result = report(
        &[
            "decrypt".as_ref(),
            input.as_os_str(),
            "-o".as_ref(),
            plain.as_os_str(),
        ],
        0,
    );
    assert_eq!(result["was_encrypted"], false);
    assert!(
        result["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w["code"] == "input_not_encrypted")
    );
    let password = dir.path().join("password.txt");
    fs::write(&password, "secret").unwrap();
    let encrypted = dir.path().join("encrypted.pdf");
    report(
        &[
            "encrypt".as_ref(),
            input.as_os_str(),
            "--password-file".as_ref(),
            password.as_os_str(),
            "-o".as_ref(),
            encrypted.as_os_str(),
        ],
        0,
    );
    let merged = dir.path().join("merged.pdf");
    let result = report(
        &[
            "merge".as_ref(),
            encrypted.as_os_str(),
            input.as_os_str(),
            "--password-file".as_ref(),
            password.as_os_str(),
            "-o".as_ref(),
            merged.as_os_str(),
        ],
        0,
    );
    assert_eq!(result["pages"], 4);
    assert_eq!(result["output_encrypted"], false);
    assert!(
        result["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w["code"] == "encryption_not_preserved")
    );
}

#[test]
fn jpeg_soft_mask_is_combined_as_png_alpha() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("masked.pdf");
    images::fixture(&input);
    let mut doc = lopdf::Document::load(&input).unwrap();
    let page = *doc.get_pages().get(&1).unwrap();
    let objects = doc
        .get_dictionary(page)
        .unwrap()
        .get(b"Resources")
        .unwrap()
        .as_dict()
        .unwrap()
        .get(b"XObject")
        .unwrap()
        .as_dict()
        .unwrap();
    let jpeg = objects.get(b"JPEG").unwrap().as_reference().unwrap();
    let transparent = objects.get(b"Alpha").unwrap().as_reference().unwrap();
    let mask = doc
        .get_object(transparent)
        .unwrap()
        .as_stream()
        .unwrap()
        .dict
        .get(b"SMask")
        .unwrap()
        .clone();
    doc.get_object_mut(jpeg)
        .unwrap()
        .as_stream_mut()
        .unwrap()
        .dict
        .set("SMask", mask);
    doc.save(&input).unwrap();
    let output = dir.path().join("images");
    let result = report(
        &[
            "extract-images".as_ref(),
            input.as_os_str(),
            "-o".as_ref(),
            output.as_os_str(),
        ],
        0,
    );
    assert!(
        result["images"]
            .as_array()
            .unwrap()
            .iter()
            .all(|i| i["format"] == "png")
    );
    let mut alpha_count = 0;
    for image in result["images"].as_array().unwrap() {
        let decoder = png::Decoder::new(std::io::BufReader::new(
            fs::File::open(output.join(image["file"].as_str().unwrap())).unwrap(),
        ));
        let mut reader = decoder.read_info().unwrap();
        let mut bytes = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut bytes).unwrap();
        if info.color_type == png::ColorType::Rgba {
            alpha_count += 1;
            assert_eq!(bytes[3], 128);
        }
    }
    assert_eq!(alpha_count, 2);
}

#[test]
fn encrypted_pdf_memory_extraction_matches_plaintext_via_pdfium() {
    let dir = tempfile::tempdir().unwrap();
    let plain = dir.path().join("plain.pdf");
    let encrypted = dir.path().join("encrypted.pdf");
    let pass_file = dir.path().join("pass.txt");
    pdf(&plain, 3, false);
    fs::write(&pass_file, "stage5-secret\n").unwrap();
    report(
        &[
            "encrypt".as_ref(),
            plain.as_os_str(),
            "--password-file".as_ref(),
            pass_file.as_os_str(),
            "-o".as_ref(),
            encrypted.as_os_str(),
        ],
        0,
    );
    let pages: Vec<PageNumber> = (1..=3).map(|p| p.try_into().unwrap()).collect();
    let direct = engine_pdfium::PdfiumEngine.extract(&plain, &pages).unwrap();
    let password = Password::read(&pass_file).unwrap();
    let decrypted = engine_qpdf::QpdfEngine
        .decrypt_to_memory(PdfSource {
            path: &encrypted,
            password: Some(&password),
        })
        .unwrap();
    let from_memory = engine_pdfium::PdfiumEngine
        .extract_memory(decrypted.as_ref(), &pages)
        .unwrap();
    assert_eq!(
        serde_json::to_value(&direct).unwrap(),
        serde_json::to_value(&from_memory).unwrap()
    );
    let base_direct = engine_pdfium::PdfiumEngine.baseline(&plain).unwrap();
    let base_mem = engine_pdfium::PdfiumEngine
        .baseline_memory(decrypted.as_ref())
        .unwrap();
    assert_eq!(base_direct.pages, base_mem.pages);
    assert_eq!(base_direct.pages_needing_ocr, base_mem.pages_needing_ocr);
    assert_eq!(base_direct.markdown, base_mem.markdown);
}

#[test]
fn qpdf_and_pdfium_coexist_across_exceptions_and_version_doctor() {
    let dir = tempfile::tempdir().unwrap();
    let valid = dir.path().join("valid.pdf");
    pdf(&valid, 1, false);
    let valid_bytes = fs::read(&valid).unwrap();
    let bad_xref = dir.path().join("bad-xref.pdf");
    fs::write(
        &bad_xref,
        b"%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 99 0 R >>\nendobj\nxref\n0 2\n0000000000 65535 f \n0000000009 00000 n \ntrailer\n<< /Size 2 /Root 1 0 R >>\nstartxref\n999999\n%%EOF\n",
    )
    .unwrap();
    let bad_flate = b"%PDF-1.5\n1 0 obj\n<< /Type /XRef /Size 2 /W [1 2 1] /Filter /FlateDecode /Length 24 >>\nstream\n\x78\x9cINVALID_ZLIB_PAYLOAD!!\nendstream\nendobj\nstartxref\n9\n%%EOF\n";
    let bad_flate_path = dir.path().join("bad-flate.pdf");
    fs::write(&bad_flate_path, bad_flate).unwrap();

    for _ in 0..3 {
        assert!(engine_qpdf::QpdfEngine.page_count(&bad_xref).is_err());
        assert!(
            engine_qpdf::QpdfEngine
                .decrypt_to_memory(PdfSource::from(bad_flate_path.as_path()))
                .is_err()
        );
        assert!(engine_pdfium::PdfiumEngine.baseline(&bad_xref).is_err());
        assert!(
            engine_pdfium::PdfiumEngine
                .baseline_memory(bad_flate)
                .is_err()
        );
        let ok = engine_pdfium::PdfiumEngine
            .baseline_memory(&valid_bytes)
            .unwrap();
        assert_eq!(ok.pages, 1);
        assert!(ok.markdown.unwrap().contains("Unique source page 1"));
        assert_eq!(engine_qpdf::QpdfEngine.page_count(&valid).unwrap(), 1);
    }

    let version_out = run(&["--version".as_ref()]);
    assert!(version_out.status.success());
    let version_text = String::from_utf8(version_out.stdout).unwrap();
    assert!(
        version_text.contains(versions::PDFIUM_VERSION),
        "{version_text}"
    );
    assert!(
        version_text.contains(versions::OPENDATALOADER_RS_VERSION),
        "{version_text}"
    );
    assert!(!version_text.contains("pdf-inspector"), "{version_text}");

    let doctor = report(&["doctor".as_ref()], 0);
    assert_eq!(doctor["pdf_operations"]["available"], true);
    assert_eq!(doctor["pdf_operations"]["pdfium"]["static"], true);
    assert_eq!(
        doctor["pdf_operations"]["pdfium"]["version"],
        versions::PDFIUM_VERSION
    );
    assert_eq!(
        doctor["pdf_operations"]["layout_engine"]["version"],
        versions::OPENDATALOADER_RS_VERSION
    );
    assert_eq!(
        doctor["pdf_operations"]["engines"]["pdfium"],
        versions::PDFIUM_VERSION
    );
}

fn read_docx_entry(path: &std::path::Path, entry: &str) -> String {
    let mut package = zip::ZipArchive::new(fs::File::open(path).unwrap()).unwrap();
    let mut text = String::new();
    package
        .by_name(entry)
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    text
}

fn assert_contains_all(haystack: &str, expected: &[&str], label: &str) {
    for needle in expected {
        assert!(
            haystack.contains(needle),
            "missing `{needle}` in {label}:\n{haystack}"
        );
    }
}

#[test]
fn merged_table_pdf_preserves_spans_and_breaks_across_md_txt_docx() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("merged.pdf");
    merged_table_pdf(&input);
    let cells = [
        "Region",
        "FY2024 Summary",
        "Revenue",
        "Profit",
        "East",
        "520.0",
        "110.5",
        "480.0",
        "Adjusted",
        "96.2",
    ];

    let md_out = dir.path().join("merged.md");
    let result = report(&[input.as_os_str(), "-o".as_ref(), md_out.as_os_str()], 0);
    let md = fs::read_to_string(&md_out).unwrap();
    assert_contains_all(
        &md,
        &["<table>", "rowspan=\"2\"", "colspan=\"2\"", "<br>"],
        "md",
    );
    assert_contains_all(&md, &cells, "md");
    let table = &result["index"]["tables"][0];
    let lines = md.lines().collect::<Vec<_>>();
    assert_eq!(
        lines[table["start_line"].as_u64().unwrap() as usize - 1],
        "<table>"
    );
    assert_eq!(
        lines[table["end_line"].as_u64().unwrap() as usize - 1],
        "</table>"
    );
    let marked_out = dir.path().join("marked.md");
    let result = report(
        &[
            input.as_os_str(),
            "--page-markers".as_ref(),
            "-o".as_ref(),
            marked_out.as_os_str(),
        ],
        0,
    );
    let marked = fs::read_to_string(marked_out).unwrap();
    assert_eq!(marked, format!("<!-- page: 1 -->\n\n{md}"));
    assert_eq!(
        result["index"]["tables"][0]["start_line"],
        table["start_line"].as_u64().unwrap() + 2
    );

    let txt_out = dir.path().join("merged.txt");
    report(&[input.as_os_str(), "-o".as_ref(), txt_out.as_os_str()], 0);
    let txt = fs::read_to_string(&txt_out).unwrap();
    for forbidden in ["<table", "<tr", "<td", "<th", "<br", "rowspan", "colspan"] {
        assert!(
            !txt.contains(forbidden),
            "raw HTML `{forbidden}` leaked into txt:\n{txt}"
        );
    }
    assert_contains_all(&txt, &cells, "txt");

    let docx_out = dir.path().join("merged.docx");
    report(&[input.as_os_str(), "-o".as_ref(), docx_out.as_os_str()], 0);
    let doc_xml = read_docx_entry(&docx_out, "word/document.xml");
    assert_contains_all(
        &doc_xml,
        &["<w:tbl>", "<w:gridSpan", "<w:vMerge", "<w:br"],
        "word/document.xml",
    );
    assert_contains_all(&doc_xml, &cells, "word/document.xml");
}

#[test]
fn chinese_merged_table_pdf_selects_zh_template_and_preserves_cells() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("zh-merged.pdf");
    chinese_merged_table_pdf(&input);
    let docx_out = dir.path().join("zh-merged.docx");
    let result = report(&[input.as_os_str(), "-o".as_ref(), docx_out.as_os_str()], 0);
    assert_eq!(result["template"], "builtin:zh", "{result}");

    let styles = read_docx_entry(&docx_out, "word/styles.xml");
    assert!(styles.contains("宋体") && styles.contains("黑体"));

    let doc_xml = read_docx_entry(&docx_out, "word/document.xml");
    assert_contains_all(
        &doc_xml,
        &[
            "<w:tbl>",
            "<w:gridSpan",
            "<w:vMerge",
            "<w:br",
            "区域",
            "年度营收",
            "收入",
            "利润",
            "华东",
            "合计",
            "总额",
            "含税",
            "明细",
        ],
        "Chinese DOCX",
    );
}

#[test]
fn gfm_html_table_and_br_bridge_into_docx_without_breaking_code() {
    let dir = tempfile::tempdir().unwrap();
    let md_in = dir.path().join("mixed.md");
    fs::write(
        &md_in,
        concat!(
            "# Report\n\n",
            "H<sub>2</sub>O and x<sup>2</sup>\n\n",
            "| Name | Notes |\n",
            "|---|---|\n",
            "| Alpha | First<br>Second |\n\n",
            "<table>\n",
            "<thead>\n",
            "<tr><th rowspan=\"2\">Dept</th><th colspan=\"2\">Totals</th></tr>\n",
            "<tr><th>Q1</th><th>Q2</th></tr>\n",
            "</thead>\n",
            "<tbody>\n",
            "<tr><td>Core</td><td>10</td><td>20</td></tr>\n",
            "</tbody>\n",
            "</table>\n\n",
            "```html\n<table><tr><td>LiteralCode</td></tr></table>\n```\n",
        ),
    )
    .unwrap();
    let docx_out = dir.path().join("mixed.docx");
    report(&[md_in.as_os_str(), "-o".as_ref(), docx_out.as_os_str()], 0);
    let doc_xml = read_docx_entry(&docx_out, "word/document.xml");
    assert_contains_all(
        &doc_xml,
        &[
            "<w:gridSpan",
            "<w:vMerge",
            "<w:br",
            "First",
            "Second",
            "Dept",
            "Totals",
            "Core",
            "LiteralCode",
            "w:val=\"superscript\"",
            "w:val=\"subscript\"",
        ],
        "mixed DOCX",
    );
}

#[test]
fn year_leading_paragraph_and_monospace_code_survive_pdf_to_md_and_docx() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("code-year.pdf");
    year_and_code_pdf(&input);

    let md_out = dir.path().join("code-year.md");
    report(&[input.as_os_str(), "-o".as_ref(), md_out.as_os_str()], 0);
    let md = fs::read_to_string(&md_out).unwrap();
    assert!(md.contains("2025\\."), "expected escaped year in md:\n{md}");
    assert!(md.contains("```"), "expected code fence in md:\n{md}");
    assert!(
        md.contains("fn check(x: i32) {") && md.contains("x < 10 && x > 0"),
        "expected raw code lines in md:\n{md}"
    );

    let docx_out = dir.path().join("code-year.docx");
    report(&[input.as_os_str(), "-o".as_ref(), docx_out.as_os_str()], 0);
    let doc_xml = read_docx_entry(&docx_out, "word/document.xml");
    assert!(doc_xml.contains("2025."));
    assert!(doc_xml.contains("Annual review summary"));
    assert!(doc_xml.contains("fn check(x: i32) {"));
}

#[test]
fn blind_revision_pdf_rewrites_and_check_alias() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source.pdf");
    pdf(&source, 4, false);
    let checked = report(&["check".as_ref(), source.as_os_str()], 0);
    assert_eq!(checked["operation"], "validate");
    assert_eq!(checked["pages"], 4);

    let rotated = dir.path().join("rotated.pdf");
    let rot = report(
        &[
            "rotate".as_ref(),
            source.as_os_str(),
            rotated.as_os_str(),
            "--pages".as_ref(),
            "2,4".as_ref(),
            "--angle".as_ref(),
            "90".as_ref(),
        ],
        0,
    );
    assert_eq!(rot["rotated_pages"], serde_json::json!([2, 4]));
    let rot_doc = lopdf::Document::load(&rotated).unwrap();
    for (num, id) in rot_doc.get_pages() {
        let angle = rot_doc
            .get_dictionary(id)
            .unwrap()
            .get(b"Rotate")
            .ok()
            .and_then(|o| o.as_i64().ok())
            .unwrap_or(0);
        assert_eq!(angle, if num == 2 || num == 4 { 90 } else { 0 });
    }

    let optimized = dir.path().join("optimized.pdf");
    let opt = report(
        &[
            "optimize".as_ref(),
            source.as_os_str(),
            optimized.as_os_str(),
        ],
        0,
    );
    assert_eq!(opt["pages"], 4);

    let user = dir.path().join("user.txt");
    let owner = dir.path().join("owner.txt");
    fs::write(&user, "user-secret\n").unwrap();
    fs::write(&owner, "owner-secret\n").unwrap();
    let locked = dir.path().join("locked.pdf");
    let enc = report(
        &[
            "encrypt".as_ref(),
            source.as_os_str(),
            locked.as_os_str(),
            "--user-password-file".as_ref(),
            user.as_os_str(),
            "--owner-password-file".as_ref(),
            owner.as_os_str(),
        ],
        0,
    );
    assert_eq!(enc["output_encrypted"], true);
    assert!(!enc.to_string().contains("secret"));

    let unlocked = dir.path().join("unlocked.pdf");
    let dec = report(
        &[
            "decrypt".as_ref(),
            locked.as_os_str(),
            unlocked.as_os_str(),
            "--password-file".as_ref(),
            user.as_os_str(),
        ],
        0,
    );
    assert_eq!(dec["output_encrypted"], false);
    assert_eq!(dec["was_encrypted"], true);
}

#[test]
fn blind_revision_extraction_split_and_baseline_positional_outputs() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source.pdf");
    pdf(&source, 4, false);

    let out_txt = dir.path().join("out.txt");
    let text = report(
        &[
            "extract-text".as_ref(),
            "--pages".as_ref(),
            "2-4".as_ref(),
            source.as_os_str(),
            out_txt.as_os_str(),
        ],
        0,
    );
    assert_eq!(text["processed_pages"], serde_json::json!([2, 3, 4]));
    let body = fs::read_to_string(&out_txt).unwrap();
    assert!(!body.contains("source page 1") && body.contains("source page 4"));

    let base_out = dir.path().join("baseline.json");
    let baseline = report(&[source.as_os_str(), base_out.as_os_str()], 0);
    assert_eq!(baseline["operation"], "baseline");
    let base: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&base_out).unwrap()).unwrap();
    assert_eq!(base["pages"], 4);

    let parts_dir = dir.path().join("parts");
    let split = report(
        &[
            "split".as_ref(),
            source.as_os_str(),
            parts_dir.as_os_str(),
            "--every".as_ref(),
            "2".as_ref(),
        ],
        0,
    );
    assert_eq!(split["outputs"].as_array().unwrap().len(), 2);

    let summary_dir = dir.path().join("summary-parts");
    let split_text = run(&[
        "split".as_ref(),
        source.as_os_str(),
        "--parts-size".as_ref(),
        "3".as_ref(),
        "--outdir".as_ref(),
        summary_dir.as_os_str(),
    ]);
    assert!(split_text.status.success());
    assert!(split_text.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&split_text.stderr);
    assert!(
        stderr.contains("split: split 4 pages into 2 files"),
        "{stderr}"
    );
    assert!(stderr.contains("summary-parts"), "{stderr}");

    for (cmd, flag) in [("encrypt", "--user-password"), ("decrypt", "--password")] {
        let secret = "synthetic-password-for-regression";
        let raw_password = run(&[
            cmd.as_ref(),
            source.as_os_str(),
            "--unknown".as_ref(),
            format!("{flag}={secret}").as_ref(),
            "--json".as_ref(),
        ]);
        assert_eq!(raw_password.status.code(), Some(2));
        let stdout = String::from_utf8_lossy(&raw_password.stdout);
        let stderr = String::from_utf8_lossy(&raw_password.stderr);
        let error: serde_json::Value = serde_json::from_str(&stdout).unwrap();
        assert_eq!(error["error"]["code"], "invalid_arguments");
        assert!(stderr.contains("Never read password file contents"));
        assert!(!stdout.contains(secret) && !stderr.contains(secret));
    }

    let img_pdf = dir.path().join("img.pdf");
    images::readable_fixture(&img_pdf);
    let img_dir = dir.path().join("images");
    let imgs = report(
        &[
            "extract-images".as_ref(),
            img_pdf.as_os_str(),
            img_dir.as_os_str(),
        ],
        0,
    );
    assert_eq!(imgs["images"].as_array().unwrap().len(), 6);
}

#[test]
fn blind_revision_preserves_overwrite_and_password_protections() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source.pdf");
    pdf(&source, 2, false);
    let existing = dir.path().join("existing.pdf");
    fs::write(&existing, b"keep-existing").unwrap();
    assert_eq!(
        report(
            &[
                "optimize".as_ref(),
                source.as_os_str(),
                existing.as_os_str()
            ],
            2
        )["error"]["code"],
        "output_exists"
    );
    assert_eq!(fs::read(&existing).unwrap(), b"keep-existing");
    assert_eq!(
        report(
            &[
                "optimize".as_ref(),
                source.as_os_str(),
                source.as_os_str(),
                "--force".as_ref(),
            ],
            2
        )["error"]["code"],
        "invalid_arguments"
    );

    let password = dir.path().join("user.txt");
    fs::write(&password, "keep-secret").unwrap();
    assert_eq!(
        report(
            &[
                "encrypt".as_ref(),
                source.as_os_str(),
                "--user-password-file".as_ref(),
                password.as_os_str(),
                "--force".as_ref(),
                "-o".as_ref(),
                password.as_os_str(),
            ],
            2
        )["error"]["code"],
        "invalid_arguments"
    );
    assert_eq!(fs::read_to_string(&password).unwrap(), "keep-secret");

    let existing_dir = dir.path().join("exists-dir");
    fs::create_dir(&existing_dir).unwrap();
    assert_eq!(
        report(
            &[
                "split".as_ref(),
                source.as_os_str(),
                existing_dir.as_os_str()
            ],
            2
        )["error"]["code"],
        "output_exists"
    );
}

#[test]
fn blind_revision_removes_skill_and_keeps_strict_option_errors() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source.pdf");
    pdf(&source, 2, false);
    let password = dir.path().join("user.txt");
    fs::write(&password, "keep-secret").unwrap();

    let removed = report(&["skill".as_ref()], 2);
    assert!(
        removed["error"]["message"]
            .as_str()
            .unwrap()
            .contains("unknown subcommand")
    );
    assert_eq!(
        report(&["help".as_ref(), "skill".as_ref()], 2)["error"]["code"],
        "invalid_arguments"
    );

    let help = run(&["--help".as_ref()]);
    assert!(help.status.success());
    let help_text = String::from_utf8(help.stdout).unwrap();
    for needle in [
        "mdspdf search",
        "mdspdf render",
        "--crop",
        "--page-markers",
        "--user-password-file",
        "--owner-password-file",
        "licenses",
    ] {
        assert!(help_text.contains(needle), "missing {needle} in help");
    }
    assert!(!help_text.contains("skill"));

    for bad in [
        vec!["split", "source.pdf", "--to", "pages"],
        vec![
            "rotate",
            "source.pdf",
            "--degrees",
            "90",
            "--outdir",
            "out.pdf",
        ],
        vec!["--encrypt", "source.pdf", "out.pdf"],
        vec!["--pandoc", "notes.md", "-o", "notes.html"],
    ] {
        let args = bad.iter().map(std::ffi::OsStr::new).collect::<Vec<_>>();
        assert_eq!(run(&args).status.code(), Some(2), "{bad:?}");
    }

    let pass_typo = report(
        &[
            "encrypt".as_ref(),
            source.as_os_str(),
            "-o".as_ref(),
            dir.path().join("enc.pdf").as_os_str(),
            "--user-pass-file".as_ref(),
            password.as_os_str(),
        ],
        2,
    );
    assert!(
        pass_typo["suggestions"][0]
            .as_array()
            .unwrap()
            .iter()
            .any(|arg| arg == "--user-password-file"),
        "{pass_typo}"
    );
}

#[test]
fn licenses_command_embeds_complete_notices_and_manifest() {
    let manifest_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets/licenses/manifest.json");
    let manifest: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(manifest_path).unwrap()).unwrap();
    let manifest_files = manifest["files"].as_array().unwrap();

    let text_out = run(&["licenses".as_ref()]);
    assert!(text_out.status.success());
    let text = String::from_utf8(text_out.stdout).unwrap();
    assert_contains_all(
        &text,
        &[
            "Apache-2.0 AND MPL-2.0",
            "Apache License",
            "Mozilla Public License, version 2.0",
            "PDFium",
            "qpdf",
            "opendataloader-pdf",
            "The FreeType Project",
            "copyright ©",
            "===== LICENSE =====",
            "===== LICENSE-MPL-2.0 =====",
            "===== native/qpdf-NOTICE.md =====",
            "===== upstream/opendataloader-pdf-NOTICE.txt =====",
        ],
        "licenses text",
    );
    assert!(!text.contains('\u{FFFD}'));

    let alias_json = report(&["license".as_ref()], 0);
    assert_eq!(alias_json["operation"], "licenses");
    assert_eq!(alias_json["project"]["license"], "Apache-2.0 AND MPL-2.0");
    assert_eq!(
        alias_json["project"]["license_files"],
        serde_json::json!(["LICENSE", "LICENSE-MPL-2.0"])
    );
    assert_eq!(alias_json["components"], manifest["components"]);
    assert_eq!(alias_json["locked_versions"], manifest["locked_versions"]);
    let notices = alias_json["notices"].as_array().unwrap();
    assert_eq!(notices.len(), manifest_files.len() + 3);
    for entry in manifest_files {
        let path = entry["path"].as_str().unwrap();
        let found = notices
            .iter()
            .find(|item| item["path"] == path)
            .unwrap_or_else(|| panic!("missing notice {path}"));
        assert!(!found["content"].as_str().unwrap().is_empty(), "{path}");
        assert_eq!(found["sha256"], entry["sha256"], "{path}");
        if path != "THIRD_PARTY_NOTICES.md" {
            assert!(
                text.contains(&format!("===== {path} =====")),
                "missing section {path}"
            );
        }
    }

    let empty_path_dir = tempfile::tempdir().unwrap();
    for args in [vec!["licenses"], vec!["licenses", "--json"]] {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_mdspdf"))
            .args(&args)
            .env("PATH", empty_path_dir.path())
            .env("MDSPDF_TEST_PANDOC_VERSION", "exit:9")
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}");
    }

    for help_args in [
        vec!["help", "licenses"],
        vec!["help", "license"],
        vec!["licenses", "--help"],
    ] {
        let args = help_args
            .iter()
            .map(std::ffi::OsStr::new)
            .collect::<Vec<_>>();
        let out = run(&args);
        assert!(out.status.success(), "{help_args:?}");
        assert!(String::from_utf8(out.stdout).unwrap().contains("NOTICE"));
    }

    assert_eq!(
        report(&["licenses".as_ref(), "extra.pdf".as_ref()], 2)["error"]["code"],
        "invalid_arguments"
    );
    assert_eq!(
        report(&["licenses".as_ref(), "-o".as_ref(), "out.txt".as_ref()], 2)["error"]["code"],
        "invalid_arguments"
    );
}

#[test]
fn extract_command_discovery_and_p0_p1_p2_end_to_end() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source.pdf");
    pdf(&source, 5, false);

    // 1. extract -> extract-pages (.pdf)
    let selected_pdf = dir.path().join("selected.pdf");
    let pages_rep = report(
        &[
            "extract".as_ref(),
            source.as_os_str(),
            "--pages".as_ref(),
            "5,1-3,1".as_ref(),
            "-o".as_ref(),
            selected_pdf.as_os_str(),
        ],
        0,
    );
    assert_eq!(pages_rep["operation"], "extract-pages");
    assert_eq!(
        lopdf::Document::load(&selected_pdf)
            .unwrap()
            .get_pages()
            .len(),
        5
    );

    // 2. extract -> extract-text (.txt & -t txt stdout)
    let out_txt = dir.path().join("out.txt");
    let text_rep = report(
        &[
            "extract".as_ref(),
            source.as_os_str(),
            "--pages".as_ref(),
            "2-4".as_ref(),
            "-o".as_ref(),
            out_txt.as_os_str(),
        ],
        0,
    );
    assert_eq!(text_rep["operation"], "extract-text");
    assert!(out_txt.is_file());

    let stdout_txt = run(&[
        "extract".as_ref(),
        source.as_os_str(),
        "-t".as_ref(),
        "txt".as_ref(),
    ]);
    assert!(stdout_txt.status.success());
    assert!(!stdout_txt.stdout.is_empty());

    // 3. extract -> baseline (.json)
    let baseline_json = dir.path().join("baseline.json");
    let base_rep = report(
        &[
            "extract".as_ref(),
            source.as_os_str(),
            "-o".as_ref(),
            baseline_json.as_os_str(),
        ],
        0,
    );
    assert_eq!(base_rep["operation"], "baseline");
    assert!(baseline_json.is_file());

    // 4. extract -> convert (.md) + --pages all
    let report_md = dir.path().join("report.md");
    let conv_rep = report(
        &[
            "extract".as_ref(),
            source.as_os_str(),
            report_md.as_os_str(),
            "--pages".as_ref(),
            "all".as_ref(),
        ],
        0,
    );
    assert_eq!(conv_rep["operation"], "convert");
    assert!(report_md.is_file());

    // 5. split --output-dir / --chunk-size / --per-page / --single-page
    let per_page_dir = dir.path().join("pages-per-page");
    let split_single = report(
        &[
            "split".as_ref(),
            source.as_os_str(),
            "--output-dir".as_ref(),
            per_page_dir.as_os_str(),
            "--single-page".as_ref(),
        ],
        0,
    );
    assert_eq!(split_single["operation"], "split");
    assert_eq!(split_single["outputs"].as_array().unwrap().len(), 5);

    let chunk_dir = dir.path().join("parts-chunk");
    let split_chunk = report(
        &[
            "split".as_ref(),
            source.as_os_str(),
            "--chunk-size".as_ref(),
            "2".as_ref(),
            "--output-dir".as_ref(),
            chunk_dir.as_os_str(),
        ],
        0,
    );
    assert_eq!(split_chunk["operation"], "split");
    assert_eq!(split_chunk["outputs"].as_array().unwrap().len(), 3);

    // 6. extract-images --output-dir
    let img_dir = dir.path().join("images-out");
    let img_rep = report(
        &[
            "extract-images".as_ref(),
            source.as_os_str(),
            "--output-dir".as_ref(),
            img_dir.as_os_str(),
        ],
        0,
    );
    assert_eq!(img_rep["operation"], "extract-images");
    assert!(img_dir.is_dir());

    // 7. licenses --summary (text & json)
    let summary_out = run(&["licenses".as_ref(), "--summary".as_ref()]);
    assert!(summary_out.status.success());
    let summary_text = String::from_utf8(summary_out.stdout).unwrap();
    assert_contains_all(
        &summary_text,
        &[
            "Apache-2.0 AND MPL-2.0",
            "PDFium",
            "qpdf",
            "THIRD_PARTY_NOTICES.md",
            "LICENSE",
            "LICENSE-MPL-2.0",
        ],
        "licenses --summary text",
    );
    assert!(summary_text.len() < 4096, "summary should stay compact");

    let summary_json = report(&["licenses".as_ref(), "--summary".as_ref()], 0);
    assert_eq!(summary_json["operation"], "licenses");
    assert_eq!(summary_json["summary"], true);
    let notice_paths = summary_json["notice_paths"].as_array().unwrap();
    assert!(notice_paths.len() >= 4);
    assert!(notice_paths.iter().any(|p| p == "LICENSE-MPL-2.0"));

    // 8. qpdf missing-action guidance & help
    let qpdf_err = run(&["qpdf".as_ref(), source.as_os_str()]);
    assert_eq!(qpdf_err.status.code(), Some(2));
    let qpdf_stderr = String::from_utf8_lossy(&qpdf_err.stderr);
    assert!(qpdf_stderr.contains("--show-npages"));
    assert!(qpdf_stderr.contains("--check"));

    let qpdf_help = run(&["qpdf".as_ref(), "--help".as_ref()]);
    assert!(qpdf_help.status.success());
    assert!(String::from_utf8_lossy(&qpdf_help.stdout).contains("mdspdf qpdf --show-npages"));

    // 9. pandoc --toc-depth=3 guidance
    let notes = dir.path().join("notes.md");
    fs::write(&notes, "# Title\n\nBody\n").unwrap();
    let pandoc_err = run(&[
        "pandoc".as_ref(),
        "--standalone".as_ref(),
        "--toc".as_ref(),
        "--toc-depth=3".as_ref(),
        "-o".as_ref(),
        dir.path().join("notes.html").as_os_str(),
        notes.as_os_str(),
    ]);
    assert_eq!(pandoc_err.status.code(), Some(2));
    let pandoc_stderr = String::from_utf8_lossy(&pandoc_err.stderr);
    assert!(pandoc_stderr.contains("unsupported_option"));
    assert!(pandoc_stderr.contains("--toc-depth"));
    assert!(pandoc_stderr.contains("--standalone --toc"));
}

#[cfg(feature = "test-hooks")]
fn wait_for_pid_file(path: &std::path::Path) -> String {
    let limit = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while std::time::Instant::now() < limit {
        if let Ok(content) = fs::read_to_string(path) {
            let pid = content.trim().to_owned();
            if !pid.is_empty() {
                return pid;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    panic!("未在时限内收到子进程 PID：{}", path.display());
}

#[cfg(feature = "test-hooks")]
fn assert_pid_stopped(pid: &str, timeout: std::time::Duration) {
    let limit = std::time::Instant::now() + timeout;
    loop {
        if !is_pid_running(pid) {
            return;
        }
        assert!(std::time::Instant::now() < limit, "子进程 {pid} 仍在运行");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

#[cfg(feature = "test-hooks")]
fn is_pid_running(pid: &str) -> bool {
    #[cfg(windows)]
    {
        let out = Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/FO", "CSV", "/NH"])
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).contains(&format!("\"{pid}\""))
    }
    #[cfg(target_os = "linux")]
    {
        fs::read_to_string(format!("/proc/{pid}/stat"))
            .ok()
            .and_then(|s| s.split(") ").nth(1).map(|rest| !rest.starts_with('Z')))
            .unwrap_or(false)
    }
    #[cfg(target_os = "macos")]
    {
        let out = Command::new("ps")
            .args(["-o", "state=", "-p", pid])
            .output()
            .unwrap();
        let state = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        output_running(out.status.success(), &state)
    }
}

#[cfg(all(feature = "test-hooks", target_os = "macos"))]
fn output_running(ok: bool, state: &str) -> bool {
    ok && !state.is_empty() && !state.starts_with('Z')
}

#[cfg(feature = "test-hooks")]
#[test]
fn hard_kill_main_terminates_worker_and_pandoc_within_two_seconds() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("in.pdf");
    pdf(&input, 1, false);
    let worker_ready = dir.path().join("worker.pid");
    let worker_out = dir.path().join("rotated.pdf");
    let mut main_worker = Command::new(env!("CARGO_BIN_EXE_mdspdf"))
        .args(["rotate", "--degrees", "90"])
        .arg(&input)
        .arg("-o")
        .arg(&worker_out)
        .env("MDSPDF_TEST_WORKER_READY", &worker_ready)
        .env("MDSPDF_TEST_WORKER_SLEEP_MS", "30000")
        .spawn()
        .unwrap();
    let worker_pid = wait_for_pid_file(&worker_ready);
    main_worker.kill().unwrap();
    let _ = main_worker.wait();
    assert_pid_stopped(&worker_pid, std::time::Duration::from_secs(2));
    assert!(!worker_out.exists());

    let fake_pandoc = dir.path().join(if cfg!(windows) {
        "pandoc.exe"
    } else {
        "pandoc"
    });
    fs::copy(env!("CARGO_BIN_EXE_mdspdf"), &fake_pandoc).unwrap();
    let md_in = dir.path().join("note.md");
    fs::write(&md_in, "# Kill Guard\n").unwrap();
    let pandoc_ready = dir.path().join("pandoc.pid");
    let pandoc_out = dir.path().join("note.docx");
    let mut main_pandoc = Command::new(env!("CARGO_BIN_EXE_mdspdf"))
        .arg(&md_in)
        .arg("-o")
        .arg(&pandoc_out)
        .env("PATH", dir.path())
        .env("MDSPDF_TEST_PANDOC_VERSION", "3.10")
        .env("MDSPDF_TEST_PANDOC_READY", &pandoc_ready)
        .env("MDSPDF_TEST_PANDOC_SLEEP_MS", "30000")
        .spawn()
        .unwrap();
    let pandoc_pid = wait_for_pid_file(&pandoc_ready);
    main_pandoc.kill().unwrap();
    let _ = main_pandoc.wait();
    assert_pid_stopped(&pandoc_pid, std::time::Duration::from_secs(2));
    assert!(!pandoc_out.exists());
}

#[test]
fn unicode_nfd_and_case_insensitive_cli_paths_work_safely() {
    let dir = tempfile::tempdir().unwrap();
    let nfd_in = dir.path().join("cafe\u{0301} 中文 报告.pdf");
    pdf(&nfd_in, 1, false);
    let nfc_out = dir.path().join("caf\u{00e9} 输出.md");
    report(&[nfd_in.as_os_str(), "-o".as_ref(), nfc_out.as_os_str()], 0);
    assert!(
        fs::read_to_string(&nfc_out)
            .unwrap()
            .contains("source page 1")
    );

    let lower = dir.path().join("case_check.pdf");
    pdf(&lower, 1, false);
    let upper = dir.path().join("CASE_CHECK.pdf");
    if upper.try_exists().unwrap() {
        assert_eq!(
            report(
                &[
                    "optimize".as_ref(),
                    lower.as_os_str(),
                    "--force".as_ref(),
                    "-o".as_ref(),
                    upper.as_os_str(),
                ],
                2
            )["error"]["code"],
            "invalid_arguments"
        );
    }
}
