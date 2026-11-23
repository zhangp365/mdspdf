use lopdf::{Document, Object, Stream, dictionary};
use serde_json::Value;
use std::{
    ffi::OsStr,
    fs,
    path::Path,
    process::{Command, Output},
};

fn run(args: &[&OsStr]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_mdspdf"))
        .args(args)
        .output()
        .unwrap()
}
fn report(args: &[&OsStr], code: i32) -> Value {
    let mut args = args.to_vec();
    args.push(OsStr::new("--json"));
    let output = run(&args);
    assert_eq!(
        output.status.code(),
        Some(code),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&output.stdout)))
}
fn pdf(path: &Path, count: u32, blank_last: bool) {
    let mut doc = Document::load_mem(include_bytes!("../../../assets/probe.pdf")).unwrap();
    let first = *doc.get_pages().get(&1).unwrap();
    let mut kids = Vec::new();
    for n in 1..=count {
        let mut page = doc.get_dictionary(first).unwrap().clone();
        let content = if blank_last && n == count {
            String::new()
        } else {
            format!("BT /F1 12 Tf 30 700 Td (Unique source page {n}) Tj ET")
        };
        let stream = doc.add_object(Stream::new(dictionary! {}, content.into_bytes()));
        page.set("Contents", stream);
        kids.push(Object::Reference(doc.add_object(page)));
    }
    let pages = doc
        .catalog()
        .unwrap()
        .get(b"Pages")
        .unwrap()
        .as_reference()
        .unwrap();
    let tree = doc.get_dictionary_mut(pages).unwrap();
    tree.set("Kids", kids);
    tree.set("Count", count);
    doc.save(path).unwrap();
}
fn signature(path: &Path, mode: &str) {
    let mut doc = Document::load(path).unwrap();
    let page = *doc.get_pages().get(&1).unwrap();
    let mut value = dictionary! {"Type"=>"Sig","SubFilter"=>"adbe.pkcs7.detached","ByteRange"=>vec![0.into(),10.into(),20.into(),10.into()],"Contents"=>Object::string_literal("test")};
    if mode == "bad-range" {
        value.set(
            "ByteRange",
            vec![0.into(), i64::MAX.into(), 20.into(), 10.into()],
        );
    }
    if mode == "timestamp" {
        value.set("Type", "DocTimeStamp");
        value.set("SubFilter", "ETSI.RFC3161");
    }
    let value = doc.add_object(value);
    let mut field = dictionary! {"FT"=>"Sig","T"=>Object::string_literal("Approval"),"Type"=>"Annot","Subtype"=>"Widget","P"=>page};
    if mode != "blank" {
        field.set("V", value);
    }
    let field = doc.add_object(field);
    doc.get_dictionary_mut(page)
        .unwrap()
        .set("Annots", vec![Object::Reference(field)]);
    let form = doc.add_object(dictionary! {"Fields"=>vec![Object::Reference(field)]});
    let catalog = doc.trailer.get(b"Root").unwrap().as_reference().unwrap();
    doc.get_dictionary_mut(catalog)
        .unwrap()
        .set("AcroForm", form);
    if mode == "certification" {
        doc.get_dictionary_mut(catalog)
            .unwrap()
            .set("Perms", dictionary! {"DocMDP"=>value});
    }
    if mode == "perms-only" {
        doc.get_dictionary_mut(catalog)
            .unwrap()
            .set("AcroForm", Object::Null);
        doc.get_dictionary_mut(catalog)
            .unwrap()
            .set("Perms", dictionary! {"DocMDP"=>value});
    }
    if mode == "inherited" {
        doc.get_dictionary_mut(field).unwrap().remove(b"FT");
        let parent=doc.add_object(dictionary!{"FT"=>"Sig","T"=>Object::string_literal("Parent"),"Kids"=>vec![Object::Reference(field)]});
        doc.get_dictionary_mut(field).unwrap().set("Parent", parent);
        doc.get_dictionary_mut(form)
            .unwrap()
            .set("Fields", vec![Object::Reference(parent)]);
    }
    doc.save(path).unwrap();
}

