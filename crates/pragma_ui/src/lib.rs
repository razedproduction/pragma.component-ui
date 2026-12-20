//! A fast, fault-tolerant UI framework for games and tools built on
//! [`pragma_core`](https://docs.rs/pragma_core).
//!
//! **Status: editor slice U1 (roadmap M1, in progress).** The core is in: geometry and color,
//! the UI's own ids and keys, the retained node tree, command buffers, input and output data,
//! reports with stable warning codes, behaviors with transactional handlers and panic
//! containment, and the frame skeleton. `docs/architecture.md` in the repository describes the
//! design and `docs/roadmap.md` the order the rest lands in.
//!
//! | Feature | Default | Crate | Module |
//! |---|---|---|---|
//! | — | always | `pragma_ui_core`: ids, tree, commands, input and draw data | [`core`] |
//! | — | always | `pragma_ui_style`: style model, PSS sheets, themes | [`style`] |
//! | — | always | `pragma_ui_text`: fonts, shaping, paragraphs, glyph atlases, editing | [`text`] |
//! | — | always | `pragma_ui_layout`: flex, grid, stack, anchors | [`layout`] |
//! | — | always | `pragma_ui_paint`: tessellation into a `UiMesh` | [`paint`] |
//! | — | always | `pragma_ui_runtime`: `Ui`, behaviors, the frame | [`runtime`] |
//! | `widgets` | ✅ | `pragma_ui_widgets`: game and tool widgets, default theme | `widgets` |
//!
//! The UI draws nothing itself: it produces a `UiMesh` that a renderer draws. The bridge to
//! `pragma_renderer` is the separate crate `pragma_ui_renderer` (roadmap M6). The headless
//! example `ui_sim` runs a whole session and checks it frame by frame on 1 and 4 workers.
//!
//! ```
//! use pragma_ui::prelude::*;
//!
//! let pool = ThreadPool::new(PoolConfig::default().with_workers(1))?;
//! let mut ui = Ui::new(UiSettings::default())?;
//!
//! // Another thread records a screen; the owner applies it.
//! let mut commands = UiCommands::new();
//! let menu = commands.spawn_root(NodeDesc::element().with_key("menu"));
//! commands.spawn(menu, NodeDesc::element().with_key("play"));
//! ui.apply(commands)?;
//!
//! assert!(ui.find("menu/play").is_some());
//!
//! let output = ui.frame(&pool, &UiInput::new(0.0, Size::new(1280.0, 720.0)))?;
//! assert!(!output.report.has_warnings());
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! PSS can set a widget's base properties while Rust continues to supply typed styles:
//!
//! ```
//! use std::cell::Cell;
//! use std::sync::Arc;
//! use pragma_ui::prelude::*;
//! use pragma_ui::core::length::Length;
//!
//! let pool = ThreadPool::new(PoolConfig::default().with_workers(1))?;
//! let mut ui = Ui::new(UiSettings::default())?;
//! ui.reload_style_sheet(
//!     "@pss 1; .warning { background: #e53935; } .warning:hover { background: #b71c1c; }",
//! )?;
//! let rust_style = Arc::new(StyleRules::new(Style::new().padding(8.0)));
//! let node = Cell::new(None);
//! let input = UiInput::new(0.0, Size::new(640.0, 480.0));
//! {
//!     let _output = ui.frame_with(&pool, &input, |im| {
//!         let button = im.node();
//!         im.style(button, &rust_style);
//!         im.style_type(button, Some("button"));
//!         im.style_class(button, "warning");
//!         im.state(button, StateFlags::HOVERED, true);
//!         node.set(Some(button));
//!     })?;
//! }
//! let button = ui.style(node.get().unwrap()).unwrap();
//! assert_eq!(button.base.visual.background, Color::rgb(183, 28, 28));
//! assert_eq!(button.base.layout.padding.top, Length::Px(8.0));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
#![forbid(unsafe_code)]

pub use pragma_ui_runtime::core::{UiError, pragma_core};
pub use pragma_ui_runtime::{core, layout, paint, style, text};

/// The runtime: `Ui`, behaviors, the frame (`pragma_ui_runtime`).
pub use pragma_ui_runtime as runtime;

/// The widget library and the default theme (`pragma_ui_widgets`).
#[cfg(feature = "widgets")]
pub use pragma_ui_widgets as widgets;

/// The names most UI code needs.
///
/// ```
/// use pragma_ui::prelude::*;
///
/// let desc = NodeDesc::element().with_key("hud");
/// assert_eq!(desc.key, Some(NodeKey::name("hud")));
/// ```
pub mod prelude {
    pub use pragma_ui_runtime::core::UiError;
    pub use pragma_ui_runtime::core::color::{Color, LinearColor};
    pub use pragma_ui_runtime::core::commands::{LocalId, NodeRef, UiCommands};
    pub use pragma_ui_runtime::core::geometry::{Affine2, Corners, Edges, Rect, Size, Vec2};
    pub use pragma_ui_runtime::core::id::{NodeId, UiId};
    pub use pragma_ui_runtime::core::input::{InputEvent, UiInput, UserId};
    pub use pragma_ui_runtime::core::key::{KeyPath, NodeKey};
    pub use pragma_ui_runtime::core::mesh::{RecordedUiFrame, UiRecorder};
    pub use pragma_ui_runtime::core::output::UiOutput;
    pub use pragma_ui_runtime::core::report::{UiReport, UiWarning, WarningCode};
    pub use pragma_ui_runtime::core::tree::{NodeDesc, NodeKind};
    pub use pragma_ui_runtime::pragma_core::jobs::{PoolConfig, ThreadPool};
    pub use pragma_ui_runtime::style::{
        AbsoluteCollision, GlyphMode, StateFlags, Style, StylePatch, StyleRules, WritingDirection,
    };
    pub use pragma_ui_runtime::{
        Behavior, Cx, HandlerError, HandlerResult, Im, Memo, Phase, ReactiveDependency, Signal,
        TextSelection, Ui, UiEvent, UiSettings,
    };
    #[cfg(feature = "widgets")]
    pub use pragma_ui_widgets::{ImWidgets, Response, Theme};
}
