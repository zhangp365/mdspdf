use std::ops::{Add, Sub};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PageIndex(u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SelectedPageSlot(pub usize);

impl SelectedPageSlot {
    pub const fn new(index: usize) -> Self {
        Self(index)
    }

    pub const fn index(self) -> usize {
        self.0
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PaintOrder(pub u32);

impl PaintOrder {
    pub const fn new(order: u32) -> Self {
        Self(order)
    }

    pub const fn value(self) -> u32 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ImageSlot(pub u32);

impl ImageSlot {
    pub const fn new(slot: u32) -> Self {
        Self(slot)
    }

    pub const fn value(self) -> u32 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ImageFingerprint(pub u64);

impl ImageFingerprint {
    pub const fn new(hash: u64) -> Self {
        Self(hash)
    }

    pub const fn value(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct RenderDpi(pub f32);

impl RenderDpi {
    pub const DEFAULT: Self = Self(150.0);

    pub const fn new(dpi: f32) -> Self {
        Self(dpi)
    }

    pub const fn value(self) -> f32 {
        self.0
    }
}

impl Default for RenderDpi {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl PageIndex {
    pub const fn from_zero_based(index: u32) -> Self {
        Self(index)
    }

    pub const fn from_one_based(page: u32) -> Option<Self> {
        match page.checked_sub(1) {
            Some(index) => Some(Self(index)),
            None => None,
        }
    }

    pub const fn zero_based(self) -> u32 {
        self.0
    }

    pub const fn one_based(self) -> u32 {
        self.0 + 1
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, PartialOrd)]
pub struct Pt(pub f32);

impl Pt {
    pub const ZERO: Self = Self(0.0);

    pub const fn new(value: f32) -> Self {
        Self(value)
    }

    pub const fn value(self) -> f32 {
        self.0
    }

    pub fn abs(self) -> Self {
        Self(self.0.abs())
    }

    pub fn min(self, other: Self) -> Self {
        Self(self.0.min(other.0))
    }

    pub fn max(self, other: Self) -> Self {
        Self(self.0.max(other.0))
    }
}

impl Add for Pt {
    type Output = Self;

    fn add(self, rhs: Self) -> Self::Output {
        Self(self.0 + rhs.0)
    }
}

impl Sub for Pt {
    type Output = Self;

    fn sub(self, rhs: Self) -> Self::Output {
        Self(self.0 - rhs.0)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, PartialOrd)]
pub struct FontSize(pub f32);

impl FontSize {
    pub const fn new(value: f32) -> Self {
        Self(value)
    }

    pub const fn value(self) -> f32 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, PartialOrd)]
pub struct RotationDeg(pub f32);

impl RotationDeg {
    pub const ZERO: Self = Self(0.0);

    pub fn normalized(degrees: f32) -> Self {
        if !degrees.is_finite() {
            return Self::ZERO;
        }
        let mut value = degrees % 360.0;
        if value < 0.0 {
            value += 360.0;
        }
        if (value - 360.0).abs() < 1e-4 || value.abs() < 1e-4 {
            value = 0.0;
        }
        Self(value)
    }

    pub const fn value(self) -> f32 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NodeId(pub usize);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct HeadingLevel(u8);

impl HeadingLevel {
    pub const fn new(level: u8) -> Option<Self> {
        if level >= 1 && level <= 6 {
            Some(Self(level))
        } else {
            None
        }
    }

    pub const fn value(self) -> u8 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba {
    pub const BLACK: Self = Self::new(0, 0, 0, 255);
    pub const WHITE: Self = Self::new(255, 255, 255, 255);
    pub const TRANSPARENT: Self = Self::new(0, 0, 0, 0);

    pub const fn new(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    pub fn from_u32_clamped(r: u32, g: u32, b: u32, a: u32) -> Self {
        Self {
            r: r.min(255) as u8,
            g: g.min(255) as u8,
            b: b.min(255) as u8,
            a: a.min(255) as u8,
        }
    }

    pub const fn is_transparent(self) -> bool {
        self.a == 0
    }

    pub const fn is_near(self, other: Self, tolerance: u8) -> bool {
        self.r.abs_diff(other.r) <= tolerance
            && self.g.abs_diff(other.g) <= tolerance
            && self.b.abs_diff(other.b) <= tolerance
            && self.a.abs_diff(other.a) <= tolerance
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BBox {
    pub left: Pt,
    pub bottom: Pt,
    pub right: Pt,
    pub top: Pt,
}

impl BBox {
    pub fn new(left: f32, bottom: f32, right: f32, top: f32) -> Self {
        let (x0, x1) = sanitize_pair(left, right);
        let (y0, y1) = sanitize_pair(bottom, top);
        Self {
            left: Pt(x0),
            bottom: Pt(y0),
            right: Pt(x1),
            top: Pt(y1),
        }
    }

    pub fn width(self) -> Pt {
        Pt((self.right.0 - self.left.0).max(0.0))
    }

    pub fn height(self) -> Pt {
        Pt((self.top.0 - self.bottom.0).max(0.0))
    }

    pub fn area(self) -> f32 {
        self.width().0 * self.height().0
    }

    pub fn center(self) -> (Pt, Pt) {
        (
            Pt((self.left.0 + self.right.0) * 0.5),
            Pt((self.bottom.0 + self.top.0) * 0.5),
        )
    }

    pub fn is_empty(self) -> bool {
        self.width().0 <= 0.0 || self.height().0 <= 0.0
    }

    pub fn union(self, other: Self) -> Self {
        Self {
            left: self.left.min(other.left),
            bottom: self.bottom.min(other.bottom),
            right: self.right.max(other.right),
            top: self.top.max(other.top),
        }
    }

    pub fn intersect(self, other: Self) -> Option<Self> {
        let left = self.left.max(other.left);
        let bottom = self.bottom.max(other.bottom);
        let right = self.right.min(other.right);
        let top = self.top.min(other.top);
        if right.0 > left.0 && top.0 > bottom.0 {
            Some(Self {
                left,
                bottom,
                right,
                top,
            })
        } else {
            None
        }
    }

    pub fn overlap_area(self, other: Self) -> f32 {
        self.intersect(other).map_or(0.0, Self::area)
    }

    pub fn overlap_ratio(self, other: Self) -> f32 {
        let area = self.area();
        if area <= 0.0 {
            return 0.0;
        }
        (self.overlap_area(other) / area).clamp(0.0, 1.0)
    }

    pub fn contains_point(self, x: Pt, y: Pt) -> bool {
        x.0 >= self.left.0 && x.0 <= self.right.0 && y.0 >= self.bottom.0 && y.0 <= self.top.0
    }

    pub fn contains_box(self, other: Self) -> bool {
        other.left.0 >= self.left.0
            && other.right.0 <= self.right.0
            && other.bottom.0 >= self.bottom.0
            && other.top.0 <= self.top.0
    }

    pub fn contains_center_of(self, other: Self) -> bool {
        let (cx, cy) = other.center();
        self.contains_point(cx, cy)
    }

    pub fn overlaps(self, other: Self) -> bool {
        self.right.0 >= other.left.0
            && other.right.0 >= self.left.0
            && self.top.0 >= other.bottom.0
            && other.top.0 >= self.bottom.0
    }

    pub fn overlaps_eps(self, other: Self, eps: f32) -> bool {
        self.right.0 + eps >= other.left.0
            && other.right.0 + eps >= self.left.0
            && self.top.0 + eps >= other.bottom.0
            && other.top.0 + eps >= self.bottom.0
    }

    pub fn intersection_percent(self, other: Self) -> f32 {
        let w = self.width().0;
        let h = self.height().0;
        if w <= 0.0 || h <= 0.0 {
            return 0.0;
        }
        let x_inter = w
            .min(other.width().0)
            .min(self.right.0 - other.left.0)
            .min(other.right.0 - self.left.0);
        let y_inter = h
            .min(other.height().0)
            .min(self.top.0 - other.bottom.0)
            .min(other.top.0 - self.bottom.0);
        if x_inter <= 0.0 || y_inter <= 0.0 {
            return 0.0;
        }
        (x_inter / w) * (y_inter / h)
    }

    pub fn vertical_intersection_percent(self, other: Self) -> f32 {
        let h = self.height().0;
        if h <= 0.0 {
            return 0.0;
        }
        let y_inter = h
            .min(other.height().0)
            .min(self.top.0 - other.bottom.0)
            .min(other.top.0 - self.bottom.0);
        if y_inter <= 0.0 { 0.0 } else { y_inter / h }
    }

    pub fn horizontal_overlap(self, other: Self) -> f32 {
        (self.right.0.min(other.right.0) - self.left.0.max(other.left.0)).max(0.0)
    }

    pub fn are_horizontally_overlapping(self, other: Self) -> bool {
        self.left.0 < other.right.0 && other.left.0 < self.right.0
    }

    pub fn vertical_gap(self, other: Self) -> f32 {
        if self.bottom.0 > other.top.0 {
            self.bottom.0 - other.top.0
        } else if other.bottom.0 > self.top.0 {
            other.bottom.0 - self.top.0
        } else {
            0.0
        }
    }

    pub fn contains_with_margin(self, other: Self, margin_x: f32, margin_y: f32) -> bool {
        other.left.0 >= self.left.0 - margin_x
            && other.right.0 <= self.right.0 + margin_x
            && other.bottom.0 >= self.bottom.0 - margin_y
            && other.top.0 <= self.top.0 + margin_y
    }

    pub fn is_close_to(self, other: Self, eps: f32) -> bool {
        (self.left.0 - other.left.0).abs() <= eps
            && (self.bottom.0 - other.bottom.0).abs() <= eps
            && (self.right.0 - other.right.0).abs() <= eps
            && (self.top.0 - other.top.0).abs() <= eps
    }
}

pub trait Bounded {
    fn bbox(&self) -> BBox;
}

impl Bounded for BBox {
    fn bbox(&self) -> BBox {
        *self
    }
}

fn sanitize_pair(a: f32, b: f32) -> (f32, f32) {
    let a = if a.is_finite() { a } else { 0.0 };
    let b = if b.is_finite() { b } else { 0.0 };
    if a <= b { (a, b) } else { (b, a) }
}

pub(super) fn coords_monotonic_non_decreasing(coords: &[f32]) -> bool {
    coords.iter().all(|v| v.is_finite()) && coords.windows(2).all(|w| w[0] <= w[1])
}

pub(super) fn coords_monotonic_non_increasing(coords: &[f32]) -> bool {
    coords.iter().all(|v| v.is_finite()) && coords.windows(2).all(|w| w[0] >= w[1])
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LooseBBox(pub BBox);

impl LooseBBox {
    pub const fn new(bbox: BBox) -> Self {
        Self(bbox)
    }

    pub const fn inner(self) -> BBox {
        self.0
    }

    pub fn is_empty(self) -> bool {
        self.0.is_empty()
    }

    pub fn union(self, other: Self) -> Self {
        if self.is_empty() {
            other
        } else if other.is_empty() {
            self
        } else {
            Self(self.0.union(other.0))
        }
    }

    pub fn horizontal_gap_to(self, next: Self) -> f32 {
        next.0.left.0 - self.0.right.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RenderCrop {
    Normalized {
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    },
    Points {
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    },
}
