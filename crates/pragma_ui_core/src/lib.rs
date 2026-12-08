//! The foundation of the pragma UI.
//!
//! **Status: M0, repository foundation.** This crate holds the UI's error type; the design of
//! everything below is in `docs/architecture.md` and lands milestone by milestone
//! (`docs/roadmap.md`).
//!
//! What this crate will own (roadmap M1):
//!
//! - **Plain data shared by every crate**: geometry (`Vec2`, `Rect`, `Affine2`), color (linear
//!   and sRGB), lengths and units, edges and corners.
//! - **The node tree**: generational `NodeId`s on `pragma_core`'s `HandlePool`, parent and
//!   sibling links, dirty flags per stage (style, layout, paint), behaviors attached to nodes.
//! - **The reactive runtime**: signals, memos and effects owned by nodes, flushed in a
//!   deterministic order once per frame (`docs/architecture.md` §5).
//! - **Commands**: `UiCommands`, plain `Send` data with reserved ids, the way other threads
//!   change the UI (§3).
//! - **Input and draw data**: `UiInput` events in, `DrawList` primitives and the `UiMesh`
//!   format out, so the layer-1 crates agree without depending on each other.
//!
//! The crate re-exports the [`pragma_core`] it is built with.
#![forbid(unsafe_code)]

mod error;

pub use error::UiError;

/// The `pragma_core` this crate is built with. Naming it through this re-export keeps the
/// version equal to the one the UI uses (DECISIONS.md #2).
///
/// ```
/// use pragma_ui_core::pragma_core::base::HandlePool;
///
/// let mut nodes = HandlePool::new();
/// let root = nodes.insert("root")?;
/// assert_eq!(nodes.get(root), Some(&"root"));
/// # Ok::<(), pragma_ui_core::UiError>(())
/// ```
pub use pragma_core;
