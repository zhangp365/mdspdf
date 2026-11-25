use std::fmt::Write as _;

pub struct PdfBuilder {
    objects: Vec<Vec<u8>>,
    pages: Vec<usize>,
    base_fonts: Vec<(String, usize)>,
    extra_fonts: Vec<(String, usize)>,
}

impl PdfBuilder {
    pub fn new() -> Self {
        let mut builder = Self {
            objects: Vec::new(),
            pages: Vec::new(),
            base_fonts: Vec::new(),
            extra_fonts: Vec::new(),
        };
        builder.objects.push(Vec::new());
        builder.objects.push(Vec::new());
        for (key, name) in [
            ("F1", "Helvetica"),
            ("F2", "Helvetica-Bold"),
            ("F3", "Helvetica-Oblique"),
            ("F4", "Courier"),
        ] {
            let id = builder.add_raw_object(format!(
                "<< /Type /Font /Subtype /Type1 /BaseFont /{name} /Encoding /WinAnsiEncoding >>"
            ));
            builder.base_fonts.push((key.to_string(), id));
        }
        builder
    }

    pub fn add_tounicode_font(&mut self, key: &str, mappings: &[(u8, u32)]) -> usize {
        let mut cmap = String::from(
            "/CIDInit /ProcSet findresource begin\n\
             12 dict begin\n\
             begincmap\n\
             /CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n\
             /CMapName /Custom-UTF16 def\n\
             /CMapType 2 def\n\
             1 begincodespacerange\n\
             <00> <FF>\n\
             endcodespacerange\n",
        );
        let _ = writeln!(cmap, "{} beginbfchar", mappings.len());
        for &(code, unicode) in mappings {
            let _ = writeln!(cmap, "<{code:02X}> <{}>", encode_utf16_hex(unicode));
        }
        cmap.push_str(
            "endbfchar\nendcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n",
        );
        let cmap_id = self.add_stream_object("", cmap.as_bytes());
        let font_id = self.add_raw_object(format!(
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /FirstChar 32 /LastChar 126 /ToUnicode {cmap_id} 0 R >>"
        ));
        self.extra_fonts.push((key.to_string(), font_id));
        font_id
    }

    pub fn add_unmapped_symbolic_font(&mut self, key: &str) -> usize {
        let font_id = self.add_raw_object(
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica \
             /Encoding << /Type /Encoding /Differences [65 /g1 /g2 /g3 /g4 /g5] >> >>"
                .to_string(),
        );
        self.extra_fonts.push((key.to_string(), font_id));
        font_id
    }

    pub fn add_rgb_image(&mut self, width: u32, height: u32, rgb: [u8; 3]) -> usize {
        let pixel_count = (width as usize).saturating_mul(height as usize);
        let mut data = Vec::with_capacity(pixel_count * 3);
        for _ in 0..pixel_count {
            data.extend_from_slice(&rgb);
        }
        self.add_stream_object(
            &format!(
                "/Type /XObject /Subtype /Image /Width {width} /Height {height} \
                 /ColorSpace /DeviceRGB /BitsPerComponent 8"
            ),
            &data,
        )
    }

    pub fn add_form_xobject(
        &mut self,
        bbox: [f32; 4],
        content: &str,
        xobjects: &[(&str, usize)],
    ) -> usize {
        let xobj_res = format_xobject_dict(xobjects);
        let dict = format!(
            "/Type /XObject /Subtype /Form /FormType 1 \
             /BBox [{} {} {} {}] /Resources << {xobj_res} >>",
            bbox[0], bbox[1], bbox[2], bbox[3]
        );
        self.add_stream_object(&dict, content.as_bytes())
    }

