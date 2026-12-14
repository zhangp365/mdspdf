use crate::layout::caption;
use crate::model::{BBox, FilledRect, Rgba, StyledSpan, Table, is_pdf_whitespace};

const AXIS_TICK_X_TOL: f32 = 6.0;
const X_AXIS_BAND_BELOW: f32 = 24.0;
const Y_AXIS_BAND_LEFT: f32 = 38.0;
const FIG_CAPTION_GAP: f32 = 55.0;

pub(crate) fn looks_like_chart_plot_grid(
    table: &Table,
    spans: &[StyledSpan],
    rects: &[FilledRect],
    line_arts: &[BBox],
) -> bool {
    if table.is_one_cell_table() || table.row_count() == 0 || table.col_count() == 0 {
        return false;
    }
    let has_x_ticks = has_x_axis_ticks(table, spans);
    let has_y_ticks = has_y_axis_ticks(table, spans);
    let has_axis_ticks = has_x_ticks || has_y_ticks;
    let has_fig_cap = has_nearby_figure_caption(table.bbox, spans);
    let profile = inspect_grid_content(table, spans, line_arts);

    if has_axis_ticks
        && (profile.occupied_ratio < 0.6
            || profile.empty_cols >= 1
            || profile.empty_rows >= 1
            || has_fig_cap
            || profile.split_ratio >= 0.25
            || profile.inside_line_arts >= 1)
    {
        return true;
    }
    if has_fig_cap
        && profile.occupied_ratio < 0.55
        && (profile.empty_cols >= 1 || profile.empty_rows >= 1)
        && (profile.text_area_ratio < 0.45 || profile.inside_line_arts >= 1)
    {
        return true;
    }
    has_chart_bar_rects(table.bbox, rects) && (profile.occupied_ratio < 0.55 || profile.all_numeric)
}

pub(crate) fn has_chart_bar_rects(table_bbox: BBox, rects: &[FilledRect]) -> bool {
    let table_w = table_bbox.width().0;
    if table_w <= 0.0 || rects.is_empty() {
        return false;
    }
    let top_pad = if table_bbox.height().0 < 60.0 {
        70.0
    } else {
        30.0
    };
    let expanded = BBox::new(
        table_bbox.left.0 - 8.0,
        table_bbox.bottom.0 - 30.0,
        table_bbox.right.0 + 8.0,
        table_bbox.top.0 + top_pad,
    );
    let mut stacks: Vec<(f32, f32, f32, bool)> = Vec::new();
    for rect in rects {
        if rect.color_uncertain
            || rect.fill_color.is_transparent()
            || is_near_white(rect.fill_color)
            || is_light_neutral_gray(rect.fill_color)
        {
            continue;
        }
        let w = rect.bbox.width().0;
        let h = rect.bbox.height().0;
        if w < 3.0 || w > table_w * 0.22 || h < 3.0 || !rect.bbox.overlaps(expanded) {
            continue;
        }
        let cx = rect.bbox.center().0.0;
        if let Some(slot) = stacks.iter_mut().find(|s| (s.0 - cx).abs() < w.max(6.0)) {
            slot.1 = slot.1.max(w);
            slot.2 += h;
            slot.3 = true;
        } else {
            stacks.push((cx, w, h, false));
        }
    }
    stacks
        .iter()
        .filter(|&&(_, w, total_h, stacked)| {
            (total_h >= 18.0 && total_h > w * 1.1) || (stacked && total_h >= 14.0)
        })
        .count()
        >= 3
}

pub(crate) fn has_chart_area_polygons(table_bbox: BBox, rects: &[FilledRect]) -> bool {
    let table_area = table_bbox.area();
    if table_area <= 0.0 || rects.is_empty() {
        return false;
    }
    let top_pad = if table_bbox.height().0 < 60.0 {
        70.0
    } else {
        12.0
    };
    let probe = BBox::new(
        table_bbox.left.0 - 8.0,
        table_bbox.bottom.0 - 12.0,
        table_bbox.right.0 + 8.0,
        table_bbox.top.0 + top_pad,
    );
    let mut distinct_boxes: Vec<BBox> = Vec::new();
    for rect in rects {
        if rect.is_exact_rect
            || rect.color_uncertain
            || rect.fill_color.is_transparent()
            || is_near_white(rect.fill_color)
            || is_light_neutral_gray(rect.fill_color)
        {
            continue;
        }
        let w = rect.bbox.width().0;
        let h = rect.bbox.height().0;
        if w < 8.0 || h < 6.0 || !rect.bbox.overlaps(probe) {
            continue;
        }
        if rect.bbox.area() >= table_area * 0.7 && table_bbox.intersection_percent(rect.bbox) > 0.85
        {
            continue;
        }
        if !distinct_boxes.iter().any(|b| b.is_close_to(rect.bbox, 2.0)) {
            distinct_boxes.push(rect.bbox);
            if distinct_boxes.len() >= 3 {
                return true;
            }
        }
    }
    false
}

