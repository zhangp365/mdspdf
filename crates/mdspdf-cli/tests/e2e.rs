mod common;

use common::{images, pdf, report, run};
use lopdf::{Document, Object};
use serde_json::{Value, json};
use std::{ffi::OsStr, fs, path::Path};

fn image_bytes(result: &Value, page: &Value, path: &Path) -> Vec<u8> {
    assert_eq!(
        page["path"],
        path.canonicalize()
            .unwrap()
            .to_string_lossy()
            .trim_start_matches(r"\\?\")
    );
    assert_eq!(
        result["outputs"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|p| **p == page["path"])
            .count(),
        1
    );
    let bytes = fs::read(path).unwrap();
    assert_eq!(page["bytes"], bytes.len());
    bytes
}

#[test]
fn image_formats_and_page_selection_route_through_pdfium() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("src.pdf");
    pdf(&input, 4, false);
    for (command, extension, dpi, width, height) in [
        ("render", "png", "72", 595, 842),
        ("extract", "png", "200", 1653, 2339),
        ("extract", "jpg", "400", 3306, 4678),
        ("rasterize", "jpeg", "72", 595, 842),
        ("extract", "webp", "72", 595, 842),
    ] {
        let out = dir.path().join(format!("{command}.{extension}"));
        let result = report(
            &[
                command.as_ref(),
                input.as_os_str(),
                "--page".as_ref(),
                "1".as_ref(),
                "--dpi".as_ref(),
                dpi.as_ref(),
                "-o".as_ref(),
                out.as_os_str(),
            ],
            0,
        );
        let page = &result["pages"][0];
        assert_eq!(result["operation"], "render");
        assert_eq!(
            result["format"],
            if extension == "jpeg" {
                "jpg"
            } else {
                extension
            }
        );
        assert_eq!(result["dpi"], dpi.parse::<u16>().unwrap());
        assert_eq!(page["page"], 1);
        assert_eq!(page["width"], width);
        assert_eq!(page["height"], height);
        let bytes = image_bytes(&result, page, &out);
        match extension {
            "png" => {
                assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
                assert_eq!(u32::from_be_bytes(bytes[16..20].try_into().unwrap()), width);
                assert_eq!(
                    u32::from_be_bytes(bytes[20..24].try_into().unwrap()),
                    height
                );
            }
            "webp" => assert_eq!((&bytes[..4], &bytes[8..12]), (&b"RIFF"[..], &b"WEBP"[..])),
            _ => assert!(bytes.starts_with(b"\xff\xd8\xff")),
        }
    }

    let out = dir.path().join("pages");
    let args = [
        "extract".as_ref(),
        input.as_os_str(),
        "--pages".as_ref(),
        "1,3-4".as_ref(),
        "--format".as_ref(),
        "png".as_ref(),
        "-o".as_ref(),
        out.as_os_str(),
    ];
    let result = report(&args, 0);
    assert_eq!(result["dpi"], 200);
    for (i, n) in [1, 3, 4].into_iter().enumerate() {
        let page = &result["pages"][i];
        assert_eq!(page["page"], n);
        assert!(
            image_bytes(&result, page, &out.join(format!("page-{n:04}.png")))
                .starts_with(b"\x89PNG")
        );
    }
    assert_eq!(report(&args, 2)["error"]["code"], "output_exists");
    let mut overwrite = args.to_vec();
    overwrite.push("--force".as_ref());
    report(&overwrite, 0);
    fs::write(out.join("keep.txt"), "keep").unwrap();
    report(&overwrite, 0);
    assert_eq!(fs::read_to_string(out.join("keep.txt")).unwrap(), "keep");
    let append = [
        "extract".as_ref(),
        input.as_os_str(),
        "--pages".as_ref(),
        "2".as_ref(),
        "--format".as_ref(),
        "png".as_ref(),
        "-o".as_ref(),
        out.as_os_str(),
    ];
    report(&append, 0);
    assert!(out.join("page-0002.png").is_file());
    assert!(out.join("page-0001.png").is_file());
    assert_eq!(fs::read_to_string(out.join("keep.txt")).unwrap(), "keep");
}

