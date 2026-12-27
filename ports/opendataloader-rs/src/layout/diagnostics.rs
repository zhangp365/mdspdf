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
                arbiter::ProposalKind::Table(table) => writeln!(
                    out,
                    "proposal\t{stage}\t{}\t{:?}\t{:?}\ttable {:?} one_cell={} chart={}",
                    state.proposal.id.0,
                    state.proposal.bbox,
                    state.status,
                    table.source,
                    table.is_one_cell,
                    table.is_chart_suspect
                ),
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
