//! Text for the pragma UI.
//!
//! **Status: M0, repository foundation.** Planned (roadmap M3): fonts from engine-provided
//! bytes, fallback chains per script, shaping (`rustybuzz`), bidirectional text, line breaking
//! and grapheme clusters, rich paragraphs, glyph atlases with crisp coverage glyphs for small
//! text and MSDF glyphs for scaled and world-space text, and the editing model (cursor,
//! selection, IME composition, undo) (`docs/architecture.md` §9).
//!
//! ```
//! // Built on pragma_ui_core, whose version it shares (lockstep, DECISIONS.md #4).
//! use pragma_ui_text::pragma_ui_core::UiError;
//! # let _ = std::marker::PhantomData::<UiError>;
//! ```
#![forbid(unsafe_code)]

/// The crate this one is built on.
pub use pragma_ui_core;
