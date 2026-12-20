use lopdf::{Document, Object, Stream, StringFormat, dictionary};
use serde_json::Value;
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};
use tempfile::TempDir;

fn run_cli(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_mdspdf"))
        .args(args)
        .output()
        .expect("run mdspdf")
}

fn assert_no_crash(output: &Output, label: &str) {
    assert!(
        output.status.code().is_some(),
        "{label} terminated by signal: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn save_raw(dir: &TempDir, name: &str, bytes: &[u8]) -> std::path::PathBuf {
    let path = dir.path().join(name);
    fs::write(&path, bytes).expect("write adversarial pdf");
    path
}

fn make_uri_annot(doc: &mut Document, rect: [i64; 4], uri: &str) -> Object {
    let action = dictionary! {
        "Type" => "Action",
        "S" => "URI",
        "URI" => Object::String(uri.as_bytes().to_vec(), StringFormat::Literal),
    };
    let annot = doc.add_object(dictionary! {
        "Type" => "Annot",
        "Subtype" => "Link",
        "Rect" => rect.into_iter().map(Object::Integer).collect::<Vec<_>>(),
        "A" => action,
    });
    Object::Reference(annot)
}

fn build_actions_and_uri_pdf(path: &Path) {
    let mut doc = Document::with_version("1.7");
    let pages = doc.new_object_id();
    let font = doc.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "Type1",
        "BaseFont" => "Helvetica",
    });
    let resources = doc.add_object(dictionary! { "Font" => dictionary! { "F1" => font } });
    let content = doc.add_object(Stream::new(
        dictionary! {},
        b"BT /F1 12 Tf 50 720 Td (Safe Link Text) Tj 0 -30 Td (Danger Link) Tj ET".to_vec(),
    ));
    let annots = vec![
        make_uri_annot(&mut doc, [45, 710, 220, 735], "https://example.com/safe"),
        make_uri_annot(&mut doc, [45, 680, 100, 705], "javascript:alert(1)"),
        make_uri_annot(&mut doc, [105, 680, 150, 705], "file:///etc/passwd"),
        make_uri_annot(&mut doc, [155, 680, 200, 705], "data:text/html,<script>"),
        make_uri_annot(&mut doc, [205, 680, 250, 705], "vbscript:msgbox(1)"),
    ];
    let page = doc.add_object(dictionary! {
        "Type" => "Page",
        "Parent" => pages,
        "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()],
        "Resources" => resources,
        "Contents" => content,
        "Annots" => annots,
    });
    doc.objects.insert(
        pages,
        Object::Dictionary(dictionary! {
            "Type" => "Pages",
            "Kids" => vec![Object::Reference(page)],
            "Count" => 1,
        }),
    );
    let xfa = doc.add_object(Stream::new(
        dictionary! {},
        b"<xdp:xdp><template><script>app.alert(1)</script></template></xdp:xdp>".to_vec(),
    ));
    let catalog = doc.add_object(dictionary! {
        "Type" => "Catalog",
        "Pages" => pages,
        "OpenAction" => dictionary! {
            "S" => "JavaScript",
            "JS" => Object::String(b"app.alert(1)".to_vec(), StringFormat::Literal),
        },
        "AA" => dictionary! {
            "O" => dictionary! {
                "S" => "Launch",
                "F" => Object::String(b"calc.exe".to_vec(), StringFormat::Literal),
            },
        },
        "AcroForm" => dictionary! { "XFA" => xfa },
    });
    doc.trailer.set("Root", catalog);
    doc.save(path).expect("save actions pdf");
}

