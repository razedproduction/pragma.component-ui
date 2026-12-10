//! Plain geometry in logical pixels: points, sizes, rectangles, affine transforms, edges and
//! corners.
//!
//! Every type is `Copy` data with `f32` components. Values from game data may be NaN or
//! infinite; [`Vec2::sanitized`], [`Size::sanitized`] and [`Rect::sanitized`] replace them with
//! zero, which is what the frame does with its inputs (DECISIONS.md #30). Transcendental
//! functions come from `libm`, so results are equal on every platform (DECISIONS.md #53).

// The operators here are `f32` arithmetic, which cannot overflow or panic; the lint fires only
// because it does not see through the `Vec2` operator impls.
#![allow(clippy::arithmetic_side_effects)]

use core::ops::{Add, AddAssign, Mul, Neg, Sub, SubAssign};

/// Replaces NaN and infinities with `0.0`.
#[inline]
fn finite_or_zero(v: f32) -> f32 {
    if v.is_finite() { v } else { 0.0 }
}

/// A point or a vector in logical pixels; `y` grows downwards.
///
/// ```
/// use pragma_ui_core::geometry::Vec2;
///
/// let a = Vec2::new(1.0, 2.0);
/// let b = a + Vec2::splat(1.0);
/// assert_eq!(b, Vec2::new(2.0, 3.0));
/// assert_eq!(b * 2.0, Vec2::new(4.0, 6.0));
/// assert_eq!(Vec2::new(f32::NAN, 1.0).sanitized(), Vec2::new(0.0, 1.0));
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Vec2 {
    /// Horizontal component.
    pub x: f32,
    /// Vertical component (down is positive).
    pub y: f32,
}

impl Vec2 {
    /// `(0, 0)`.
    pub const ZERO: Self = Self::new(0.0, 0.0);
    /// `(1, 1)`.
    pub const ONE: Self = Self::new(1.0, 1.0);

    /// A vector from its components.
    #[must_use]
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    /// A vector with both components equal to `v`.
    #[must_use]
    pub const fn splat(v: f32) -> Self {
        Self { x: v, y: v }
    }

    /// The dot product.
    #[must_use]
    pub fn dot(self, other: Self) -> f32 {
        self.x * other.x + self.y * other.y
    }

    /// The Euclidean length.
    #[must_use]
    pub fn length(self) -> f32 {
        libm::sqrtf(self.dot(self))
    }

    /// The componentwise minimum.
    #[must_use]
    pub fn min(self, other: Self) -> Self {
        Self::new(self.x.min(other.x), self.y.min(other.y))
    }

    /// The componentwise maximum.
    #[must_use]
    pub fn max(self, other: Self) -> Self {
        Self::new(self.x.max(other.x), self.y.max(other.y))
    }

    /// Linear interpolation: `self` at `t = 0`, `other` at `t = 1`.
    #[must_use]
    pub fn lerp(self, other: Self, t: f32) -> Self {
        self + (other - self) * t
    }

    /// Whether both components are finite.
    #[must_use]
    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite()
    }

    /// The vector with NaN and infinite components replaced by `0.0`.
    #[must_use]
    pub fn sanitized(self) -> Self {
        Self::new(finite_or_zero(self.x), finite_or_zero(self.y))
    }
}

impl Add for Vec2 {
    type Output = Self;
    fn add(self, rhs: Self) -> Self {
        Self::new(self.x + rhs.x, self.y + rhs.y)
    }
}

impl AddAssign for Vec2 {
    fn add_assign(&mut self, rhs: Self) {
        *self = *self + rhs;
    }
}

impl Sub for Vec2 {
    type Output = Self;
    fn sub(self, rhs: Self) -> Self {
        Self::new(self.x - rhs.x, self.y - rhs.y)
    }
}

impl SubAssign for Vec2 {
    fn sub_assign(&mut self, rhs: Self) {
        *self = *self - rhs;
    }
}

impl Mul<f32> for Vec2 {
    type Output = Self;
    fn mul(self, rhs: f32) -> Self {
        Self::new(self.x * rhs, self.y * rhs)
    }
}

