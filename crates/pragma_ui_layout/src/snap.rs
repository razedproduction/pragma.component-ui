//! Scaling and physical pixel snapping (`docs/architecture.md` §8, DECISIONS.md #22).

use pragma_ui_core::geometry::{Rect, Vec2};

/// How a root's logical pixels map to physical pixels, on top of the display's scale factor.
/// `Reference { width, height, match }` supports HUDs authored at a reference resolution.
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
    /// Scales a reference-resolution HUD to fit the current viewport.
    Reference {
        /// Authored reference width.
        width: f32,
        /// Authored reference height.
        height: f32,
        /// Match the viewport's width or height.
        match_width_or_height: ReferenceMatch,
    },
}

/// Which axis a reference scale uses.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ReferenceMatch {
    /// Match the reference and viewport widths.
    #[default]
    Width,
    /// Match the reference and viewport heights.
    Height,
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
            Self::Reference { .. } => 1.0,
        };
        let user = if user.is_finite() && user > 0.0 {
            user
        } else {
            1.0
        };
        let s = user * scale_factor;
        if s.is_finite() && s > 0.0 { s } else { 1.0 }
    }

    /// Physical pixels per logical pixel for a reference resolution and viewport.
    #[must_use]
    pub fn scale_for(self, scale_factor: f32, viewport: pragma_ui_core::geometry::Size) -> f32 {
        match self {
            Self::Constant { .. } => self.scale(scale_factor),
            Self::Reference {
                width,
                height,
                match_width_or_height,
            } => {
                if !width.is_finite()
                    || !height.is_finite()
                    || width <= 0.0
                    || height <= 0.0
                    || !viewport.width.is_finite()
                    || !viewport.height.is_finite()
                {
                    return self.scale(scale_factor);
                }
                let ratio = match match_width_or_height {
                    ReferenceMatch::Width => viewport.width / width,
                    ReferenceMatch::Height => viewport.height / height,
                };
                let display = if scale_factor.is_finite() && scale_factor > 0.0 {
                    scale_factor
                } else {
                    1.0
                };
                let result = ratio * display;
                if result.is_finite() && result > 0.0 {
                    result
                } else {
                    1.0
                }
            }
        }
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
    use pragma_ui_core::geometry::Size;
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

    #[test]
    fn reference_scale_matches_width_or_height() {
        let width = ScaleMode::Reference {
            width: 1920.0,
            height: 1080.0,
            match_width_or_height: ReferenceMatch::Width,
        };
        assert_eq!(width.scale_for(1.0, Size::new(960.0, 540.0)), 0.5);
        let height = ScaleMode::Reference {
            width: 1920.0,
            height: 1080.0,
            match_width_or_height: ReferenceMatch::Height,
        };
        assert_eq!(height.scale_for(2.0, Size::new(960.0, 540.0)), 1.0);
    }
}
