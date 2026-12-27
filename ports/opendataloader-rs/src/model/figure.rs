use super::geometry::{BBox, Bounded, ImageSlot, NodeId, PageIndex};
use super::primitive::{ImageBox, VectorLine};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FigureOrigin {
    VectorPlot,
    CaptionedComposite,
    TechnicalDiagram,
    MathFormula,
    TiledImages,
    RasterSubCrop { source_slot: ImageSlot },
    FullPageVisual,
    OcrFallback,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AssetRenderPlan {
    ExtractEmbedded(ImageSlot),
    CropPageRegion,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FigureNode {
    pub id: Option<NodeId>,
    pub page: PageIndex,
    pub bbox: BBox,
    pub origin: FigureOrigin,
    pub render_plan: AssetRenderPlan,
    pub alt_text: Option<String>,
    pub asset_file: Option<String>,
}

impl FigureNode {
    pub const fn new_cropped(page: PageIndex, bbox: BBox, origin: FigureOrigin) -> Self {
        Self {
            id: None,
            page,
            bbox,
            origin,
            render_plan: AssetRenderPlan::CropPageRegion,
            alt_text: None,
            asset_file: None,
        }
    }

    pub const fn is_vector_figure(&self) -> bool {
        !matches!(self.origin, FigureOrigin::RasterSubCrop { .. })
    }
}

impl Bounded for FigureNode {
    fn bbox(&self) -> BBox {
        self.bbox
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LineArtNode {
    pub id: Option<NodeId>,
    pub page: PageIndex,
    pub bbox: BBox,
    pub rules: Vec<VectorLine>,
}

impl Bounded for LineArtNode {
    fn bbox(&self) -> BBox {
        self.bbox
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ImageNode {
    pub id: Option<NodeId>,
    pub page: PageIndex,
    pub image: ImageBox,
    pub alt_text: Option<String>,
    pub asset_file: Option<String>,
}

impl Bounded for ImageNode {
    fn bbox(&self) -> BBox {
        self.image.bbox
    }
}
