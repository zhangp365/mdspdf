mod common;
use common::*;
use std::fs;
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
    use std::io::Read;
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
    assert_eq!(report(&args, 7)["skipped_pages"], serde_json::json!([2]));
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
    use std::io::Read;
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
        result["warnings"]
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
    let partial = dir.path().join("partial.docx");
    let args = [mixed.as_os_str(), "-o".as_ref(), partial.as_os_str()];
    report(&args, 4);
    assert!(!partial.exists());
    let mut args = args.to_vec();
    args.push("--allow-partial".as_ref());
    assert_eq!(report(&args, 7)["processed_pages"], serde_json::json!([1]));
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
