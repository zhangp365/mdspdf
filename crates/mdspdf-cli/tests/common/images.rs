use lopdf::{Document, Object, Stream, dictionary};
use std::path::Path;

fn image(doc: &mut Document, space: Object, bits: i64, pixels: Vec<u8>) -> lopdf::ObjectId {
    doc.add_object(Stream::new(dictionary! {"Type"=>"XObject","Subtype"=>"Image","Width"=>16,"Height"=>16,"ColorSpace"=>space,"BitsPerComponent"=>bits},pixels))
}

pub fn fixture(path: &Path) {
    super::pdf(path, 2, false);
    let mut doc = Document::load(path).unwrap();
    let rgb = image(&mut doc, "DeviceRGB".into(), 8, vec![120; 16 * 16 * 3]);
    let indexed = image(
        &mut doc,
        vec![
            "Indexed".into(),
            "DeviceRGB".into(),
            1.into(),
            Object::string_literal(vec![255, 0, 0, 0, 255, 0]),
        ]
        .into(),
        1,
        vec![0b01010101; 32],
    );
    let cmyk = image(&mut doc, "DeviceCMYK".into(), 8, vec![20; 16 * 16 * 4]);
    let gray = image(&mut doc, "DeviceGray".into(), 8, vec![110; 16 * 16]);
    let alpha = image(&mut doc, "DeviceGray".into(), 8, vec![128; 16 * 16]);
    let transparent = image(
        &mut doc,
        "DeviceRGB".into(),
        8,
        [40, 120, 200].repeat(16 * 16),
    );
    doc.get_object_mut(transparent)
        .unwrap()
        .as_stream_mut()
        .unwrap()
        .dict
        .set("SMask", alpha);
    let jpeg = doc.add_object(Stream::new(dictionary! {"Type"=>"XObject","Subtype"=>"Image","Width"=>16,"Height"=>16,"ColorSpace"=>"DeviceRGB","BitsPerComponent"=>8,"Filter"=>"DCTDecode"},include_bytes!("../../../../tests/fixtures/tiny.jpg").to_vec()));
    let jpx = doc.add_object(Stream::new(dictionary! {"Type"=>"XObject","Subtype"=>"Image","Width"=>16,"Height"=>16,"ColorSpace"=>"DeviceRGB","BitsPerComponent"=>8,"Filter"=>"JPXDecode"},include_bytes!("../../../../tests/fixtures/tiny.jpx").to_vec()));
    let mask = image(&mut doc, "DeviceGray".into(), 1, vec![255; 32]);
    doc.get_object_mut(mask)
        .unwrap()
        .as_stream_mut()
        .unwrap()
        .dict
        .set("ImageMask", true);
    let lab = image(
        &mut doc,
        vec!["Lab".into(), dictionary! {}.into()].into(),
        8,
        vec![0; 16 * 16 * 3],
    );
    let huge = image(&mut doc, "DeviceGray".into(), 8, vec![]);
    let stream = doc.get_object_mut(huge).unwrap().as_stream_mut().unwrap();
    stream.dict.set("Width", 200_000_001);
    doc.get_object_mut(gray)
        .unwrap()
        .as_stream_mut()
        .unwrap()
        .dict
        .set("ColorSpace", "LocalGray");
    let form = doc.add_object(Stream::new(dictionary! {"Type"=>"XObject","Subtype"=>"Form","BBox"=>vec![0.into(),0.into(),100.into(),100.into()],"Resources"=>dictionary!{"XObject"=>dictionary!{"Nested"=>gray},"ColorSpace"=>dictionary!{"LocalGray"=>"DeviceGray"}}},b"q /Nested Do Q".to_vec()));
    let pages = doc.get_pages();
    for (n, id) in pages {
        let text =
            "Readable text for image conversion and editable document verification. ".repeat(6);
        let content = doc.add_object(Stream::new(
            dictionary! {},
            format!("BT /F1 12 Tf 30 700 Td ({text}) Tj ET").into_bytes(),
        ));
        doc.get_dictionary_mut(id).unwrap().set("Contents", content);
        let font = dictionary! {"F1"=>dictionary!{"Type"=>"Font","Subtype"=>"Type1","BaseFont"=>"Helvetica"}};
        let images = if n == 1 {
            dictionary! {"RGB"=>rgb,"Indexed"=>indexed,"CMYK"=>cmyk,"Alpha"=>transparent,"JPEG"=>jpeg,"JPX"=>jpx,"Mask"=>mask,"Lab"=>lab,"Huge"=>huge}
        } else {
            dictionary! {"Shared"=>rgb,"Form"=>form}
        };
        doc.get_dictionary_mut(id)
            .unwrap()
            .set("Resources", dictionary! {"Font"=>font,"XObject"=>images});
    }
    doc.compress();
    doc.save(path).unwrap();
}