#[test]
fn summary_conversion_sequence_and_split() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("中文 空格.pdf");
    pdf(&input, 12, false);
    let info = report(&[input.as_os_str()], 0);
    assert_eq!(info["pages"], 12);
    assert_eq!(info["signatures"], serde_json::json!([]));
    let md = dir.path().join("out.md");
    let result = report(
        &[
            input.as_os_str(),
            "--pages".as_ref(),
            "5,1-3,1".as_ref(),
            "-o".as_ref(),
            md.as_os_str(),
        ],
        0,
    );
    assert_eq!(result["processed_pages"], serde_json::json!([1, 2, 3, 5]));
    let text = fs::read_to_string(md).unwrap();
    assert!(text.contains("source page 1"));
    assert!(!text.contains("source page 4"));
    let selected = dir.path().join("selected.pdf");
    let result = report(
        &[
            input.as_os_str(),
            "--pages".as_ref(),
            "5,1-3,1".as_ref(),
            "-o".as_ref(),
            selected.as_os_str(),
        ],
        0,
    );
    assert_eq!(
        result["processed_pages"],
        serde_json::json!([5, 1, 2, 3, 1])
    );
    let doc = Document::load(selected).unwrap();
    for (n, source) in [5, 1, 2, 3, 1].into_iter().enumerate() {
        assert!(
            doc.extract_text(&[n as u32 + 1])
                .unwrap()
                .contains(&format!("source page {source}"))
        );
    }
    for (every, expected) in [(None, vec![1; 12]), (Some("5"), vec![5, 5, 2])] {
        let output = dir
            .path()
            .join(if every.is_some() { "grouped" } else { "pages" });
        let mut args = vec![
            OsStr::new("split"),
            input.as_os_str(),
            OsStr::new("-o"),
            output.as_os_str(),
        ];
        if let Some(every) = every {
            args.extend([OsStr::new("--every"), OsStr::new(every)]);
        }
        let result = report(&args, 0);
        let files = result["outputs"].as_array().unwrap();
        assert_eq!(files.len(), expected.len());
        for (file, pages) in files.iter().zip(expected) {
            assert_eq!(
                Document::load(file.as_str().unwrap())
                    .unwrap()
                    .get_pages()
                    .len(),
                pages
            );
        }
    }
}

#[test]
fn blind_report_first_commands_deliver_complete_results() {
    // 覆盖盲测报告中的 15 条首命令，重复写法也独立执行、验收。
    let cases: [(&str, &[&str]); 15] = [
        ("info", &["info", "source.pdf"]),
        ("convert", &["convert", "source.pdf", "-o", "report.md"]),
        (
            "merge",
            &["merge", "first.pdf", "second.pdf", "-o", "merged.pdf"],
        ),
        (
            "select",
            &[
                "select",
                "--input",
                "source.pdf",
                "--output",
                "selected.pdf",
                "--pages",
                "5,1-3,1",
            ],
        ),
        (
            "split",
            &["split", "source.pdf", "--output", "parts", "--size", "5"],
        ),
        ("info", &["info", "source.pdf"]),
        ("convert", &["source.pdf", "report.md"]),
        (
            "merge",
            &["merge", "first.pdf", "second.pdf", "-o", "merged.pdf"],
        ),
        (
            "select",
            &[
                "select",
                "--input",
                "source.pdf",
                "--output",
                "selected.pdf",
                "--pages",
                "5,1-3,1",
            ],
        ),
        (
            "split",
            &["split", "source.pdf", "--output", "parts", "--every", "5"],
        ),
        ("info", &["info", "source.pdf"]),
        ("convert", &["source.pdf", "report.md"]),
        ("merge", &["merge", "first.pdf", "second.pdf", "merged.pdf"]),
        (
            "select",
            &["-i", "source.pdf", "-o", "selected.pdf", "-p", "5,1,2,3,1"],
        ),
        (
            "split",
            &["split", "source.pdf", "--every", "5", "--output", "parts"],
        ),
    ];
    assert_blind_command_cases(&cases);
}

