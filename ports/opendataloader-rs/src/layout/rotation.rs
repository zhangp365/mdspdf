use crate::model::{BBox, FillGeometry, LineOrientation, Pt, RawPage, RotationDeg};
use std::borrow::Cow;

/// Layout uses the dominant text's upright frame. Raw PDF primitives keep
/// their public display coordinates, including the page dictionary rotation.
#[derive(Clone, Copy)]
struct TextFrame {
    quarter_turns: u8,
    bounds: BBox,
}

impl TextFrame {
    fn for_page(page: &RawPage) -> Self {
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
        Self {
            quarter_turns,
            bounds: page.effective_box(),
        }
    }

    fn point(self, (x, y): (Pt, Pt)) -> (Pt, Pt) {
        let b = self.bounds;
        let (x, y) = match self.quarter_turns {
            1 => (y.0 - b.bottom.0, b.right.0 - x.0),
            2 => (b.right.0 - x.0, b.top.0 - y.0),
            3 => (b.top.0 - y.0, x.0 - b.left.0),
            _ => return (x, y),
        };
        (Pt(x), Pt(y))
    }

    fn bbox(self, b: BBox) -> BBox {
        let (x0, y0) = self.point((b.left, b.bottom));
        let (x1, y1) = self.point((b.right, b.top));
        BBox::new(
            x0.0.min(x1.0),
            y0.0.min(y1.0),
            x0.0.max(x1.0),
            y0.0.max(y1.0),
        )
    }
}

pub(super) fn page_box(page: &RawPage) -> BBox {
    let frame = TextFrame::for_page(page);
    frame.bbox(frame.bounds)
}

pub(super) fn upright_page(page: &RawPage) -> Cow<'_, RawPage> {
    let frame = TextFrame::for_page(page);
    if frame.quarter_turns == 0 {
        return Cow::Borrowed(page);
    }
    let mut page = page.clone();
    page.media_box = frame.bbox(page.media_box);
    page.crop_box = page.crop_box.map(|b| frame.bbox(b));
    for span in &mut page.texts {
        span.bbox = frame.bbox(span.bbox);
        span.loose_bbox = frame.bbox(span.loose_bbox);
        span.origin = frame.point(span.origin);
        span.rotation =
            RotationDeg::normalized(span.rotation.value() - f32::from(frame.quarter_turns) * 90.0);
        for glyph in &mut span.glyph_boxes {
            *glyph = frame.bbox(*glyph);
        }
        span.symbol_ends.clear();
        if span.rotation.value().min(360.0 - span.rotation.value()) <= 5.0
            && span.glyph_boxes.len() == span.text.chars().count()
            && let Some(first) = span.glyph_boxes.first()
        {
            span.symbol_ends.push(first.left.0);
            span.symbol_ends
                .extend(span.glyph_boxes.iter().map(|g| g.right.0));
        }
    }
    for line in &mut page.lines {
        line.start = frame.point(line.start);
        line.end = frame.point(line.end);
        if frame.quarter_turns % 2 == 1 {
            line.orientation = match line.orientation {
                LineOrientation::Horizontal => LineOrientation::Vertical,
                LineOrientation::Vertical => LineOrientation::Horizontal,
            };
        }
    }
    for rect in &mut page.rects {
        rect.bbox = frame.bbox(rect.bbox);
        if let FillGeometry::Polygon(path) = &mut rect.geometry {
            for subpath in &mut path.subpaths {
                for point in subpath {
                    *point = frame.point(*point);
                }
            }
        }
    }
    for art in &mut page.line_arts {
        *art = frame.bbox(*art);
    }
    for image in &mut page.images {
        image.bbox = frame.bbox(image.bbox);
    }
    for link in &mut page.links {
        link.bbox = frame.bbox(link.bbox);
    }
    Cow::Owned(page)
}
