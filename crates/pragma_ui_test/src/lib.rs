//! A headless test harness for UIs built with the pragma UI.
//!
//! **Status: M0, repository foundation.** Planned from M1, growing with each milestone
//! (DECISIONS.md #51): `UiTester` steps frames deterministically; finds nodes by key path, role,
//! text or selector; drives mouse, touch, keyboard, gamepad navigation actions and IME per user;
//! asserts focus, computed styles, layout boxes, warnings and output requests; and dumps the
//! laid-out tree as text for snapshot tests (`docs/architecture.md` §19). The component's own
//! tests use it, so games test their UI with the same tool.
//!
//! ```
//! // Built on the runtime, whose version it shares (lockstep, DECISIONS.md #4).
//! use pragma_ui_test::pragma_ui_runtime::core::UiError;
//! # let _ = std::marker::PhantomData::<UiError>;
//! ```
#![forbid(unsafe_code)]

/// The runtime this crate is built on.
pub use pragma_ui_runtime;
