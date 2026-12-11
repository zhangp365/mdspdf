use super::{ClipRegion, PageGeometry, PathDrawStyle, SubpathRecord};
use crate::model::{BBox, FillRule, LineOrientation, Pt, VectorLine};

const MAX_RULE_THICKNESS: f32 = 3.0;
const MIN_RULE_LENGTH: f32 = 12.0;
const EDGE_EPS: f32 = 0.05;

#[derive(Clone, Copy)]
struct OutlineEdge {
    axis: f32,
    lo: f32,
    hi: f32,
    forward: bool,
}

/// Some producers fill the outline of an entire ruled form, including rounded
/// corners, instead of stroking its rules. Recover only thin, filled strips
/// bounded by opposing parallel edges; a solid panel is not a grid.
pub(super) fn recover(
    paths: &[SubpathRecord],
    clip: ClipRegion,
    geometry: &PageGeometry,
    style: PathDrawStyle,
    lines: &mut Vec<VectorLine>,
) {
    let Some(bounds) = paths.iter().map(|p| p.bbox).reduce(BBox::union) else {
        return;
    };
    // Preserve the existing polygonal-frame interpretation. Rounded frames and
    // narrow compound strips lose their rules in that representation.
    if bounds.width().0 >= 40.0 && bounds.height().0 >= 40.0 && !paths.iter().any(|p| p.has_curve) {
        return;
    }
    let mut horizontal = Vec::new();
    let mut vertical = Vec::new();
    for path in paths {
        if path.points.len() < 4 {
            continue;
        }
        for (a, b) in path
            .points
            .iter()
            .zip(path.points.iter().cycle().skip(1))
            .take(path.points.len())
        {
            let a = geometry.map_point(a.0, a.1);
            let b = geometry.map_point(b.0, b.1);
            let dx = b.0.0 - a.0.0;
            let dy = b.1.0 - a.1.0;
            if dy.abs() <= EDGE_EPS && dx.abs() >= MIN_RULE_LENGTH {
                horizontal.push(OutlineEdge {
                    axis: (a.1.0 + b.1.0) * 0.5,
                    lo: a.0.0.min(b.0.0),
                    hi: a.0.0.max(b.0.0),
                    forward: dx > 0.0,
                });
            } else if dx.abs() <= EDGE_EPS && dy.abs() >= MIN_RULE_LENGTH {
                vertical.push(OutlineEdge {
                    axis: (a.0.0 + b.0.0) * 0.5,
                    lo: a.1.0.min(b.1.0),
                    hi: a.1.0.max(b.1.0),
                    forward: dy > 0.0,
                });
            }
        }
    }
    for (edges, orientation) in [
        (&mut horizontal, LineOrientation::Horizontal),
        (&mut vertical, LineOrientation::Vertical),
    ] {
        edges.sort_by(|a, b| a.axis.total_cmp(&b.axis).then(a.lo.total_cmp(&b.lo)));
        for (i, edge) in edges.iter().enumerate() {
            for other in &edges[i + 1..] {
                let thickness = other.axis - edge.axis;
                if thickness > MAX_RULE_THICKNESS {
                    break;
                }
                if thickness < EDGE_EPS || edge.forward == other.forward {
                    continue;
                }
                let lo = edge.lo.max(other.lo);
                let hi = edge.hi.min(other.hi);
                if hi - lo < MIN_RULE_LENGTH || hi - lo < thickness * 12.0 {
                    continue;
                }
                // Opposing contours may enclose an empty slit. Check the fill
                // at the strip midpoint using the path's actual winding rule.
                let axis = (edge.axis + other.axis) * 0.5;
                let (x, y) = match orientation {
                    LineOrientation::Horizontal => ((lo + hi) * 0.5, axis),
                    LineOrientation::Vertical => (axis, (lo + hi) * 0.5),
                };
                if !contains_fill(paths, geometry, style.fill_rule, x, y) {
                    continue;
                }
                let bbox = match orientation {
                    LineOrientation::Horizontal => BBox::new(lo, edge.axis, hi, other.axis),
                    LineOrientation::Vertical => BBox::new(edge.axis, lo, other.axis, hi),
                };
                let Some(bbox) = clip.apply_bbox(bbox) else {
                    continue;
                };
                let (start, end) = match orientation {
                    LineOrientation::Horizontal => ((bbox.left, Pt(axis)), (bbox.right, Pt(axis))),
                    LineOrientation::Vertical => ((Pt(axis), bbox.bottom), (Pt(axis), bbox.top)),
                };
                lines.push(VectorLine {
                    start,
                    end,
                    thickness: Pt(thickness),
                    orientation,
                    color: style.fill_color,
                    is_dashed: false,
                    is_stroked: false,
                });
            }
        }
    }
}

fn contains_fill(
    paths: &[SubpathRecord],
    geometry: &PageGeometry,
    rule: FillRule,
    x: f32,
    y: f32,
) -> bool {
    let mut winding: i32 = 0;
    for path in paths {
        for (a, b) in path
            .points
            .iter()
            .zip(path.points.iter().cycle().skip(1))
            .take(path.points.len())
        {
            let a = geometry.map_point(a.0, a.1);
            let b = geometry.map_point(b.0, b.1);
            if (a.1.0 > y) != (b.1.0 > y) {
                let intersection = a.0.0 + (y - a.1.0) * (b.0.0 - a.0.0) / (b.1.0 - a.1.0);
                if intersection > x {
                    winding += if b.1.0 > a.1.0 { 1 } else { -1 };
                }
            }
        }
    }
    match rule {
        FillRule::Winding => winding != 0,
        FillRule::EvenOdd => winding.abs() % 2 == 1,
    }
}
