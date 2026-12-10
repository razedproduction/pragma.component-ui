//! Colors: sRGB as authored, linear for blending (`docs/architecture.md` §7, §10).
//!
//! Styles and themes write colors in sRGB ([`Color`], 8 bits per channel, straight alpha);
//! interpolation and blending happen in linear light ([`LinearColor`]); the mesh carries
//! premultiplied sRGB bytes ([`Color::to_premultiplied`]). The transfer functions use `libm`, so
//! conversions are bit-identical on every platform (DECISIONS.md #53).

/// An sRGB color with straight (non-premultiplied) alpha, 8 bits per channel.
///
/// ```
/// use pragma_ui_core::color::Color;
///
/// let accent = Color::from_hex(0x4fc3f7ff);
/// assert_eq!(accent, Color::rgb(0x4f, 0xc3, 0xf7));
/// assert_eq!(accent.with_alpha(0x80).a, 0x80);
/// // Round trip through linear light is exact for every 8-bit value.
/// assert_eq!(accent.to_linear().to_srgb(), accent);
/// // Half-transparent white, premultiplied for the mesh.
/// assert_eq!(Color::rgba(255, 255, 255, 128).to_premultiplied(), [128, 128, 128, 128]);
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Color {
    /// Red, sRGB-encoded.
    pub r: u8,
    /// Green, sRGB-encoded.
    pub g: u8,
    /// Blue, sRGB-encoded.
    pub b: u8,
    /// Alpha, linear (straight, not premultiplied).
    pub a: u8,
}

impl Color {
    /// Fully transparent black.
    pub const TRANSPARENT: Self = Self::rgba(0, 0, 0, 0);
    /// Opaque black.
    pub const BLACK: Self = Self::rgb(0, 0, 0);
    /// Opaque white.
    pub const WHITE: Self = Self::rgb(255, 255, 255);

    /// An opaque color.
    #[must_use]
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self::rgba(r, g, b, 255)
    }

    /// A color with alpha.
    #[must_use]
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    /// A color from `0xRRGGBBAA`.
    #[must_use]
    pub const fn from_hex(rgba: u32) -> Self {
        let [r, g, b, a] = rgba.to_be_bytes();
        Self::rgba(r, g, b, a)
    }

    /// The color as `0xRRGGBBAA`.
    #[must_use]
    pub const fn to_hex(self) -> u32 {
        u32::from_be_bytes([self.r, self.g, self.b, self.a])
    }

    /// The same color with another alpha.
    #[must_use]
    pub const fn with_alpha(self, a: u8) -> Self {
        Self { a, ..self }
    }

    /// The color in linear light, alpha in `0.0..=1.0`.
    #[must_use]
    pub fn to_linear(self) -> LinearColor {
        LinearColor::new(
            srgb_to_linear(self.r),
            srgb_to_linear(self.g),
            srgb_to_linear(self.b),
            f32::from(self.a) / 255.0,
        )
    }

    /// Premultiplied sRGB bytes `[r, g, b, a]`, the vertex color format of the `UiMesh`
    /// (DECISIONS.md #23). Each channel is `round(c × a / 255)`.
    #[must_use]
    pub fn to_premultiplied(self) -> [u8; 4] {
        let a = u16::from(self.a);
        let mul = |c: u8| -> u8 {
            // c·a ≤ 255·255, +127 rounds; the quotient is ≤ 255.
            let p = u16::from(c).saturating_mul(a).saturating_add(127) / 255;
            u8::try_from(p).unwrap_or(u8::MAX)
        };
        [mul(self.r), mul(self.g), mul(self.b), self.a]
    }
}

/// A color in linear light with straight alpha, `f32` per channel.
///
/// Interpolate colors here, not in sRGB: halfway between red and green is then a bright yellow,
/// not a muddy one (DECISIONS.md #26).
///
/// ```
/// use pragma_ui_core::color::{Color, LinearColor};
///
/// let mid = Color::rgb(255, 0, 0).to_linear().lerp(Color::rgb(0, 255, 0).to_linear(), 0.5);
/// assert_eq!(mid.to_srgb(), Color::rgb(188, 188, 0));
/// assert_eq!(LinearColor::new(f32::NAN, 2.0, -1.0, 1.0).to_srgb(), Color::rgb(0, 255, 0));
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct LinearColor {
    /// Red, linear.
    pub r: f32,
    /// Green, linear.
    pub g: f32,
    /// Blue, linear.
    pub b: f32,
    /// Alpha.
    pub a: f32,
}

impl LinearColor {
    /// A color from linear channels.
    #[must_use]
    pub const fn new(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }

    /// Linear interpolation of every channel: `self` at `t = 0`, `other` at `t = 1`.
    #[must_use]
    pub fn lerp(self, other: Self, t: f32) -> Self {
        let l = |a: f32, b: f32| a + (b - a) * t;
        Self::new(
            l(self.r, other.r),
            l(self.g, other.g),
            l(self.b, other.b),
            l(self.a, other.a),
        )
    }

    /// The color encoded as sRGB bytes; channels are clamped to `0.0..=1.0` and NaN becomes 0.
    #[must_use]
    pub fn to_srgb(self) -> Color {
        Color::rgba(
            linear_to_srgb(self.r),
            linear_to_srgb(self.g),
            linear_to_srgb(self.b),
            unit_to_u8(self.a),
        )
    }
}

/// `0.0..=1.0` → `0..=255`, rounding; NaN → 0.
fn unit_to_u8(v: f32) -> u8 {
    let v = if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) };
    // In 0.0..=255.5 after the clamp, so the cast cannot truncate out of range.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let byte = libm::floorf(v * 255.0 + 0.5) as u8;
    byte
}

/// The sRGB transfer function, decoding (IEC 61966-2-1).
fn srgb_to_linear(c: u8) -> f32 {
    let c = f32::from(c) / 255.0;
    if c <= 0.040_45 {
        c / 12.92
    } else {
        libm::powf((c + 0.055) / 1.055, 2.4)
    }
}

/// The sRGB transfer function, encoding.
fn linear_to_srgb(v: f32) -> u8 {
    let v = if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) };
    let c = if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * libm::powf(v, 1.0 / 2.4) - 0.055
    };
    unit_to_u8(c)
}

#[cfg(test)]
#[allow(clippy::arithmetic_side_effects)]
mod tests {
    use super::*;

    #[test]
    fn srgb_round_trip_is_exact_for_every_byte() {
        for v in 0..=255_u8 {
            assert_eq!(linear_to_srgb(srgb_to_linear(v)), v, "byte {v}");
        }
    }

    #[test]
    fn premultiplied_extremes() {
        assert_eq!(Color::WHITE.to_premultiplied(), [255; 4]);
        assert_eq!(Color::TRANSPARENT.to_premultiplied(), [0; 4]);
        assert_eq!(Color::from_hex(0x1234_5678).to_hex(), 0x1234_5678);
    }
}
