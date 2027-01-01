use super::{caption_region, extract_figure_title, propose_vector_figure_regions};
use crate::{
    layout::{
        arbiter::{
            Confidence, FigureCandidate, ProposalId, ProposalKind, RegionProposal, RegionProposer,
        },
        caption,
        features::{PageFeatures, estimate_page_body_font_size, is_body_prose},
    },
    model::{BBox, FigureOrigin, ImageOrigin, LayoutConfig},
};

pub(crate) struct CaptionedFigureProposer;

pub(crate) struct FramedDiagramProposer;

pub(crate) struct AnnotatedImageProposer;

impl RegionProposer for AnnotatedImageProposer {
    fn name(&self) -> &'static str {
        "annotated_image"
    }

    fn propose(&self, features: &PageFeatures<'_>, config: &LayoutConfig) -> Vec<RegionProposal> {
        if !config.detect_figures() || features.is_cad_blueprint {
            return Vec::new();
        }
        let body_font = estimate_page_body_font_size(&features.base_lines);
        let page_area = features.page_box.area().max(1.0);
        let mut proposals = Vec::new();
        for img in &features.filtered.images {
            if img.origin == ImageOrigin::RasterSubCrop
                || img.bbox.width().0 < 60.0
                || img.bbox.height().0 < 60.0
                || img.bbox.area() >= page_area * 0.70
            {
                continue;
            }
            if is_annotated_embedded_figure(features, img.bbox, body_font) {
                proposals.push(RegionProposal {
                    id: ProposalId((proposals.len() + 1) as u32),
                    bbox: img.bbox,
                    kind: ProposalKind::Figure(FigureCandidate {
                        origin: FigureOrigin::CaptionedComposite,
                        alt_text: None,
                        caption_anchored: false,
                        is_framed_card: false,
                    }),
                    confidence: Confidence::new(790),
                });
            }
        }
        proposals
    }
}

fn is_annotated_embedded_figure(features: &PageFeatures<'_>, bbox: BBox, body_font: f32) -> bool {
    let protected = &features.protected_text;
    if protected.all().any(|p| p.intersection_percent(bbox) > 0.15)
        || features
            .caption_anchors
            .iter()
            .any(|c| c.bbox.intersection_percent(bbox) > 0.20)
    {
        return false;
    }
    let mut short_labels = 0usize;
    let mut text_area = 0.0_f32;
    let mut all_smaller = true;
    for line in &features.base_lines {
        if !bbox.contains_center_of(line.bbox) || line.bbox.intersection_percent(bbox) < 0.80 {
            continue;
        }
        let trimmed = line.text.trim();
        let compact = trimmed.chars().filter(|c| !c.is_whitespace()).count();
        if compact == 0 {
            continue;
        }
        if compact > 28
            || is_body_prose(trimmed)
            || caption::is_figure_caption_text(trimmed)
            || caption::is_table_caption_text(trimmed)
        {
            return false;
        }
        short_labels += 1;
        text_area += line.bbox.area();
        all_smaller &= line.font_size < body_font * 0.95;
    }
    if short_labels < 2 {
        return false;
    }
    let has_vector_overlay = features
        .filtered
        .chart_line_arts
        .iter()
        .any(|&art| bbox.contains_center_of(art))
        || features
            .filtered
            .lines
            .iter()
            .filter(|l| bbox.contains_center_of(l.bbox()))
            .take(3)
            .count()
            >= 3;
    let has_nested_image = features.filtered.images.iter().any(|other| {
        other.bbox != bbox
            && other.bbox.area() < bbox.area() * 0.90
            && other.bbox.intersection_percent(bbox) >= 0.70
    });
    has_vector_overlay
        || has_nested_image
        || (short_labels >= 3 && all_smaller && text_area / bbox.area().max(1.0) < 0.12)
}

