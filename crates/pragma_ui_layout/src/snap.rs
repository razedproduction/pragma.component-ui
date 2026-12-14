//! Scaling and physical pixel snapping (`docs/architecture.md` §8, DECISIONS.md #22).

use pragma_ui_core::geometry::{Rect, Vec2};

/// How a root's logical pixels map to physical pixels, on top of the display's scale factor.
/// `Reference { width, height, match }` for HUDs authored at a reference resolution joins in
/// roadmap M2.
///
/// ```
/// use pragma_ui_layout::ScaleMode;
///
/// assert_eq!(ScaleMode::default().scale(2.0), 2.0);
/// assert_eq!(ScaleMode::Constant { scale: 1.5 }.scale(2.0), 3.0);
/// assert_eq!(ScaleMode::Constant { scale: f32::NAN }.scale(2.0), 2.0);
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum ScaleMode {
    /// A constant user scale (accessibility, density) times the display scale.
    Constant {
        /// The user scale; `1.0` is the display's own.
        scale: f32,
    },
}

impl Default for ScaleMode {
    fn default() -> Self {
        Self::Constant { scale: 1.0 }
    }
}

impl ScaleMode {
    /// Physical pixels per logical pixel for a display scale factor. A non-finite or
    /// non-positive user scale counts as 1.
    #[must_use]
    pub fn scale(self, scale_factor: f32) -> f32 {
        let user = match self {
            Self::Constant { scale } => scale,
        };
        let user = if user.is_finite() && user > 0.0 {
            user
        } else {
            1.0
        };
        let s = user * scale_factor;
        if s.is_finite() && s > 0.0 { s } else { 1.0 }
    }
}

/// A coordinate in logical pixels rounded to the nearest physical pixel edge. Rounding each
/// edge (not each size) is what keeps adjacent boxes exactly adjacent: a shared logical edge
/// becomes one physical edge.
///
/// ```
/// use pragma_ui_layout::snap;
///
/// assert_eq!(snap(10.3, 2.0), 21.0);
/// assert_eq!(snap(f32::NAN, 2.0), 0.0);
/// ```
#[must_use]
pub fn snap(v: f32, scale: f32) -> f32 {
    let p = libm::roundf(v * scale);
    if p.is_finite() { p } else { 0.0 }
}

/// A rectangle in logical pixels as a whole-pixel rectangle in physical pixels.
///
/// ```
/// use pragma_ui_layout::snap_rect;
/// use pragma_ui_layout::pragma_ui_core::geometry::{Rect, Vec2};
///
/// let r = snap_rect(Rect::new(Vec2::new(0.4, 0.6), Vec2::new(10.5, 3.2)), 1.0);
/// assert_eq!(r, Rect::new(Vec2::new(0.0, 1.0), Vec2::new(11.0, 3.0)));
/// ```
#[must_use]
pub fn snap_rect(r: Rect, scale: f32) -> Rect {
    let min = Vec2::new(snap(r.min.x, scale), snap(r.min.y, scale));
    let max = Vec2::new(snap(r.max.x, scale), snap(r.max.y, scale));
    Rect::new(min, max.max(min))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        /// Boxes placed edge to edge stay edge to edge after snapping: no gaps, no overlaps.
        #[test]
        fn adjacent_boxes_never_gap_or_overlap(
            widths in proptest::collection::vec(0.0_f32..80.0, 1..40),
            start in -100.0_f32..100.0,
            scale in prop_oneof![Just(1.0_f32), Just(1.25), Just(1.5), Just(2.0), 0.5_f32..3.0],
        ) {
            let mut x = start;
            let mut prev: Option<Rect> = None;
            for w in widths {
                let r = Rect::new(Vec2::new(x, 0.0), Vec2::new(x + w, 10.0));
                let s = snap_rect(r, scale);
                if let Some(p) = prev {
                    prop_assert_eq!(p.max.x, s.min.x);
                }
                prop_assert!(s.max.x >= s.min.x);
                prev = Some(s);
                x += w;
            }
        }
    }
}