#[test]
fn render_rejects_conflicts_and_oversize_without_publishing_outputs() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("src.pdf");
    pdf(&input, 2, false);
    let output = dir.path().join("out.png");
    for (command, extra) in [
        ("render", ["--pages", "1,2"]),
        ("render", ["--dpi", "601"]),
        ("render", ["--dpi", "71"]),
        ("extract", ["-t", "jpg"]),
        ("extract", ["-t", "images"]),
    ] {
        let result = report(
            &[
                command.as_ref(),
                input.as_os_str(),
                "-o".as_ref(),
                output.as_os_str(),
                extra[0].as_ref(),
                extra[1].as_ref(),
            ],
            2,
        );
        assert_eq!(result["error"]["code"], "invalid_arguments");
        assert!(!output.exists());
    }

    let mut doc = Document::load(&input).unwrap();
    let pages = doc.get_pages();
    doc.get_dictionary_mut(pages[&1]).unwrap().set("Rotate", 90);
    doc.get_dictionary_mut(pages[&2]).unwrap().set(
        "MediaBox",
        [0, 0, 10_000, 792]
            .into_iter()
            .map(Object::from)
            .collect::<Vec<_>>(),
    );
    doc.save(&input).unwrap();
    let rotated = report(
        &[
            "render".as_ref(),
            input.as_os_str(),
            "-p".as_ref(),
            "1".as_ref(),
            "--dpi".as_ref(),
            "600".as_ref(),
            "-o".as_ref(),
            output.as_os_str(),
        ],
        0,
    );
    assert_eq!(rotated["pages"][0]["width"], 7017);
    assert_eq!(rotated["pages"][0]["height"], 4959);
    let directory = dir.path().join("pages");
    let oversize = report(
        &[
            "render".as_ref(),
            input.as_os_str(),
            "--dpi".as_ref(),
            "72".as_ref(),
            "-o".as_ref(),
            directory.as_os_str(),
        ],
        6,
    );
    assert_eq!(oversize["error"]["code"], "resource_limit");
    assert!(
        oversize["error"]["message"]
            .as_str()
            .unwrap()
            .contains("page 2")
    );
    assert!(!directory.exists());

    // Render into an existing empty directory and append non-conflicting pages
    let merge_dir = dir.path().join("rendered_pages");
    std::fs::create_dir(&merge_dir).unwrap();
    let p1 = report(
        &[
            "render".as_ref(),
            input.as_os_str(),
            "-p".as_ref(),
            "1".as_ref(),
            "--dpi".as_ref(),
            "72".as_ref(),
            "-o".as_ref(),
            merge_dir.as_os_str(),
        ],
        0,
    );
    assert_eq!(p1["status"], "ok");
    assert!(merge_dir.join("page-0001.png").is_file());

    // Re-rendering the same page without --force is rejected
    let conflict = report(
        &[
            "render".as_ref(),
            input.as_os_str(),
            "-p".as_ref(),
            "1".as_ref(),
            "--dpi".as_ref(),
            "72".as_ref(),
            "-o".as_ref(),
            merge_dir.as_os_str(),
        ],
        2,
    );
    assert_eq!(conflict["error"]["code"], "output_exists");

    // Re-rendering with --force overwrites the conflicting page cleanly
    let forced = report(
        &[
            "render".as_ref(),
            input.as_os_str(),
            "-p".as_ref(),
            "1".as_ref(),
            "--dpi".as_ref(),
            "72".as_ref(),
            "--force".as_ref(),
            "-o".as_ref(),
            merge_dir.as_os_str(),
        ],
        0,
    );
    assert_eq!(forced["status"], "ok");
    assert!(merge_dir.join("page-0001.png").is_file());
}

#[test]
fn alias_extracts_embedded_images_without_rasterizing_whole_pages() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("image.pdf");
    images::readable_fixture(&input);
    for (target, output) in [
        (&["-t", "image"][..], "images-target"),
        (&["--images"], "images-flag"),
        (&["--embedded"], "images-alias"),
    ] {
        let output = dir.path().join(output);
        let mut args: Vec<&OsStr> = vec![
            "extract".as_ref(),
            input.as_os_str(),
            "--page".as_ref(),
            "1".as_ref(),
        ];
        args.extend(target.iter().map(OsStr::new));
        args.push(output.as_os_str());
        let result = report(&args, 0);
        assert_eq!(result["operation"], "extract-images");
        let images = result["images"].as_array().unwrap();
        assert!(!images.is_empty());
        assert!(images.iter().all(|image| image["pages"] == json!([1])));
        assert!(!output.join("page-0001.png").exists());
    }
}