    pub fn add_page(&mut self, page: PageSpec) -> usize {
        let content_id = self.add_stream_object("", page.content.as_bytes());
        let mut annot_ids = Vec::with_capacity(page.links.len());
        for link in &page.links {
            let escaped = escape_pdf_literal(&link.uri);
            let id = self.add_raw_object(format!(
                "<< /Type /Annot /Subtype /Link /Rect [{} {} {} {}] \
                 /Border [0 0 0] /A << /Type /Action /S /URI /URI ({escaped}) >> >>",
                link.rect[0], link.rect[1], link.rect[2], link.rect[3]
            ));
            annot_ids.push(id);
        }
        let font_entries = self
            .base_fonts
            .iter()
            .chain(self.extra_fonts.iter())
            .map(|(k, id)| format!("/{k} {id} 0 R"))
            .collect::<Vec<_>>()
            .join(" ");
        let xobj_res = format_xobject_dict(&page.xobjects);
        let crop = page.crop_box.map_or_else(String::new, |c| {
            format!(" /CropBox [{} {} {} {}]", c[0], c[1], c[2], c[3])
        });
        let rotate = if page.rotate != 0 {
            format!(" /Rotate {}", page.rotate)
        } else {
            String::new()
        };
        let annots = if annot_ids.is_empty() {
            String::new()
        } else {
            let refs = annot_ids
                .iter()
                .map(|id| format!("{id} 0 R"))
                .collect::<Vec<_>>()
                .join(" ");
            format!(" /Annots [{refs}]")
        };
        let mb = page.media_box;
        let page_id = self.add_raw_object(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [{} {} {} {}]{crop}{rotate} \
             /Contents {content_id} 0 R /Resources << /Font << {font_entries} >> {xobj_res} >>{annots} >>",
            mb[0], mb[1], mb[2], mb[3]
        ));
        self.pages.push(page_id);
        page_id
    }

    pub fn build(mut self) -> Vec<u8> {
        let kids = self
            .pages
            .iter()
            .map(|id| format!("{id} 0 R"))
            .collect::<Vec<_>>()
            .join(" ");
        self.objects[0] = b"<< /Type /Catalog /Pages 2 0 R >>".to_vec();
        self.objects[1] = format!(
            "<< /Type /Pages /Kids [{kids}] /Count {} >>",
            self.pages.len()
        )
        .into_bytes();
        serialize_pdf(&self.objects)
    }

    fn add_raw_object(&mut self, body: String) -> usize {
        self.objects.push(body.into_bytes());
        self.objects.len()
    }

    fn add_stream_object(&mut self, extra_dict: &str, data: &[u8]) -> usize {
        let mut obj = Vec::with_capacity(data.len() + 64);
        let header = if extra_dict.is_empty() {
            format!("<< /Length {} >>\nstream\n", data.len())
        } else {
            format!("<< {extra_dict} /Length {} >>\nstream\n", data.len())
        };
        obj.extend_from_slice(header.as_bytes());
        obj.extend_from_slice(data);
        obj.extend_from_slice(b"\nendstream");
        self.objects.push(obj);
        self.objects.len()
    }
}

pub struct LinkSpec {
    pub rect: [f32; 4],
    pub uri: String,
}

pub struct PageSpec {
    pub media_box: [f32; 4],
    pub crop_box: Option<[f32; 4]>,
    pub rotate: i32,
    pub content: String,
    pub xobjects: Vec<(String, usize)>,
    pub links: Vec<LinkSpec>,
}

impl PageSpec {
    pub fn new(width: f32, height: f32) -> Self {
        Self {
            media_box: [0.0, 0.0, width, height],
            crop_box: None,
            rotate: 0,
            content: String::new(),
            xobjects: Vec::new(),
            links: Vec::new(),
        }
    }

    pub fn with_rotate(mut self, degrees: i32) -> Self {
        self.rotate = degrees;
        self
    }

    pub fn text(mut self, font: &str, size: f32, x: f32, y: f32, text: &str) -> Self {
        let escaped = escape_pdf_literal(text);
        let _ = writeln!(
            self.content,
            "BT /{font} {size} Tf {x} {y} Td ({escaped}) Tj ET"
        );
        self
    }

    pub fn text_runs(mut self, x: f32, y: f32, size: f32, runs: &[(&str, &str)]) -> Self {
        let _ = write!(self.content, "BT {x} {y} Td ");
        for &(font, text) in runs {
            let escaped = escape_pdf_literal(text);
            let _ = write!(self.content, "/{font} {size} Tf ({escaped}) Tj ");
        }
        self.content.push_str("ET\n");
        self
    }

    pub fn word_spaced_text(
        mut self,
        font: &str,
        size: f32,
        x: f32,
        y: f32,
        word_spacing: f32,
        text: &str,
    ) -> Self {
        let escaped = escape_pdf_literal(text);
        let _ = writeln!(
            self.content,
            "BT /{font} {size} Tf {word_spacing} Tw {x} {y} Td ({escaped}) Tj 0 Tw ET"
        );
        self
    }

