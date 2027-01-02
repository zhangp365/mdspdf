//! Opt-in layout inspection. Normal conversion does not allocate a trace.
use std::io::{self, Write};

use super::{arbiter, features, filter};
use crate::model::{LayoutConfig, RawPage};

/// Write a deterministic, human-readable trace before any span vectors are compacted.
/// Span IDs are scoped to the filtered page at the `features` stage. They must not
/// be interpreted as indices into the later, mutable materialization buffers.
pub fn write_page_diagnostics(
    raw: &RawPage,
    config: &LayoutConfig,
    out: &mut impl Write,
) -> io::Result<()> {
    let mut filtered = filter::filter_page(raw, config);
    let corner_footer = super::footer_numbers::detach(&mut filtered);
    if let Some(footer) = corner_footer {
        writeln!(out, "corner_footer\t{footer:?}")?;
    }
    let prepared = features::prepare_page_decorations_and_grids(&mut filtered, config);
    let features = features::PageFeatures::from_prepared(&filtered, prepared);
    writeln!(
        out,
        "frames\t{:?}\ncaptions\t{:?}\ndiagrams\t{:?}\nprimitive_counts\tlines={} arts={}",
        features.one_cell_frames,
        features.caption_anchors,
        features.diagram_regions,
        filtered.lines.len(),
        filtered.chart_line_arts.len()
    )?;
    writeln!(
        out,
        "page\t{}\tcad={}\thidden={:?}",
        raw.index.one_based(),
        features.is_cad_blueprint,
        filtered.hidden_text
    )?;
    for (id, span) in raw.texts.iter().enumerate() {
        writeln!(
            out,
            "raw\t{id}\t{:?}\tfont={}\tpaint={:?}\tfill={:?}\t{:?}",
            span.bbox, span.font_size.0, span.paint_order, span.fill_color, span.text
        )?;
    }
    for (id, span) in filtered.spans.iter().enumerate() {
        writeln!(
            out,
            "span\t{id}\t{:?}\tfont={}\tname={:?}\tbaseline={}\t{:?}",
            span.bbox, span.font_size.0, span.font_name, span.baseline.0, span.text
        )?;
    }
    for (line, role) in features.base_lines.iter().zip(&features.text_roles) {
        writeln!(
            out,
            "line\t{:?}\t{:?}\t{:?}\t{:?}",
            line.span_indices, line.bbox, role, line.text
        )?;
    }
    for (id, image) in filtered.images.iter().enumerate() {
        writeln!(
            out,
            "image\t{id}\t{:?}\t{:?}",
            image.bbox, image.object_slot
        )?;
    }
    for (id, rect) in raw.rects.iter().enumerate() {
        writeln!(out, "rect\t{id}\t{rect:?}")?;
    }
    let mut error = None;
    arbiter::propose_and_arbitrate_with_observer(&features, config, |stage, states| {
        if error.is_some() {
            return;
        }
        for state in states {
            let result = match &state.proposal.kind {
                arbiter::ProposalKind::Figure(fig) => writeln!(
                    out,
                    "proposal\t{stage}\t{}\t{:?}\t{:?}\t{fig:?}",
                    state.proposal.id.0, state.proposal.bbox, state.status
                ),
                arbiter::ProposalKind::Table(table) => {
                    let (rows, cols) = table
                        .entry
                        .as_ref()
                        .map_or((0, 0), |e| (e.table.row_count(), e.table.col_count()));
                    let comp = table
                        .quality
                        .competitive_score(table.source, table.detector)
                        .0;
                    writeln!(
                        out,
                        "proposal\t{stage}\t{}\t{:?}\t{:?}\ttable {:?}/{:?} {}x{} conf={} comp={} {} one_cell={} chart={}",
                        state.proposal.id.0,
                        state.proposal.bbox,
                        state.status,
                        table.source,
                        table.detector,
                        rows,
                        cols,
                        state.proposal.confidence.0,
                        comp,
                        table.quality,
                        table.is_one_cell,
                        table.is_chart_suspect
                    )
                }
            };
            if let Err(e) = result {
                error = Some(e);
                break;
            }
        }
    });
    if let Some(error) = error {
        return Err(error);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::write_page_diagnostics;
    use crate::model::{
        BBox, FontFlags, FontSize, LayoutConfig, LineOrientation, PageIndex, PageStats, PaintOrder,
        Pt, RawPage, Rgba, RotationDeg, TextRenderMode, TextSpan, VectorLine,
    };

    fn make_raw_span(text: &str, bbox: BBox, bold: bool) -> TextSpan {
        TextSpan {
            text: text.to_string(),
            bbox,
            loose_bbox: bbox,
            origin: (bbox.left, Pt(bbox.bottom.0 + 2.0)),
            font_name: if bold { "Helvetica-Bold" } else { "Helvetica" }.to_string(),
            raw_font_size: FontSize(10.0),
            font_size: FontSize(10.0),
            font_weight: Some(if bold { 700 } else { 400 }),
            font_flags: FontFlags::default(),
            is_bold: bold,
            is_italic: false,
            rotation: RotationDeg::ZERO,
            fill_color: Rgba::BLACK,
            stroke_color: None,
            render_mode: TextRenderMode::Fill,
            paint_order: PaintOrder::new(1),
            has_unicode_map_error: false,
            is_generated: false,
            char_count: text.chars().count(),
            symbol_ends: Vec::new(),
            glyph_boxes: Vec::new(),
            followed_by_space: false,
            ends_with_pdf_hyphen: false,
        }
    }

    #[test]
    fn diagnostics_includes_table_detector_and_quality_breakdown() {
        let hline = |y: f32| VectorLine {
            start: (Pt(60.0), Pt(y)),
            end: (Pt(260.0), Pt(y)),
            thickness: Pt(0.8),
            orientation: LineOrientation::Horizontal,
            color: Rgba::BLACK,
            is_dashed: false,
            is_stroked: true,
        };
        let raw = RawPage {
            index: PageIndex::from_zero_based(0),
            media_box: BBox::new(0.0, 0.0, 600.0, 800.0),
            crop_box: Some(BBox::new(0.0, 0.0, 600.0, 800.0)),
            rotation: RotationDeg::ZERO,
            texts: vec![
                make_raw_span("Item", BBox::new(66.0, 725.0, 96.0, 735.0), true),
                make_raw_span("Score", BBox::new(180.0, 725.0, 215.0, 735.0), true),
                make_raw_span("Alpha", BBox::new(66.0, 705.0, 100.0, 715.0), false),
                make_raw_span("0.91", BBox::new(180.0, 705.0, 205.0, 715.0), false),
                make_raw_span("Beta", BBox::new(66.0, 685.0, 96.0, 695.0), false),
                make_raw_span("0.88", BBox::new(180.0, 685.0, 205.0, 695.0), false),
            ],
            lines: vec![hline(742.0), hline(720.0), hline(678.0)],
            rects: Vec::new(),
            line_arts: Vec::new(),
            images: Vec::new(),
            raster_candidates: Vec::new(),
            links: Vec::new(),
            stats: PageStats::default(),
        };
        let mut out = Vec::new();
        write_page_diagnostics(&raw, &LayoutConfig::default(), &mut out).unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(text.contains("HorizontalRule"));
        assert!(text.contains("comp="));
        assert!(text.contains("score="));
        assert!(text.contains("vis="));
        assert!(text.contains("clean="));
    }
}
