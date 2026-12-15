//! Lengths and units (`docs/architecture.md` §7, DECISIONS.md #22).
//!
//! Layout runs in logical pixels; a [`Length`] names a value in one of the style units and
//! resolves to logical pixels against a [`LengthContext`]. Grid tracks (`fr`) are a layout
//! concept and live with the grid in the layout crate.

/// A length in one of the style units.
///
/// ```
/// use pragma_ui_core::length::{Length, LengthContext, pct, px};
///
/// let cx = LengthContext::new(200.0, 16.0, 16.0, (1280.0, 720.0));
/// assert_eq!(px(12.0).resolve(&cx), 12.0);
/// assert_eq!(pct(50.0).resolve(&cx), 100.0);
/// assert_eq!(Length::Em(2.0).resolve(&cx), 32.0);
/// assert_eq!(Length::Vmin(10.0).resolve(&cx), 72.0);
/// assert_eq!(Length::Px(f32::NAN).resolve(&cx), 0.0); // non-finite values resolve to zero
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum Length {
    /// Logical pixels.
    Px(f32),
    /// Percent of the reference length (usually the containing block's size on the same axis).
    Percent(f32),
    /// Multiples of the node's font size.
    Em(f32),
    /// Multiples of the root's font size.
    Rem(f32),
    /// Percent of the root viewport's width.
    Vw(f32),
    /// Percent of the root viewport's height.
    Vh(f32),
    /// Percent of the smaller of the root viewport's width and height.
    Vmin(f32),
}

impl Default for Length {
    fn default() -> Self {
        Self::Px(0.0)
    }
}

/// `Length::Px(v)`.
#[must_use]
pub const fn px(v: f32) -> Length {
    Length::Px(v)
}

/// `Length::Percent(v)`.
#[must_use]
pub const fn pct(v: f32) -> Length {
    Length::Percent(v)
}

impl Length {
    /// The length in logical pixels. A non-finite value or result resolves to `0.0`, so game data
    /// with NaN in it cannot poison layout (DECISIONS.md #30).
    #[must_use]
    pub fn resolve(self, cx: &LengthContext) -> f32 {
        let v = match self {
            Self::Px(v) => v,
            Self::Percent(p) => p * cx.reference / 100.0,
            Self::Em(e) => e * cx.font_size,
            Self::Rem(e) => e * cx.root_font_size,
            Self::Vw(p) => p * cx.viewport.0 / 100.0,
            Self::Vh(p) => p * cx.viewport.1 / 100.0,
            Self::Vmin(p) => p * cx.viewport.0.min(cx.viewport.1) / 100.0,
        };
        if v.is_finite() { v } else { 0.0 }
    }
}

/// What a [`Length`] resolves against.
///
/// ```
/// use pragma_ui_core::length::{Length, LengthContext};
///
/// let cx = LengthContext::new(0.0, 14.0, 16.0, (800.0, 600.0));
/// assert_eq!(Length::Rem(1.5).resolve(&cx), 24.0);
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct LengthContext {
    /// The length that 100 % refers to.
    pub reference: f32,
    /// The node's font size, for `em`.
    pub font_size: f32,
    /// The root's font size, for `rem`.
    pub root_font_size: f32,
    /// The root viewport `(width, height)`, for `vw`, `vh` and `vmin`.
    pub viewport: (f32, f32),
}

impl LengthContext {
    /// A context from its parts.
    #[must_use]
    pub const fn new(
        reference: f32,
        font_size: f32,
        root_font_size: f32,
        viewport: (f32, f32),
    ) -> Self {
        Self {
            reference,
            font_size,
            root_font_size,
            viewport,
        }
    }
}

impl From<f32> for Length {
    /// Logical pixels: `Length::from(8.0) == px(8.0)`.
    fn from(v: f32) -> Self {
        Self::Px(v)
    }
}