pub(crate) fn has_nearby_figure_caption(target: BBox, spans: &[StyledSpan]) -> bool {
    let mut candidates: Vec<&StyledSpan> = spans
        .iter()
        .filter(|s| {
            if s.is_empty() || s.is_whitespace_only() {
                return false;
            }
            let h_overlap =
                s.bbox.right.0 > target.left.0 - 30.0 && s.bbox.left.0 < target.right.0 + 30.0;
            if !h_overlap {
                return false;
            }
            let above = s.bbox.bottom.0 >= target.top.0 - 2.0
                && s.bbox.bottom.0 <= target.top.0 + FIG_CAPTION_GAP;
            let below = s.bbox.top.0 <= target.bottom.0 + 2.0
                && s.bbox.top.0 >= target.bottom.0 - FIG_CAPTION_GAP;
            above || below
        })
        .collect();
    if candidates.is_empty() {
        return false;
    }
    candidates.sort_by(|a, b| {
        b.baseline
            .0
            .total_cmp(&a.baseline.0)
            .then_with(|| a.bbox.left.0.total_cmp(&b.bbox.left.0))
    });
    let mut lines: Vec<(f32, f32, Vec<&StyledSpan>)> = Vec::new();
    for span in candidates {
        if let Some(last) = lines.last_mut()
            && (last.0 - span.baseline.0).abs() <= last.1.min(span.font_size.0).max(4.0) * 0.55
        {
            last.2.push(span);
        } else {
            lines.push((span.baseline.0, span.font_size.0, vec![span]));
        }
    }
    for (_, _, mut row) in lines {
        row.sort_by(|a, b| a.bbox.left.0.total_cmp(&b.bbox.left.0));
        let text = join_line_spans(&row);
        if caption::is_figure_caption_text(text.trim()) {
            return true;
        }
    }
    false
}

fn join_line_spans(spans: &[&StyledSpan]) -> String {
    let mut out = String::new();
    let mut prev_right: Option<f32> = None;
    for span in spans {
        if let Some(pr) = prev_right
            && span.bbox.left.0 - pr > span.font_size.0 * 0.2
            && !out.ends_with(' ')
            && !span.text.starts_with(' ')
        {
            out.push(' ');
        }
        out.push_str(&span.text);
        prev_right = Some(span.bbox.right.0);
    }
    out
}

fn has_x_axis_ticks(table: &Table, spans: &[StyledSpan]) -> bool {
    if table.x_coords.len() < 3 {
        return false;
    }
    let mut matched_grid_xs: Vec<usize> = Vec::new();
    for span in spans {
        let trimmed = span.text.trim();
        if trimmed.is_empty() || trimmed.chars().count() > 10 || !looks_like_tick_token(trimmed) {
            continue;
        }
        let (cx, cy) = span.bbox.center();
        if cy.0 > table.bbox.bottom.0 + 2.0
            || cy.0 < table.bbox.bottom.0 - X_AXIS_BAND_BELOW
            || cx.0 < table.bbox.left.0 - 8.0
            || cx.0 > table.bbox.right.0 + 8.0
        {
            continue;
        }
        if let Some((idx, _)) = table
            .x_coords
            .iter()
            .enumerate()
            .find(|(_, x)| (**x - cx.0).abs() <= AXIS_TICK_X_TOL)
            && !matched_grid_xs.contains(&idx)
        {
            matched_grid_xs.push(idx);
        }
    }
    matched_grid_xs.len() >= 3
}

fn has_y_axis_ticks(table: &Table, spans: &[StyledSpan]) -> bool {
    let mut tick_ys: Vec<f32> = Vec::new();
    for span in spans {
        let trimmed = span.text.trim();
        if trimmed.is_empty() || trimmed.chars().count() > 10 || !looks_like_tick_token(trimmed) {
            continue;
        }
        let (cx, cy) = span.bbox.center();
        if span.bbox.right.0 > table.bbox.left.0 + 2.0
            || cx.0 < table.bbox.left.0 - Y_AXIS_BAND_LEFT
            || cy.0 < table.bbox.bottom.0 - 8.0
            || cy.0 > table.bbox.top.0 + 8.0
        {
            continue;
        }
        if !tick_ys.iter().any(|&y| (y - cy.0).abs() < 8.0) {
            tick_ys.push(cy.0);
        }
    }
    tick_ys.len() >= 3
}

