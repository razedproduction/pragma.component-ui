//! Layout for the pragma UI.
//!
//! **Status: M0, repository foundation.** Planned (roadmap M2): an incremental layout engine
//! with flexbox, grid, stack (overlay), anchors for HUDs and absolute positioning, scroll
//! content, right-to-left mirroring, pixel snapping and a measure protocol for text and custom
//! nodes; deterministic and allocation-free in steady state (`docs/architecture.md` §8).
//!
//! ```
//! // Built on pragma_ui_core, whose version it shares (lockstep, DECISIONS.md #4).
//! use pragma_ui_layout::pragma_ui_core::UiError;
//! # let _ = std::marker::PhantomData::<UiError>;
//! ```
#![forbid(unsafe_code)]

/// The crate this one is built on.
pub use pragma_ui_core;