#[test]
fn rerun_blind_report_first_commands_deliver_complete_results() {
    // 原样保留第二轮 15 条首命令，包含拆分的两次 --out 与一次 --pages-per-part。
    let cases: [(&str, &[&str]); 15] = [
        ("info", &["info", "source.pdf"]),
        ("convert", &["convert", "source.pdf", "report.md"]),
        (
            "merge",
            &["merge", "first.pdf", "second.pdf", "-o", "merged.pdf"],
        ),
        (
            "select",
            &[
                "select",
                "source.pdf",
                "--pages",
                "5,1-3,1",
                "-o",
                "selected.pdf",
            ],
        ),
        (
            "split",
            &["split", "source.pdf", "--every", "5", "--out", "parts"],
        ),
        ("info", &["info", "source.pdf"]),
        ("convert", &["source.pdf", "report.md"]),
        ("merge", &["merge", "first.pdf", "second.pdf", "merged.pdf"]),
        (
            "select",
            &["select", "source.pdf", "selected.pdf", "--pages", "5,1-3,1"],
        ),
        (
            "split",
            &["split", "source.pdf", "--every", "5", "--out", "parts"],
        ),
        ("info", &["info", "source.pdf"]),
        ("convert", &["source.pdf", "report.md"]),
        ("merge", &["first.pdf", "second.pdf", "merged.pdf"]),
        (
            "select",
            &[
                "select",
                "--pages",
                "5,1-3,1",
                "source.pdf",
                "-o",
                "selected.pdf",
            ],
        ),
        (
            "split",
            &[
                "split",
                "source.pdf",
                "--pages-per-part",
                "5",
                "--output",
                "parts",
            ],
        ),
    ];
    assert_blind_command_cases(&cases);
}

fn assert_blind_command_cases(cases: &[(&str, &[&str])]) {
    for &(task, args) in cases {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.pdf");
        pdf(&source, 12, false);
        let mut doc = Document::load(&source).unwrap();
        let info = doc.add_object(dictionary! {
            "Title" => Object::string_literal("M1 blind sample"),
            "Author" => Object::string_literal("mdspdf acceptance"),
        });
        doc.trailer.set("Info", info);
        doc.save(&source).unwrap();
        pdf(&dir.path().join("first.pdf"), 3, false);
        pdf(&dir.path().join("second.pdf"), 2, false);
        let result = Command::new(env!("CARGO_BIN_EXE_mdspdf"))
            .current_dir(dir.path())
            .args(args)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        match task {
            "info" => {
                let text = String::from_utf8(result.stdout).unwrap();
                for field in [
                    "12 页",
                    "PDF 1.7",
                    "M1 blind sample",
                    "mdspdf acceptance",
                    "加密：false",
                    "需 OCR 页面：[]",
                    "签名：[]",
                ] {
                    assert!(text.contains(field), "缺少 {field}: {text}");
                }
            }
            "convert" => {
                let text = fs::read_to_string(dir.path().join("report.md")).unwrap();
                let mut previous = 0;
                for page in 1..=12 {
                    let marker = format!("Unique source page {page}\n");
                    assert_eq!(text.matches(&marker).count(), 1, "{text}");
                    let index = text.find(&marker).unwrap();
                    assert!(index >= previous);
                    previous = index + marker.len();
                }
            }
            "merge" => assert_page_sequence(&dir.path().join("merged.pdf"), &[1, 2, 3, 1, 2]),
            "select" => assert_page_sequence(&dir.path().join("selected.pdf"), &[5, 1, 2, 3, 1]),
            "split" => {
                let mut files = fs::read_dir(dir.path().join("parts"))
                    .unwrap()
                    .map(|entry| entry.unwrap().path())
                    .collect::<Vec<_>>();
                files.sort();
                assert_eq!(files.len(), 3);
                for (path, sequence) in
                    files
                        .iter()
                        .zip([&[1, 2, 3, 4, 5][..], &[6, 7, 8, 9, 10], &[11, 12]])
                {
                    assert_page_sequence(path, sequence);
                }
            }
            _ => unreachable!(),
        }
    }
}

