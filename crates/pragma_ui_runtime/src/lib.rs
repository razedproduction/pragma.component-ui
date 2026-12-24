//! The pragma UI runtime: `Ui`, its frame, behaviors and transactional handlers.
//!
//! **Status: editor slice U1 (roadmap M1, in progress).** What is here:
//!
//! - [`Ui`]: the single owner of a UI tree (DECISIONS.md #11). It applies [`UiCommands`]
//!   handed over by other threads, delivers events to behaviors and runs the frame —
//!   commands → input → react → style → layout → animate → paint → output (DECISIONS.md #14).
//!   Stages 3–7 visit only dirty nodes and fill in with their milestones; an idle frame does
//!   nothing and allocates nothing.
//! - [`Behavior`]s: state and event handling attached to nodes, owned by them and dropped with
//!   them (DECISIONS.md #15).
//! - [`Cx`]: the handler's context. Changes are **staged** and committed atomically when the
//!   handler returns `Ok`; a panic or an error discards them and quarantines the behavior until
//!   [`Ui::retry`] (DECISIONS.md #30, #39).
//! - [`UiSettings`].
//!
//! Planned (roadmap M2–M5): style, layout, text and paint in their stages; input dispatch,
//! focus and navigation; the immediate facade; then the reactive runtime and declarative views
//! (DECISIONS.md #56).
//!
//! The runtime is built on every layer-1 crate, re-exported under short names:
//!
//! ```
//! use pragma_ui_runtime::core::UiError;
//! use pragma_ui_runtime::{layout, paint, style, text};
//! # let _ = std::marker::PhantomData::<UiError>;
//! ```
#![forbid(unsafe_code)]

mod behavior;
mod cx;
mod immediate;
mod input;
mod node_api;
mod nodes;
pub mod reactive;
mod resources;
mod settings;
mod stages;
mod ui;

pub use behavior::{
    Behavior, ClickInput, DragInput, DragPhase, FocusInput, HandlerError, HandlerResult, Phase,
    PointerAction, PointerInput, UiEvent, WheelInput,
};
pub use cx::Cx;
pub use immediate::Im;
pub use node_api::StylePropertyError;
pub use nodes::{NodeStore, TextSelection};
pub use reactive::{Effect, Memo, ReactiveDependency, Signal};
pub use settings::UiSettings;
pub use ui::Ui;

pub use pragma_ui_core::commands::UiCommands;
pub use pragma_ui_core::input::UiInput;
pub use pragma_ui_core::output::UiOutput;
pub use pragma_ui_core::report::UiReport;

/// The UI core: ids, the tree, commands, input and draw data (`pragma_ui_core`).
pub use pragma_ui_core as core;
/// The `pragma_core` the UI is built with (DECISIONS.md #2).
pub use pragma_ui_core::pragma_core;
/// Layout (`pragma_ui_layout`).
pub use pragma_ui_layout as layout;
/// Painting (`pragma_ui_paint`).
pub use pragma_ui_paint as paint;
/// Styling (`pragma_ui_style`).
pub use pragma_ui_style as style;
/// Text (`pragma_ui_text`).
pub use pragma_ui_text as text;
