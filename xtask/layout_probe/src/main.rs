use opendataloader_rs::{layout, model::*, pdfium::PdfiumExtractor};
use serde_json::{Value, json};
use std::{path::Path, time::Instant};
fn bbox(b: BBox) -> Value {
    json!([b.left.0, b.bottom.0, b.right.0, b.top.0])
}
fn span(s: &StyledSpan) -> Value {
    json!({"text":s.text,"bbox":bbox(s.bbox),"font_size":s.font_size.0,"font":s.font_name,"bold":s.is_bold,"hidden":s.is_hidden,"uri":s.uri,"strike":s.is_strikethrough,"underline":s.is_underlined,"format":format!("{:?}",s.format)})
}
fn line(l: &TextLine) -> Value {
    json!({"text":l.text(),"page":l.page.one_based(),"bbox":bbox(l.bbox),"spans":l.spans.iter().map(span).collect::<Vec<_>>()})
}
fn node(n: &LayoutNode) -> Value {
    let mut v = json!({"id":n.id().map(|v|v.0),"page":n.page().one_based(),"bbox":bbox(n.bbox()),"text":n.text(),"font_size":n.font_size().map(|v|v.0),"level":format!("{:?}",n.level())});
    let (kind, lines) = match n {
        LayoutNode::TextLine(l) => ("line", Some(std::slice::from_ref(l))),
        LayoutNode::Paragraph(p) => ("paragraph", Some(p.lines.as_slice())),
        LayoutNode::Heading(h) => {
            v["heading_level"] = json!(h.level.value());
            ("heading", Some(h.paragraph.lines.as_slice()))
        }
        LayoutNode::Caption(c) => {
            v["target"] = json!(c.linked_content_id.map(|x| x.0));
            ("caption", Some(c.paragraph.lines.as_slice()))
        }
        LayoutNode::List(l) => {
            v["style"] = json!(format!("{:?}", l.numbering_style));
            v["previous"] = json!(l.previous_list_id.map(|x| x.0));
            v["next"] = json!(l.next_list_id.map(|x| x.0));
            v["items"]=json!(l.items.iter().map(|i|json!({"id":i.id.map(|x|x.0),"page":i.page.one_based(),"text":i.text(),"label_length":i.label_length,"lines":i.lines.iter().map(line).collect::<Vec<_>>(),"children":i.contents.iter().map(node).collect::<Vec<_>>()})).collect::<Vec<_>>());
            ("list", None)
        }
        LayoutNode::HeaderFooter(h) => {
            v["region"] = json!(format!("{:?}", h.kind));
            v["children"] = json!(h.contents.iter().map(node).collect::<Vec<_>>());
            ("header_footer", None)
        }
        LayoutNode::Table(t) => {
            v["rows"]=json!(t.rows.iter().map(|r|json!({"id":r.id.map(|x|x.0),"row_index":r.row_index,"bbox":bbox(r.bbox),"cells":r.cell_ids.iter().map(|x|x.index()).collect::<Vec<_>>(),"header":r.is_header_row})).collect::<Vec<_>>());
            v["cells"]=json!(t.cells.iter().map(|c|json!({"id":c.id.map(|x|x.0),"page":c.page.one_based(),"row":c.row,"col":c.col,"row_span":c.row_span,"col_span":c.col_span,"kind":format!("{:?}",c.kind),"bbox":bbox(c.bbox),"text":c.text(),"children":c.contents.iter().map(node).collect::<Vec<_>>()})).collect::<Vec<_>>());
            v["col_count"] = json!(t.col_count);
            v["end_page"] = json!(t.end_page.one_based());
            v["x_coords"] = json!(t.x_coords);
            v["y_coords"] = json!(t.y_coords);
            v["borderless"] = json!(t.is_borderless);
            v["topology_valid"] = json!(t.verify_topology());
            v["previous"] = json!(t.previous_table_id.map(|x| x.0));
            v["next"] = json!(t.next_table_id.map(|x| x.0));
            v["gfm"] = json!(layout::table::render_gfm_table(t));
            v["html"] = json!(layout::table::render_html_table(t));
            ("table", None)
        }
        LayoutNode::Image(image) => {
            v["pixel_size"] = json!([image.image.pixel_width, image.image.pixel_height]);
            v["asset_file"] = json!(image.asset_file);
            ("image", None)
        }
        LayoutNode::LineArt(art) => {
            v["is_figure"] = json!(false);
            v["rule_count"] = json!(art.rules.len());
            ("line_art", None)
        }
        LayoutNode::Figure(figure) => {
            v["is_figure"] = json!(true);
            v["origin"] = json!(format!("{:?}", figure.origin));
            v["render_plan"] = json!(format!("{:?}", figure.render_plan));
            v["alt_text"] = json!(figure.alt_text);
            v["asset_file"] = json!(figure.asset_file);
            ("figure", None)
        }
    };
    v["kind"] = json!(kind);
    if let Some(ls) = lines {
        v["lines"] = json!(ls.iter().map(line).collect::<Vec<_>>());
    }
    v
}
fn main() {
    let args: Vec<_> = std::env::args().collect();
    if args.len() < 3 {
        eprintln!(
            "Usage: layout-probe INPUT.pdf OUTPUT_DIR [all|PAGES] [default|cluster] [merge|nomerge] [figures]"
        );
        std::process::exit(2);
    }
    let path = Path::new(&args[1]);
    let out = Path::new(&args[2]);
    std::fs::create_dir_all(out).unwrap();
    let pages: Option<Vec<PageIndex>> = args.get(3).filter(|s| s.as_str() != "all").map(|s| {
        s.split(',')
            .map(|s| PageIndex::from_one_based(s.parse().unwrap()).unwrap())
            .collect()
    });
    let now = Instant::now();
    let raw = PdfiumExtractor
        .extract_path(path, pages.as_deref())
        .unwrap();
    let extract_ms = now.elapsed().as_secs_f64() * 1000.;
    let mut config = LayoutConfig::default();
    config.threads = 1;
    if args.get(6).is_some_and(|s| s == "figures") {
        config.figure_detection = FigureDetectionMode::DetectAndIsolate;
        config.filter_repeated_logos = true;
    }
    if args.get(4).is_some_and(|s| s == "cluster") {
        config.table_method = TableMethod::Cluster;
    }
    if args.get(5).is_some_and(|s| s == "merge") {
        config.merge_continuation_tables = true;
    }
    if args.get(5).is_some_and(|s| s == "nomerge") {
        config.merge_continuation_tables = false;
    }
    let started = Instant::now();
    let analyzed = layout::analyze_document(&raw, &config);
    let layout_ms = started.elapsed().as_secs_f64() * 1000.;
    let mut parallel = config.clone();
    parallel.threads = 0;
    let parallel_result = layout::analyze_document(&raw, &parallel);
    let result = json!({"threads":config.threads,"table_method":format!("{:?}",config.table_method),"merge_continuation_tables":config.merge_continuation_tables,"input":path,"extract_ms":extract_ms,"layout_ms":layout_ms,"page_count":raw.page_count,"deterministic":analyzed==parallel_result,"pages":raw.pages.iter().zip(&analyzed.pages).map(|(r,p)|{
 let f=layout::filter::filter_page(r,&config);let filtered=f.spans.iter().map(span).collect::<Vec<_>>();let lines=layout::line::build_page_lines(f,&config);
 json!({"page":p.index.one_based(),"raw":r.texts.iter().map(|s|json!({"text":s.text,"bbox":bbox(s.bbox),"font_size":s.font_size.0,"font":s.font_name,"fill":format!("{:?}",s.fill_color),"stroke":format!("{:?}",s.stroke_color),"mode":format!("{:?}",s.render_mode)})).collect::<Vec<_>>(),"rects":r.rects.iter().map(|s|json!({"bbox":bbox(s.bbox),"fill":format!("{:?}",s.fill_color)})).collect::<Vec<_>>(),"filtered":filtered,"line_nodes":lines.iter().map(node).collect::<Vec<_>>(),"nodes":p.nodes.iter().map(node).collect::<Vec<_>>(),"headers_footers":p.headers_footers.iter().cloned().map(LayoutNode::HeaderFooter).map(|n|node(&n)).collect::<Vec<_>>(),"needs_ocr":p.stats.needs_ocr})}).collect::<Vec<_>>()});
    std::fs::write(
        out.join("result.json"),
        serde_json::to_vec_pretty(&result).unwrap(),
    )
    .unwrap();
    std::fs::write(
        out.join("text.txt"),
        analyzed
            .pages
            .iter()
            .map(|p| {
                format!(
                    "--- PAGE {} ---\n{}",
                    p.index.one_based(),
                    layout::collect_page_text(&p.nodes)
                )
            })
            .collect::<Vec<_>>()
            .join("\n\n"),
    )
    .unwrap();
    println!(
        "pages={} extract_ms={extract_ms:.2} layout_ms={layout_ms:.2}",
        raw.pages.len()
    );
}
