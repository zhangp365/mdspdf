use super::{
    Affine2D, ClipRegion, PageGeometry, PathDrawStyle, SubpathRecord, decode_segment, ffi,
};
use crate::model::{
    BBox, FontFlags, FontSize, PaintOrder, Pt, Rgba, RotationDeg, TextRenderMode, TextSpan,
};
use std::ffi::c_void;

#[derive(Clone, Copy)]
enum MarkKind {
    Check,
    Cross,
    Diagonal(bool),
}

pub(crate) struct VectorMark {
    bbox: BBox,
    kind: MarkKind,
    color: Rgba,
    paint_order: PaintOrder,
}

/// Recognize just the two elementary straight-line marks. Curves, filled
/// artwork, arrows and general outlined text are deliberately excluded.
pub(super) fn extract(
    object: *mut c_void,
    count: i32,
    ctm: Affine2D,
    clip: ClipRegion,
    geometry: &PageGeometry,
    style: PathDrawStyle,
) -> Option<VectorMark> {
    if style.filled || !style.stroked || style.is_dashed || !(2..=4).contains(&count) {
        return None;
    }
    let mut points = [(0.0, 0.0); 4];
    let mut kinds = [0; 4];
    for i in 0..count as usize {
        // SAFETY: the live path owns count segments; no handle escapes this call.
        let segment = unsafe { ffi::FPDFPath_GetPathSegment(object, i as i32) };
        let sample = decode_segment(segment, ctm)?;
        if sample.closes {
            return None;
        }
        let p = geometry.map_point(sample.point.0, sample.point.1);
        points[i] = (p.0.0, p.1.0);
        kinds[i] = sample.kind;
    }
    let used = &points[..count as usize];
    let bbox = BBox::new(
        used.iter().map(|p| p.0).fold(f32::INFINITY, f32::min),
        used.iter().map(|p| p.1).fold(f32::INFINITY, f32::min),
        used.iter().map(|p| p.0).fold(f32::NEG_INFINITY, f32::max),
        used.iter().map(|p| p.1).fold(f32::NEG_INFINITY, f32::max),
    );
    let w = bbox.width().0;
    let h = bbox.height().0;
    if !(3.0..=12.0).contains(&w)
        || !(3.0..=12.0).contains(&h)
        || !(0.6..=1.6).contains(&(w / h))
        || style.stroke_width > w * 0.3
        || !clip.apply_bbox(bbox).is_some_and(|b| b.contains_box(bbox))
    {
        return None;
    }
    let m = ffi::FPDF_SEGMENT_MOVETO;
    let l = ffi::FPDF_SEGMENT_LINETO;
    let kind = if count == 2 && kinds[..2] == [m, l] {
        MarkKind::Diagonal((points[1].0 - points[0].0) * (points[1].1 - points[0].1) > 0.0)
    } else if count == 3 && kinds[..3] == [m, l, l] {
        let [a, b, c, _] = points;
        if !(a.0 < b.0
            && b.0 < c.0
            && a.1 > b.1 + h * 0.25
            && c.1 > a.1 + h * 0.2
            && b.0 - a.0 < w * 0.65)
        {
            return None;
        }
        MarkKind::Check
    } else if count == 4 && kinds == [m, l, m, l] {
        let [a, b, c, d] = points;
        let opposite = (b.0 - a.0) * (b.1 - a.1) * (d.0 - c.0) * (d.1 - c.1) < 0.0;
        let centered = (((a.0 + b.0) - (c.0 + d.0)).abs() < w * 0.3)
            && (((a.1 + b.1) - (c.1 + d.1)).abs() < h * 0.3);
        if !opposite
            || !centered
            || [b.0 - a.0, d.0 - c.0].iter().any(|v| v.abs() < w * 0.75)
            || [b.1 - a.1, d.1 - c.1].iter().any(|v| v.abs() < h * 0.75)
        {
            return None;
        }
        MarkKind::Cross
    } else {
        return None;
    };
    Some(VectorMark {
        bbox,
        kind,
        color: style.stroke_color,
        paint_order: style.paint_order,
    })
}

