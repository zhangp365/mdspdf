use crate::model::{
    BBox, FillGeometry, FilledRect, LayoutNode, LineOrientation, LooseBBox, Pt, RawPage,
    RotationDeg, StyledSpan, Table, TextLine, VectorLine,
};
use std::borrow::Cow;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct QuarterTurnFrame {
    quarter_turns: u8,
    bounds: BBox,
}

impl QuarterTurnFrame {
    pub(crate) const fn new(quarter_turns: u8, bounds: BBox) -> Self {
        Self {
            quarter_turns: quarter_turns % 4,
            bounds,
        }
    }

    pub(crate) fn for_page(page: &RawPage) -> Self {
        let mut weights = [0usize; 4];
        let mut total = 0;
        let mut spans = 0;
        for span in &page.texts {
            if span.render_mode.is_invisible() || span.fill_color.is_transparent() {
                continue;
            }
            let count = span.text.chars().filter(|c| c.is_alphanumeric()).count();
            total += count;
            spans += usize::from(count > 0);
            let angle = span.rotation.value();
            let nearest = (angle / 90.0).round();
            if (angle - nearest * 90.0).abs() <= 5.0 {
                weights[nearest as usize % 4] += count;
            }
        }
        let dominant = (0..4).max_by_key(|&i| weights[i]).unwrap_or(0);
        let quarter_turns = if spans >= 4 && total >= 20 && weights[dominant] * 4 >= total * 3 {
            dominant as u8
        } else {
            0
        };
        Self::new(quarter_turns, page.effective_box())
    }

    pub(crate) fn forward_point(self, (x, y): (Pt, Pt)) -> (Pt, Pt) {
        let b = self.bounds;
        let (nx, ny) = match self.quarter_turns {
            1 => (y.0 - b.bottom.0, b.right.0 - x.0),
            2 => (b.right.0 - x.0, b.top.0 - y.0),
            3 => (b.top.0 - y.0, x.0 - b.left.0),
            _ => return (x, y),
        };
        (Pt(nx), Pt(ny))
    }

    pub(crate) fn inverse_point(self, (x, y): (Pt, Pt)) -> (Pt, Pt) {
        let b = self.bounds;
        let (ox, oy) = match self.quarter_turns {
            1 => (b.right.0 - y.0, b.bottom.0 + x.0),
            2 => (b.right.0 - x.0, b.top.0 - y.0),
            3 => (b.left.0 + y.0, b.top.0 - x.0),
            _ => return (x, y),
        };
        (Pt(ox), Pt(oy))
    }

    pub(crate) fn forward_bbox(self, b: BBox) -> BBox {
        let (x0, y0) = self.forward_point((b.left, b.bottom));
        let (x1, y1) = self.forward_point((b.right, b.top));
        BBox::new(
            x0.0.min(x1.0),
            y0.0.min(y1.0),
            x0.0.max(x1.0),
            y0.0.max(y1.0),
        )
    }

    pub(crate) fn inverse_bbox(self, b: BBox) -> BBox {
        let (x0, y0) = self.inverse_point((b.left, b.bottom));
        let (x1, y1) = self.inverse_point((b.right, b.top));
        BBox::new(
            x0.0.min(x1.0),
            y0.0.min(y1.0),
            x0.0.max(x1.0),
            y0.0.max(y1.0),
        )
    }

    pub(crate) fn forward_line(self, line: &VectorLine) -> VectorLine {
        let mut out = *line;
        out.start = self.forward_point(out.start);
        out.end = self.forward_point(out.end);
        if self.quarter_turns % 2 == 1 {
            out.orientation = match out.orientation {
                LineOrientation::Horizontal => LineOrientation::Vertical,
                LineOrientation::Vertical => LineOrientation::Horizontal,
            };
        }
        out
    }

