use crate::model::{BBox, ImageBox, ImageFingerprint, LayoutConfig, LayoutNode, RawPage};
use std::collections::{HashMap, HashSet};

const MAX_LOGO_AREA_RATIO: f32 = 0.04;
const MAX_LOGO_WIDTH_PT: f32 = 140.0;
const MAX_LOGO_HEIGHT_PT: f32 = 100.0;
const MIN_LOGO_REPEAT_PAGES: usize = 3;
const MARGIN_LOGO_BAND_RATIO: f32 = 0.14;
const MARGIN_LOGO_MAX_WIDTH_RATIO: f32 = 0.45;
const MARGIN_LOGO_MAX_HEIGHT_RATIO: f32 = 0.15;

type LogoKey = (ImageFingerprint, u32, u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct QuantizedMarginKey {
    left_q: i32,
    bottom_q: i32,
    right_q: i32,
    top_q: i32,
    pixel_width: u32,
    pixel_height: u32,
}

#[derive(Clone, Copy)]
struct MarginLogoSlot {
    is_header: bool,
    mirror_x: f32,
    edge_y: f32,
    width: f32,
    height: f32,
}

impl MarginLogoSlot {
    fn from_image(img: &ImageBox, page_box: BBox) -> Option<Self> {
        let b = img.bbox;
        if img.area_ratio >= MAX_LOGO_AREA_RATIO
            || b.width().0 >= MAX_LOGO_WIDTH_PT
            || b.height().0 >= MAX_LOGO_HEIGHT_PT
        {
            return None;
        }
        let page_h = page_box.height().0;
        let page_w = page_box.width().0;
        if page_h <= 100.0 || page_w <= 100.0 {
            return None;
        }
        let band = page_h * MARGIN_LOGO_BAND_RATIO;
        let dist_top = (page_box.top.0 - b.top.0).max(0.0);
        let dist_bot = (b.bottom.0 - page_box.bottom.0).max(0.0);
        let (is_header, edge_y) = if b.bottom.0 >= page_box.top.0 - band {
            (true, dist_top)
        } else if b.top.0 <= page_box.bottom.0 + band {
            (false, dist_bot)
        } else {
            return None;
        };
        let left_margin = (b.left.0 - page_box.left.0).max(0.0);
        let right_margin = (page_box.right.0 - b.right.0).max(0.0);
        Some(Self {
            is_header,
            mirror_x: left_margin.min(right_margin),
            edge_y,
            width: b.width().0,
            height: b.height().0,
        })
    }

    fn matches(self, other: Self) -> bool {
        self.is_header == other.is_header
            && (self.mirror_x - other.mirror_x).abs() <= 10.0
            && (self.edge_y - other.edge_y).abs() <= 12.0
            && (self.width - other.width).abs() <= 6.0
            && (self.height - other.height).abs() <= 6.0
    }
}

fn quantized_margin_key(page_box: BBox, img: &ImageBox) -> Option<QuantizedMarginKey> {
    let page_w = page_box.width().0;
    let page_h = page_box.height().0;
    if page_w <= 0.0 || page_h <= 0.0 {
        return None;
    }
    let w = img.bbox.width().0;
    let h = img.bbox.height().0;
    if w <= 0.0
        || h <= 0.0
        || w > page_w * MARGIN_LOGO_MAX_WIDTH_RATIO
        || h > page_h * MARGIN_LOGO_MAX_HEIGHT_RATIO
    {
        return None;
    }
    let top_band = page_box.top.0 - page_h * MARGIN_LOGO_BAND_RATIO;
    let bottom_band = page_box.bottom.0 + page_h * MARGIN_LOGO_BAND_RATIO;
    if img.bbox.bottom.0 < top_band && img.bbox.top.0 > bottom_band {
        return None;
    }
    let quantize = |v: f32| (v / 4.0).round() as i32;
    Some(QuantizedMarginKey {
        left_q: quantize(img.bbox.left.0 - page_box.left.0),
        bottom_q: quantize(img.bbox.bottom.0 - page_box.bottom.0),
        right_q: quantize(img.bbox.right.0 - page_box.left.0),
        top_q: quantize(img.bbox.top.0 - page_box.bottom.0),
        pixel_width: img.pixel_width,
        pixel_height: img.pixel_height,
    })
}

pub(crate) fn prune_document_images(
    raw_pages: &[RawPage],
    page_boxes: &[Option<BBox>],
    page_nodes: &mut [Vec<LayoutNode>],
    config: &LayoutConfig,
) {
    for nodes in page_nodes.iter_mut() {
        deduplicate_page_images(nodes);
    }
    if !config.filter_repeated_logos || raw_pages.len() < MIN_LOGO_REPEAT_PAGES {
        return;
    }
    let repeated_keys = find_repeated_logo_keys(raw_pages);
    let repeated_slots = find_repeated_margin_logo_slots(raw_pages, page_boxes);
    let repeated_margin_keys = find_repeated_quantized_margin_keys(raw_pages, page_boxes);
    if repeated_keys.is_empty() && repeated_slots.is_empty() && repeated_margin_keys.is_empty() {
        return;
    }
    for (idx, nodes) in page_nodes.iter_mut().enumerate() {
        if raw_pages
            .get(idx)
            .is_some_and(|raw| raw.stats.needs_ocr || raw.stats.is_visual_only)
        {
            continue;
        }
        let page_box = page_boxes.get(idx).copied().flatten();
        prune_repeated_logos_in_nodes(
            nodes,
            page_box,
            &repeated_keys,
            &repeated_slots,
            &repeated_margin_keys,
        );
    }
}

fn prune_repeated_logos_in_nodes(
    nodes: &mut Vec<LayoutNode>,
    page_box: Option<BBox>,
    repeated_keys: &HashSet<LogoKey>,
    repeated_slots: &[MarginLogoSlot],
    repeated_margin_keys: &HashSet<QuantizedMarginKey>,
) {
    nodes.retain(|node| {
        !is_repeated_logo_node(
            node,
            page_box,
            repeated_keys,
            repeated_slots,
            repeated_margin_keys,
        )
    });
    for node in nodes.iter_mut() {
        match node {
            LayoutNode::List(list) => {
                for item in &mut list.items {
                    prune_repeated_logos_in_nodes(
                        &mut item.contents,
                        page_box,
                        repeated_keys,
                        repeated_slots,
                        repeated_margin_keys,
                    );
                }
            }
            LayoutNode::Table(table) => {
                for cell in &mut table.cells {
                    prune_repeated_logos_in_nodes(
                        &mut cell.contents,
                        page_box,
                        repeated_keys,
                        repeated_slots,
                        repeated_margin_keys,
                    );
                }
            }
            _ => {}
        }
    }
}

fn deduplicate_page_images(nodes: &mut Vec<LayoutNode>) {
    let mut kept_indices: Vec<usize> = Vec::new();
    let mut drop_mask = vec![false; nodes.len()];
    for (idx, node) in nodes.iter().enumerate() {
        let LayoutNode::Image(img) = node else {
            continue;
        };
        let mut replaced = false;
        for slot in &mut kept_indices {
            let LayoutNode::Image(prev) = &nodes[*slot] else {
                continue;
            };
            if images_heavily_overlap(prev.image.bbox, img.image.bbox) {
                let cur_score = (
                    img.image.paint_order.value(),
                    u64::from(img.image.pixel_width) * u64::from(img.image.pixel_height),
                );
                let prev_score = (
                    prev.image.paint_order.value(),
                    u64::from(prev.image.pixel_width) * u64::from(prev.image.pixel_height),
                );
                if cur_score > prev_score {
                    drop_mask[*slot] = true;
                    *slot = idx;
                } else {
                    drop_mask[idx] = true;
                }
                replaced = true;
                break;
            }
        }
        if !replaced {
            kept_indices.push(idx);
        }
    }
    let mut cursor = 0usize;
    nodes.retain(|_| {
        let keep = !drop_mask[cursor];
        cursor += 1;
        keep
    });
}

fn images_heavily_overlap(a: BBox, b: BBox) -> bool {
    let inter = a.overlap_area(b);
    if inter <= 0.0 {
        return false;
    }
    let min_area = a.area().min(b.area()).max(1.0);
    let union_area = (a.area() + b.area() - inter).max(1.0);
    inter / min_area >= 0.85 && inter / union_area >= 0.80
}

fn find_repeated_margin_logo_slots(
    raw_pages: &[RawPage],
    page_boxes: &[Option<BBox>],
) -> Vec<MarginLogoSlot> {
    let mut clusters: Vec<(MarginLogoSlot, usize)> = Vec::new();
    for (idx, page) in raw_pages.iter().enumerate() {
        if page.stats.needs_ocr || page.stats.is_visual_only {
            continue;
        }
        let Some(page_box) = page_boxes.get(idx).copied().flatten() else {
            continue;
        };
        let mut hit_clusters = vec![false; clusters.len()];
        for img in &page.images {
            let Some(slot) = MarginLogoSlot::from_image(img, page_box) else {
                continue;
            };
            if let Some(ci) = clusters.iter().position(|(rep, _)| rep.matches(slot)) {
                if !hit_clusters[ci] {
                    hit_clusters[ci] = true;
                    clusters[ci].1 += 1;
                }
            } else {
                clusters.push((slot, 1));
                hit_clusters.push(true);
            }
        }
    }
    clusters
        .into_iter()
        .filter_map(|(slot, count)| (count >= MIN_LOGO_REPEAT_PAGES).then_some(slot))
        .collect()
}

fn find_repeated_quantized_margin_keys(
    raw_pages: &[RawPage],
    page_boxes: &[Option<BBox>],
) -> HashSet<QuantizedMarginKey> {
    let mut counts: HashMap<QuantizedMarginKey, usize> = HashMap::new();
    let mut page_keys: HashSet<QuantizedMarginKey> = HashSet::new();
    for (idx, page) in raw_pages.iter().enumerate() {
        if page.stats.needs_ocr || page.stats.is_visual_only {
            continue;
        }
        let Some(page_box) = page_boxes.get(idx).copied().flatten() else {
            continue;
        };
        page_keys.clear();
        for img in &page.images {
            if let Some(key) = quantized_margin_key(page_box, img) {
                page_keys.insert(key);
            }
        }
        for key in &page_keys {
            *counts.entry(*key).or_insert(0) += 1;
        }
    }
    counts
        .into_iter()
        .filter_map(|(key, count)| (count >= MIN_LOGO_REPEAT_PAGES).then_some(key))
        .collect()
}

fn find_repeated_logo_keys(raw_pages: &[RawPage]) -> HashSet<LogoKey> {
    let mut page_hits: HashMap<LogoKey, usize> = HashMap::new();
    for page in raw_pages {
        if page.stats.needs_ocr || page.stats.is_visual_only {
            continue;
        }
        let mut seen_on_page: HashSet<LogoKey> = HashSet::new();
        for img in &page.images {
            if let Some(key) = small_logo_key_from_box(img) {
                seen_on_page.insert(key);
            }
        }
        for key in seen_on_page {
            *page_hits.entry(key).or_insert(0) += 1;
        }
    }
    page_hits
        .into_iter()
        .filter_map(|(key, count)| (count >= MIN_LOGO_REPEAT_PAGES).then_some(key))
        .collect()
}

fn small_logo_key_from_box(img: &ImageBox) -> Option<LogoKey> {
    let b = img.bbox;
    if img.area_ratio >= MAX_LOGO_AREA_RATIO
        || b.width().0 >= MAX_LOGO_WIDTH_PT
        || b.height().0 >= MAX_LOGO_HEIGHT_PT
    {
        return None;
    }
    let fp = img.fingerprint?;
    Some((fp, img.pixel_width, img.pixel_height))
}

fn is_repeated_logo_node(
    node: &LayoutNode,
    page_box: Option<BBox>,
    repeated: &HashSet<LogoKey>,
    repeated_slots: &[MarginLogoSlot],
    repeated_margin_keys: &HashSet<QuantizedMarginKey>,
) -> bool {
    let LayoutNode::Image(img) = node else {
        return false;
    };
    if small_logo_key_from_box(&img.image).is_some_and(|key| repeated.contains(&key)) {
        return true;
    }
    let Some(pb) = page_box else {
        return false;
    };
    if MarginLogoSlot::from_image(&img.image, pb)
        .is_some_and(|slot| repeated_slots.iter().any(|rep| rep.matches(slot)))
    {
        return true;
    }
    quantized_margin_key(pb, &img.image).is_some_and(|key| repeated_margin_keys.contains(&key))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ImageNode, ImageOrigin, PageIndex, PageStats, PaintOrder, RotationDeg};

    fn make_img(bbox: BBox, px_w: u32, px_h: u32, area_ratio: f32) -> ImageBox {
        ImageBox {
            bbox,
            pixel_width: px_w,
            pixel_height: px_h,
            area_ratio,
            has_transparency: false,
            paint_order: PaintOrder::default(),
            object_slot: None,
            fingerprint: None,
            origin: ImageOrigin::Embedded,
        }
    }

    #[test]
    fn repeated_margin_logo_is_pruned_while_body_chart_is_preserved() {
        let page_box = BBox::new(0.0, 0.0, 612.0, 792.0);
        let logo = make_img(BBox::new(36.0, 730.0, 120.0, 770.0), 168, 80, 0.007);
        let chart = make_img(BBox::new(72.0, 260.0, 480.0, 520.0), 800, 500, 0.22);

        let make_raw = |idx: u32, imgs: Vec<ImageBox>| RawPage {
            index: PageIndex::from_zero_based(idx),
            media_box: page_box,
            crop_box: None,
            rotation: RotationDeg(0.0),
            texts: Vec::new(),
            lines: Vec::new(),
            rects: Vec::new(),
            line_arts: Vec::new(),
            images: imgs,
            raster_candidates: Vec::new(),
            links: Vec::new(),
            stats: PageStats::default(),
        };
        let raw_pages = vec![
            make_raw(0, vec![logo, chart]),
            make_raw(1, vec![logo]),
            make_raw(2, vec![logo]),
        ];
        let page_boxes = vec![Some(page_box); 3];
        let mut page_nodes: Vec<Vec<LayoutNode>> = raw_pages
            .iter()
            .map(|raw| {
                raw.images
                    .iter()
                    .map(|&image| {
                        LayoutNode::Image(ImageNode {
                            id: None,
                            page: raw.index,
                            image,
                            alt_text: None,
                            asset_file: None,
                        })
                    })
                    .collect()
            })
            .collect();

        prune_document_images(
            &raw_pages,
            &page_boxes,
            &mut page_nodes,
            &LayoutConfig::default(),
        );

        assert_eq!(page_nodes[0].len(), 1);
        assert!(page_nodes[1].is_empty());
        assert!(page_nodes[2].is_empty());
    }
}
