pub(crate) use crate::layout::features::coalesce_adjacent_same_color_rects;
use crate::layout::{
    caption,
    color::{is_light_neutral_gray, is_near_white},
    features::CaptionAnchor,
};
use crate::model::{BBox, FilledRect, ImageBox, StyledSpan, Table, VectorLine, is_pdf_whitespace};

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
    let coalesced = coalesce_adjacent_same_color_rects(rects);
    looks_like_chart_plot_grid_with_coalesced(table, spans, rects, &coalesced, line_arts, &[])
}

pub(crate) fn looks_like_chart_plot_grid_with_coalesced(
    table: &Table,
    spans: &[StyledSpan],
    rects: &[FilledRect],
    coalesced_rects: &[FilledRect],
    line_arts: &[BBox],
    caption_anchors: &[CaptionAnchor],
) -> bool {
    if table.is_one_cell_table() || table.row_count() == 0 || table.col_count() == 0 {
        return false;
    }
    if is_checkmark_matrix(table, spans) {
        return false;
    }
    if has_clipped_diagram_labels(table, spans) {
        return true;
    }
    let has_axis_ticks = has_x_axis_ticks(table, spans) || has_y_axis_ticks(table, spans);
    let has_fig_cap = has_nearby_figure_caption(table.bbox, spans);
    let profile = inspect_grid_content(table, spans, line_arts);
    let has_bars_or_area = has_chart_bar_rects_with_coalesced(table.bbox, coalesced_rects)
        || has_chart_area_polygons(table.bbox, rects);

    if !has_fig_cap
        && !has_bars_or_area
        && profile.inside_line_arts == 0
        && has_nearby_table_caption(table.bbox, spans)
    {
        return false;
    }

    if looks_like_framed_plot_panel_grid(table, spans, line_arts, &profile, caption_anchors)
        || has_internal_chart_axis_profile(table, spans, &profile)
        || (has_fig_cap && looks_like_ic_pinout_diagram(table, spans))
    {
        return true;
    }
    if has_axis_ticks
        && (profile.occupied_ratio < 0.6
            || profile.empty_cols >= 1
            || profile.empty_rows >= 1
            || profile.all_numeric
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
    has_bars_or_area && (profile.occupied_ratio < 0.55 || profile.all_numeric)
}

/// Grid fragments in drawings often cut through nearby labels rather than
/// enclosing records. Two alphabetic labels crossing the outer walls are strong
/// evidence that those walls belong to a drawing, unless a table caption proves
/// that this is a separately identified data region.
fn has_clipped_diagram_labels(table: &Table, spans: &[StyledSpan]) -> bool {
    if table.col_count() > 4 || has_nearby_table_caption(table.bbox, spans) {
        return false;
    }
    let b = table.bbox;
    let mut clipped = 0;
    let mut has_word = false;
    for s in spans {
        let sb = s.bbox;
        let y = sb.center().1.0;
        if y >= b.bottom.0
            && y <= b.top.0
            && sb.right.0.min(b.right.0) - sb.left.0.max(b.left.0) > 1.5
            && (sb.left.0 < b.left.0 - 1.5 || sb.right.0 > b.right.0 + 1.5)
            && s.text.chars().filter(|c| c.is_alphanumeric()).count() >= 3
            && s.text.chars().any(char::is_alphabetic)
        {
            clipped += 1;
            has_word |= s.text.chars().filter(|c| c.is_alphabetic()).count() >= 3;
            if clipped >= 2 && has_word {
                return true;
            }
        }
    }
    false
}

pub(crate) fn looks_like_ic_pinout_diagram(table: &Table, spans: &[StyledSpan]) -> bool {
    if table.row_count() < 4 || table.col_count() < 4 {
        return false;
    }
    let mut asc_cols = Vec::new();
    let mut desc_cols = Vec::new();
    for col in 0..table.col_count() {
        let vals = collect_col_integer_sequence(table, col, spans);
        if vals.len() >= 4 && vals.len() * 10 >= table.row_count() * 7 {
            if vals.windows(2).all(|w| w[1] == w[0] + 1) {
                asc_cols.push((col, vals[0], *vals.last().unwrap()));
            } else if vals.windows(2).all(|w| w[0] == w[1] + 1) {
                desc_cols.push((col, vals[0], *vals.last().unwrap()));
            }
        }
    }
    asc_cols.iter().any(|&(ac, a_start, a_end)| {
        desc_cols.iter().any(|&(dc, d_start, d_end)| {
            dc > ac && a_start == 1 && d_end == a_end + 1 && d_start == a_end * 2
        })
    })
}

fn collect_col_integer_sequence(table: &Table, col: usize, spans: &[StyledSpan]) -> Vec<u32> {
    if col + 1 >= table.x_coords.len() {
        return Vec::new();
    }
    let (cl, cr) = (table.x_coords[col], table.x_coords[col + 1]);
    let mut items: Vec<(f32, u32)> = Vec::new();
    for span in spans {
        let t = span.text.trim();
        let (cx, cy) = span.bbox.center();
        if cx.0 >= cl - 2.0
            && cx.0 <= cr + 2.0
            && cy.0 >= table.bbox.bottom.0 - 2.0
            && cy.0 <= table.bbox.top.0 + 2.0
            && let Ok(n) = t.parse::<u32>()
        {
            items.push((cy.0, n));
        }
    }
    items.sort_by(|a, b| b.0.total_cmp(&a.0));
    items.into_iter().map(|(_, n)| n).collect()
}

fn has_internal_chart_axis_profile(
    table: &Table,
    spans: &[StyledSpan],
    profile: &GridContentProfile,
) -> bool {
    if table.row_count() >= 5
        && (2..=4).contains(&table.col_count())
        && (0..table.col_count()).all(|col| column_has_monotonic_axis_ticks(table, col, spans))
        && (has_nearby_figure_caption(table.bbox, spans)
            || table_top_row_has_figure_caption(table, spans))
    {
        return true;
    }
    if table.row_count() < 5
        || table.col_count() < 2
        || profile.occupied_ratio >= 0.72
        || has_multi_column_text_header(table, spans)
    {
        return false;
    }
    let has_tick_col =
        (0..table.col_count()).any(|col| column_has_monotonic_axis_ticks(table, col, spans));
    if !has_tick_col {
        return false;
    }
    let has_bottom_ticks = bottom_row_has_axis_ticks(table, spans);
    has_bottom_ticks
        || profile.inside_line_arts >= 1
        || (table.is_borderless && profile.occupied_ratio < 0.58)
}

fn has_multi_column_text_header(table: &Table, spans: &[StyledSpan]) -> bool {
    let header_rows = table.rows.len().min(2);
    for row in &table.rows[..header_rows] {
        let mut text_cols = 0usize;
        for col in 0..table.col_count() {
            if col + 1 >= table.x_coords.len() {
                break;
            }
            let (cl, cr) = (table.x_coords[col], table.x_coords[col + 1]);
            let has_header_word = spans.iter().any(|sp| {
                if sp.is_whitespace_only() || !row.bbox.contains_center_of(sp.bbox) {
                    return false;
                }
                let (cx, _) = sp.bbox.center();
                if cx.0 < cl - 2.0 || cx.0 > cr + 2.0 {
                    return false;
                }
                let alpha = sp.text.chars().filter(|c| c.is_alphabetic()).count();
                let cjk = sp
                    .text
                    .chars()
                    .filter(|c| matches!(c, '\u{3400}'..='\u{9fff}'))
                    .count();
                alpha >= 3 || cjk >= 2
            });
            if has_header_word {
                text_cols += 1;
            }
        }
        if text_cols >= 3 {
            return true;
        }
    }
    false
}

fn column_has_monotonic_axis_ticks(table: &Table, col: usize, spans: &[StyledSpan]) -> bool {
    if col + 1 >= table.x_coords.len() {
        return false;
    }
    let col_left = table.x_coords[col];
    let col_right = table.x_coords[col + 1];
    let mut ticks: Vec<(f32, f64)> = Vec::new();
    for span in spans {
        let trimmed = span.text.trim();
        if trimmed.is_empty() || trimmed.len() > 10 {
            continue;
        }
        let (cx, cy) = span.bbox.center();
        if cx.0 < col_left - 2.0
            || cx.0 > col_right + 2.0
            || cy.0 < table.bbox.bottom.0 - 2.0
            || cy.0 > table.bbox.top.0 + 2.0
        {
            continue;
        }
        let clean: String = trimmed
            .chars()
            .filter_map(|c| match c {
                ',' | '%' | '$' | '_' => None,
                '−' => Some('-'),
                other => Some(other),
            })
            .collect();
        if let Ok(val) = clean.parse::<f64>()
            && val.is_finite()
        {
            ticks.push((cy.0, val));
        }
    }
    if ticks.len() < 4 {
        return false;
    }
    ticks.sort_by(|a, b| b.0.total_cmp(&a.0));
    let indexed: Vec<(usize, f64)> = ticks
        .into_iter()
        .enumerate()
        .map(|(i, (_, v))| (i, v))
        .collect();
    has_regular_descending_run(&indexed)
}

/// Vertical chart Y-axis ticks decrease from top to bottom (higher values at top).
/// Ascending top-to-bottom integer columns (1, 2, 3, ... or 0, 1, 2, ...) are table
/// row indices or time-series columns, not chart axes.
fn has_regular_descending_run(values: &[(usize, f64)]) -> bool {
    let mut best_run = 1usize;
    let mut cur_run = 1usize;
    let mut prev_step: Option<f64> = None;
    for pair in values.windows(2) {
        let diff = pair[1].1 - pair[0].1;
        if diff >= -1e-6 {
            cur_run = 1;
            prev_step = None;
            continue;
        }
        let consistent = prev_step.is_none_or(|step| {
            diff.signum() == step.signum()
                && ((diff - step).abs() <= step.abs() * 0.15 + 1e-4
                    || (diff - step * 2.0).abs() <= step.abs() * 0.15 + 1e-4)
        });
        if consistent {
            cur_run += 1;
            best_run = best_run.max(cur_run);
            if prev_step.is_none() {
                prev_step = Some(diff);
            }
        } else {
            cur_run = 2;
            prev_step = Some(diff);
        }
    }
    best_run >= 4
}

fn bottom_row_has_axis_ticks(table: &Table, spans: &[StyledSpan]) -> bool {
    let start = table.rows.len().saturating_sub(3);
    table.rows[start..].iter().any(|row| {
        let mut tick_tokens = 0usize;
        for span in spans {
            if span.is_whitespace_only() || !row.bbox.contains_center_of(span.bbox) {
                continue;
            }
            for tok in span.text.split_whitespace() {
                if looks_like_tick_token(tok) {
                    tick_tokens += 1;
                }
            }
        }
        tick_tokens >= 4
    })
}

fn looks_like_framed_plot_panel_grid(
    table: &Table,
    spans: &[StyledSpan],
    line_arts: &[BBox],
    profile: &GridContentProfile,
    caption_anchors: &[CaptionAnchor],
) -> bool {
    if table.col_count() > 4 {
        return false;
    }
    let mut vertical_axis_labels = 0usize;
    // Anchors already join split PDF tokens and reject inline references.
    // Reuse that per-page evidence instead of parsing each fragment as a caption.
    let mut internal_fig_captions = caption_anchors
        .iter()
        .filter(|anchor| {
            anchor.kind == caption::CaptionKind::Figure
                && anchor.bbox.intersection_percent(table.bbox) > 0.5
        })
        .count();
    let mut internal_ticks = 0usize;
    for span in spans {
        let trimmed = span.text.trim();
        if trimmed.is_empty() || span.bbox.intersection_percent(table.bbox) <= 0.5 {
            continue;
        }
        let rot = span.rotation.0.rem_euclid(180.0);
        if (rot - 90.0).abs() <= 10.0 && trimmed.chars().filter(|c| c.is_alphabetic()).count() >= 3
        {
            vertical_axis_labels += 1;
        }
        if caption::is_figure_caption_text(trimmed) {
            internal_fig_captions += 1;
        }
        if looks_like_tick_token(trimmed) {
            internal_ticks += 1;
        }
    }
    let has_plot_art = profile.inside_line_arts >= 1
        || line_arts
            .iter()
            .any(|&b| !b.is_close_to(table.bbox, 2.0) && b.intersection_percent(table.bbox) > 0.4);
    // Revision/action tables can refer to figures inside their prose cells.
    // Inline references do not turn a dense, labelled data grid into plots.
    if vertical_axis_labels == 0
        && profile.occupied_ratio >= 0.75
        && has_multi_column_text_header(table, spans)
    {
        return false;
    }
    if table.row_count() <= 2 {
        return (vertical_axis_labels >= 1
            && (internal_fig_captions >= 1 || internal_ticks >= 4 || has_plot_art))
            || (internal_fig_captions >= 1 && internal_ticks >= 4);
    }
    (internal_fig_captions >= 1
        && (internal_ticks >= 4 || vertical_axis_labels >= 1 || has_plot_art))
        || (vertical_axis_labels >= 2 && internal_ticks >= 8 && has_plot_art)
}

fn is_checkmark_matrix(table: &Table, spans: &[StyledSpan]) -> bool {
    if table.col_count() < 3 || table.row_count() < 3 {
        return false;
    }
    let mut rows = vec![false; table.row_count()];
    let mut checks = 0;
    for span in spans.iter().filter(|s| is_checkmark_cell(&s.text)) {
        if let Some(cell) = table
            .cells
            .iter()
            .find(|c| c.bbox.contains_center_of(span.bbox))
        {
            checks += 1;
            rows[cell.row] = true;
        }
    }
    checks >= 3 && rows.iter().filter(|&&hit| hit).count() >= 2
}

pub(crate) fn is_checkmark_cell(text: &str) -> bool {
    let text = text.trim();
    !text.is_empty()
        && text
            .chars()
            .all(|c| matches!(c, '√' | '✓' | '✔' | '☑' | '✗' | '✘'))
}

pub(crate) fn has_chart_bar_rects(table_bbox: BBox, rects: &[FilledRect]) -> bool {
    if rects.is_empty() {
        return false;
    }
    let coalesced = coalesce_adjacent_same_color_rects(rects);
    has_chart_bar_rects_with_coalesced(table_bbox, &coalesced)
}

pub(crate) fn has_chart_bar_rects_with_coalesced(
    table_bbox: BBox,
    coalesced_rects: &[FilledRect],
) -> bool {
    if coalesced_rects.is_empty() {
        return false;
    }
    let filtered = strip_row_aligned_pastel_table_cells(coalesced_rects);
    if filtered.is_empty() {
        return false;
    }
    has_vertical_bar_rects(table_bbox, &filtered) || has_horizontal_bar_rects(table_bbox, &filtered)
}

fn strip_row_aligned_pastel_table_cells(rects: &[FilledRect]) -> Vec<FilledRect> {
    let mut is_table_cell = vec![false; rects.len()];
    let mut row_groups: Vec<Vec<usize>> = Vec::new();
    for (idx, rect) in rects.iter().enumerate() {
        let c = rect.fill_color;
        let h = rect.bbox.height().0;
        if rect.color_uncertain
            || c.is_transparent()
            || is_near_white(c)
            || !(c.r >= 175 && c.g >= 175 && c.b >= 175)
            || !(5.0..=72.0).contains(&h)
        {
            continue;
        }
        if let Some(g) = row_groups.iter_mut().find(|g| {
            let f = &rects[g[0]];
            (f.bbox.top.0 - rect.bbox.top.0).abs() <= 2.5
                && (f.bbox.bottom.0 - rect.bbox.bottom.0).abs() <= 2.5
        }) {
            g.push(idx);
        } else {
            row_groups.push(vec![idx]);
        }
    }
    for g in row_groups {
        if g.len() < 3 {
            continue;
        }
        let mut band = rects[g[0]].bbox;
        for &idx in &g[1..] {
            band = band.union(rects[idx].bbox);
        }
        if band.width().0 >= 120.0 {
            for &idx in &g {
                is_table_cell[idx] = true;
            }
        }
    }
    rects
        .iter()
        .enumerate()
        .filter_map(|(i, r)| (!is_table_cell[i]).then_some(r.clone()))
        .collect()
}

fn has_vertical_bar_rects(table_bbox: BBox, rects: &[FilledRect]) -> bool {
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
        if !is_saturated_chart_fill(rect) {
            continue;
        }
        let w = rect.bbox.width().0;
        let h = rect.bbox.height().0;
        if w < 3.0 || w > table_w * 0.28 || h < 3.0 || !rect.bbox.overlaps(expanded) {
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

fn has_horizontal_bar_rects(table_bbox: BBox, rects: &[FilledRect]) -> bool {
    let table_h = table_bbox.height().0;
    let table_w = table_bbox.width().0;
    if table_h <= 0.0 || table_w <= 0.0 || rects.is_empty() {
        return false;
    }
    let expanded = BBox::new(
        table_bbox.left.0 - 12.0,
        table_bbox.bottom.0 - 12.0,
        table_bbox.right.0 + 12.0,
        table_bbox.top.0 + 12.0,
    );
    let mut rows: Vec<(f32, f32, f32, f32, f32)> = Vec::new();
    for rect in rects {
        if !is_saturated_chart_fill(rect) {
            continue;
        }
        let w = rect.bbox.width().0;
        let h = rect.bbox.height().0;
        if h < 3.0 || h > table_h * 0.22 || w < 10.0 || !rect.bbox.overlaps(expanded) {
            continue;
        }
        let cy = rect.bbox.center().1.0;
        if let Some(slot) = rows.iter_mut().find(|r| (r.0 - cy).abs() < h.max(6.0)) {
            slot.1 = slot.1.max(h);
            slot.2 += w;
            slot.3 = slot.3.min(rect.bbox.left.0);
            slot.4 = slot.4.max(rect.bbox.right.0);
        } else {
            rows.push((cy, h, w, rect.bbox.left.0, rect.bbox.right.0));
        }
    }
    let bars: Vec<&(f32, f32, f32, f32, f32)> = rows
        .iter()
        .filter(|&&(_, h, total_w, _, _)| total_w >= 14.0 && total_w > h * 1.15)
        .collect();
    if bars.len() < 3 {
        return false;
    }
    let min_l = bars.iter().map(|b| b.3).fold(f32::INFINITY, f32::min);
    let max_l = bars.iter().map(|b| b.3).fold(f32::NEG_INFINITY, f32::max);
    let min_r = bars.iter().map(|b| b.4).fold(f32::INFINITY, f32::min);
    let max_r = bars.iter().map(|b| b.4).fold(f32::NEG_INFINITY, f32::max);
    let is_uniform_zebra_stripes =
        (max_l - min_l) <= 3.0 && (max_r - min_r) <= 3.0 && (min_r - max_l) >= table_w * 0.65;
    let is_uniform_margin_indents =
        (max_l - min_l) <= 3.0 && (max_r - min_r) <= 3.0 && (max_r - min_l) <= 24.0;
    !is_uniform_zebra_stripes && !is_uniform_margin_indents
}

fn is_saturated_chart_fill(rect: &FilledRect) -> bool {
    !rect.color_uncertain
        && !rect.fill_color.is_transparent()
        && !is_near_white(rect.fill_color)
        && !is_light_neutral_gray(rect.fill_color)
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
        // Filled check marks and other glyph-sized paths are cell content, not areas.
        if w < table_bbox.width().0 * 0.18 && h < table_bbox.height().0 * 0.25 {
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
    nearby_caption_lines(target, spans)
        .iter()
        .any(|text| caption::is_figure_caption_text(text.trim()))
}

pub(crate) fn has_nearby_table_caption(target: BBox, spans: &[StyledSpan]) -> bool {
    nearby_caption_lines(target, spans)
        .iter()
        .any(|text| caption::is_table_caption_text(text.trim()))
}

pub(crate) fn is_framed_chart_region(
    frame: BBox,
    spans: &[StyledSpan],
    rects: &[FilledRect],
    line_arts: &[BBox],
    lines: &[VectorLine],
    images: &[ImageBox],
) -> bool {
    if !has_nearby_figure_caption(frame, spans) || has_nearby_table_caption(frame, spans) {
        return false;
    }
    has_visual_chart_elements(frame, spans, rects, line_arts, lines, images)
}

fn has_visual_chart_elements(
    frame: BBox,
    spans: &[StyledSpan],
    rects: &[FilledRect],
    line_arts: &[BBox],
    lines: &[VectorLine],
    images: &[ImageBox],
) -> bool {
    let frame_area = frame.area().max(1.0);
    let mut colored_shapes = 0usize;
    for rect in rects {
        if !is_saturated_chart_fill(rect) || rect.bbox.intersection_percent(frame) <= 0.6 {
            continue;
        }
        let w = rect.bbox.width().0;
        let h = rect.bbox.height().0;
        if w < 4.0 || h < 4.0 || rect.bbox.area() >= frame_area * 0.85 {
            continue;
        }
        colored_shapes += 1;
        if colored_shapes >= 2 {
            return true;
        }
        if w >= 36.0 && h >= 28.0 && count_chars_inside(rect.bbox, spans) < 20 {
            return true;
        }
    }
    let mut art_count = 0usize;
    for &art in line_arts {
        if art.intersection_percent(frame) > 0.6 && !art.is_close_to(frame, 3.0) {
            art_count += 1;
            if art_count >= 2 || art.width().0 >= 45.0 || art.height().0 >= 45.0 {
                return true;
            }
        }
    }
    let inner_lines = lines
        .iter()
        .filter(|l| {
            let lb = l.bbox();
            lb.intersection_percent(frame) > 0.6
                && !is_frame_edge_or_full_divider(lb, frame)
                && l.length().0 >= 8.0
        })
        .count();
    if inner_lines >= 3 {
        return true;
    }
    images.iter().any(|img| {
        if img.bbox.intersection_percent(frame) <= 0.7 {
            return false;
        }
        let ratio = img.bbox.area() / frame_area;
        (0.06..=0.78).contains(&ratio) && img.bbox.width().0 < frame.width().0 * 0.94
    })
}

fn is_frame_edge_or_full_divider(lb: BBox, frame: BBox) -> bool {
    let is_h = lb.width().0 > lb.height().0 * 4.0;
    let is_v = lb.height().0 > lb.width().0 * 4.0;
    if is_h {
        let on_tb = (lb.center().1.0 - frame.top.0).abs() <= 3.0
            || (lb.center().1.0 - frame.bottom.0).abs() <= 3.0;
        on_tb || lb.width().0 >= frame.width().0 * 0.92
    } else if is_v {
        (lb.center().0.0 - frame.left.0).abs() <= 3.0
            || (lb.center().0.0 - frame.right.0).abs() <= 3.0
    } else {
        false
    }
}

fn count_chars_inside(region: BBox, spans: &[StyledSpan]) -> usize {
    spans
        .iter()
        .filter(|s| s.bbox.intersection_percent(region) > 0.6)
        .map(|s| s.text.chars().filter(|&c| !is_pdf_whitespace(c)).count())
        .sum()
}

fn nearby_caption_lines(target: BBox, spans: &[StyledSpan]) -> Vec<String> {
    let mut candidates: Vec<&StyledSpan> = spans
        .iter()
        .filter(|s| {
            if s.is_empty() || s.is_whitespace_only() {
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
        return Vec::new();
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
    let mut out = Vec::new();
    for (_, _, mut row) in lines {
        row.sort_by(|a, b| a.bbox.left.0.total_cmp(&b.bbox.left.0));
        let mut start = 0usize;
        for i in 1..=row.len() {
            let split = i == row.len()
                || row[i].bbox.left.0 - row[i - 1].bbox.right.0
                    > (row[i].font_size.0.max(row[i - 1].font_size.0) * 4.0).max(36.0);
            if split {
                let seg = &row[start..i];
                let seg_l = seg[0].bbox.left.0;
                let seg_r = seg
                    .iter()
                    .map(|s| s.bbox.right.0)
                    .fold(f32::NEG_INFINITY, f32::max);
                if seg_r > target.left.0 - 30.0 && seg_l < target.right.0 + 30.0 {
                    out.push(join_line_spans(seg));
                }
                start = i;
            }
        }
    }
    out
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

fn line_below_table_is_prose(cy: f32, table: &Table, spans: &[StyledSpan]) -> bool {
    let mut non_tick_alpha_spans = 0usize;
    let mut alpha_chars = 0usize;
    for s in spans {
        let trimmed = s.text.trim();
        if trimmed.is_empty() || looks_like_tick_token(trimmed) {
            continue;
        }
        let (sx, sy) = s.bbox.center();
        if (sy.0 - cy).abs() > 4.0
            || sx.0 < table.bbox.left.0 - 8.0
            || sx.0 > table.bbox.right.0 + 8.0
        {
            continue;
        }
        let n_alpha = trimmed.chars().filter(|c| c.is_alphabetic()).count();
        if n_alpha >= 2 {
            non_tick_alpha_spans += 1;
            alpha_chars += n_alpha;
        }
    }
    non_tick_alpha_spans >= 4 || alpha_chars >= 25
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
            || line_below_table_is_prose(cy.0, table, spans)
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

pub(crate) fn looks_like_tick_token(text: &str) -> bool {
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

#[cfg(test)]
mod regression_tests {
    use super::*;
    use crate::model::{FillGeometry, PaintOrder, Rgba};

    #[test]
    fn small_filled_checkmarks_are_not_area_chart_polygons() {
        let table = BBox::new(0.0, 0.0, 400.0, 200.0);
        let make = |bbox| FilledRect {
            bbox,
            fill_color: Rgba::BLACK,
            paint_order: PaintOrder::default(),
            is_exact_rect: false,
            is_clipped_non_rect: false,
            color_uncertain: false,
            geometry: FillGeometry::OpaqueApprox,
        };
        let checks: Vec<_> = (0..6)
            .map(|i| {
                make(BBox::new(
                    40.0 + i as f32 * 50.0,
                    50.0,
                    55.0 + i as f32 * 50.0,
                    65.0,
                ))
            })
            .collect();
        assert!(!has_chart_area_polygons(table, &checks));
        let areas: Vec<_> = (0..3)
            .map(|i| {
                make(BBox::new(
                    30.0 + i as f32 * 80.0,
                    30.0,
                    120.0 + i as f32 * 80.0,
                    150.0,
                ))
            })
            .collect();
        assert!(has_chart_area_polygons(table, &areas));
    }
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

fn table_top_row_has_figure_caption(table: &Table, spans: &[StyledSpan]) -> bool {
    let Some(top_row) = table.rows.first() else {
        return false;
    };
    let mut row_spans: Vec<&StyledSpan> = spans
        .iter()
        .filter(|sp| !sp.is_whitespace_only() && top_row.bbox.contains_center_of(sp.bbox))
        .collect();
    row_spans.sort_by(|a, b| a.bbox.left.0.total_cmp(&b.bbox.left.0));
    let mut combined = String::new();
    for sp in &row_spans {
        if crate::layout::caption::is_figure_caption_text(sp.text.trim()) {
            return true;
        }
        if !combined.is_empty() {
            combined.push(' ');
        }
        combined.push_str(sp.text.trim());
    }
    crate::layout::caption::is_figure_caption_text(&combined)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{FillGeometry, PaintOrder, Rgba};

    fn solid_rect(l: f32, b: f32, r: f32, t: f32, rgb: (u8, u8, u8)) -> FilledRect {
        FilledRect {
            bbox: BBox::new(l, b, r, t),
            fill_color: Rgba::new(rgb.0, rgb.1, rgb.2, 255),
            paint_order: PaintOrder::new(0),
            is_exact_rect: true,
            color_uncertain: false,
            geometry: FillGeometry::ExactRect,
            is_clipped_non_rect: false,
        }
    }

    #[test]
    fn tiled_table_column_and_header_shading_is_not_treated_as_bar_chart() {
        let mut rects = Vec::new();
        for x0 in [50.0, 200.0, 320.0, 400.0] {
            rects.push(solid_rect(x0, 650.0, x0 + 80.0, 690.0, (165, 177, 165)));
        }
        for i in 0..8 {
            let top = 650.0 - i as f32 * 20.0;
            rects.push(solid_rect(320.0, top - 20.0, 400.0, top, (142, 156, 141)));
        }
        let table_box = BBox::new(50.0, 490.0, 480.0, 690.0);
        assert!(!has_chart_bar_rects(table_box, &rects));
    }

    #[test]
    fn prose_footnote_numbers_below_table_are_not_x_axis_ticks() {
        use crate::model::{
            FontSize, LooseBBox, PageIndex, Pt, RotationDeg, TableCell, TableCellKind, TextFormat,
            TextRenderMode,
        };
        let page = PageIndex::from_zero_based(0);
        let xs = [45.0, 110.0, 200.0, 310.0, 430.0, 567.0];
        let ys = [710.0, 680.0, 560.0, 411.0];
        let mut cells = Vec::new();
        for r in 0..3 {
            for c in 0..5 {
                cells.push(TableCell {
                    id: None,
                    page,
                    bbox: BBox::new(xs[c], ys[r + 1], xs[c + 1], ys[r]),
                    row: r,
                    col: c,
                    row_span: 1,
                    col_span: 1,
                    kind: TableCellKind::Data,
                    contents: Vec::new(),
                });
            }
        }
        let table = Table::from_cells(page, 3, 5, cells).unwrap();
        let mk = |text: &str, l: f32, r: f32, y: f32| {
            let bbox = BBox::new(l, y - 4.0, r, y + 4.0);
            StyledSpan {
                text: text.to_string(),
                bbox,
                loose_bbox: LooseBBox::new(bbox),
                origin_x: Pt(l),
                baseline: Pt(y),
                font_name: "Helvetica".to_string(),
                font_size: FontSize(8.0),
                font_weight: 400.0,
                is_bold: false,
                is_italic: false,
                is_monospace: false,
                rotation: RotationDeg(0.0),
                fill_color: Rgba::BLACK,
                stroke_color: None,
                render_mode: TextRenderMode::Fill,
                paint_order: PaintOrder::new(0),
                format: TextFormat::Normal,
                is_strikethrough: false,
                is_underlined: false,
                is_hidden: false,
                uri: None,
                symbol_ends: Vec::new(),
                glyph_boxes: Vec::new(),
                preceded_by_space: false,
                followed_by_space: false,
                ends_with_pdf_hyphen: false,
            }
        };
        let spans = vec![
            mk("All", 46.0, 60.0, 400.0),
            mk("solutions", 64.0, 102.0, 400.0),
            mk("contained", 106.0, 150.0, 400.0),
            mk("5", 198.0, 203.0, 400.0),
            mk("mM", 206.0, 222.0, 400.0),
            mk("HEPES", 226.0, 260.0, 400.0),
            mk("10", 308.0, 315.0, 400.0),
            mk("and", 320.0, 340.0, 400.0),
            mk("7.4", 428.0, 436.0, 400.0),
        ];
        assert!(!has_x_axis_ticks(&table, &spans));
    }

    #[test]
    fn dual_axis_monotonic_tick_grid_under_top_row_figure_caption_is_rejected() {
        use crate::model::{
            FontSize, LooseBBox, PageIndex, Pt, RotationDeg, TableCell, TableCellKind, TextFormat,
            TextRenderMode,
        };
        let page = PageIndex::from_zero_based(0);
        let xs = [50.0, 220.0, 390.0, 560.0];
        let ys = [700.0, 680.0, 660.0, 640.0, 620.0, 600.0, 580.0];
        let mut cells = Vec::new();
        for r in 0..6 {
            for c in 0..3 {
                cells.push(TableCell {
                    id: None,
                    page,
                    bbox: BBox::new(xs[c], ys[r + 1], xs[c + 1], ys[r]),
                    row: r,
                    col: c,
                    row_span: 1,
                    col_span: 1,
                    kind: TableCellKind::Data,
                    contents: Vec::new(),
                });
            }
        }
        let table = Table::from_cells(page, 6, 3, cells).unwrap();
        let mk = |text: &str, l: f32, r: f32, y: f32| {
            let bbox = BBox::new(l, y - 4.0, r, y + 4.0);
            StyledSpan {
                text: text.to_string(),
                bbox,
                loose_bbox: LooseBBox::new(bbox),
                origin_x: Pt(l),
                baseline: Pt(y),
                font_name: "SimSun".to_string(),
                font_size: FontSize(8.0),
                font_weight: 400.0,
                is_bold: false,
                is_italic: false,
                is_monospace: false,
                rotation: RotationDeg(0.0),
                fill_color: Rgba::BLACK,
                stroke_color: None,
                render_mode: TextRenderMode::Fill,
                paint_order: PaintOrder::new(0),
                format: TextFormat::Normal,
                is_strikethrough: false,
                is_underlined: false,
                is_hidden: false,
                uri: None,
                symbol_ends: Vec::new(),
                glyph_boxes: Vec::new(),
                preceded_by_space: false,
                followed_by_space: false,
                ends_with_pdf_hyphen: false,
            }
        };
        let mut spans = vec![
            mk("图 12：主图标题", 60.0, 180.0, 690.0),
            mk("图 13：副图标题", 240.0, 360.0, 690.0),
        ];
        for (i, (v0, v1, v2)) in [
            ("3.30", "100", "50%"),
            ("3.20", "80", "40%"),
            ("3.10", "60", "30%"),
            ("3.00", "40", "20%"),
            ("2.90", "20", "10%"),
        ]
        .into_iter()
        .enumerate()
        {
            let y = 670.0 - i as f32 * 20.0;
            spans.push(mk(v0, 60.0, 85.0, y));
            spans.push(mk(v1, 230.0, 255.0, y));
            spans.push(mk(v2, 400.0, 425.0, y));
        }
        let profile = GridContentProfile {
            occupied_ratio: 0.78,
            empty_cols: 0,
            empty_rows: 0,
            split_ratio: 0.0,
            text_area_ratio: 0.25,
            inside_line_arts: 0,
            all_numeric: false,
        };
        assert!(has_internal_chart_axis_profile(&table, &spans, &profile));
    }
}
