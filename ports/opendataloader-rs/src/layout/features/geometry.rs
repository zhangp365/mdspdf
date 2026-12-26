use crate::{
    layout::filter::FilteredPage,
    model::{BBox, FilledRect, LineOrientation, VectorLine},
};

const CAD_LARGE_SHEET_MIN_LONG_SIDE_PT: f32 = 1100.0;
const CAD_LARGE_SHEET_MIN_SHORT_SIDE_PT: f32 = 800.0;
const CAD_LARGE_SHEET_MIN_AREA_PT2: f32 = 1_200_000.0;
const CAD_EXTREME_LINE_COUNT: usize = 1500;
const CAD_HARD_LINE_LIMIT: usize = 5000;
const CAD_REGULAR_GRID_MAX_AXES: usize = 160;
const CAD_REGULAR_GRID_MAX_LINE_ARTS: usize = 150;
const CAD_LARGE_SHEET_VECTOR_THRESHOLD: usize = 300;
const MIN_FRAME_WIDTH: f32 = 140.0;
const MIN_FRAME_HEIGHT: f32 = 95.0;

pub(crate) fn is_cad_blueprint_page(filtered: &FilteredPage) -> bool {
    let w = filtered.page_box.width().0;
    let h = filtered.page_box.height().0;
    let long_side = w.max(h);
    let short_side = w.min(h);
    let area = w * h;
    if filtered.lines.len() >= CAD_EXTREME_LINE_COUNT && !is_dense_regular_table_lines(filtered) {
        return true;
    }
    let is_large_format = long_side >= CAD_LARGE_SHEET_MIN_LONG_SIDE_PT
        && short_side >= CAD_LARGE_SHEET_MIN_SHORT_SIDE_PT
        && area >= CAD_LARGE_SHEET_MIN_AREA_PT2;
    if !is_large_format {
        return false;
    }
    filtered.lines.len() + filtered.line_arts.len() >= CAD_LARGE_SHEET_VECTOR_THRESHOLD
}

fn is_dense_regular_table_lines(filtered: &FilteredPage) -> bool {
    if filtered.lines.len() >= CAD_HARD_LINE_LIMIT
        || filtered.line_arts.len() >= CAD_REGULAR_GRID_MAX_LINE_ARTS
    {
        return false;
    }
    let mut axes: Vec<(bool, i32)> = filtered
        .lines
        .iter()
        .map(|l| {
            let b = l.bbox();
            let is_h = l.orientation == LineOrientation::Horizontal;
            let coord = if is_h { b.center().1.0 } else { b.center().0.0 };
            (is_h, (coord * 0.5).round() as i32)
        })
        .collect();
    axes.sort_unstable();
    axes.dedup();
    axes.len() <= CAD_REGULAR_GRID_MAX_AXES
}

pub(crate) fn coalesce_adjacent_same_color_rects(rects: &[FilledRect]) -> Vec<FilledRect> {
    let mut exact: Vec<FilledRect> = Vec::new();
    let mut others: Vec<FilledRect> = Vec::new();
    for rect in rects {
        if rect.is_exact_rect && !rect.color_uncertain && !rect.fill_color.is_transparent() {
            exact.push(rect.clone());
        } else {
            others.push(rect.clone());
        }
    }
    let h_merged = coalesce_rects_pass(exact, true);
    let mut v_merged = coalesce_rects_pass(h_merged, false);
    v_merged.extend(others);
    v_merged
}

fn coalesce_rects_pass(mut rects: Vec<FilledRect>, horizontal: bool) -> Vec<FilledRect> {
    if rects.len() < 2 {
        return rects;
    }
    if horizontal {
        rects.sort_by(|a, b| {
            b.bbox
                .top
                .0
                .total_cmp(&a.bbox.top.0)
                .then_with(|| a.bbox.left.0.total_cmp(&b.bbox.left.0))
        });
    } else {
        rects.sort_by(|a, b| {
            a.bbox
                .left
                .0
                .total_cmp(&b.bbox.left.0)
                .then_with(|| b.bbox.top.0.total_cmp(&a.bbox.top.0))
        });
    }
    let mut out: Vec<FilledRect> = Vec::with_capacity(rects.len());
    for rect in rects {
        if let Some(target) = out
            .iter_mut()
            .rev()
            .find(|prev| can_coalesce_rects(prev, &rect, horizontal))
        {
            target.bbox = target.bbox.union(rect.bbox);
            continue;
        }
        out.push(rect);
    }
    out
}

fn can_coalesce_rects(a: &FilledRect, b: &FilledRect, horizontal: bool) -> bool {
    if !a.fill_color.is_near(b.fill_color, 12) {
        return false;
    }
    if horizontal {
        (a.bbox.top.0 - b.bbox.top.0).abs() <= 1.5
            && (a.bbox.bottom.0 - b.bbox.bottom.0).abs() <= 1.5
            && b.bbox.left.0 <= a.bbox.right.0 + 1.5
            && a.bbox.left.0 <= b.bbox.right.0 + 1.5
    } else {
        (a.bbox.left.0 - b.bbox.left.0).abs() <= 1.5
            && (a.bbox.right.0 - b.bbox.right.0).abs() <= 1.5
            && a.bbox.bottom.0 <= b.bbox.top.0 + 1.5
            && b.bbox.bottom.0 <= a.bbox.top.0 + 1.5
    }
}

pub(crate) fn detect_rect_frames(lines: &[VectorLine]) -> Vec<BBox> {
    let mut horizontals: Vec<VectorLine> = Vec::new();
    let mut verticals: Vec<VectorLine> = Vec::new();
    for &line in lines {
        match line.orientation {
            LineOrientation::Horizontal if line.length().0 >= MIN_FRAME_WIDTH => {
                horizontals.push(line);
            }
            LineOrientation::Vertical if line.length().0 >= MIN_FRAME_HEIGHT => {
                verticals.push(line);
            }
            _ => {}
        }
    }
    let mut frames = Vec::new();
    for (i, top) in horizontals.iter().enumerate() {
        let top_y = top.start.1.0;
        let x0 = top.start.0.0.min(top.end.0.0);
        let x1 = top.start.0.0.max(top.end.0.0);
        for bot in horizontals.iter().skip(i + 1) {
            let bot_y = bot.start.1.0;
            let bx0 = bot.start.0.0.min(bot.end.0.0);
            let bx1 = bot.start.0.0.max(bot.end.0.0);
            let (y_lo, y_hi) = if bot_y < top_y {
                (bot_y, top_y)
            } else {
                (top_y, bot_y)
            };
            if y_hi - y_lo < MIN_FRAME_HEIGHT || (x0 - bx0).abs() > 4.0 || (x1 - bx1).abs() > 4.0 {
                continue;
            }
            let has_left = has_vertical_side(&verticals, x0, y_lo, y_hi);
            let has_right = has_vertical_side(&verticals, x1, y_lo, y_hi);
            if has_left && has_right {
                frames.push(BBox::new(x0.min(bx0), y_lo, x1.max(bx1), y_hi));
            }
        }
    }
    frames
}

fn has_vertical_side(verticals: &[VectorLine], x: f32, y_lo: f32, y_hi: f32) -> bool {
    verticals.iter().any(|v| {
        let vx = v.start.0.0;
        let vy0 = v.start.1.0.min(v.end.1.0);
        let vy1 = v.start.1.0.max(v.end.1.0);
        (vx - x).abs() <= 4.0 && vy0 <= y_lo + 4.0 && vy1 >= y_hi - 4.0
    })
}
