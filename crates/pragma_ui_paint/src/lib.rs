//! Painting for the pragma UI.
//!
//! **Status: M0, repository foundation.** Planned (roadmap M2): draw lists of rounded rectangles,
//! borders, shadows, gradients, images, 9-slice images and glyph runs, tessellated with
//! anti-aliased edges into a `UiMesh` of batches (texture, clip rectangle, kind), cached per node
//! and per layer so that an unchanged UI costs nothing to paint (`docs/architecture.md` §10).
//!
//! ```
//! // Built on pragma_ui_core, whose version it shares (lockstep, DECISIONS.md #4).
//! use pragma_ui_paint::pragma_ui_core::UiError;
//! # let _ = std::marker::PhantomData::<UiError>;
//! ```
#![forbid(unsafe_code)]

/// The crate this one is built on.
pub use pragma_ui_core;