#[test]
fn rerun_aliases_and_positional_selection_preserve_protections() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("source.pdf");
    pdf(&input, 12, false);
    let original = fs::read(&input).unwrap();
    let parts = dir.path().join("parts");
    for value in ["0", "-1", "4294967296"] {
        let result = report(
            &[
                "split".as_ref(),
                input.as_os_str(),
                "--pages-per-part".as_ref(),
                value.as_ref(),
                "--out".as_ref(),
                parts.as_os_str(),
            ],
            2,
        );
        assert_eq!(result["operation"], "split");
        assert_eq!(result["error"]["code"], "invalid_arguments");
        assert!(!parts.exists());
    }
    for options in [
        vec!["--pages-per-part", "5", "--every", "2"],
        vec!["--pages-per-part", "5", "--out", "-"],
        vec![
            "--pages-per-part",
            "5",
            "--out",
            "parts",
            "--output",
            "other",
        ],
    ] {
        let mut args = vec![OsStr::new("split"), input.as_os_str()];
        args.extend(options.iter().map(OsStr::new));
        let result = report(&args, 2);
        assert_eq!(result["error"]["code"], "invalid_arguments");
        assert!(!parts.exists());
    }
    // 每份页数别名不能被误当作内容选页或用于非 split 操作。
    let result = report(
        &[
            "info".as_ref(),
            input.as_os_str(),
            "--pages-per-part".as_ref(),
            "5".as_ref(),
        ],
        2,
    );
    assert_eq!(result["error"]["code"], "invalid_arguments");
    fs::create_dir(&parts).unwrap();
    let marker = parts.join("keep.txt");
    fs::write(&marker, "existing directory").unwrap();
    report(
        &[
            "split".as_ref(),
            input.as_os_str(),
            "--pages-per-part".as_ref(),
            "5".as_ref(),
            "--out".as_ref(),
            parts.as_os_str(),
        ],
        2,
    );
    assert_eq!(fs::read_to_string(&marker).unwrap(), "existing directory");

    let selected = dir.path().join("selected.pdf");
    pdf(&selected, 1, false);
    let existing = fs::read(&selected).unwrap();
    let positional = [
        "select".as_ref(),
        input.as_os_str(),
        selected.as_os_str(),
        "--pages".as_ref(),
        "5,1-3,1".as_ref(),
    ];
    let result = report(&positional, 2);
    assert_eq!(result["error"]["code"], "output_exists");
    assert_eq!(fs::read(&selected).unwrap(), existing);
    let mut forced = positional.to_vec();
    forced.push("--force".as_ref());
    let result = report(&forced, 0);
    assert_eq!(result["operation"], "extract-pages");
    assert_eq!(
        result["processed_pages"],
        serde_json::json!([5, 1, 2, 3, 1])
    );
    assert_page_sequence(&selected, &[5, 1, 2, 3, 1]);
    report(
        &[
            "select".as_ref(),
            input.as_os_str(),
            input.as_os_str(),
            "-p".as_ref(),
            "1".as_ref(),
            "--force".as_ref(),
        ],
        2,
    );
    assert_eq!(fs::read(&input).unwrap(), original);

    let missing = dir.path().join("missing.pdf");
    report(
        &[
            "select".as_ref(),
            "-i".as_ref(),
            input.as_os_str(),
            "-i".as_ref(),
            missing.as_os_str(),
            "-p".as_ref(),
            "1".as_ref(),
        ],
        2,
    );
    assert!(!missing.exists());
    let signed = dir.path().join("signed.pdf");
    pdf(&signed, 2, false);
    signature(&signed, "signed");
    let result = report(
        &[
            "extract-pages".as_ref(),
            signed.as_os_str(),
            missing.as_os_str(),
            "--pages".as_ref(),
            "2,1,1".as_ref(),
        ],
        2,
    );
    assert_eq!(result["error"]["code"], "signed_pdf");
    assert!(!missing.exists());
    let signed_parts = dir.path().join("signed-parts");
    let result = report(
        &[
            "split".as_ref(),
            signed.as_os_str(),
            "--pages-per-part".as_ref(),
            "1".as_ref(),
            "--out".as_ref(),
            signed_parts.as_os_str(),
        ],
        2,
    );
    assert_eq!(result["error"]["code"], "signed_pdf");
    assert!(!signed_parts.exists());
}

fn assert_page_sequence(path: &Path, pages: &[u32]) {
    let doc = Document::load(path).unwrap();
    assert_eq!(doc.get_pages().len(), pages.len());
    for (index, page) in pages.iter().enumerate() {
        assert_eq!(
            doc.extract_text(&[index as u32 + 1]).unwrap().trim(),
            format!("Unique source page {page}")
        );
    }
}

