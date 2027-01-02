use crate::model::is_pdf_whitespace;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct MergeTolerance(pub f32);

impl MergeTolerance {
    pub(crate) const TOUCHING: Self = Self(0.0);
    pub(crate) const LOOSE: Self = Self(1.0);
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct XInterval {
    pub left: f32,
    pub right: f32,
}

impl XInterval {
    pub(crate) fn new(left: f32, right: f32) -> Self {
        Self { left, right }
    }

    pub(crate) fn width(self) -> f32 {
        (self.right - self.left).max(0.0)
    }

    pub(crate) fn center(self) -> f32 {
        0.5 * (self.left + self.right)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ProjectedGutter {
    pub left_edge: f32,
    pub right_edge: f32,
    pub mid: f32,
    pub gap: f32,
}

pub(crate) struct ColumnProjector;

impl ColumnProjector {
    pub(crate) fn merge_intervals(
        mut intervals: Vec<(f32, f32)>,
        tol: MergeTolerance,
    ) -> Vec<XInterval> {
        if intervals.is_empty() {
            return Vec::new();
        }
        intervals.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
        let mut merged: Vec<XInterval> = Vec::new();
        for (left, right) in intervals {
            if let Some(last) = merged.last_mut()
                && left <= last.right + tol.0
            {
                last.right = last.right.max(right);
            } else {
                merged.push(XInterval::new(left, right));
            }
        }
        merged
    }

    pub(crate) fn gutters(projected: &[XInterval]) -> impl Iterator<Item = ProjectedGutter> + '_ {
        projected.windows(2).map(|pair| {
            let left_edge = pair[0].right;
            let right_edge = pair[1].left;
            ProjectedGutter {
                left_edge,
                right_edge,
                mid: 0.5 * (left_edge + right_edge),
                gap: right_edge - left_edge,
            }
        })
    }

    pub(crate) fn is_bridged_by_rows<R, F>(
        left: f32,
        right: f32,
        margin: f32,
        min_gap: f32,
        required_witnesses: usize,
        rows: &[R],
        mut collect_row_intervals: F,
    ) -> bool
    where
        F: FnMut(&R, f32, f32, &mut Vec<(f32, f32)>),
    {
        if required_witnesses == 0 || rows.is_empty() {
            return false;
        }
        let rl = left - margin;
        let rr = right + margin;
        let mut witnesses = 0usize;
        let mut scratch: Vec<(f32, f32)> = Vec::new();
        for row in rows {
            scratch.clear();
            collect_row_intervals(row, rl, rr, &mut scratch);
            if scratch.len() < 2 {
                continue;
            }
            scratch.sort_by(|a, b| a.0.total_cmp(&b.0));
            if scratch.windows(2).any(|w| w[1].0 - w[0].1 >= min_gap) {
                witnesses += 1;
                if witnesses >= required_witnesses {
                    return true;
                }
            }
        }
        false
    }

    pub(crate) fn locate_column_index(x: f32, bounds: &[f32]) -> usize {
        let col_count = bounds.len().saturating_sub(1);
        for idx in 0..col_count {
            if x < bounds[idx + 1] {
                return idx;
            }
        }
        col_count.saturating_sub(1)
    }

    pub(crate) fn median_positive_f32(values: impl Iterator<Item = f32>, fallback: f32) -> f32 {
        let mut buf: Vec<f32> = values.filter(|&v| v > 0.0 && v.is_finite()).collect();
        if buf.is_empty() {
            return fallback;
        }
        buf.sort_by(f32::total_cmp);
        buf[buf.len() / 2]
    }

    pub(crate) fn best_alignment_ratio(values: &[f32], tol: f32) -> f32 {
        if values.is_empty() {
            return 0.0;
        }
        let best_count = values
            .iter()
            .map(|&anchor| {
                values
                    .iter()
                    .filter(|&&v| (v - anchor).abs() <= tol)
                    .count()
            })
            .max()
            .unwrap_or(0);
        best_count as f32 / values.len() as f32
    }
}

pub(crate) fn is_dot_leader_text(text: &str) -> bool {
    let mut dots = 0usize;
    for ch in text.chars() {
        if is_pdf_whitespace(ch) {
            continue;
        }
        if matches!(ch, '.' | '·' | '…') {
            dots += if ch == '…' { 3 } else { 1 };
        } else {
            return false;
        }
    }
    dots >= 2
}

pub(crate) fn is_cjk_char(ch: char) -> bool {
    matches!(
        ch as u32,
        0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x3000..=0x303F | 0xFF00..=0xFFEF
    )
}

pub(crate) fn contains_cjk(text: &str) -> bool {
    text.chars().any(is_cjk_char)
}

pub(crate) fn unclosed_bracket_delta(text: &str) -> isize {
    let mut delta = 0isize;
    for ch in text.chars() {
        match ch {
            '(' | '[' | '{' | '（' | '【' | '《' | '“' => delta += 1,
            ')' | ']' | '}' | '）' | '】' | '》' | '”' => delta -= 1,
            _ => {}
        }
    }
    delta
}

pub(crate) fn is_english_prose_connector(word: &str) -> bool {
    matches!(
        word,
        "the"
            | "a"
            | "an"
            | "of"
            | "in"
            | "to"
            | "for"
            | "with"
            | "and"
            | "or"
            | "by"
            | "from"
            | "on"
            | "at"
            | "as"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_intervals_respects_tolerance_and_yields_gutters() {
        let touching = ColumnProjector::merge_intervals(
            vec![(10.0, 20.0), (20.8, 30.0), (45.0, 60.0)],
            MergeTolerance::TOUCHING,
        );
        assert_eq!(touching.len(), 3);

        let loose = ColumnProjector::merge_intervals(
            vec![(10.0, 20.0), (20.8, 30.0), (45.0, 60.0)],
            MergeTolerance::LOOSE,
        );
        assert_eq!(loose.len(), 2);
        let gutters: Vec<ProjectedGutter> = ColumnProjector::gutters(&loose).collect();
        assert_eq!(gutters.len(), 1);
        assert!((gutters[0].mid - 37.5).abs() < 1e-4);
        assert!((gutters[0].gap - 15.0).abs() < 1e-4);
    }

    #[test]
    fn detects_bridged_intervals_across_rows_without_false_positives() {
        let rows = [
            vec![(10.0, 28.0), (40.0, 60.0)],
            vec![(12.0, 29.0), (41.0, 58.0)],
            vec![(10.0, 60.0)],
        ];
        let bridged = ColumnProjector::is_bridged_by_rows(
            10.0,
            60.0,
            1.5,
            6.0,
            2,
            &rows,
            |row, rl, rr, out| {
                for &(l, r) in row {
                    if r > rl && l < rr {
                        out.push((l, r));
                    }
                }
            },
        );
        assert!(bridged);

        let narrow_not_bridged = ColumnProjector::is_bridged_by_rows(
            10.0,
            28.0,
            1.5,
            6.0,
            2,
            &rows,
            |row, rl, rr, out| {
                for &(l, r) in row {
                    if r > rl && l < rr {
                        out.push((l, r));
                    }
                }
            },
        );
        assert!(!narrow_not_bridged);
    }

    #[test]
    fn locates_columns_and_computes_median_and_dot_leaders() {
        let bounds = [0.0, 100.0, 200.0, 300.0];
        assert_eq!(ColumnProjector::locate_column_index(-5.0, &bounds), 0);
        assert_eq!(ColumnProjector::locate_column_index(150.0, &bounds), 1);
        assert_eq!(ColumnProjector::locate_column_index(320.0, &bounds), 2);
        assert_eq!(
            ColumnProjector::median_positive_f32([-1.0, 0.0, 8.0, 10.0, 12.0].into_iter(), 9.0),
            10.0
        );
        assert!(is_dot_leader_text(". . . ."));
        assert!(is_dot_leader_text("…"));
        assert!(!is_dot_leader_text("1.23"));
        assert_eq!(unclosed_bracket_delta("(a + b"), 1);
        assert_eq!(unclosed_bracket_delta("(a + b)"), 0);
    }
}
