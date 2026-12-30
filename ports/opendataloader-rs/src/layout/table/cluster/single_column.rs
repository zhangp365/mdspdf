// SPDX-License-Identifier: MPL-2.0
// Derived in part from veraPDF-wcag-algs (https://github.com/veraPDF/veraPDF-wcag-algs),
// licensed under MPL-2.0 (see LICENSE-MPL-2.0).

use super::*;

/// A captioned, three-rule one-column table has a schema row and a single
/// multiline value cell. It must not disappear as an ordinary list or callout.
pub(super) fn build(
    page: PageIndex,
    rules: &[HorizontalRule],
    spans: &[StyledSpan],
) -> Option<DetectedClusterTable> {
    let [top, divider, bottom] = rules else {
        return None;
    };
    let header = build_row_bands(&collect_spans_in_y_range(
        spans, top.left, top.right, divider.y, top.y,
    ));
    if header.len() != 1
        || header[0].runs.len() != 1
        || top.y - divider.y > header[0].font_size * 3.0
    {
        return None;
    }
    let body = build_row_bands(&collect_spans_in_y_range(
        spans, top.left, top.right, bottom.y, divider.y,
    ));
    if body.len() < 3
        || body
            .iter()
            .any(|b| b.runs.len() != 1 || caption::is_caption_or_note_text(b.text().trim()))
        || has_excessive_vertical_gap(&body, 2.0, 28.0)
    {
        return None;
    }
    let below = build_row_bands(&collect_spans_in_y_range(
        spans,
        top.left - 4.0,
        top.right + 4.0,
        bottom.y - header[0].font_size * 3.5,
        bottom.y,
    ));
    if !below
        .first()
        .is_some_and(|b| caption::is_table_caption_text(&b.text()))
    {
        return None;
    }
    let mut schema = TableCell::new(
        page,
        0,
        0,
        1,
        1,
        BBox::new(top.left, divider.y, top.right, top.y),
    );
    schema.kind = TableCellKind::Header;
    let value = TableCell::new(
        page,
        1,
        0,
        1,
        1,
        BBox::new(top.left, bottom.y, top.right, divider.y),
    );
    let mut table = Table::from_cells(page, 2, 1, vec![schema, value])?;
    table.is_borderless = true;
    Some(DetectedClusterTable {
        table,
        double_rule_ys: vec![divider.y],
        used_line_indices: rules
            .iter()
            .flat_map(|r| r.line_indices.iter().copied())
            .collect(),
    })
}
