use crate::layout::caption::matcher::{CaptionKind, parse_caption_label};
#[cfg(feature = "pdfium")]
use crate::model::LayoutPage;
use crate::model::{BBox, Bounded, LayoutNode, NodeId, PageIndex};
use std::collections::HashMap;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PageMarkdownIndex {
    pub headings: Vec<HeadingLocation>,
    pub tables: Vec<TableLocation>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeadingLocation {
    pub level: u8,
    pub text: String,
    pub line: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableLocation {
    pub start_line: usize,
    pub end_line: usize,
    pub caption: Option<String>,
    pub continuation: Vec<(PageIndex, usize, usize)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageKind {
    Embedded,
    VectorFigure,
    OcrPage,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageItem {
    pub page: PageIndex,
    pub file: String,
    pub kind: ImageKind,
    pub caption: Option<String>,
}

#[derive(Default)]
pub(super) struct Captions {
    linked: HashMap<NodeId, String>,
    nearby: Vec<(BBox, Option<NodeId>, String)>,
}

impl Captions {
    pub(super) fn new(nodes: &[LayoutNode]) -> Self {
        let mut captions = Self::default();
        captions.collect(nodes);
        captions
    }

    fn collect(&mut self, nodes: &[LayoutNode]) {
        for node in nodes {
            let target = match node {
                LayoutNode::Caption(caption) => caption.linked_content_id,
                LayoutNode::Paragraph(_) | LayoutNode::Heading(_) | LayoutNode::TextLine(_) => None,
                LayoutNode::List(list) => {
                    for item in &list.items {
                        self.collect(&item.contents);
                    }
                    continue;
                }
                LayoutNode::Table(table) => {
                    for cell in &table.cells {
                        self.collect(&cell.contents);
                    }
                    continue;
                }
                _ => continue,
            };
            let text = node.text();
            if let Some(id) = target {
                let trimmed = text.trim();
                if !trimmed.is_empty() {
                    self.linked.entry(id).or_insert_with(|| trimmed.to_owned());
                }
            }
            if caption_label(&text).is_some() {
                self.nearby.push((node.bbox(), target, text));
            }
        }
    }

    pub(super) fn find(&self, id: Option<NodeId>, bbox: BBox, table: bool) -> Option<&str> {
        if let Some(linked) = id.and_then(|id| self.linked.get(&id)) {
            return Some(linked);
        }
        self.nearby
            .iter()
            .filter(|(_, linked, text)| {
                linked.is_none()
                    && (!table || caption_label(text).is_some_and(|(kind, _)| kind == "Table"))
            })
            .filter_map(|(candidate, _, text)| {
                let x_overlap =
                    bbox.right.0.min(candidate.right.0) - bbox.left.0.max(candidate.left.0);
                let gap = (candidate.bottom.0 - bbox.top.0).max(bbox.bottom.0 - candidate.top.0);
                let height = candidate.height().0;
                let preferred_side = if table {
                    candidate.bottom.0 >= bbox.top.0 - 1.0
                } else {
                    candidate.top.0 <= bbox.bottom.0 + 1.0
                };
                (x_overlap > 0.0 && gap >= -height && gap <= 3.0 * height).then_some((
                    !preferred_side,
                    gap.abs(),
                    text.as_str(),
                ))
            })
            .min_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)))
            .map(|(_, _, text)| text)
    }

    #[cfg(feature = "pdfium")]
    fn within_full_page_image(&self, bbox: BBox) -> Option<String> {
        let captions = self
            .nearby
            .iter()
            .filter_map(|(bounds, _, text)| {
                let matched = parse_caption_label(text)?;
                ((matched.has_delimiter || matched.is_cjk) && bbox.contains_center_of(*bounds))
                    .then_some(text.trim())
            })
            .collect::<Vec<_>>();
        (!captions.is_empty()).then(|| captions.join("\n"))
    }
}

fn caption_label(text: &str) -> Option<(&'static str, &str)> {
    let matched = parse_caption_label(text)?;
    Some((matched.kind.label(), matched.number))
}

pub(super) fn preceding_table_title(markdown: &str) -> Option<&str> {
    let line = markdown
        .lines()
        .rev()
        .find(|line| !line.trim().is_empty())?;
    let title = line
        .trim()
        .trim_start_matches([' ', '\t', '-', '*', '#', '>'])
        .trim_end_matches('*')
        .trim_end();
    parse_caption_label(title)
        .is_some_and(|m| m.kind == CaptionKind::Table)
        .then_some(title)
}

#[cfg(feature = "pdfium")]
pub(crate) fn collect_page_images(
    page: &mut LayoutPage,
    labels: bool,
    manifest: bool,
) -> Vec<ImageItem> {
    let captions = Captions::new(&page.nodes);
    let mut images = Vec::new();
    collect_images(
        &mut page.nodes,
        &captions,
        page.media_box,
        page.stats.needs_ocr,
        labels,
        manifest,
        &mut images,
    );
    images
}

#[cfg(feature = "pdfium")]
fn collect_images(
    nodes: &mut [LayoutNode],
    captions: &Captions,
    page_box: BBox,
    needs_ocr: bool,
    labels: bool,
    manifest: bool,
    images: &mut Vec<ImageItem>,
) {
    for node in nodes {
        let (page, id, bbox, file, alt, kind) = match node {
            LayoutNode::Image(image) => (
                image.page,
                image.id,
                image.image.bbox,
                &image.asset_file,
                &mut image.alt_text,
                ImageKind::Embedded,
            ),
            LayoutNode::Figure(fig) => {
                let kind = if fig.is_vector_figure() {
                    ImageKind::VectorFigure
                } else {
                    ImageKind::Embedded
                };
                (
                    fig.page,
                    fig.id,
                    fig.bbox,
                    &fig.asset_file,
                    &mut fig.alt_text,
                    kind,
                )
            }
            LayoutNode::List(list) => {
                for item in &mut list.items {
                    collect_images(
                        &mut item.contents,
                        captions,
                        page_box,
                        needs_ocr,
                        labels,
                        manifest,
                        images,
                    );
                }
                continue;
            }
            LayoutNode::Table(table) => {
                for cell in &mut table.cells {
                    collect_images(
                        &mut cell.contents,
                        captions,
                        page_box,
                        needs_ocr,
                        labels,
                        manifest,
                        images,
                    );
                }
                continue;
            }
            _ => continue,
        };
        let Some(file) = file else { continue };
        let caption = captions
            .find(id, bbox, false)
            .map(std::borrow::Cow::Borrowed)
            .or_else(|| {
                // A scanned page includes its visible captions inside the image bounds.
                (page_box.overlap_ratio(bbox) >= 0.9)
                    .then(|| captions.within_full_page_image(bbox))
                    .flatten()
                    .map(std::borrow::Cow::Owned)
            });
        if labels {
            let number = page.one_based();
            *alt = Some(match caption.as_deref().and_then(caption_label) {
                Some((kind, id)) => format!("p{number} {kind} {id}"),
                None => format!("p{number}"),
            });
        }
        if manifest {
            images.push(ImageItem {
                page,
                file: file.clone(),
                kind: if needs_ocr { ImageKind::OcrPage } else { kind },
                caption: caption.map(std::borrow::Cow::into_owned),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caption_label_and_table_title_support_english_and_chinese() {
        assert_eq!(caption_label("Figure 2. Overview"), Some(("Figure", "2")));
        assert_eq!(caption_label("图 3-2：系统架构"), Some(("Figure", "3-2")));
        assert_eq!(caption_label("表 1：主要指标"), Some(("Table", "1")));
        assert_eq!(
            preceding_table_title("前言\n\n**表 2.1：季度营收汇总**"),
            Some("表 2.1：季度营收汇总")
        );
        assert_eq!(
            preceding_table_title("Intro\n\nTable IV - Summary"),
            Some("Table IV - Summary")
        );
    }
}
