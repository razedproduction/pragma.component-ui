//! A fast, fault-tolerant UI framework for games and tools built on
//! [`pragma_core`](https://docs.rs/pragma_core).
//!
//! **Status: M0, repository foundation.** This facade re-exports the UI's crates behind
//! features; `docs/architecture.md` in the repository describes the design and
//! `docs/roadmap.md` the order it lands in.
//!
//! | Feature | Default | Crate | Module |
//! |---|---|---|---|
//! | — | always | `pragma_ui_core`: ids, tree, signals, commands, input and draw data | [`core`] |
//! | — | always | `pragma_ui_style`: style model, PSS sheets, themes | [`style`] |
//! | — | always | `pragma_ui_text`: fonts, shaping, paragraphs, glyph atlases, editing | [`text`] |
//! | — | always | `pragma_ui_layout`: flex, grid, stack, anchors | [`layout`] |
//! | — | always | `pragma_ui_paint`: tessellation into a `UiMesh` | [`paint`] |
//! | — | always | `pragma_ui_runtime`: `Ui`, views, immediate facade, input, focus | [`runtime`] |
//! | `widgets` | ✅ | `pragma_ui_widgets`: game and tool widgets, default theme | `widgets` |
//!
//! The UI draws nothing itself: it produces a `UiMesh` that a renderer draws. The bridge to
//! `pragma_renderer` is the separate crate `pragma_ui_renderer` (roadmap M6).
//!
//! ```
//! use pragma_ui::UiError;
//! use pragma_ui::pragma_core::base::BaseError;
//!
//! let error = UiError::from(BaseError::CapacityExhausted);
//! assert!(!error.is_out_of_memory());
//! ```
#![forbid(unsafe_code)]

pub use pragma_ui_runtime::core::{UiError, pragma_core};
pub use pragma_ui_runtime::{core, layout, paint, style, text};

/// The runtime: `Ui`, the frame, views, the immediate facade, input, focus (`pragma_ui_runtime`).
pub use pragma_ui_runtime as runtime;

/// The widget library and the default theme (`pragma_ui_widgets`).
#[cfg(feature = "widgets")]
pub use pragma_ui_widgets as widgets;