#[test]
fn help_routes_and_input_output_boundaries() {
    for (args, expected) in [
        (vec!["help"], "示例："),
        (
            vec!["help", "merge"],
            "mdspdf merge first.pdf second.pdf -o merged.pdf",
        ),
        (
            vec!["merge", "--help"],
            "mdspdf merge first.pdf second.pdf -o merged.pdf",
        ),
        (vec!["help", "select"], "保留指定页序与重复页"),
        (vec!["help", "qpdf"], "--show-npages"),
        (vec!["help", "pandoc"], "--defaults"),
    ] {
        let result = Command::new(env!("CARGO_BIN_EXE_mdspdf"))
            .args(&args)
            .output()
            .unwrap();
        assert!(result.status.success(), "{args:?}");
        assert!(String::from_utf8(result.stdout).unwrap().contains(expected));
    }
    let result = report(&["help".as_ref(), "unknown".as_ref()], 2);
    assert_eq!(result["error"]["code"], "invalid_arguments");

    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("first.pdf");
    let second = dir.path().join("second.pdf");
    let third = dir.path().join("third.pdf");
    pdf(&first, 3, false);
    pdf(&second, 2, false);
    pdf(&third, 1, false);
    let original = fs::read(&third).unwrap();
    // 已有末尾 PDF 不能被误当输出，即使指定 --force 也不推断。
    report(
        &[
            "merge".as_ref(),
            first.as_os_str(),
            second.as_os_str(),
            third.as_os_str(),
            "--force".as_ref(),
        ],
        2,
    );
    assert_eq!(fs::read(&third).unwrap(), original);
    let missing = dir.path().join("missing.pdf");
    report(
        &[
            "merge".as_ref(),
            "-i".as_ref(),
            first.as_os_str(),
            "-i".as_ref(),
            second.as_os_str(),
            "-i".as_ref(),
            missing.as_os_str(),
        ],
        2,
    );
    assert!(!missing.exists());

    let output = dir.path().join("out.pdf");
    report(
        &[
            "merge".as_ref(),
            "--input".as_ref(),
            first.as_os_str(),
            second.as_os_str(),
            "-i".as_ref(),
            third.as_os_str(),
            "-o".as_ref(),
            output.as_os_str(),
        ],
        0,
    );
    assert_page_sequence(&output, &[1, 2, 3, 1, 2, 1]);
    let result = report(
        &[
            "select".as_ref(),
            "--input".as_ref(),
            first.as_os_str(),
            "-p".as_ref(),
            "3,1".as_ref(),
            "-o".as_ref(),
            dir.path().join("selection.pdf").as_os_str(),
        ],
        0,
    );
    assert_eq!(result["operation"], "extract-pages");
    assert_eq!(result["processed_pages"], serde_json::json!([3, 1]));

    let text = dir.path().join("report.md");
    fs::write(&text, "existing output").unwrap();
    let result = report(&[first.as_os_str(), text.as_os_str()], 2);
    assert_eq!(result["error"]["code"], "output_exists");
    assert_eq!(fs::read_to_string(&text).unwrap(), "existing output");
    report(
        &[first.as_os_str(), text.as_os_str(), "--force".as_ref()],
        0,
    );
    assert!(
        fs::read_to_string(text)
            .unwrap()
            .contains("Unique source page 3")
    );
}

#[test]
fn signatures_protect_every_rewrite_and_ignore_reports_impact() {
    let dir = tempfile::tempdir().unwrap();
    let plain = dir.path().join("plain.pdf");
    pdf(&plain, 2, false);
    for mode in [
        "blank",
        "signed",
        "certification",
        "timestamp",
        "bad-range",
        "perms-only",
        "inherited",
    ] {
        let input = dir.path().join(format!("{mode}.pdf"));
        pdf(&input, 2, false);
        signature(&input, mode);
        let original = fs::read(&input).unwrap();
        let info = report(&[input.as_os_str()], 0);
        let signatures = info["signatures"].as_array().unwrap();
        assert_eq!(signatures.len(), usize::from(mode != "blank"), "{mode}");
        if mode == "bad-range" {
            assert!(signatures[0]["bytes_affected"].is_null());
        }
        if mode == "signed" {
            assert_eq!(signatures[0]["bytes_affected"], 20);
            assert_eq!(signatures[0]["page"], 1);
            assert_eq!(signatures[0]["field"], "Approval");
        }
        if mode == "inherited" {
            assert_eq!(signatures[0]["field"], "Parent.Approval");
            assert_eq!(signatures[0]["page"], 1);
        }
        for operation in ["merge", "split", "extract-pages", "rotate"] {
            let output = dir.path().join(format!("{mode}-{operation}.pdf"));
            let mut args = vec![OsStr::new(operation), input.as_os_str()];
            if operation == "merge" {
                args.push(plain.as_os_str());
            }
            if operation == "extract-pages" {
                args.extend([OsStr::new("--pages"), OsStr::new("1")]);
            }
            if operation == "rotate" {
                args.extend([OsStr::new("--degrees"), OsStr::new("90")]);
            }
            args.extend([OsStr::new("-o"), output.as_os_str()]);
            let result = report(&args, if mode == "blank" { 0 } else { 2 });
            if mode != "blank" {
                assert_eq!(result["error"]["code"], "signed_pdf");
                assert!(!output.exists());
                args.push(OsStr::new("--ignore-signatures"));
                let ignored = report(&args, 0);
                assert_eq!(
                    ignored["warnings"][0]["code"],
                    "signatures_may_be_invalidated"
                );
            }
            assert_eq!(fs::read(&input).unwrap(), original);
        }
    }
}