pub fn readable_fixture(path: &Path) {
    fixture(path);
    let mut doc = Document::load(path).unwrap();
    let pages = doc.get_pages();
    let page1 = *pages.get(&1).unwrap();
    let page2 = *pages.get(&2).unwrap();
    let resources = doc
        .get_dictionary_mut(page1)
        .unwrap()
        .get_mut(b"Resources")
        .unwrap()
        .as_dict_mut()
        .unwrap();
    let objects = resources
        .get_mut(b"XObject")
        .unwrap()
        .as_dict_mut()
        .unwrap();
    for key in [b"Huge".as_slice(), b"JPX", b"Mask", b"Lab"] {
        objects.remove(key);
    }
    let head = "Introductory paragraph above embedded images on page one. ".repeat(4);
    let tail = "Concluding paragraph below embedded images on page one. ".repeat(4);
    let p1_stream = format!(
        "BT /F1 12 Tf 40 740 Td ({head}) Tj ET \
         q 48 0 0 48 40 620 cm /RGB Do Q \
         q 48 0 0 48 110 620 cm /Indexed Do Q \
         q 48 0 0 48 180 620 cm /CMYK Do Q \
         q 48 0 0 48 250 620 cm /Alpha Do Q \
         q 48 0 0 48 320 620 cm /JPEG Do Q \
         BT /F1 12 Tf 40 520 Td ({tail}) Tj ET"
    );
    let c1 = doc.add_object(Stream::new(dictionary! {}, p1_stream.into_bytes()));
    doc.get_dictionary_mut(page1).unwrap().set("Contents", c1);

    let p2_head = "Second page heading paragraph above reused and nested form images. ".repeat(4);
    let p2_tail = "Second page closing paragraph below images. ".repeat(4);
    set_nested_form_colorspace(&mut doc, page2, "DeviceGray");
    let p2_stream = format!(
        "BT /F1 12 Tf 40 740 Td ({p2_head}) Tj ET \
         q 48 0 0 48 40 620 cm /Shared Do Q \
         q 48 0 0 48 140 620 cm /Form Do Q \
         BT /F1 12 Tf 40 520 Td ({p2_tail}) Tj ET"
    );
    let c2 = doc.add_object(Stream::new(dictionary! {}, p2_stream.into_bytes()));
    doc.get_dictionary_mut(page2).unwrap().set("Contents", c2);
    doc.save(path).unwrap();
}

fn set_nested_form_colorspace(doc: &mut Document, page: lopdf::ObjectId, color_space: &str) {
    let form_id = doc
        .get_dictionary(page)
        .unwrap()
        .get(b"Resources")
        .unwrap()
        .as_dict()
        .unwrap()
        .get(b"XObject")
        .unwrap()
        .as_dict()
        .unwrap()
        .get(b"Form")
        .unwrap()
        .as_reference()
        .unwrap();
    let nested_id = doc
        .get_object(form_id)
        .unwrap()
        .as_stream()
        .unwrap()
        .dict
        .get(b"Resources")
        .unwrap()
        .as_dict()
        .unwrap()
        .get(b"XObject")
        .unwrap()
        .as_dict()
        .unwrap()
        .get(b"Nested")
        .unwrap()
        .as_reference()
        .unwrap();
    doc.get_object_mut(nested_id)
        .unwrap()
        .as_stream_mut()
        .unwrap()
        .dict
        .set("ColorSpace", color_space);
}
