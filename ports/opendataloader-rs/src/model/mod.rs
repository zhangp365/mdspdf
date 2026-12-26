mod config;
mod export;
mod figure;
mod geometry;
mod node;
mod primitive;
mod table;

pub use config::*;
pub use export::*;
pub use figure::*;
pub use geometry::*;
pub use node::*;
pub use primitive::*;
pub use table::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_index_and_heading_level_enforce_bounds() {
        assert_eq!(PageIndex::from_one_based(0), None);
        let first = PageIndex::from_one_based(1).unwrap();
        assert_eq!(first.zero_based(), 0);
        assert_eq!(first.one_based(), 1);
        assert_eq!(HeadingLevel::new(0), None);
        assert_eq!(HeadingLevel::new(7), None);
        assert_eq!(HeadingLevel::new(3).unwrap().value(), 3);
    }

    #[test]
    fn bbox_normalizes_and_computes_overlap() {
        let a = BBox::new(100.0, 200.0, 0.0, 100.0);
        assert_eq!(a.left, Pt(0.0));
        assert_eq!(a.right, Pt(100.0));
        assert_eq!(a.bottom, Pt(100.0));
        assert_eq!(a.top, Pt(200.0));
        assert_eq!(a.area(), 10_000.0);

        let b = BBox::new(50.0, 100.0, 150.0, 200.0);
        assert_eq!(a.overlap_area(b), 5_000.0);
        assert!((a.overlap_ratio(b) - 0.5).abs() < 1e-6);
        assert!(a.contains_center_of(BBox::new(20.0, 120.0, 40.0, 140.0)));
    }

    #[test]
    fn rotation_normalizes_and_sanitizes_non_finite() {
        assert_eq!(RotationDeg::normalized(-90.0), RotationDeg(270.0));
        assert_eq!(RotationDeg::normalized(360.0), RotationDeg(0.0));
        assert_eq!(RotationDeg::normalized(f32::NAN), RotationDeg(0.0));
    }

    #[test]
    fn sanitize_uri_allows_safe_schemes_and_rejects_dangerous_ones() {
        assert_eq!(
            sanitize_uri("  HTTPS://example.com/a?b=1  "),
            Some("HTTPS://example.com/a?b=1")
        );
        assert_eq!(
            sanitize_uri("mailto:user@example.com"),
            Some("mailto:user@example.com")
        );
        for bad in [
            "javascript:alert(1)",
            "file:///etc/passwd",
            "data:text/html,<script>alert(1)</script>",
            "vbscript:msgbox(1)",
            "https://",
            "https://example.com/\ninjected",
        ] {
            assert_eq!(sanitize_uri(bad), None, "{bad}");
        }
    }
}