impl Neg for Vec2 {
    type Output = Self;
    fn neg(self) -> Self {
        Self::new(-self.x, -self.y)
    }
}

impl From<[f32; 2]> for Vec2 {
    fn from([x, y]: [f32; 2]) -> Self {
        Self::new(x, y)
    }
}

impl From<Vec2> for [f32; 2] {
    fn from(v: Vec2) -> Self {
        [v.x, v.y]
    }
}

/// A size in logical pixels. Negative and non-finite sizes are clamped to zero by
/// [`sanitized`](Self::sanitized).
///
/// ```
/// use pragma_ui_core::geometry::Size;
///
/// let s = Size::new(1280.0, 720.0);
/// assert_eq!(s.area(), 921_600.0);
/// assert_eq!(Size::new(-5.0, f32::INFINITY).sanitized(), Size::ZERO);
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Size {
    /// The width.
    pub width: f32,
    /// The height.
    pub height: f32,
}

impl Size {
    /// A zero size.
    pub const ZERO: Self = Self::new(0.0, 0.0);

    /// A size from its width and height.
    #[must_use]
    pub const fn new(width: f32, height: f32) -> Self {
        Self { width, height }
    }

    /// `width × height`.
    #[must_use]
    pub fn area(self) -> f32 {
        self.width * self.height
    }

    /// The size as a vector `(width, height)`.
    #[must_use]
    pub const fn to_vec2(self) -> Vec2 {
        Vec2::new(self.width, self.height)
    }

    /// The size with non-finite or negative components replaced by `0.0`.
    #[must_use]
    pub fn sanitized(self) -> Self {
        Self::new(
            finite_or_zero(self.width).max(0.0),
            finite_or_zero(self.height).max(0.0),
        )
    }
}

/// An axis-aligned rectangle from `min` (top-left) to `max` (bottom-right), in logical pixels.
///
/// ```
/// use pragma_ui_core::geometry::{Rect, Size, Vec2};
///
/// let r = Rect::from_origin_size(Vec2::new(10.0, 20.0), Size::new(100.0, 50.0));
/// assert!(r.contains(Vec2::new(10.0, 20.0)));
/// assert!(!r.contains(Vec2::new(110.0, 20.0))); // `max` is exclusive
/// let clip = Rect::new(Vec2::ZERO, Vec2::new(50.0, 50.0));
/// assert_eq!(r.intersect(clip), Some(Rect::new(Vec2::new(10.0, 20.0), Vec2::new(50.0, 50.0))));
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Rect {
    /// The top-left corner (inclusive).
    pub min: Vec2,
    /// The bottom-right corner (exclusive).
    pub max: Vec2,
}

impl Rect {
    /// The empty rectangle at the origin.
    pub const ZERO: Self = Self::new(Vec2::ZERO, Vec2::ZERO);

    /// A rectangle from its corners.
    #[must_use]
    pub const fn new(min: Vec2, max: Vec2) -> Self {
        Self { min, max }
    }

    /// A rectangle from its top-left corner and size.
    #[must_use]
    pub fn from_origin_size(origin: Vec2, size: Size) -> Self {
        Self::new(origin, origin + size.to_vec2())
    }

    /// The width (never negative).
    #[must_use]
    pub fn width(self) -> f32 {
        (self.max.x - self.min.x).max(0.0)
    }

    /// The height (never negative).
    #[must_use]
    pub fn height(self) -> f32 {
        (self.max.y - self.min.y).max(0.0)
    }

    /// The size.
    #[must_use]
    pub fn size(self) -> Size {
        Size::new(self.width(), self.height())
    }

    /// The center point.
    #[must_use]
    pub fn center(self) -> Vec2 {
        (self.min + self.max) * 0.5
    }

    /// Whether the rectangle has no area.
    #[must_use]
    pub fn is_empty(self) -> bool {
        // Written with negations so that NaN counts as empty.
        !(self.max.x > self.min.x && self.max.y > self.min.y)
    }

