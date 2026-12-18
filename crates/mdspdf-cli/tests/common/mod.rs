#![allow(dead_code)]
pub mod images;
use lopdf::{Document, Object, Stream, dictionary};
use serde_json::Value;
use std::{
    ffi::OsStr,
    path::Path,
    process::{Command, Output},
};

pub fn run(args: &[&OsStr]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_mdspdf"))
        .args(args)
        .output()
        .unwrap()
}
pub fn report(args: &[&OsStr], code: i32) -> Value {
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
pub fn pdf(path: &Path, count: u32, scan_last: bool) {
    let mut doc = Document::load_mem(include_bytes!("../../../../assets/probe.pdf")).unwrap();
    let first = *doc.get_pages().get(&1).unwrap();
    let mut kids = Vec::new();
    // A truly blank page does not need OCR. Model a scan with a page-sized
    // raster instead of relying on an empty content stream as a scan proxy.
    let scan = doc.add_object(Stream::new(
        dictionary! {
            "Type"=>"XObject", "Subtype"=>"Image", "Width"=>16, "Height"=>16,
            "ColorSpace"=>"DeviceRGB", "BitsPerComponent"=>8,
        },
        vec![180; 16 * 16 * 3],
    ));
    for n in 1..=count {
        let mut page = doc.get_dictionary(first).unwrap().clone();
        let content = if scan_last && n == count {
            let mut resources = match page.get(b"Resources").unwrap() {
                Object::Reference(id) => doc.get_dictionary(*id).unwrap().clone(),
                Object::Dictionary(resources) => resources.clone(),
                other => panic!("unexpected resources: {other:?}"),
            };
            resources.set("XObject", dictionary! { "Scan"=>scan });
            page.set("Resources", resources);
            "q 612 0 0 792 0 0 cm /Scan Do Q".to_owned()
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

/// 5 页电子正文（每页约 180 字）+ 1 页整页位图插图页：电子文字主导的
/// 图文报告（BornDigital）形态，末页为正常视觉页而非扫描页。
pub fn born_digital_pdf(path: &Path) {
    let pixels = (0..32 * 32 * 3)
        .map(|i| (80 + (i % 7) * 20) as u8)
        .collect();
    born_digital_with_visual_page(
        path,
        "q 612 0 0 792 0 0 cm /CoverArt Do Q",
        (32, 32),
        pixels,
    );
}

pub fn born_digital_with_visual_page(
    path: &Path,
    visual: &str,
    (width, height): (u32, u32),
    pixels: Vec<u8>,
) {
    let mut doc = Document::load_mem(include_bytes!("../../../../assets/probe.pdf")).unwrap();
    let first = *doc.get_pages().get(&1).unwrap();
    let full_page_art = doc.add_object(Stream::new(
        dictionary! {
            "Type"=>"XObject", "Subtype"=>"Image", "Width"=>width, "Height"=>height,
            "ColorSpace"=>"DeviceRGB", "BitsPerComponent"=>8,
        },
        pixels,
    ));
    let body = "Born digital report body paragraph carrying enough readable characters to satisfy the document level text gate. ".repeat(3);
    let mut kids = Vec::new();
    for n in 1..=6 {
        let mut page = doc.get_dictionary(first).unwrap().clone();
        let content = if n == 6 {
            let mut resources = match page.get(b"Resources").unwrap() {
                Object::Reference(id) => doc.get_dictionary(*id).unwrap().clone(),
                Object::Dictionary(resources) => resources.clone(),
                other => panic!("unexpected resources: {other:?}"),
            };
            resources.set("XObject", dictionary! { "CoverArt"=>full_page_art });
            page.set("Resources", resources);
            visual.to_owned()
        } else {
            format!("BT /F1 12 Tf 30 700 Td ({body}) Tj ET")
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
    tree.set("Count", 6);
    doc.save(path).unwrap();
}
pub fn signature(path: &Path, mode: &str) {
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

pub fn chinese_pdf(path: &Path) {
    pdf(path, 1, false);
    let mut doc = Document::load(path).unwrap();
    let cmap = b"/CIDInit /ProcSet findresource begin 12 dict begin begincmap /CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def /CMapName /Test def /CMapType 2 def 1 begincodespacerange <00> <FF> endcodespacerange 5 beginbfchar <41> <4E2D> <42> <6587> <43> <5408> <44> <540C> <45> <6B63> endbfchar endcmap CMapName currentdict /CMap defineresource pop end end";
    let unicode = doc.add_object(Stream::new(dictionary! {}, cmap.to_vec()));
    let font=doc.add_object(dictionary!{"Type"=>"Font","Subtype"=>"Type1","BaseFont"=>"Helvetica","ToUnicode"=>unicode});
    let content = doc.add_object(Stream::new(
        dictionary! {},
        b"BT /F1 12 Tf 30 700 Td (ABCDEABCDEABCDE) Tj ET".to_vec(),
    ));
    let page = *doc.get_pages().get(&1).unwrap();
    let page = doc.get_dictionary_mut(page).unwrap();
    page.set("Resources", dictionary! {"Font"=>dictionary!{"F1"=>font}});
    page.set("Contents", content);
    doc.save(path).unwrap();
}

fn merged_table_grid_commands() -> &'static str {
    "0.8 w \
     60 700 m 420 700 l S \
     180 670 m 420 670 l S \
     60 640 m 420 640 l S \
     180 610 m 420 610 l S \
     60 530 m 420 530 l S \
     60 530 m 60 700 l S \
     180 530 m 180 700 l S \
     300 530 m 300 670 l S \
     420 530 m 420 700 l S "
}

fn table_text_commands(cells: &[(&str, f32, f32)]) -> String {
    let mut out = String::from(merged_table_grid_commands());
    for (text, x, y) in cells {
        out.push_str(&format!("BT /F1 10 Tf {x} {y} Td ({text}) Tj ET "));
    }
    out
}

pub fn merged_table_pdf(path: &Path) {
    pdf(path, 1, false);
    let mut doc = Document::load(path).unwrap();
    let font = doc.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "Type1",
        "BaseFont" => "Helvetica"
    });
    let stream_data = table_text_commands(&[
        ("Region", 72.0, 666.0),
        ("FY2024 Summary", 225.0, 681.0),
        ("Revenue", 192.0, 651.0),
        ("Profit", 312.0, 651.0),
        ("East", 72.0, 585.0),
        ("520.0", 192.0, 621.0),
        ("110.5", 312.0, 621.0),
        ("480.0", 192.0, 590.0),
        ("Adjusted", 192.0, 548.0),
        ("96.2", 312.0, 570.0),
    ]);
    let content = doc.add_object(Stream::new(dictionary! {}, stream_data.into_bytes()));
    let page = *doc.get_pages().get(&1).unwrap();
    let page = doc.get_dictionary_mut(page).unwrap();
    page.set(
        "Resources",
        dictionary! {"Font" => dictionary! {"F1" => font}},
    );
    page.set("Contents", content);
    doc.save(path).unwrap();
}

pub fn chinese_merged_table_pdf(path: &Path) {
    pdf(path, 1, false);
    let mut doc = Document::load(path).unwrap();
    let cmap = b"/CIDInit /ProcSet findresource begin 12 dict begin begincmap \
        /CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def \
        /CMapName /ZhTable def /CMapType 2 def \
        1 begincodespacerange <00> <FF> endcodespacerange \
        20 beginbfchar \
        <41> <533A> <42> <57DF> <43> <5E74> <44> <5EA6> <45> <8425> \
        <46> <6536> <47> <6536> <48> <5165> <49> <5229> <4A> <6DA6> \
        <4B> <534E> <4C> <4E1C> <4D> <542B> <4E> <7A0E> <4F> <5408> \
        <50> <8BA1> <51> <660E> <52> <7EC6> <53> <603B> <54> <989D> \
        endbfchar endcmap CMapName currentdict /CMap defineresource pop end end";
    let unicode = doc.add_object(Stream::new(dictionary! {}, cmap.to_vec()));
    let font = doc.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "Type1",
        "BaseFont" => "Helvetica",
        "ToUnicode" => unicode
    });
    let stream_data = table_text_commands(&[
        ("AB", 72.0, 666.0),
        ("CDEF", 225.0, 681.0),
        ("GH", 192.0, 651.0),
        ("IJ", 312.0, 651.0),
        ("KL", 72.0, 585.0),
        ("OP", 192.0, 621.0),
        ("ST", 312.0, 621.0),
        ("MN", 192.0, 590.0),
        ("QR", 192.0, 548.0),
        ("OPST", 312.0, 570.0),
    ]);
    let content = doc.add_object(Stream::new(dictionary! {}, stream_data.into_bytes()));
    let page = *doc.get_pages().get(&1).unwrap();
    let page = doc.get_dictionary_mut(page).unwrap();
    page.set(
        "Resources",
        dictionary! {"Font" => dictionary! {"F1" => font}},
    );
    page.set("Contents", content);
    doc.save(path).unwrap();
}

pub fn year_and_code_pdf(path: &Path) {
    pdf(path, 1, false);
    let mut doc = Document::load(path).unwrap();
    let body_font = doc.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "Type1",
        "BaseFont" => "Helvetica"
    });
    let mono_font = doc.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "Type1",
        "BaseFont" => "Courier"
    });
    let stream_data = concat!(
        "BT /F1 18 Tf 60 750 Td (Annual Report) Tj ET ",
        "BT /F1 10 Tf 60 715 Td (2025. Annual review summary for all regions and teams.) Tj ET ",
        "BT /F1 10 Tf 60 701 Td (Detailed metrics follow in the next section.) Tj ET ",
        "BT /F2 10 Tf 60 665 Td (fn check\\(x: i32\\) {) Tj ET ",
        "BT /F2 10 Tf 72 651 Td (x < 10 && x > 0) Tj ET ",
        "BT /F2 10 Tf 60 637 Td (}) Tj ET"
    );
    let content = doc.add_object(Stream::new(dictionary! {}, stream_data.as_bytes().to_vec()));
    let page = *doc.get_pages().get(&1).unwrap();
    let page = doc.get_dictionary_mut(page).unwrap();
    page.set(
        "Resources",
        dictionary! {"Font" => dictionary! {"F1" => body_font, "F2" => mono_font}},
    );
    page.set("Contents", content);
    doc.save(path).unwrap();
}
