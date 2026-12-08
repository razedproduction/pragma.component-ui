//! The widget library of the pragma UI.
//!
//! **Status: M0, repository foundation.** Planned (roadmap M5, M7): game widgets (button, toggle,
//! slider, text field, scroll view, list, tabs, progress, popup, tooltip, modal, radial menu)
//! and tool widgets (virtualized table and tree, menus, context menus, drag and drop, docking,
//! property grid, color picker), with the default theme as a PSS sheet. Every widget is built
//! only on the public API of `pragma_ui_runtime`, so third-party widgets have exactly the same
//! access (`docs/architecture.md` §14).
//!
//! ```
//! // Built on the runtime, whose version it shares (lockstep, DECISIONS.md #4).
//! use pragma_ui_widgets::pragma_ui_runtime::core::UiError;
//! # let _ = std::marker::PhantomData::<UiError>;
//! ```
#![forbid(unsafe_code)]

/// The runtime this crate is built on.
pub use pragma_ui_runtime;
