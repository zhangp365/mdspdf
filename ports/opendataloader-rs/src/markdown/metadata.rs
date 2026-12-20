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
                (x_overlap > 0.0 && gap >= -height && gap <= 3.0 * height)
                    .then_some((gap.abs(), text.as_str()))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, text)| text)
    }

    #[cfg(feature = "pdfium")]
    fn within_full_page_image(&self, bbox: BBox) -> Option<String> {
        let captions = self
            .nearby
            .iter()
            .filter_map(|(bounds, _, text)| {
                let mut parts = text.split_whitespace();
                let _ = parts.next()?;
                let number = parts.next()?;
                let separator = number.ends_with(['.', ':', '-', '–', '—'])
                    || parts
                        .next()
                        .is_some_and(|part| matches!(part, "-" | "–" | "—" | ":"));
                (separator && bbox.contains_center_of(*bounds)).then_some(text.trim())
            })
            .collect::<Vec<_>>();
        (!captions.is_empty()).then(|| captions.join("\n"))
    }
}

fn caption_label(text: &str) -> Option<(&'static str, &str)> {
    let mut parts = text.split_whitespace();
    let prefix = parts.next()?.trim_end_matches('.');
    let kind = if prefix.eq_ignore_ascii_case("figure") || prefix.eq_ignore_ascii_case("fig") {
        "Figure"
    } else if prefix.eq_ignore_ascii_case("table") {
        "Table"
    } else {
        return None;
    };
    let id = parts
        .next()?
        .trim_matches(|c: char| !c.is_ascii_alphanumeric());
    if id.is_empty() || id.len() > 16 {
        return None;
    }
    let valid = if id.starts_with(|c: char| c.is_ascii_digit()) {
        id.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
    } else {
        let (numeral, suffix) = id.split_once('-').map_or((id, None), |(n, s)| (n, Some(s)));
        !numeral.is_empty()
            && numeral
                .bytes()
                .all(|b| b"IVXLCDM".contains(&b.to_ascii_uppercase()))
            && suffix.is_none_or(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric()))
    };
    valid.then_some((kind, id))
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
    caption_label(title)
        .is_some_and(|(kind, _)| kind == "Table")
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
            LayoutNode::LineArt(art) => (
                art.page,
                art.id,
                art.bbox,
                &art.asset_file,
                &mut art.alt_text,
                ImageKind::VectorFigure,
            ),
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