fn build_flate_bomb_pdf(path: &Path) {
    let mut doc = Document::with_version("1.4");
    let pages = doc.new_object_id();
    let mut ok_img = Stream::new(
        dictionary! {
            "Type" => "XObject",
            "Subtype" => "Image",
            "Width" => 2,
            "Height" => 2,
            "ColorSpace" => "DeviceRGB",
            "BitsPerComponent" => 8,
        },
        vec![255u8; 12],
    );
    ok_img.compress().expect("compress ok image");
    let ok_img_id = doc.add_object(ok_img);

    let mut bomb_img = Stream::new(
        dictionary! {
            "Type" => "XObject",
            "Subtype" => "Image",
            "Width" => 2,
            "Height" => 2,
            "ColorSpace" => "DeviceRGB",
            "BitsPerComponent" => 8,
        },
        vec![0u8; 4 * 1024 * 1024],
    );
    bomb_img.compress().expect("compress image bomb");
    let bomb_img_id = doc.add_object(bomb_img);

    let mut content_payload = Vec::with_capacity(512 * 1024);
    content_payload.extend_from_slice(b"q 100 0 0 100 10 10 cm /ImOk Do /ImBomb Do Q\n");
    content_payload.resize(512 * 1024, b' ');
    let mut bomb_content = Stream::new(dictionary! {}, content_payload);
    bomb_content.compress().expect("compress content bomb");
    let bomb_content_id = doc.add_object(bomb_content);

    let resources = doc.add_object(dictionary! {
        "XObject" => dictionary! { "ImOk" => ok_img_id, "ImBomb" => bomb_img_id },
    });
    let page = doc.add_object(dictionary! {
        "Type" => "Page",
        "Parent" => pages,
        "MediaBox" => vec![0.into(), 0.into(), 200.into(), 200.into()],
        "Resources" => resources,
        "Contents" => bomb_content_id,
    });
    doc.objects.insert(
        pages,
        Object::Dictionary(dictionary! {
            "Type" => "Pages",
            "Kids" => vec![Object::Reference(page)],
            "Count" => 1,
        }),
    );
    let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
    doc.trailer.set("Root", catalog);
    doc.save(path).expect("save flate bomb pdf");
}

fn build_huge_image_pdf(path: &Path) {
    let mut doc = Document::with_version("1.4");
    let pages = doc.new_object_id();
    let huge_1 = doc.add_object(Stream::new(
        dictionary! {
            "Type" => "XObject",
            "Subtype" => "Image",
            "Width" => 65535,
            "Height" => 65535,
            "ColorSpace" => "DeviceRGB",
            "BitsPerComponent" => 8,
        },
        vec![0u8; 16],
    ));
    let huge_2 = doc.add_object(Stream::new(
        dictionary! {
            "Type" => "XObject",
            "Subtype" => "Image",
            "Width" => 2_147_483_647_i64,
            "Height" => 2_147_483_647_i64,
            "ColorSpace" => "DeviceRGB",
            "BitsPerComponent" => 8,
        },
        vec![0u8; 16],
    ));
    let resources = doc.add_object(dictionary! {
        "XObject" => dictionary! { "Im1" => huge_1, "Im2" => huge_2 },
    });
    let content = doc.add_object(Stream::new(
        dictionary! {},
        b"q 50 0 0 50 10 10 cm /Im1 Do Q q 50 0 0 50 70 10 cm /Im2 Do Q".to_vec(),
    ));
    let page = doc.add_object(dictionary! {
        "Type" => "Page",
        "Parent" => pages,
        "MediaBox" => vec![0.into(), 0.into(), 200.into(), 200.into()],
        "Resources" => resources,
        "Contents" => content,
    });
    doc.objects.insert(
        pages,
        Object::Dictionary(dictionary! {
            "Type" => "Pages",
            "Kids" => vec![Object::Reference(page)],
            "Count" => 1,
        }),
    );
    let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
    doc.trailer.set("Root", catalog);
    doc.save(path).expect("save huge image pdf");
}