#[test]
fn errors_stdout_overwrite_and_partial_delivery() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("mixed.pdf");
    pdf(&input, 2, true);
    let output = dir.path().join("out.md");
    assert_eq!(
        report(&[input.as_os_str(), "-o".as_ref(), output.as_os_str()], 4)["error"]["code"],
        "needs_ocr"
    );
    assert!(!output.exists());
    let result = report(
        &[
            input.as_os_str(),
            "-o".as_ref(),
            output.as_os_str(),
            "--allow-partial".as_ref(),
        ],
        7,
    );
    assert_eq!(result["processed_pages"], serde_json::json!([1]));
    assert_eq!(result["skipped_pages"], serde_json::json!([2]));
    for pages in ["0", "3", "2-1", "even,3"] {
        let result = report(
            &[
                "extract-pages".as_ref(),
                input.as_os_str(),
                "--pages".as_ref(),
                pages.as_ref(),
                "-o".as_ref(),
                dir.path().join("bad.pdf").as_os_str(),
            ],
            2,
        );
        assert_eq!(result["page_count"], 2);
    }
    let result = report(
        &[
            input.as_os_str(),
            "--pages".as_ref(),
            "1".as_ref(),
            "-o".as_ref(),
            "-".as_ref(),
        ],
        2,
    );
    assert!(result["outputs"].as_array().unwrap().is_empty());
    let piped = run(&[
        "extract-pages".as_ref(),
        input.as_os_str(),
        "--pages".as_ref(),
        "1".as_ref(),
        "-o".as_ref(),
        "-".as_ref(),
    ]);
    assert!(piped.status.success());
    assert_eq!(
        Document::load_mem(&piped.stdout).unwrap().get_pages().len(),
        1
    );
    let original = fs::read(&input).unwrap();
    let independent = dir.path().join("independent.pdf");
    fs::write(&independent, b"old content").unwrap();
    report(
        &[
            "extract-pages".as_ref(),
            input.as_os_str(),
            "--pages".as_ref(),
            "1".as_ref(),
            "-o".as_ref(),
            independent.as_os_str(),
        ],
        2,
    );
    assert_eq!(fs::read(&independent).unwrap(), b"old content");
    report(
        &[
            "extract-pages".as_ref(),
            input.as_os_str(),
            "--pages".as_ref(),
            "3".as_ref(),
            "-o".as_ref(),
            independent.as_os_str(),
            "--force".as_ref(),
        ],
        2,
    );
    assert_eq!(fs::read(&independent).unwrap(), b"old content");
    report(
        &[
            "extract-pages".as_ref(),
            input.as_os_str(),
            "--pages".as_ref(),
            "1".as_ref(),
            "-o".as_ref(),
            independent.as_os_str(),
            "--force".as_ref(),
        ],
        0,
    );
    assert_eq!(Document::load(&independent).unwrap().get_pages().len(), 1);
    report(
        &[
            "extract-pages".as_ref(),
            input.as_os_str(),
            "--pages".as_ref(),
            "1".as_ref(),
            "-o".as_ref(),
            input.as_os_str(),
            "--force".as_ref(),
        ],
        2,
    );
    let link = dir.path().join("hardlink.pdf");
    fs::hard_link(&input, &link).unwrap();
    report(
        &[
            "extract-pages".as_ref(),
            input.as_os_str(),
            "--pages".as_ref(),
            "1".as_ref(),
            "-o".as_ref(),
            link.as_os_str(),
            "--force".as_ref(),
        ],
        2,
    );
    assert_eq!(fs::read(&input).unwrap(), original);
    let broken = dir.path().join("broken.pdf");
    fs::write(&broken, b"broken").unwrap();
    assert_eq!(
        report(&[broken.as_os_str()], 3)["error"]["code"],
        "invalid_pdf"
    );
    assert_eq!(
        report(&[dir.path().join("missing.pdf").as_os_str()], 2)["error"]["code"],
        "path_unreachable"
    );
    let result = report(&["a.docx".as_ref(), "-o".as_ref(), "b.pdf".as_ref()], 2);
    assert_eq!(result["error"]["code"], "unsupported_format");
    assert_eq!(result["suggestions"], serde_json::json!([]));
    assert!(!fs::read_dir(dir.path()).unwrap().any(|e| {
        e.unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".mdspdf-")
    }));
}