    pub(crate) fn forward_rect(self, rect: &FilledRect) -> FilledRect {
        let mut out = rect.clone();
        out.bbox = self.forward_bbox(out.bbox);
        if let FillGeometry::Polygon(path) = &mut out.geometry {
            for subpath in &mut path.subpaths {
                for point in subpath {
                    *point = self.forward_point(*point);
                }
            }
        }
        out
    }

    pub(crate) fn forward_styled_span(self, span: &StyledSpan) -> StyledSpan {
        let mut out = span.clone();
        let tight = self.forward_bbox(span.bbox);
        let loose = self.forward_bbox(span.loose_bbox.0);
        let (origin_x, baseline) = self.forward_point((span.origin_x, span.baseline));
        out.rotation =
            RotationDeg::normalized(span.rotation.value() - f32::from(self.quarter_turns) * 90.0);
        out.bbox = if !loose.is_empty() && out.rotation.0.to_radians().cos().abs() >= 0.7 {
            BBox::new(
                tight.left.0,
                loose.bottom.0.min(tight.bottom.0),
                tight.right.0,
                loose.top.0.max(tight.top.0),
            )
        } else {
            tight
        };
        out.loose_bbox = LooseBBox::new(if loose.is_empty() { out.bbox } else { loose });
        out.origin_x = origin_x;
        out.baseline = baseline;
        for glyph in &mut out.glyph_boxes {
            *glyph = self.forward_bbox(*glyph);
        }
        rebuild_upright_symbol_ends(
            &mut out.symbol_ends,
            &out.glyph_boxes,
            &out.text,
            out.rotation,
        );
        out
    }

    pub(crate) fn inverse_layout_node(self, node: &mut LayoutNode) {
        if self.quarter_turns == 0 {
            return;
        }
        match node {
            LayoutNode::TextLine(line) => self.inverse_text_line(line),
            LayoutNode::Paragraph(para) => {
                para.bbox = self.inverse_bbox(para.bbox);
                for line in &mut para.lines {
                    self.inverse_text_line(line);
                }
            }
            LayoutNode::Heading(heading) => {
                heading.paragraph.bbox = self.inverse_bbox(heading.paragraph.bbox);
                for line in &mut heading.paragraph.lines {
                    self.inverse_text_line(line);
                }
            }
            LayoutNode::Caption(caption) => {
                caption.paragraph.bbox = self.inverse_bbox(caption.paragraph.bbox);
                for line in &mut caption.paragraph.lines {
                    self.inverse_text_line(line);
                }
            }
            LayoutNode::List(list) => {
                list.bbox = self.inverse_bbox(list.bbox);
                for item in &mut list.items {
                    item.bbox = self.inverse_bbox(item.bbox);
                    for line in &mut item.lines {
                        self.inverse_text_line(line);
                    }
                    for child in &mut item.contents {
                        self.inverse_layout_node(child);
                    }
                }
            }
            LayoutNode::HeaderFooter(hf) => {
                hf.bbox = self.inverse_bbox(hf.bbox);
                for child in &mut hf.contents {
                    self.inverse_layout_node(child);
                }
            }
            LayoutNode::LineArt(art) => {
                art.bbox = self.inverse_bbox(art.bbox);
            }
            LayoutNode::Figure(fig) => {
                fig.bbox = self.inverse_bbox(fig.bbox);
            }
            LayoutNode::Image(img) => {
                img.image.bbox = self.inverse_bbox(img.image.bbox);
            }
            LayoutNode::Table(table) => self.inverse_table(table),
        }
    }

    fn inverse_text_line(self, line: &mut TextLine) {
        line.bbox = self.inverse_bbox(line.bbox);
        line.rotation =
            RotationDeg::normalized(line.rotation.value() + f32::from(self.quarter_turns) * 90.0);
        for span in &mut line.spans {
            let (ox, by) = self.inverse_point((span.origin_x, span.baseline));
            span.bbox = self.inverse_bbox(span.bbox);
            span.loose_bbox = LooseBBox::new(self.inverse_bbox(span.loose_bbox.0));
            span.origin_x = ox;
            span.baseline = by;
            span.rotation = RotationDeg::normalized(
                span.rotation.value() + f32::from(self.quarter_turns) * 90.0,
            );
            for glyph in &mut span.glyph_boxes {
                *glyph = self.inverse_bbox(*glyph);
            }
            span.symbol_ends.clear();
        }
    }