fn parse_json_stdout(output: &Output, label: &str) -> Value {
    assert!(
        output.status.success(),
        "{label} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("parse json output")
}

#[test]
fn adversarial_actions_and_uri_sanitization() {
    let dir = TempDir::new().unwrap();
    let pdf = dir.path().join("actions_uri.pdf");
    build_actions_and_uri_pdf(&pdf);
    let input = pdf.to_str().unwrap();

    let info = run_cli(&["info", input, "--json"]);
    assert!(
        info.status.success(),
        "{}",
        String::from_utf8_lossy(&info.stderr)
    );

    let out_md = dir.path().join("out.md");
    let convert = run_cli(&["convert", input, "-o", out_md.to_str().unwrap()]);
    assert!(
        convert.status.success(),
        "{}",
        String::from_utf8_lossy(&convert.stderr)
    );
    let md = fs::read_to_string(&out_md).expect("read extracted markdown");
    assert!(
        md.contains("https://example.com/safe"),
        "missing safe link: {md}"
    );
    for forbidden in [
        "javascript:",
        "file:///",
        "data:text/html",
        "vbscript:",
        "calc.exe",
        "app.alert",
    ] {
        assert!(
            !md.contains(forbidden),
            "leaked forbidden marker {forbidden}: {md}"
        );
    }
}

#[test]
fn adversarial_flate_bomb_is_bounded() {
    let dir = TempDir::new().unwrap();
    let pdf = dir.path().join("flate_bomb.pdf");
    build_flate_bomb_pdf(&pdf);
    assert!(fs::metadata(&pdf).unwrap().len() < 32 * 1024);

    let out_dir = dir.path().join("imgs");
    let images = run_cli(&[
        "extract-images",
        pdf.to_str().unwrap(),
        "-o",
        out_dir.to_str().unwrap(),
        "--json",
    ]);
    let report = parse_json_stdout(&images, "extract-images on flate bomb");
    assert_eq!(report["images"].as_array().unwrap().len(), 1);
    let skipped = report["skipped_images"].as_array().unwrap();
    assert_eq!(skipped.len(), 1);
    let reason = skipped[0]["reason"].as_str().unwrap();
    assert!(
        matches!(
            reason,
            "invalid_pixel_data:stream_too_large" | "unsupported_filter:decode_failed"
        ),
        "unexpected skip reason: {reason}"
    );
    let total_written: u64 = fs::read_dir(&out_dir)
        .unwrap()
        .map(|entry| entry.unwrap().metadata().unwrap().len())
        .sum();
    assert!(
        total_written < 16 * 1024,
        "flate bomb wrote too many bytes: {total_written}"
    );

    let out_md = dir.path().join("bomb.md");
    let convert = run_cli(&[
        "convert",
        pdf.to_str().unwrap(),
        "-o",
        out_md.to_str().unwrap(),
    ]);
    assert_no_crash(&convert, "convert on flate bomb");
}

#[test]
fn adversarial_huge_image_dimensions_rejected() {
    let dir = TempDir::new().unwrap();
    let pdf = dir.path().join("huge_images.pdf");
    build_huge_image_pdf(&pdf);
    let out_dir = dir.path().join("imgs");

    let images = run_cli(&[
        "extract-images",
        pdf.to_str().unwrap(),
        "-o",
        out_dir.to_str().unwrap(),
        "--json",
    ]);
    let report = parse_json_stdout(&images, "extract-images on huge dimensions");
    assert_eq!(report["images"].as_array().unwrap().len(), 0);
    let skipped = report["skipped_images"].as_array().unwrap();
    assert_eq!(skipped.len(), 2);
    for item in skipped {
        assert_eq!(item["reason"], "pixel_limit");
    }

    let rendered = dir.path().join("page.png");
    let render = run_cli(&[
        "render",
        pdf.to_str().unwrap(),
        "--pages",
        "1",
        "--dpi",
        "72",
        "-o",
        rendered.to_str().unwrap(),
    ]);
    assert_no_crash(&render, "render on huge dimensions");
}

#[test]
fn adversarial_cyclic_objects_and_recursive_colorspace() {
    let dir = TempDir::new().unwrap();
    let cyclic = save_raw(
        &dir,
        "cyclic_pages.pdf",
        b"%PDF-1.7\n\
1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj\n\
2 0 obj << /Type /Pages /Parent 2 0 R /Kids [2 0 R 3 0 R] /Count 2 >> endobj\n\
3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] >> endobj\n\
trailer << /Root 1 0 R >>\n%%EOF\n",
    );
    let cyclic_str = cyclic.to_str().unwrap();
    let cyclic_md = dir.path().join("cyclic.md");
    assert_no_crash(&run_cli(&["info", cyclic_str, "--json"]), "info cyclic");
    assert_no_crash(
        &run_cli(&["convert", cyclic_str, "-o", cyclic_md.to_str().unwrap()]),
        "convert cyclic",
    );

    let recursive_cs = save_raw(
        &dir,
        "recursive_cs.pdf",
        b"%PDF-1.4\n\
1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj\n\
2 0 obj << /Type /Pages /Kids [3 0 R] /Count 1 >> endobj\n\
3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] \
/Resources << /ColorSpace << /CS1 /CS1 >> /XObject << /Im1 4 0 R >> >> >> endobj\n\
4 0 obj << /Type /XObject /Subtype /Image /Width 2 /Height 2 /ColorSpace /CS1 \
/BitsPerComponent 8 /Length 4 >> stream\n\x00\x00\x00\x00\nendstream endobj\n\
trailer << /Root 1 0 R >>\n%%EOF\n",
    );
    let out_dir = dir.path().join("imgs");
    let images = run_cli(&[
        "extract-images",
        recursive_cs.to_str().unwrap(),
        "-o",
        out_dir.to_str().unwrap(),
        "--json",
    ]);
    let report = parse_json_stdout(&images, "extract-images on recursive colorspace");
    let skipped = report["skipped_images"].as_array().unwrap();
    assert_eq!(skipped.len(), 1);
    assert_eq!(skipped[0]["reason"], "unsupported_color:recursive");
}

#[test]
fn adversarial_deep_nesting_and_malformed_encrypt() {
    let dir = TempDir::new().unwrap();
    let nested_open = "[".repeat(256);
    let nested_close = "]".repeat(256);
    let deep_pdf = format!(
        "%PDF-1.7\n\
1 0 obj << /Type /Catalog /Pages 2 0 R /Deep {nested_open}0{nested_close} >> endobj\n\
2 0 obj << /Type /Pages /Kids [3 0 R] /Count 1 >> endobj\n\
3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] >> endobj\n\
trailer << /Root 1 0 R >>\n%%EOF\n"
    );
    let deep = save_raw(&dir, "deep_nesting.pdf", deep_pdf.as_bytes());
    let deep_str = deep.to_str().unwrap();
    let deep_md = dir.path().join("deep.md");
    assert_no_crash(&run_cli(&["info", deep_str, "--json"]), "info deep");
    assert_no_crash(
        &run_cli(&["convert", deep_str, "-o", deep_md.to_str().unwrap()]),
        "convert deep",
    );

    let malformed_encrypt = save_raw(
        &dir,
        "malformed_encrypt.pdf",
        b"%PDF-1.7\n\
1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj\n\
2 0 obj << /Type /Pages /Kids [3 0 R] /Count 1 >> endobj\n\
3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] >> endobj\n\
4 0 obj << /Filter /Standard /V 99 /R 99 /Length 99999 /O (bad) /U (bad) /P -1 >> endobj\n\
xref\n0 5\n9999999999 65535 f \n\
trailer << /Size 5 /Root 1 0 R /Encrypt 4 0 R >>\nstartxref\n999999\n%%EOF\n",
    );
    let enc_str = malformed_encrypt.to_str().unwrap();
    let enc_md = dir.path().join("enc.md");
    assert_no_crash(&run_cli(&["info", enc_str, "--json"]), "info encrypt");
    assert_no_crash(
        &run_cli(&["convert", enc_str, "-o", enc_md.to_str().unwrap()]),
        "convert encrypt",
    );
}
