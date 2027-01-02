use crate::model::{BBox, StyledSpan};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BaselineTolRatio(pub f32);

pub(crate) trait RowElement {
    fn baseline(&self) -> f32;
    fn font_size(&self) -> f32;
    fn bbox(&self) -> BBox;
}

impl RowElement for &StyledSpan {
    fn baseline(&self) -> f32 {
        self.baseline.0
    }

    fn font_size(&self) -> f32 {
        self.font_size.0
    }

    fn bbox(&self) -> BBox {
        self.bbox
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct RowClusterConfig {
    pub baseline_ratio: BaselineTolRatio,
    pub use_max_font_size: bool,
    pub vertical_overlap_fallback: bool,
    pub script_merge: Option<(f32, f32)>,
    pub early_stop_height_factor: Option<f32>,
}

impl RowClusterConfig {
    pub(crate) const CLUSTER_ROW_BANDS: Self = Self {
        baseline_ratio: BaselineTolRatio(0.35),
        use_max_font_size: false,
        vertical_overlap_fallback: true,
        script_merge: None,
        early_stop_height_factor: Some(1.6),
    };

    pub(crate) const SUBCOL_LINES: Self = Self {
        baseline_ratio: BaselineTolRatio(0.42),
        use_max_font_size: true,
        vertical_overlap_fallback: false,
        script_merge: Some((0.8, 0.72)),
        early_stop_height_factor: None,
    };
}

pub(crate) struct RowSegmenter;

impl RowSegmenter {
    pub(crate) fn group_elements_by_baseline<T: RowElement>(
        mut items: Vec<T>,
        cfg: RowClusterConfig,
    ) -> Vec<Vec<T>> {
        items.sort_by(|a, b| {
            b.baseline()
                .total_cmp(&a.baseline())
                .then_with(|| a.bbox().left.0.total_cmp(&b.bbox().left.0))
        });
        let mut groups: Vec<(f32, f32, Vec<T>)> = Vec::new();
        for item in items {
            let target = find_matching_group(&groups, &item, cfg);
            if let Some(idx) = target {
                groups[idx].1 = groups[idx].1.max(item.bbox().height().0);
                groups[idx].2.push(item);
            } else {
                groups.push((item.baseline(), item.bbox().height().0, vec![item]));
            }
        }
        groups
            .into_iter()
            .map(|(_, _, mut row)| {
                row.sort_by(|a, b| a.bbox().left.0.total_cmp(&b.bbox().left.0));
                row
            })
            .collect()
    }

    pub(crate) fn group_sorted_baselines<T>(
        mut items: Vec<(f32, f32, T)>,
        ratio: BaselineTolRatio,
        min_tol: f32,
    ) -> Vec<(f32, Vec<T>)> {
        items.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut bands: Vec<(f32, Vec<T>)> = Vec::new();
        for (baseline, font_size, payload) in items {
            let tol = (font_size * ratio.0).max(min_tol);
            if let Some(last) = bands.last_mut()
                && (last.0 - baseline).abs() <= tol
            {
                last.1.push(payload);
            } else {
                bands.push((baseline, vec![payload]));
            }
        }
        bands
    }

    pub(crate) fn split_y_boundaries(
        upper: f32,
        lower: f32,
        bands: &[(f32, f32, f32)],
    ) -> Vec<f32> {
        let mut ys = Vec::with_capacity(bands.len().saturating_sub(1));
        let mut prev = upper;
        for pair in bands.windows(2) {
            let raw_mid = 0.5 * (pair[0].1 + pair[1].0);
            let base_mid = 0.5 * (pair[0].2 + pair[1].2);
            let candidate = if raw_mid < prev - 0.05 && raw_mid > lower + 0.05 {
                raw_mid
            } else {
                base_mid
            };
            let clamped = candidate.clamp(lower + 0.05, (prev - 0.05).max(lower + 0.05));
            ys.push(clamped);
            prev = clamped;
        }
        ys
    }
}

fn find_matching_group<T: RowElement>(
    groups: &[(f32, f32, Vec<T>)],
    item: &T,
    cfg: RowClusterConfig,
) -> Option<usize> {
    for idx in (0..groups.len()).rev() {
        let (anchor_base, max_h, ref row) = groups[idx];
        let reference = if cfg.use_max_font_size {
            row.iter()
                .max_by(|a, b| a.font_size().total_cmp(&b.font_size()))
                .unwrap_or(&row[0])
        } else {
            &row[0]
        };
        if elements_share_row(reference, item, cfg) {
            return Some(idx);
        }
        if let Some(factor) = cfg.early_stop_height_factor
            && anchor_base - item.baseline() > max_h.max(item.bbox().height().0) * factor + 8.0
        {
            break;
        }
    }
    None
}

fn elements_share_row<T: RowElement>(a: &T, b: &T, cfg: RowClusterConfig) -> bool {
    let ref_fs = if cfg.use_max_font_size {
        a.font_size().max(b.font_size()).max(1.0)
    } else {
        a.font_size().min(b.font_size()).max(1.0)
    };
    let dy = (a.baseline() - b.baseline()).abs();
    if dy <= ref_fs * cfg.baseline_ratio.0 {
        return true;
    }
    if cfg.vertical_overlap_fallback
        && a.bbox().vertical_intersection_percent(b.bbox()) >= 0.5
        && b.bbox().vertical_intersection_percent(a.bbox()) >= 0.5
    {
        return true;
    }
    if let Some((small_ratio, script_dy_ratio)) = cfg.script_merge {
        let is_small_script = b.font_size() <= a.font_size() * small_ratio
            || a.font_size() <= b.font_size() * small_ratio;
        let max_fs = a.font_size().max(b.font_size()).max(1.0);
        if is_small_script && dy <= max_fs * script_dy_ratio {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestItem {
        baseline: f32,
        font_size: f32,
        bbox: BBox,
    }

    impl RowElement for TestItem {
        fn baseline(&self) -> f32 {
            self.baseline
        }

        fn font_size(&self) -> f32 {
            self.font_size
        }

        fn bbox(&self) -> BBox {
            self.bbox
        }
    }

    #[test]
    fn groups_elements_by_baseline_and_sorts_left_to_right() {
        let items = vec![
            TestItem {
                baseline: 100.0,
                font_size: 10.0,
                bbox: BBox::new(120.0, 98.0, 160.0, 108.0),
            },
            TestItem {
                baseline: 101.0,
                font_size: 10.0,
                bbox: BBox::new(20.0, 99.0, 60.0, 109.0),
            },
            TestItem {
                baseline: 80.0,
                font_size: 10.0,
                bbox: BBox::new(25.0, 78.0, 75.0, 88.0),
            },
        ];
        let grouped =
            RowSegmenter::group_elements_by_baseline(items, RowClusterConfig::CLUSTER_ROW_BANDS);
        assert_eq!(grouped.len(), 2);
        assert_eq!(grouped[0].len(), 2);
        assert!((grouped[0][0].bbox.left.0 - 20.0).abs() < 1e-4);
        assert!((grouped[0][1].bbox.left.0 - 120.0).abs() < 1e-4);
        assert_eq!(grouped[1].len(), 1);
    }

    #[test]
    fn computes_monotonic_split_y_boundaries() {
        let bands = [
            (200.0, 190.0, 192.0),
            (180.0, 170.0, 172.0),
            (160.0, 150.0, 152.0),
        ];
        let ys = RowSegmenter::split_y_boundaries(210.0, 140.0, &bands);
        assert_eq!(ys.len(), 2);
        assert!((ys[0] - 185.0).abs() < 1e-4);
        assert!((ys[1] - 165.0).abs() < 1e-4);
    }
}