    /// Whether `p` lies inside: `min` inclusive, `max` exclusive.
    #[must_use]
    pub fn contains(self, p: Vec2) -> bool {
        p.x >= self.min.x && p.y >= self.min.y && p.x < self.max.x && p.y < self.max.y
    }

    /// The overlap of two rectangles, or `None` if they do not overlap.
    #[must_use]
    pub fn intersect(self, other: Self) -> Option<Self> {
        let r = Self::new(self.min.max(other.min), self.max.min(other.max));
        (!r.is_empty()).then_some(r)
    }

    /// The smallest rectangle containing both.
    #[must_use]
    pub fn union(self, other: Self) -> Self {
        Self::new(self.min.min(other.min), self.max.max(other.max))
    }

    /// The rectangle moved by `offset`.
    #[must_use]
    pub fn translate(self, offset: Vec2) -> Self {
        Self::new(self.min + offset, self.max + offset)
    }

    /// The rectangle shrunk by `edges` on each side (grown for negative values).
    #[must_use]
    pub fn inset(self, edges: Edges<f32>) -> Self {
        Self::new(
            Vec2::new(self.min.x + edges.left, self.min.y + edges.top),
            Vec2::new(self.max.x - edges.right, self.max.y - edges.bottom),
        )
    }

    /// The rectangle with non-finite coordinates replaced by `0.0` and `max ≥ min`.
    #[must_use]
    pub fn sanitized(self) -> Self {
        let min = self.min.sanitized();
        Self::new(min, self.max.sanitized().max(min))
    }
}

/// A 2D affine transform: a 2×2 linear part and a translation, applied as
/// `p' = (a·x + c·y + tx, b·x + d·y + ty)`.
///
/// ```
/// use pragma_ui_core::geometry::{Affine2, Vec2};
///
/// let t = Affine2::translation(Vec2::new(10.0, 0.0)) * Affine2::scale(Vec2::splat(2.0));
/// assert_eq!(t.transform_point(Vec2::new(1.0, 1.0)), Vec2::new(12.0, 2.0));
/// let inv = t.inverse().expect("a scale of 2 is invertible");
/// assert_eq!(inv.transform_point(Vec2::new(12.0, 2.0)), Vec2::new(1.0, 1.0));
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Affine2 {
    /// The linear part in column order: `[a, b, c, d]`.
    pub matrix: [f32; 4],
    /// The translation.
    pub translation: Vec2,
}

impl Default for Affine2 {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Affine2 {
    /// The identity transform.
    pub const IDENTITY: Self = Self {
        matrix: [1.0, 0.0, 0.0, 1.0],
        translation: Vec2::ZERO,
    };

    /// A translation.
    #[must_use]
    pub const fn translation(offset: Vec2) -> Self {
        Self {
            matrix: [1.0, 0.0, 0.0, 1.0],
            translation: offset,
        }
    }

    /// A scale about the origin.
    #[must_use]
    pub const fn scale(factor: Vec2) -> Self {
        Self {
            matrix: [factor.x, 0.0, 0.0, factor.y],
            translation: Vec2::ZERO,
        }
    }

    /// A rotation about the origin by `radians`, clockwise on screen (`y` points down).
    /// `sin` and `cos` come from `libm`, equal on every platform (DECISIONS.md #53).
    #[must_use]
    pub fn rotation(radians: f32) -> Self {
        let (s, c) = (libm::sinf(radians), libm::cosf(radians));
        Self {
            matrix: [c, s, -s, c],
            translation: Vec2::ZERO,
        }
    }

    /// Applies the transform to a point.
    #[must_use]
    pub fn transform_point(self, p: Vec2) -> Vec2 {
        self.transform_vector(p) + self.translation
    }

    /// Applies the linear part only (no translation).
    #[must_use]
    pub fn transform_vector(self, v: Vec2) -> Vec2 {
        let [a, b, c, d] = self.matrix;
        Vec2::new(a * v.x + c * v.y, b * v.x + d * v.y)
    }

    /// The determinant of the linear part.
    #[must_use]
    pub fn determinant(self) -> f32 {
        let [a, b, c, d] = self.matrix;
        a * d - b * c
    }

