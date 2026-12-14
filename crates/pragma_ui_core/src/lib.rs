//! The foundation of the pragma UI: plain data and the retained tree, shared by every crate.
//!
//! **Status: editor slices U1–U4 (roadmap M1–M5, in progress).** The design of everything is in
//! `docs/architecture.md`; this crate holds:
//!
//! | Module | What |
//! |---|---|
//! | [`geometry`] | `Vec2`, `Size`, `Rect`, `Affine2`, `Edges`, `Corners` (NaN-safe, `libm`) |
//! | [`color`] | `Color` (sRGB, straight alpha) and `LinearColor` (blending) |
//! | [`length`] | `Length` in style units, resolved to logical pixels |
//! | [`id`] | the UI's own generational ids and their allocator (DECISIONS.md #37) |
//! | [`key`] | `NodeKey`s and `KeyPath`s (DECISIONS.md #37) |
//! | [`tree`] | `NodeTree`: SoA tables, links, dirty bits, iterative traversal, transactions |
//! | [`commands`] | `UiCommands`: `Send` buffers with local ids and receipts (DECISIONS.md #38) |
//! | [`input`] | `UiInput` and its events, per user (DECISIONS.md #24, #44) |
//! | [`output`] | `UiOutput`: the mesh, consumed input and requests to the engine |
//! | [`mesh`] | the versioned `UiMesh` format (DECISIONS.md #23, #49) |
//! | [`draw`] | `DrawList`: the primitives painting a node produces (DECISIONS.md #23) |
//! | [`texture`] | atlas pages and images with CPU copies and dirty rectangles (DECISIONS.md #52) |
//! | [`props`] | layout and text property values shared by layout, text and style (DECISIONS.md #59) |
//! | [`cache`] | `BoundedCache`: byte budgets and LRU eviction for every cache (DECISIONS.md #40) |
//! | [`report`] | `UiReport`: counters and `UiWarning`s with stable codes (DECISIONS.md #50) |
//! | [`limits`] | `UiLimits`: hard limits on the tree and per-frame work |
//! | [`hash`] | `StableHasher` for replay hashes (DECISIONS.md #31, #53) |
//!
//! The reactive runtime (signals, memos, effects) lands after the immediate facade
//! (DECISIONS.md #56); the tree's dirty bits and per-node ownership are what it binds to.
//!
//! ```
//! use pragma_ui_core::commands::UiCommands;
//! use pragma_ui_core::limits::UiLimits;
//! use pragma_ui_core::tree::{NodeDesc, NodeTree};
//!
//! let mut tree = NodeTree::new(UiLimits::default());
//! let mut cmds = UiCommands::new();
//! let hud = cmds.spawn_root(NodeDesc::element().with_key("hud"));
//! cmds.spawn(hud, NodeDesc::element().with_key("health"));
//! cmds.apply(&mut tree)?;
//! assert!(tree.find("hud/health").is_some());
//! # Ok::<(), pragma_ui_core::UiError>(())
//! ```
//!
//! The crate re-exports the [`pragma_core`] it is built with.
#![forbid(unsafe_code)]

pub mod cache;
pub mod color;
pub mod commands;
pub mod draw;
mod error;
pub mod geometry;
pub mod hash;
pub mod id;
pub mod input;
pub mod key;
pub mod length;
pub mod limits;
pub mod mesh;
pub mod output;
pub mod props;
pub mod report;
pub mod texture;
pub mod tree;

pub use error::UiError;

/// The `pragma_core` this crate is built with. Naming it through this re-export keeps the
/// version equal to the one the UI uses (DECISIONS.md #2).
///
/// ```
/// use pragma_ui_core::pragma_core::prelude::{PoolConfig, ThreadPool};
///
/// // The engine's pool, which the UI runs its parallel stages on; the UI owns no threads.
/// let pool = ThreadPool::new(PoolConfig::default())?;
/// let (a, b) = pool.join(|| 1, || 2)?;
/// assert_eq!(a + b, 3);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub use pragma_core;
