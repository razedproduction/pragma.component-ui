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
//! - **Ids and the node tree**: the UI's own generational ids with iteration and `to_bits`
//!   (DECISIONS.md #37), keys and key paths, parent and sibling links, dirty flags per stage
//!   (style, layout, paint), behaviors attached to nodes.
//! - **The reactive runtime**: signals, memos and effects owned by nodes, flushed in a
//!   deterministic order once per frame (`docs/architecture.md` §5).
//! - **Commands**: `UiCommands`, plain `Send` data with local ids resolved when the buffer is
//!   applied (DECISIONS.md #38), the way other threads change the UI (§3).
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
/// use pragma_ui_core::pragma_core::prelude::{PoolConfig, ThreadPool};
///
/// // The engine's pool, which the UI runs its parallel stages on; the UI owns no threads.
/// let pool = ThreadPool::new(PoolConfig::default())?;
/// let (a, b) = pool.join(|| 1, || 2)?;
/// assert_eq!(a + b, 3);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub use pragma_core;