    /// The inverse transform, or `None` if the transform is singular or not finite.
    #[must_use]
    pub fn inverse(self) -> Option<Self> {
        let det = self.determinant();
        if det == 0.0 || !det.is_finite() {
            return None;
        }
        let [a, b, c, d] = self.matrix;
        let inv = 1.0 / det;
        let linear = Self {
            matrix: [d * inv, -b * inv, -c * inv, a * inv],
            translation: Vec2::ZERO,
        };
        let t = -linear.transform_vector(self.translation);
        Some(Self {
            translation: t,
            ..linear
        })
    }
}

impl Mul for Affine2 {
    type Output = Self;

    /// The composition: `(self * rhs)` applies `rhs` first, then `self`.
    fn mul(self, rhs: Self) -> Self {
        let [a, b, c, d] = self.matrix;
        let [e, f, g, h] = rhs.matrix;
        Self {
            matrix: [a * e + c * f, b * e + d * f, a * g + c * h, b * g + d * h],
            translation: self.transform_point(rhs.translation),
        }
    }
}

/// Values for the four edges of a box (padding, margins, border widths, safe-area insets).
///
/// ```
/// use pragma_ui_core::geometry::Edges;
///
/// let padding = Edges::symmetric(8.0, 4.0);
/// assert_eq!(padding.left, 8.0);
/// assert_eq!(padding.top, 4.0);
/// assert_eq!(padding.horizontal(), 16.0);
/// assert_eq!(Edges::all(1_u8).map(u32::from), Edges::all(1_u32));
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Edges<T> {
    /// The top edge.
    pub top: T,
    /// The right edge.
    pub right: T,
    /// The bottom edge.
    pub bottom: T,
    /// The left edge.
    pub left: T,
}

impl<T: Copy> Edges<T> {
    /// Edges from each side, in CSS order: top, right, bottom, left.
    #[must_use]
    pub const fn new(top: T, right: T, bottom: T, left: T) -> Self {
        Self {
            top,
            right,
            bottom,
            left,
        }
    }

    /// The same value on all four edges.
    #[must_use]
    pub const fn all(v: T) -> Self {
        Self::new(v, v, v, v)
    }

    /// `horizontal` on the left and right edges, `vertical` on the top and bottom.
    #[must_use]
    pub const fn symmetric(horizontal: T, vertical: T) -> Self {
        Self::new(vertical, horizontal, vertical, horizontal)
    }

    /// Applies `f` to every edge.
    #[must_use]
    pub fn map<U: Copy>(self, mut f: impl FnMut(T) -> U) -> Edges<U> {
        Edges::new(f(self.top), f(self.right), f(self.bottom), f(self.left))
    }
}

impl Edges<f32> {
    /// `left + right`.
    #[must_use]
    pub fn horizontal(self) -> f32 {
        self.left + self.right
    }

    /// `top + bottom`.
    #[must_use]
    pub fn vertical(self) -> f32 {
        self.top + self.bottom
    }
}

/// Values for the four corners of a box (border radii).
///
/// ```
/// use pragma_ui_core::geometry::Corners;
///
/// let radii = Corners::all(6.0_f32);
/// assert_eq!(radii.top_left, 6.0);
/// assert_eq!(radii.map(|r| r * 2.0).bottom_right, 12.0);
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Corners<T> {
    /// The top-left corner.
    pub top_left: T,
    /// The top-right corner.
    pub top_right: T,
    /// The bottom-right corner.
    pub bottom_right: T,
    /// The bottom-left corner.
    pub bottom_left: T,
}

impl<T: Copy> Corners<T> {
    /// Corners clockwise from the top-left, as in CSS.
    #[must_use]
    pub const fn new(top_left: T, top_right: T, bottom_right: T, bottom_left: T) -> Self {
        Self {
            top_left,
            top_right,
            bottom_right,
            bottom_left,
        }
    }

    /// The same value on all four corners.
    #[must_use]
    pub const fn all(v: T) -> Self {
        Self::new(v, v, v, v)
    }

