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
pub fn pdf(path: &Path, count: u32, blank_last: bool) {
    let mut doc = Document::load_mem(include_bytes!("../../../../assets/probe.pdf")).unwrap();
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
