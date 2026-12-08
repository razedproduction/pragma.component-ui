//! Styling for the pragma UI.
//!
//! **Status: M0, repository foundation.** Planned (roadmap M4): the typed style model shared by
//! Rust code and style sheets; **PSS**, a CSS subset with selectors (type, class, name,
//! pseudo-classes such as `:hover`, `:focus-visible`, `:disabled`), specificity, variables,
//! themes and conditions on input modality and size classes; transitions; hot reload that keeps
//! the previous sheet on an error (`docs/architecture.md` §7).
//!
//! ```
//! // Built on pragma_ui_core, whose version it shares (lockstep, DECISIONS.md #4).
//! use pragma_ui_style::pragma_ui_core::UiError;
//! # let _ = std::marker::PhantomData::<UiError>;
//! ```
#![forbid(unsafe_code)]

/// The crate this one is built on.
pub use pragma_ui_core;