    fn inverse_table(self, table: &mut Table) {
        table.bbox = self.inverse_bbox(table.bbox);
        table.x_coords = vec![table.bbox.left.0, table.bbox.right.0];
        table.x_widths = vec![0.0, 0.0];
        table.y_coords = vec![table.bbox.top.0, table.bbox.bottom.0];
        table.y_widths = vec![0.0, 0.0];
        for row in &mut table.rows {
            row.bbox = self.inverse_bbox(row.bbox);
        }
        for cell in &mut table.cells {
            cell.bbox = self.inverse_bbox(cell.bbox);
            for child in &mut cell.contents {
                self.inverse_layout_node(child);
            }
        }
        for seg in &mut table.page_segments {
            seg.bbox = self.inverse_bbox(seg.bbox);
            seg.x_coords = vec![seg.bbox.left.0, seg.bbox.right.0];
            seg.x_widths = vec![0.0, 0.0];
            seg.y_coords = vec![seg.bbox.top.0, seg.bbox.bottom.0];
            seg.y_widths = vec![0.0, 0.0];
        }
    }
}

fn rebuild_upright_symbol_ends(
    symbol_ends: &mut Vec<f32>,
    glyph_boxes: &[BBox],
    text: &str,
    rotation: RotationDeg,
) {
    symbol_ends.clear();
    if rotation.value().min(360.0 - rotation.value()) <= 5.0
        && glyph_boxes.len() == text.chars().count()
        && let Some(first) = glyph_boxes.first()
    {
        symbol_ends.push(first.left.0);
        symbol_ends.extend(glyph_boxes.iter().map(|g| g.right.0));
    }
}

pub(super) fn page_box(page: &RawPage) -> BBox {
    let frame = QuarterTurnFrame::for_page(page);
    frame.forward_bbox(frame.bounds)
}

pub(super) fn upright_page(page: &RawPage) -> Cow<'_, RawPage> {
    let frame = QuarterTurnFrame::for_page(page);
    if frame.quarter_turns == 0 {
        return Cow::Borrowed(page);
    }
    let mut page = page.clone();
    page.media_box = frame.forward_bbox(page.media_box);
    page.crop_box = page.crop_box.map(|b| frame.forward_bbox(b));
    for span in &mut page.texts {
        span.bbox = frame.forward_bbox(span.bbox);
        span.loose_bbox = frame.forward_bbox(span.loose_bbox);
        span.origin = frame.forward_point(span.origin);
        span.rotation =
            RotationDeg::normalized(span.rotation.value() - f32::from(frame.quarter_turns) * 90.0);
        for glyph in &mut span.glyph_boxes {
            *glyph = frame.forward_bbox(*glyph);
        }
        rebuild_upright_symbol_ends(
            &mut span.symbol_ends,
            &span.glyph_boxes,
            &span.text,
            span.rotation,
        );
    }
    for line in &mut page.lines {
        *line = frame.forward_line(line);
    }
    for rect in &mut page.rects {
        *rect = frame.forward_rect(rect);
    }
    for art in &mut page.line_arts {
        *art = frame.forward_bbox(*art);
    }
    for image in &mut page.images {
        image.bbox = frame.forward_bbox(image.bbox);
    }
    for cand in &mut page.raster_candidates {
        cand.bbox = frame.forward_bbox(cand.bbox);
        for line in &mut cand.grid_lines {
            *line = frame.forward_line(line);
        }
        for res in &mut cand.residual_boxes {
            *res = frame.forward_bbox(*res);
        }
    }
    for link in &mut page.links {
        link.bbox = frame.forward_bbox(link.bbox);
    }
    Cow::Owned(page)
}
