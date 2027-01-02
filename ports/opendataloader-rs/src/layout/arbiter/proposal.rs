use crate::{
    layout::{
        features::PageFeatures,
        table::{
            TableBorderEntry,
            scoring::{TableDetectorKind, TableQualityScore},
        },
    },
    model::{BBox, FigureOrigin, LayoutConfig, LayoutNode},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct ProposalId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct Confidence(pub u16);

impl Confidence {
    pub(crate) const fn new(value: u16) -> Self {
        if value > 1000 {
            Self(1000)
        } else {
            Self(value)
        }
    }

    pub(crate) const fn saturating_add(self, delta: u16) -> Self {
        let sum = self.0.saturating_add(delta);
        if sum > 1000 { Self(1000) } else { Self(sum) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum RejectReason {
    ProtectsTitleOrProse,
    ChartGridHandoff,
    YieldsToStructuredTable,
    OverlapsHigherPriorityTable,
    DuplicateOrNestedFigure,
    IndependentProseColumns,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ProposalStatus {
    Active,
    Rejected(RejectReason),
}

impl ProposalStatus {
    pub(crate) const fn is_active(self) -> bool {
        matches!(self, Self::Active)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum TableProposalSource {
    BorderlessCluster = 1,
    RuledOrShaded = 2,
    BorderedGrid = 3,
    VerticalRule = 4,
    Rotated = 5,
}

#[derive(Clone, Debug)]
pub(crate) struct RotatedTableBundle {
    pub nodes: Vec<LayoutNode>,
    pub consumed_spans: Vec<usize>,
    pub consumed_lines: Vec<usize>,
    pub consumed_images: Vec<usize>,
    pub consumed_line_arts: Vec<usize>,
}

#[derive(Clone, Debug)]
pub(crate) struct TableCandidate {
    pub source: TableProposalSource,
    pub detector: TableDetectorKind,
    pub quality: TableQualityScore,
    pub entry: Option<TableBorderEntry>,
    pub rotated: Option<RotatedTableBundle>,
    pub is_one_cell: bool,
    pub is_chart_suspect: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct FigureCandidate {
    pub origin: FigureOrigin,
    pub alt_text: Option<String>,
    pub caption_anchored: bool,
    pub is_framed_card: bool,
}

#[derive(Clone, Debug)]
pub(crate) enum ProposalKind {
    Table(Box<TableCandidate>),
    Figure(FigureCandidate),
}

#[derive(Clone, Debug)]
pub(crate) struct RegionProposal {
    pub id: ProposalId,
    pub bbox: BBox,
    pub kind: ProposalKind,
    pub confidence: Confidence,
}

#[derive(Clone, Debug)]
pub(crate) struct ProposalState {
    pub proposal: RegionProposal,
    pub status: ProposalStatus,
}

impl ProposalState {
    pub(crate) fn new(proposal: RegionProposal) -> Self {
        Self {
            proposal,
            status: ProposalStatus::Active,
        }
    }

    pub(crate) fn is_active(&self) -> bool {
        self.status.is_active()
    }

    pub(crate) fn reject(&mut self, reason: RejectReason) {
        self.status = ProposalStatus::Rejected(reason);
    }
}

pub(crate) trait RegionProposer: Sync {
    fn name(&self) -> &'static str;
    fn propose(&self, features: &PageFeatures<'_>, config: &LayoutConfig) -> Vec<RegionProposal>;
}

pub(crate) trait ArbitrationRule: Sync {
    fn resolve(&self, features: &PageFeatures<'_>, proposals: &mut [ProposalState]);
}
