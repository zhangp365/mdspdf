use super::GridWalls;
use crate::model::{BBox, StyledSpan};

// Some grouped headers omit the horizontal rule above their leaf labels. A
// divider starting at that boundary forms a geometric T, so wall-only merging
// produces an invalid L-shaped cell. Recover only the first header tier, with
// a textual group label, populated leaves and persistent body dividers.
pub(super) fn complete_open_group_header(
    walls: &mut GridWalls,
    xs: &[f32],
    ys: &[f32],
    spans: &[StyledSpan],
) -> bool {
    if ys.len() < 5 || xs.len() < 4 || spans.is_empty() {
        return false;
    }
    let cols = xs.len() - 1;
    let mut changed = false;
    let mut start = 0;
    while start < cols {
        let end = (start..cols)
            .find(|&col| col + 1 == cols || walls.has_right[0][col])
            .map_or(cols, |col| col + 1);
        if end - start >= 2
            && walls.has_top_outer[start..end].iter().all(|&v| v)
            && walls.has_bottom[0][start..end].iter().all(|&v| !v)
            && walls.has_bottom[1][start..end].iter().all(|&v| v)
            && walls.has_right[1..]
                .iter()
                .all(|row| row[start..end - 1].iter().all(|&v| v))
        {
            let group = BBox::new(xs[start], ys[1], xs[end], ys[0]);
            let mut chars = 0;
            let mut has_label = false;
            for span in spans.iter().filter(|s| group.contains_center_of(s.bbox)) {
                has_label |= span.text.chars().any(char::is_alphabetic);
                chars += span.text.chars().count();
            }
            let leaves_populated = (start..end).all(|col| {
                let leaf = BBox::new(xs[col], ys[2], xs[col + 1], ys[1]);
                spans.iter().any(|s| {
                    leaf.contains_center_of(s.bbox) && s.text.chars().any(char::is_alphanumeric)
                })
            });
            if has_label && chars <= 64 && leaves_populated {
                walls.has_bottom[0][start..end].fill(true);
                changed = true;
            }
        }
        start = end;
    }
    changed
}