#[test]
fn qpdf_checks_preserve_stdout_exit_and_block_writes() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("in.pdf");
    pdf(&input, 3, false);
    let output = run(&["qpdf".as_ref(), "--show-npages".as_ref(), input.as_os_str()]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "3");
    let result = run(&[
        "qpdf".as_ref(),
        "--is-encrypted".as_ref(),
        input.as_os_str(),
    ]);
    assert_eq!(result.status.code(), Some(2));
    let result = run(&["qpdf".as_ref(), "--decrypt".as_ref(), input.as_os_str()]);
    assert_eq!(result.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&result.stderr).contains("unsupported_option"));
}

#[test]
fn pandoc_rejects_unsupported_options_and_reports_missing_dependency() {
    for args in [
        vec!["pandoc", "--lua-filter=bad.lua"],
        vec!["pandoc", "-t", "./writer.lua"],
        vec!["pandoc", "-o", "bad.pdf"],
    ] {
        let output = run(&args.iter().map(OsStr::new).collect::<Vec<_>>());
        assert_eq!(output.status.code(), Some(2));
        assert!(String::from_utf8_lossy(&output.stderr).contains("unsupported_option"));
    }
    let dir = tempfile::tempdir().unwrap();
    let md = dir.path().join("input.md");
    fs::write(&md, "# readable").unwrap();
    let out = dir.path().join("out.docx");
    let result = Command::new(env!("CARGO_BIN_EXE_mdspdf"))
        .env("PATH", dir.path())
        .args([
            md.as_os_str(),
            "-o".as_ref(),
            out.as_os_str(),
            "--json".as_ref(),
        ])
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(8));
    let result: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(result["error"]["code"], "dependency_missing");
    assert_eq!(result["dependency"]["minimum_version"], "3.10");
    assert!(result["dependency"]["found_version"].is_null());
    assert_eq!(result["suggestions"].as_array().unwrap().len(), 1);
    assert!(!out.exists());
}

#[test]
fn parser_json_typo_suggestion_and_no_stdout_mixing() {
    let result = report(
        &[
            "split".as_ref(),
            "a.pdf".as_ref(),
            "--evry".as_ref(),
            "5".as_ref(),
            "-o".as_ref(),
            "parts".as_ref(),
        ],
        2,
    );
    assert_eq!(result["operation"], "split");
    assert!(
        result["suggestions"][0]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s == "--every")
    );
    let result = report(&["a.pdf".as_ref(), "-t".as_ref(), "gfm".as_ref()], 2);
    assert_eq!(result["error"]["code"], "invalid_arguments");
    let result = Command::new(env!("CARGO_BIN_EXE_mdspdf"))
        .args(["info", "--", "--json"])
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(2));
    assert!(result.stdout.is_empty());
}

