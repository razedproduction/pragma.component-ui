//! The pragma UI runtime.
//!
//! **Status: M0, repository foundation.** Planned (roadmap M1–M5): `Ui`, the single owner of a
//! UI tree, and its frame — commands → input → reactive flush → style → layout → animation →
//! paint → output; declarative views over signals; the immediate facade for tools and debug
//! panels; input dispatch, hit testing, gestures, focus and spatial (gamepad) navigation;
//! animation; world-anchored elements (`docs/architecture.md` §3–§6, §11–§15).
//!
//! The runtime is built on every layer-1 crate, re-exported under short names:
//!
//! ```
//! use pragma_ui_runtime::core::UiError;
//! use pragma_ui_runtime::{layout, paint, style, text};
//! # let _ = std::marker::PhantomData::<UiError>;
//! ```
#![forbid(unsafe_code)]

/// The UI core: ids, the tree, signals, commands, input and draw data (`pragma_ui_core`).
pub use pragma_ui_core as core;
/// Layout (`pragma_ui_layout`).
pub use pragma_ui_layout as layout;
/// Painting (`pragma_ui_paint`).
pub use pragma_ui_paint as paint;
/// Styling (`pragma_ui_style`).
pub use pragma_ui_style as style;
/// Text (`pragma_ui_text`).
pub use pragma_ui_text as text;