impl RegionProposer for FramedDiagramProposer {
    fn name(&self) -> &'static str {
        "framed_diagram"
    }
    fn propose(&self, features: &PageFeatures<'_>, config: &LayoutConfig) -> Vec<RegionProposal> {
        if !config.detect_figures() {
            return Vec::new();
        }
        features
            .diagram_regions
            .iter()
            .map(|&bbox| (bbox, FigureOrigin::TechnicalDiagram))
            .chain(
                features
                    .math_regions
                    .iter()
                    .map(|&bbox| (bbox, FigureOrigin::MathFormula)),
            )
            .enumerate()
            .map(|(i, (bbox, origin))| RegionProposal {
                id: ProposalId((i + 1) as u32),
                bbox,
                kind: ProposalKind::Figure(FigureCandidate {
                    origin,
                    alt_text: None,
                    caption_anchored: true,
                    is_framed_card: false,
                }),
                confidence: Confidence::new(940),
            })
            .collect()
    }
}

impl RegionProposer for CaptionedFigureProposer {
    fn name(&self) -> &'static str {
        "captioned_figure"
    }

    fn propose(&self, features: &PageFeatures<'_>, config: &LayoutConfig) -> Vec<RegionProposal> {
        if !config.detect_figures() {
            return Vec::new();
        }
        let mut regions = caption_region::propose_caption_figures(features);
        regions.extend(caption_region::propose_image_table_regions(features));
        regions
            .into_iter()
            .enumerate()
            .map(|(i, bbox)| RegionProposal {
                id: ProposalId((i + 1) as u32),
                bbox,
                kind: ProposalKind::Figure(FigureCandidate {
                    origin: FigureOrigin::CaptionedComposite,
                    alt_text: extract_figure_title(bbox, &features.filtered.spans),
                    caption_anchored: true,
                    is_framed_card: false,
                }),
                confidence: Confidence::new(860),
            })
            .collect()
    }
}

pub(crate) struct VectorPlotProposer;

impl RegionProposer for VectorPlotProposer {
    fn name(&self) -> &'static str {
        "vector_plot"
    }

    fn propose(&self, features: &PageFeatures<'_>, config: &LayoutConfig) -> Vec<RegionProposal> {
        if !config.detect_figures() || features.is_cad_blueprint {
            return Vec::new();
        }
        propose_vector_figure_regions(features, config)
            .into_iter()
            .enumerate()
            .map(|(i, region)| RegionProposal {
                id: ProposalId((i + 1) as u32),
                bbox: region.bbox,
                kind: ProposalKind::Figure(FigureCandidate {
                    origin: region.origin,
                    alt_text: region.alt_text,
                    caption_anchored: region.caption_anchored,
                    is_framed_card: region.is_framed_card,
                }),
                confidence: Confidence::new(780),
            })
            .collect()
    }
}

pub(crate) struct RasterSubCropProposer;

impl RegionProposer for RasterSubCropProposer {
    fn name(&self) -> &'static str {
        "raster_sub_crop"
    }

    fn propose(&self, features: &PageFeatures<'_>, config: &LayoutConfig) -> Vec<RegionProposal> {
        if !config.detect_figures() {
            return Vec::new();
        }
        let mut proposals = Vec::new();
        let mut next_id = 1u32;
        for cand in &features.filtered.raster_candidates {
            if !cand.should_strip_source {
                continue;
            }
            let Some(source_slot) = cand.source_slot else {
                continue;
            };
            for &bbox in &cand.residual_boxes {
                let id = ProposalId(next_id);
                next_id = next_id.saturating_add(1);
                proposals.push(RegionProposal {
                    id,
                    bbox,
                    kind: ProposalKind::Figure(FigureCandidate {
                        origin: FigureOrigin::RasterSubCrop { source_slot },
                        alt_text: None,
                        caption_anchored: false,
                        is_framed_card: false,
                    }),
                    confidence: Confidence::new(740),
                });
            }
        }
        for img in &features.filtered.images {
            if img.origin != ImageOrigin::RasterSubCrop {
                continue;
            }
            let Some(source_slot) = img.object_slot else {
                continue;
            };
            let id = ProposalId(next_id);
            next_id = next_id.saturating_add(1);
            proposals.push(RegionProposal {
                id,
                bbox: img.bbox,
                kind: ProposalKind::Figure(FigureCandidate {
                    origin: FigureOrigin::RasterSubCrop { source_slot },
                    alt_text: None,
                    caption_anchored: false,
                    is_framed_card: false,
                }),
                confidence: Confidence::new(740),
            });
        }
        proposals
    }
}