#[cfg(feature = "test-hooks")]
#[test]
fn incompatible_dependency_and_panic_have_structured_exit_codes() {
    let dir = tempfile::tempdir().unwrap();
    let executable = dir.path().join(if cfg!(windows) {
        "pandoc.exe"
    } else {
        "pandoc"
    });
    fs::copy(env!("CARGO_BIN_EXE_mdspdf"), &executable).unwrap();
    let md = dir.path().join("input.md");
    fs::write(&md, "# input").unwrap();
    for version in ["3.9", "unrecognized", "exit:9"] {
        let result = Command::new(env!("CARGO_BIN_EXE_mdspdf"))
            .env("PATH", dir.path())
            .env("MDSPDF_TEST_PANDOC_VERSION", version)
            .args([
                md.as_os_str(),
                "-o".as_ref(),
                dir.path().join("out.docx").as_os_str(),
                "--json".as_ref(),
            ])
            .output()
            .unwrap();
        assert_eq!(
            result.status.code(),
            Some(8),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let report: Value = serde_json::from_slice(&result.stdout).unwrap();
        assert_eq!(report["error"]["code"], "dependency_incompatible");
        assert_eq!(
            report["dependency"]["found_version"],
            if version == "exit:9" {
                Value::Null
            } else {
                Value::from(version)
            }
        );
        assert!(!dir.path().join("out.docx").exists());
    }
    assert_eq!(
        report(&["__panic".as_ref()], 1)["error"]["code"],
        "internal_error"
    );
    let request = dir.path().join("request.json");
    let response = dir.path().join("response.json");
    fs::write(
        &request,
        serde_json::to_vec(&serde_json::json!("Panic")).unwrap(),
    )
    .unwrap();
    let result = run(&[
        "__worker".as_ref(),
        request.as_os_str(),
        response.as_os_str(),
    ]);
    assert!(result.status.success());
    let result: Value = serde_json::from_slice(&fs::read(response).unwrap()).unwrap();
    assert_eq!(result["Err"]["exit"], 1);
}

#[test]
fn review_regressions_signatures_cli_and_advanced_guards() {
    let dir = tempfile::tempdir().unwrap();
    let bad_form = dir.path().join("bad-acroform.pdf");
    pdf(&bad_form, 2, false);
    {
        let mut doc = Document::load(&bad_form).unwrap();
        let catalog = doc.trailer.get(b"Root").unwrap().as_reference().unwrap();
        let form = doc.add_object(dictionary! {"Fields" => vec![Object::Integer(42)]});
        doc.get_dictionary_mut(catalog)
            .unwrap()
            .set("AcroForm", form);
        doc.save(&bad_form).unwrap();
    }
    let info = report(&[bad_form.as_os_str()], 0);
    assert_eq!(info["pages"], 2);
    assert!(info["signatures"].is_null());
    assert!(
        info["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w["code"] == "signature_check_unavailable")
    );
    let md = dir.path().join("bad-form.md");
    report(&[bad_form.as_os_str(), "-o".as_ref(), md.as_os_str()], 0);
    assert!(
        fs::read_to_string(&md)
            .unwrap()
            .contains("Unique source page 1")
    );
    let rotated = dir.path().join("bad-form-rotated.pdf");
    let rewrite = report(
        &[
            "rotate".as_ref(),
            bad_form.as_os_str(),
            "--degrees".as_ref(),
            "90".as_ref(),
            "-o".as_ref(),
            rotated.as_os_str(),
        ],
        3,
    );
    assert_eq!(rewrite["error"]["code"], "invalid_pdf");
    assert!(!rotated.exists());

    let inline_fields = dir.path().join("inline-fields.pdf");
    pdf(&inline_fields, 1, false);
    {
        let mut doc = Document::load(&inline_fields).unwrap();
        let catalog = doc.trailer.get(b"Root").unwrap().as_reference().unwrap();
        let dup =
            Object::Dictionary(dictionary! {"FT" => "Tx", "T" => Object::string_literal("Same")});
        let form = doc.add_object(dictionary! {"Fields" => vec![dup.clone(), dup]});
        doc.get_dictionary_mut(catalog)
            .unwrap()
            .set("AcroForm", form);
        doc.save(&inline_fields).unwrap();
    }
    let inline_out = dir.path().join("inline-rotated.pdf");
    report(
        &[
            "rotate".as_ref(),
            inline_fields.as_os_str(),
            "--degrees".as_ref(),
            "90".as_ref(),
            "-o".as_ref(),
            inline_out.as_os_str(),
        ],
        0,
    );
    assert!(inline_out.exists());

    let missing_worker_arg = run(&["__worker".as_ref()]);
    assert_eq!(missing_worker_arg.status.code(), Some(2));

    let bad_typo = report(
        &[
            "info".as_ref(),
            inline_fields.as_os_str(),
            "--evry".as_ref(),
            "5".as_ref(),
        ],
        2,
    );
    assert_eq!(bad_typo["suggestions"], serde_json::json!([]));

    let eq_typo = report(
        &[
            "split".as_ref(),
            inline_fields.as_os_str(),
            "--evry=5".as_ref(),
            "-o".as_ref(),
            dir.path().join("parts").as_os_str(),
        ],
        2,
    );
    assert!(
        eq_typo["suggestions"][0]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s == "--every=5")
    );

    let same_file = report(
        &[
            "select".as_ref(),
            inline_fields.as_os_str(),
            inline_fields.as_os_str(),
            "-p".as_ref(),
            "1".as_ref(),
            "--force".as_ref(),
        ],
        2,
    );
    assert_eq!(same_file["error"]["code"], "invalid_arguments");

    let qpdf_dash_h = run(&[
        "qpdf".as_ref(),
        "--check".as_ref(),
        "--".as_ref(),
        "-h".as_ref(),
    ]);
    assert_eq!(qpdf_dash_h.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&qpdf_dash_h.stderr).contains("path_unreachable"));

    let remote_res = run(&[
        "pandoc".as_ref(),
        "--resource-path".as_ref(),
        "https://example.com/assets".as_ref(),
        md.as_os_str(),
    ]);
    assert_eq!(remote_res.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&remote_res.stderr).contains("unsupported_option"));
}
