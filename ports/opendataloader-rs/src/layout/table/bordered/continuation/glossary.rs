use crate::model::{BBox, Bounded, LayoutNode, Table, TableCell, TextLine};

/// A borderless glossary's outer edge follows its longest definition. Compare
/// physical text starts instead, only for ordered, unspanned acronym records.
pub(super) fn is_aligned_acronym_continuation(before: &Table, after: &Table) -> bool {
    let Some(first) = AcronymColumns::from_table(before) else {
        return false;
    };
    let Some(second) = AcronymColumns::from_table(after) else {
        return false;
    };
    first
        .starts
        .iter()
        .zip(second.starts)
        .all(|(a, b)| (a - b).abs() <= 3.0)
        && (first.font_size - second.font_size).abs() <= 1.0
        && key_chars(before.cell_at(before.row_count() - 1, 0).unwrap())
            .cmp(key_chars(after.cell_at(0, 0).unwrap()))
            .is_lt()
}

struct AcronymColumns {
    starts: [f32; 2],
    font_size: f32,
}

impl AcronymColumns {
    fn from_table(table: &Table) -> Option<Self> {
        if !table.is_borderless || table.col_count() != 2 || table.row_count() < 3 {
            return None;
        }
        let mut profile: Option<Self> = None;
        let mut previous = None;
        for row in 0..table.row_count() {
            if table.rows[row].is_header_row {
                return None;
            }
            let key = table.cell_at(row, 0)?;
            let definition = table.cell_at(row, 1)?;
            let mut boxes = [BBox::default(); 2];
            let mut size = 0.0_f32;
            for (col, cell) in [key, definition].into_iter().enumerate() {
                if cell.row != row || cell.col != col || cell.row_span != 1 || cell.col_span != 1 {
                    return None;
                }
                // Do not infer an anchor from nested tables, figures or lists.
                if cell.contents.is_empty()
                    || cell.contents.iter().any(|n| text_lines(n).is_empty())
                {
                    return None;
                }
                boxes[col] = cell
                    .contents
                    .iter()
                    .map(Bounded::bbox)
                    .reduce(BBox::union)?;
                let font = cell.contents.first()?.font_size()?.0;
                if let Some(p) = &profile
                    && ((boxes[col].left.0 - p.starts[col]).abs() > 3.0
                        || (font - p.font_size).abs() > 1.0)
                {
                    return None;
                }
                size = size.max(font);
            }
            if boxes[0].width().0 > 130.0 || boxes[1].left.0 - boxes[0].right.0 < 16.0 {
                return None;
            }
            let mut letters = 0;
            let mut capitals = 0;
            let mut count = 0;
            for ch in cell_chars(key).filter(|ch| !ch.is_whitespace()) {
                if !ch.is_ascii_alphanumeric() && !matches!(ch, '-' | '/' | '®' | '™') {
                    return None;
                }
                count += 1;
                letters += usize::from(ch.is_ascii_alphabetic());
                capitals += usize::from(ch.is_ascii_uppercase());
            }
            if !(2..=24).contains(&count)
                || letters < 2
                || capitals * 2 < letters
                || cell_chars(definition)
                    .filter(|ch| ch.is_alphabetic())
                    .take(3)
                    .count()
                    < 3
                || previous.is_some_and(|p| key_chars(p).cmp(key_chars(key)).is_gt())
            {
                return None;
            }
            previous = Some(key);
            profile.get_or_insert(Self {
                starts: [boxes[0].left.0, boxes[1].left.0],
                font_size: size,
            });
        }
        profile
    }
}

fn text_lines(node: &LayoutNode) -> &[TextLine] {
    match node {
        LayoutNode::TextLine(line) => std::slice::from_ref(line),
        LayoutNode::Paragraph(paragraph) => &paragraph.lines,
        _ => &[],
    }
}

fn cell_chars(cell: &TableCell) -> impl Iterator<Item = char> + '_ {
    cell.contents
        .iter()
        .flat_map(text_lines)
        .flat_map(|line| &line.spans)
        .flat_map(|span| span.text.chars())
}

fn key_chars(cell: &TableCell) -> impl Iterator<Item = char> + '_ {
    cell_chars(cell)
        .filter(|ch| !ch.is_whitespace())
        .map(|ch| ch.to_ascii_uppercase())
}
