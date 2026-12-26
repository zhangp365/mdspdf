use super::{caption_region, extract_figure_title, propose_vector_figure_regions};
use crate::{
    layout::{
        arbiter::{
            Confidence, FigureCandidate, ProposalId, ProposalKind, RegionProposal, RegionProposer,
        },
        features::PageFeatures,
    },
    model::{FigureOrigin, ImageOrigin, LayoutConfig},
};

pub(crate) struct CaptionedFigureProposer;

impl RegionProposer for CaptionedFigureProposer {
    fn name(&self) -> &'static str {
        "captioned_figure"
    }

    fn propose(&self, features: &PageFeatures<'_>, config: &LayoutConfig) -> Vec<RegionProposal> {
        if !config.detect_figures() {
            return Vec::new();
        }
        caption_region::propose_caption_figures(features)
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