    /// Applies `f` to every corner.
    #[must_use]
    pub fn map<U: Copy>(self, mut f: impl FnMut(T) -> U) -> Corners<U> {
        Corners::new(
            f(self.top_left),
            f(self.top_right),
            f(self.bottom_right),
            f(self.bottom_left),
        )
    }
}

#[cfg(test)]
#[allow(clippy::arithmetic_side_effects)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn rect_union_and_empty() {
        let a = Rect::new(Vec2::ZERO, Vec2::splat(1.0));
        let b = Rect::new(Vec2::splat(2.0), Vec2::splat(3.0));
        assert_eq!(a.intersect(b), None);
        assert_eq!(a.union(b), Rect::new(Vec2::ZERO, Vec2::splat(3.0)));
        assert!(Rect::new(Vec2::splat(f32::NAN), Vec2::ONE).is_empty());
        assert!(
            !Rect::new(Vec2::splat(f32::NAN), Vec2::ONE)
                .sanitized()
                .is_empty()
        );
    }

    #[test]
    fn rotation_quarter_turn() {
        let r = Affine2::rotation(core::f32::consts::FRAC_PI_2);
        let p = r.transform_point(Vec2::new(1.0, 0.0));
        assert!((p.x - 0.0).abs() < 1e-6 && (p.y - 1.0).abs() < 1e-6);
        assert!(Affine2::scale(Vec2::ZERO).inverse().is_none());
    }

    #[test]
    fn inset_edges() {
        let r = Rect::new(Vec2::ZERO, Vec2::splat(10.0)).inset(Edges::all(2.0));
        assert_eq!(r, Rect::new(Vec2::splat(2.0), Vec2::splat(8.0)));
    }

    fn finite() -> impl Strategy<Value = f32> {
        -1.0e4_f32..1.0e4
    }

    proptest! {
        /// Sanitized values are always finite, and `max ≥ min` for rectangles.
        #[test]
        fn sanitized_is_finite(x in any::<f32>(), y in any::<f32>(), z in any::<f32>(), w in any::<f32>()) {
            let r = Rect::new(Vec2::new(x, y), Vec2::new(z, w)).sanitized();
            prop_assert!(r.min.is_finite() && r.max.is_finite());
            prop_assert!(r.max.x >= r.min.x && r.max.y >= r.min.y);
            let s = Size::new(x, y).sanitized();
            prop_assert!(s.width >= 0.0 && s.height >= 0.0 && s.width.is_finite());
        }

        /// The intersection lies inside both rectangles (oracle: containment of its corners).
        #[test]
        fn intersection_inside_both(a in finite(), b in finite(), c in finite(), d in finite(),
                                    e in finite(), f in finite(), g in finite(), h in finite()) {
            let r1 = Rect::new(Vec2::new(a.min(c), b.min(d)), Vec2::new(a.max(c), b.max(d)));
            let r2 = Rect::new(Vec2::new(e.min(g), f.min(h)), Vec2::new(e.max(g), f.max(h)));
            if let Some(i) = r1.intersect(r2) {
                prop_assert!(r1.contains(i.min) && r2.contains(i.min));
                prop_assert!(i.max.x <= r1.max.x && i.max.x <= r2.max.x);
                prop_assert!(i.max.y <= r1.max.y && i.max.y <= r2.max.y);
            }
        }

        /// `t * t⁻¹` maps points back (within rounding) for well-conditioned transforms.
        #[test]
        fn inverse_round_trip(angle in -6.0_f32..6.0, sx in 0.5_f32..4.0, sy in 0.5_f32..4.0,
                              tx in finite(), ty in finite(), px in finite(), py in finite()) {
            let t = Affine2::translation(Vec2::new(tx, ty)) * Affine2::rotation(angle)
                * Affine2::scale(Vec2::new(sx, sy));
            let inv = t.inverse().unwrap();
            let p = Vec2::new(px, py);
            let back = inv.transform_point(t.transform_point(p));
            prop_assert!((back - p).length() <= 1e-2 * (1.0 + p.length() + Vec2::new(tx, ty).length()));
        }
    }
}