    pub fn colored_text(
        mut self,
        font: &str,
        size: f32,
        x: f32,
        y: f32,
        rgb: [f32; 3],
        text: &str,
    ) -> Self {
        let escaped = escape_pdf_literal(text);
        let _ = writeln!(
            self.content,
            "q {} {} {} rg BT /{font} {size} Tf {x} {y} Td ({escaped}) Tj ET Q",
            rgb[0], rgb[1], rgb[2]
        );
        self
    }

    pub fn rotated_text_90(mut self, font: &str, size: f32, x: f32, y: f32, text: &str) -> Self {
        let escaped = escape_pdf_literal(text);
        let _ = writeln!(
            self.content,
            "BT /{font} {size} Tf 0 1 -1 0 {x} {y} Tm ({escaped}) Tj ET"
        );
        self
    }

    pub fn invisible_text(mut self, font: &str, size: f32, x: f32, y: f32, text: &str) -> Self {
        let escaped = escape_pdf_literal(text);
        let _ = writeln!(
            self.content,
            "BT 3 Tr /{font} {size} Tf {x} {y} Td ({escaped}) Tj 0 Tr ET"
        );
        self
    }

    pub fn stroked_line(
        mut self,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        width: f32,
        dashed: bool,
    ) -> Self {
        let dash = if dashed { "[3 2] 0 d " } else { "" };
        let _ = writeln!(
            self.content,
            "q {width} w {dash}0 0 0 RG {x0} {y0} m {x1} {y1} l S Q"
        );
        self
    }

    pub fn filled_rect(mut self, x: f32, y: f32, w: f32, h: f32, rgb: [f32; 3]) -> Self {
        let _ = writeln!(
            self.content,
            "q {} {} {} rg {x} {y} {w} {h} re f Q",
            rgb[0], rgb[1], rgb[2]
        );
        self
    }

    pub fn place_xobject(mut self, name: &str, id: usize, matrix: [f32; 6]) -> Self {
        self.xobjects.push((name.to_string(), id));
        let _ = writeln!(
            self.content,
            "q {} {} {} {} {} {} cm /{name} Do Q",
            matrix[0], matrix[1], matrix[2], matrix[3], matrix[4], matrix[5]
        );
        self
    }

    pub fn uri_link(mut self, rect: [f32; 4], uri: &str) -> Self {
        self.links.push(LinkSpec {
            rect,
            uri: uri.to_string(),
        });
        self
    }

    pub fn raw_op(mut self, op: &str) -> Self {
        self.content.push_str(op);
        self.content.push('\n');
        self
    }
}

fn format_xobject_dict<S: AsRef<str>>(xobjects: &[(S, usize)]) -> String {
    if xobjects.is_empty() {
        return String::new();
    }
    let items = xobjects
        .iter()
        .map(|(name, id)| format!("/{} {id} 0 R", name.as_ref()))
        .collect::<Vec<_>>()
        .join(" ");
    format!("/XObject << {items} >>")
}

fn escape_pdf_literal(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\\' => escaped.push_str("\\\\"),
            '(' => escaped.push_str("\\("),
            ')' => escaped.push_str("\\)"),
            '\u{2022}' => escaped.push_str("\\225"),
            _ => escaped.push(ch),
        }
    }
    escaped
}

fn encode_utf16_hex(codepoint: u32) -> String {
    if codepoint <= 0xFFFF {
        return format!("{codepoint:04X}");
    }
    let offset = codepoint - 0x10000;
    let hi = 0xD800 + ((offset >> 10) & 0x3FF);
    let lo = 0xDC00 + (offset & 0x3FF);
    format!("{hi:04X}{lo:04X}")
}

fn serialize_pdf(objects: &[Vec<u8>]) -> Vec<u8> {
    let mut pdf = Vec::from(&b"%PDF-1.7\n"[..]);
    let mut offsets = Vec::with_capacity(objects.len() + 1);
    offsets.push(0_usize);
    for (idx, body) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend_from_slice(format!("{} 0 obj\n", idx + 1).as_bytes());
        pdf.extend_from_slice(body);
        pdf.extend_from_slice(b"\nendobj\n");
    }
    let xref_offset = pdf.len();
    pdf.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len()).as_bytes());
    for &offset in &offsets[1..] {
        pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n",
            offsets.len()
        )
        .as_bytes(),
    );
    pdf
}
