//! Text for the pragma UI (`docs/architecture.md` §9, DECISIONS.md #19, #20, #42, #54, #60).
//!
//! **Status: editor slice U3 (part of roadmap M3), and the editing model of U4.** What is here:
//!
//! | Item | What |
//! |---|---|
//! | [`FontStore`] | fonts from bytes (TrueType, OpenType, collections), checked once on add |
//! | [`Shaper`] | shaping with HarfRust (kerning, ligatures, marks), cached under a budget |
//! | [`layout_text`], [`TextLayout`] | UAX #14 line breaking, alignment, line height, max lines, truncation with `…`, measurement, carets and hit testing |
//! | [`raster`] | the coverage rasterizer: exact area coverage of flattened outlines, 4 subpixel positions |
//! | [`GlyphAtlas`] | `R8` pages, skyline packing, LRU page recycling under a budget, per-frame rasterization budget |
//! | [`TextSystem`] | all of the above for one UI, painting layouts as glyph quads into a `DrawList` |
//! | [`editing`] | the rope buffer (DECISIONS.md #54) and the single-line editing model |
//! | `bundled` | Noto Sans, Latin and Cyrillic (SIL OFL 1.1), with the feature `bundled-font` |
//!
//! Later in M3: fallback chains, bidi, script itemization, MSDF glyphs, rich spans, and the
//! user-content sanitizer.
//!
//! ```
//! # #[cfg(feature = "bundled-font")] {
//! use pragma_ui_text::{TextSettings, TextSystem, bundled};
//! use pragma_ui_text::pragma_ui_core::props::{TextOverflow, TextStyle, TextWrap};
//!
//! let mut text = TextSystem::new(TextSettings::default());
//! text.add_font(bundled::NOTO_SANS.to_vec())?;
//! let style = TextStyle::default().with_wrap(TextWrap::NoWrap).with_overflow(TextOverflow::Ellipsis);
//! let layout = text.layout("Настройки отображения", &style, Some(90.0));
//! assert!(layout.is_truncated() && layout.size().width <= 90.0);
//! # }
//! # Ok::<(), pragma_ui_text::TextError>(())
//! ```
#![forbid(unsafe_code)]
// Text layout and rasterization are `f32` arithmetic on positions; integer arithmetic is on
// indices bounded by the text and bitmap sizes, which are capped (`MAX_TEXT_BYTES`,
// `MAX_GLYPH_SIDE`).
#![allow(clippy::arithmetic_side_effects)]

mod atlas;
#[cfg(feature = "bundled-font")]
pub mod bundled;
pub mod editing;
mod font;
mod paragraph;
pub mod raster;
mod shape;
mod system;

pub use atlas::{AtlasCounters, AtlasGlyph, GlyphAtlas, GlyphKey, GlyphKind, Lookup, SUBPIXELS};
pub use font::{FontMetrics, FontStore, MAX_FONT_BYTES};
pub use paragraph::{
    MAX_TEXT_BYTES, MAX_TEXT_CLUSTERS, PositionedGlyph, SanitizedText, TextItem, TextLayout,
    TextLine, TextSpan, bidi_isolate, itemize_text, layout_text, reorder_text_items,
    rich_text_spans, sanitize_text,
};
pub use raster::{GlyphBitmap, MsdfBitmap, generate_msdf, rasterize, rasterize_lines};
pub use shape::{ShapedGlyph, ShapedRun, Shaper};
pub use system::{PaintedText, TextSettings, TextSystem};

/// The crate this one is built on.
pub use pragma_ui_core;

use pragma_ui_core::UiError;

/// An error of the text crate.
///
/// ```
/// use pragma_ui_text::TextError;
/// use pragma_ui_text::pragma_ui_core::UiError;
///
/// let e: UiError = TextError::UnknownFont.into();
/// assert!(e.to_string().contains("font"));
/// ```
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum TextError {
    /// The bytes are not a usable font.
    #[error("invalid font: {reason}")]
    #[non_exhaustive]
    InvalidFont {
        /// Why.
        reason: &'static str,
    },
    /// The font file is larger than [`MAX_FONT_BYTES`].
    #[error("font of {bytes} bytes is over the limit of {limit}")]
    #[non_exhaustive]
    FontTooLarge {
        /// Its size.
        bytes: usize,
        /// The limit.
        limit: usize,
    },
    /// No such font in the store.
    #[error("unknown font")]
    UnknownFont,
    /// Memory could not be reserved.
    #[error("out of memory growing the {what}")]
    #[non_exhaustive]
    OutOfMemory {
        /// What was growing.
        what: &'static str,
    },
}

impl From<TextError> for UiError {
    fn from(e: TextError) -> Self {
        match e {
            TextError::InvalidFont { reason } => UiError::invalid_data("font", reason),
            TextError::FontTooLarge { limit, .. } => {
                UiError::capacity_exhausted("font bytes", u32::try_from(limit).unwrap_or(u32::MAX))
            }
            TextError::UnknownFont => UiError::invalid_data("font", "unknown font"),
            TextError::OutOfMemory { what } => UiError::out_of_memory(what),
        }
    }
}
