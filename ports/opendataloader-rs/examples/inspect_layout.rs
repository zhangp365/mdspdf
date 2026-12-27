//! Local, opt-in inspection: inspect_layout input.pdf 8,30,31 output.txt
#[cfg(feature = "pdfium")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use opendataloader_rs::{
        layout,
        model::{LayoutConfig, PageIndex, PdfPrimitiveSource},
        pdfium::PdfiumExtractor,
    };
    use std::{io::Write, path::Path};
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 4 {
        return Err("usage: inspect_layout input.pdf 1,2 output.txt".into());
    }
    let pages: Vec<PageIndex> = args[2]
        .split(',')
        .filter(|s| *s != "all")
        .map(|s| {
            let n = s.parse::<u32>()?;
            n.checked_sub(1)
                .map(PageIndex::from_zero_based)
                .ok_or("pages start at 1".into())
        })
        .collect::<Result<_, Box<dyn std::error::Error>>>()?;
    let raw = PdfiumExtractor.extract_path(
        Path::new(&args[1]),
        (!pages.is_empty()).then_some(pages.as_slice()),
    )?;
    let mut out = std::io::BufWriter::new(std::fs::File::create(&args[3])?);
    for page in &raw.pages {
        layout::diagnostics::write_page_diagnostics(page, &LayoutConfig::default(), &mut out)?;
    }
    let doc = layout::analyze_document(&raw, &LayoutConfig::default());
    std::fs::write(
        std::path::Path::new(&args[3]).with_extension("md"),
        opendataloader_rs::render_document(&doc, &opendataloader_rs::MarkdownConfig::default())
            .combined_markdown(),
    )?;
    for page in &doc.pages {
        writeln!(out, "final_page\t{}", page.index.one_based())?;
        for node in &page.nodes {
            writeln!(out, "node\t{node:?}")?;
        }
    }
    Ok(())
}

#[cfg(not(feature = "pdfium"))]
fn main() {
    eprintln!("inspect_layout requires the pdfium feature");
}