pub(in crate::pdfium) fn append_table_marks(marks: &[VectorMark], texts: &mut Vec<TextSpan>) {
    if marks.len() < 9 {
        return;
    }
    let mut resolved = Vec::with_capacity(marks.len());
    for mark in marks {
        match mark.kind {
            MarkKind::Diagonal(false) => continue,
            MarkKind::Diagonal(true) => {
                let Some(other) = marks.iter().find(|other| {
                    matches!(other.kind, MarkKind::Diagonal(false))
                        && other.color == mark.color
                        && other.bbox.intersection_percent(mark.bbox) > 0.8
                        && mark.bbox.intersection_percent(other.bbox) > 0.8
                }) else {
                    continue;
                };
                resolved.push(VectorMark {
                    bbox: mark.bbox.union(other.bbox),
                    kind: MarkKind::Cross,
                    color: mark.color,
                    paint_order: mark.paint_order,
                });
            }
            _ => resolved.push(VectorMark {
                bbox: mark.bbox,
                kind: mark.kind,
                color: mark.color,
                paint_order: mark.paint_order,
            }),
        }
    }
    let mut xs = Vec::new();
    let mut ys = Vec::new();
    let original_text_count = texts.len();
    for mark in &resolved {
        let (x, y) = mark.bbox.center();
        let tolerance = mark.bbox.height().0 * 0.35;
        if !xs.iter().any(|v: &f32| (*v - x.0).abs() < tolerance) {
            xs.push(x.0);
        }
        if !ys.iter().any(|v: &f32| (*v - y.0).abs() < tolerance) {
            ys.push(y.0);
        }
    }
    if xs.len() < 3 || ys.len() < 3 {
        return;
    }
    for mark in &resolved {
        let (cx, cy) = mark.bbox.center();
        let size = mark.bbox.height().0;
        // A matrix must repeat marks on both axes and have textual row labels.
        // A check-list or isolated icon cannot create synthetic table text.
        let row = resolved
            .iter()
            .filter(|m| (m.bbox.center().1.0 - cy.0).abs() < size * 0.35)
            .count();
        let col = resolved
            .iter()
            .filter(|m| (m.bbox.center().0.0 - cx.0).abs() < size * 0.35)
            .count();
        let labelled = texts[..original_text_count].iter().any(|t| {
            t.bbox.right.0 < mark.bbox.left.0
                && mark.bbox.left.0 - t.bbox.right.0 < 500.0
                && (t.bbox.center().1.0 - cy.0).abs() < size
                && t.text.chars().any(char::is_alphabetic)
        });
        if (row < 2 && col < 3) || !labelled {
            continue;
        }
        if texts
            .iter()
            .any(|t| t.bbox.intersection_percent(mark.bbox) > 0.5)
        {
            continue;
        }
        let font_size = FontSize::new(size.max(5.0));
        texts.push(TextSpan {
            text: match mark.kind {
                MarkKind::Check => "√",
                MarkKind::Cross => "X",
                MarkKind::Diagonal(_) => unreachable!(),
            }
            .into(),
            bbox: mark.bbox,
            loose_bbox: mark.bbox,
            origin: (mark.bbox.left, Pt(mark.bbox.bottom.0)),
            font_name: "VectorTableMark".into(),
            raw_font_size: font_size,
            font_size,
            font_weight: None,
            font_flags: FontFlags::default(),
            is_bold: false,
            is_italic: false,
            rotation: RotationDeg::ZERO,
            fill_color: mark.color,
            stroke_color: None,
            render_mode: TextRenderMode::Fill,
            paint_order: mark.paint_order,
            has_unicode_map_error: false,
            is_generated: true,
            char_count: 1,
            symbol_ends: vec![mark.bbox.right.0],
            glyph_boxes: vec![mark.bbox],
            followed_by_space: false,
            ends_with_pdf_hyphen: false,
        });
    }
}

/// A filled check has a low central elbow, a short left arm and a long
/// ascending right arm. Bounding boxes alone cannot distinguish it from art.
pub(super) fn collect_filled(
    paths: &[SubpathRecord],
    clip: ClipRegion,
    geometry: &PageGeometry,
    style: PathDrawStyle,
    marks: &mut Vec<VectorMark>,
) {
    if !style.filled || style.stroked {
        return;
    }
    for path in paths {
        let bbox = path.bbox;
        let w = bbox.width().0;
        let h = bbox.height().0;
        if !path.closed
            || !(6..=24).contains(&path.points.len())
            || !(3.0..=24.0).contains(&w)
            || !(3.0..=24.0).contains(&h)
            || !(0.7..=1.5).contains(&(w / h))
            || !clip
                .apply_bbox(bbox)
                .is_some_and(|b| bbox.intersection_percent(b) > 0.95)
        {
            continue;
        }
        let mut storage = [(0.0_f32, 0.0_f32); 24];
        for (slot, &(x, y)) in storage.iter_mut().zip(&path.points) {
            let p = geometry.map_point(x, y);
            *slot = ((p.0.0 - bbox.left.0) / w, (p.1.0 - bbox.bottom.0) / h);
        }
        let points = &storage[..path.points.len()];
        let bottom = points.iter().min_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
        let left = points.iter().min_by(|a, b| a.0.total_cmp(&b.0)).unwrap();
        let top = points.iter().max_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
        if !(0.25..=0.6).contains(&bottom.0)
            || !(0.3..=0.7).contains(&left.1)
            || top.0 < 0.75
            || points
                .iter()
                .any(|p| p.0 > 0.8 && p.1 < 0.55 || p.0 < 0.2 && p.1 > 0.8)
        {
            continue;
        }
        let area = points
            .iter()
            .zip(points.iter().cycle().skip(1))
            .take(points.len())
            .map(|(a, b)| a.0 * b.1 - b.0 * a.1)
            .sum::<f32>()
            .abs()
            * 0.5;
        if !(0.05..=0.4).contains(&area) {
            continue;
        }
        marks.push(VectorMark {
            bbox,
            kind: MarkKind::Check,
            color: style.fill_color,
            paint_order: style.paint_order,
        });
    }
}