fn looks_like_tick_token(text: &str) -> bool {
    let mut has_digit = false;
    for ch in text.chars() {
        if is_pdf_whitespace(ch) {
            continue;
        }
        if ch.is_ascii_digit() || ('\u{FF10}'..='\u{FF19}').contains(&ch) {
            has_digit = true;
        } else if !matches!(
            ch,
            '.' | ',' | '-' | '−' | '+' | '%' | 'e' | 'E' | '^' | '$' | '€' | '£' | '¥'
        ) {
            return false;
        }
    }
    has_digit
}

struct GridContentProfile {
    occupied_ratio: f32,
    empty_cols: usize,
    empty_rows: usize,
    split_ratio: f32,
    text_area_ratio: f32,
    inside_line_arts: usize,
    all_numeric: bool,
}

fn inspect_grid_content(
    table: &Table,
    spans: &[StyledSpan],
    line_arts: &[BBox],
) -> GridContentProfile {
    let row_count = table.row_count();
    let col_count = table.col_count();
    let mut cell_hit = vec![false; table.cells.len()];
    let mut row_hit = vec![false; row_count];
    let mut col_hit = vec![false; col_count];
    let mut inside_spans = 0usize;
    let mut split_spans = 0usize;
    let mut non_numeric_spans = 0usize;
    let mut text_union: Option<BBox> = None;

    for span in spans {
        if span.is_empty() || span.is_whitespace_only() {
            continue;
        }
        if span.bbox.intersection_percent(table.bbox) <= 0.5 {
            continue;
        }
        inside_spans += 1;
        text_union = Some(text_union.map_or(span.bbox, |acc| acc.union(span.bbox)));
        if !looks_like_tick_token(span.text.trim()) {
            non_numeric_spans += 1;
        }
        if span_crosses_internal_v_line(span.bbox, &table.x_coords) {
            split_spans += 1;
        }
        mark_hit_cells(table, span.bbox, &mut cell_hit, &mut row_hit, &mut col_hit);
    }
    let occupied_cells = cell_hit.iter().filter(|&&h| h).count();
    let total_cells = table.cells.len().max(1);
    let inside_line_arts = line_arts
        .iter()
        .filter(|&&b| !b.is_close_to(table.bbox, 1.0) && b.intersection_percent(table.bbox) > 0.6)
        .count();
    let table_area = table.bbox.area().max(1.0);
    let text_area_ratio = text_union.map_or(0.0, |b| b.area() / table_area);
    GridContentProfile {
        occupied_ratio: occupied_cells as f32 / total_cells as f32,
        empty_cols: col_hit.iter().filter(|&&h| !h).count(),
        empty_rows: row_hit.iter().filter(|&&h| !h).count(),
        split_ratio: if inside_spans > 0 {
            split_spans as f32 / inside_spans as f32
        } else {
            0.0
        },
        text_area_ratio,
        inside_line_arts,
        all_numeric: inside_spans > 0 && non_numeric_spans == 0,
    }
}

fn span_crosses_internal_v_line(bbox: BBox, x_coords: &[f32]) -> bool {
    if x_coords.len() <= 2 {
        return false;
    }
    x_coords[1..x_coords.len() - 1]
        .iter()
        .any(|&x| bbox.left.0 < x - 1.5 && bbox.right.0 > x + 1.5)
}

fn mark_hit_cells(
    table: &Table,
    bbox: BBox,
    cell_hit: &mut [bool],
    row_hit: &mut [bool],
    col_hit: &mut [bool],
) {
    for (idx, cell) in table.cells.iter().enumerate() {
        if cell.bbox.contains_center_of(bbox) || bbox.intersection_percent(cell.bbox) > 0.3 {
            cell_hit[idx] = true;
            for r in cell.row..cell.row + cell.row_span {
                if let Some(slot) = row_hit.get_mut(r) {
                    *slot = true;
                }
            }
            for c in cell.col..cell.col + cell.col_span {
                if let Some(slot) = col_hit.get_mut(c) {
                    *slot = true;
                }
            }
        }
    }
}

fn is_near_white(color: Rgba) -> bool {
    color.r >= 248 && color.g >= 248 && color.b >= 248
}

fn is_light_neutral_gray(color: Rgba) -> bool {
    let min_c = color.r.min(color.g).min(color.b);
    let max_c = color.r.max(color.g).max(color.b);
    min_c >= 224 && max_c.saturating_sub(min_c) <= 8
}