#[test]
fn text_coordinates_match_form_feeds_markers_and_skipped_pages() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("mixed.pdf");
    let output = dir.path().join("out.txt");
    pdf(&input, 3, true);
    let args = [
        "extract-text".as_ref(),
        input.as_os_str(),
        "--allow-partial".as_ref(),
        "-o".as_ref(),
        output.as_os_str(),
    ];
    let result = report(&args, 0);
    let text = fs::read_to_string(&output).unwrap();
    assert_eq!(text, "Unique source page 1\x0cUnique source page 2\n");
    assert_eq!(result["status"], "partial");
    assert_eq!(
        result["pages"],
        json!([
            {"page":1,"status":"ok","start_line":1,"end_line":1,"start_column":1,"end_column":20},
            {"page":2,"status":"ok","start_line":1,"end_line":1,"start_column":22,"end_column":41},
            {"page":3,"status":"needs_ocr","start_line":null,"end_line":null,"start_column":null,"end_column":null},
        ])
    );
    let mut marked = args.to_vec();
    marked.extend([OsStr::new("--force"), OsStr::new("--page-markers")]);
    let result = report(&marked, 0);
    let contents = fs::read_to_string(&output).unwrap();
    let lines: Vec<_> = contents.lines().collect();
    assert_eq!(lines[0], "=== Page 1 ===");
    assert_eq!(lines[2], "=== Page 2 ===");
    assert_eq!(result["pages"][0]["start_line"], 2);
    assert_eq!(result["pages"][1]["start_line"], 4);
    assert!(!contents.contains("=== Page 3 ==="));
    let non_json = run(&marked);
    assert!(non_json.status.success());
    assert!(String::from_utf8_lossy(&non_json.stderr).contains("partial_extraction"));
}

#[test]
fn markdown_markers_and_image_manifest_use_committed_paths() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("mixed.pdf");
    let output = dir.path().join("report.md");
    pdf(&input, 2, true);
    let args = [input.as_os_str(), "-o".as_ref(), output.as_os_str()];
    assert!(run(&args).status.success());
    let original = fs::read_to_string(&output).unwrap();
    let mut indexed = args.to_vec();
    indexed.push("--force".as_ref());
    let result = report(&indexed, 0);
    assert_eq!(fs::read_to_string(&output).unwrap(), original);
    assert!(!original.contains("<!-- page:"));
    let asset = &result["images"]["items"][0];
    assert_eq!(asset["page"], 2);
    assert_eq!(asset["kind"], "ocr_page");
    let path = Path::new(asset["path"].as_str().unwrap());
    assert!(path.is_file());
    assert_eq!(
        path.parent().unwrap(),
        Path::new(result["images"]["directory"].as_str().unwrap())
    );
    assert_eq!(result["index"]["pages"][0]["start_line"], 1);
    assert_eq!(result["index"]["pages"][1]["start_line"], 3);

    indexed.push("--page-markers".as_ref());
    let result = report(&indexed, 0);
    let contents = fs::read_to_string(output).unwrap();
    let lines: Vec<_> = contents.lines().collect();
    assert_eq!(lines[0], "<!-- page: 1 -->");
    assert_eq!(lines[4], "<!-- page: 2 -->");
    assert_eq!(result["index"]["pages"][1]["start_line"], 7);
    assert!(lines[6].starts_with("![p2]("));
}

#[test]
fn nearby_figure_caption_is_reported_and_labels_the_image_on_request() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("caption.pdf");
    let output = dir.path().join("caption.md");
    images::readable_fixture(&input);
    let mut doc = Document::load(&input).unwrap();
    let page = doc.get_pages()[&1];
    let mut contents = doc.get_page_content(page);
    contents.extend_from_slice(b"\nBT /F1 11 Tf 40 605 Td (Figure 12. Sample plot) Tj ET\n");
    doc.change_page_content(page, contents).unwrap();
    doc.save(&input).unwrap();

    let mut args = vec![input.as_os_str(), "-o".as_ref(), output.as_os_str()];
    let result = report(&args, 0);
    let image = result["images"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| {
            item["caption"]
                .as_str()
                .is_some_and(|text| text.contains("Figure 12"))
        })
        .expect("Figure 12 is associated with an exported image");
    assert_eq!(image["page"], 1);
    let md = fs::read_to_string(&output).unwrap();
    assert!(!md.contains("![p1 Figure 12]"));
    args.extend([OsStr::new("--force"), OsStr::new("--page-markers")]);
    report(&args, 0);
    assert!(
        fs::read_to_string(output)
            .unwrap()
            .contains("![p1 Figure 12](")
    );
}
