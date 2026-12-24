//! Layout for the pragma UI (`docs/architecture.md` §8, DECISIONS.md #21, #22, #59).
//!
//! **Status: editor slice U2 (part of roadmap M2).** What is here:
//!
//! - [`Layout`]: the engine. It lays out a root of a core [`NodeTree`](pragma_ui_core::tree::NodeTree) from each node's
//!   [`LayoutStyle`](pragma_ui_core::props::LayoutStyle) — `flex` (direction, wrap, grow and shrink, basis, justify, align, gaps),
//!   `stack`, `absolute` positioning against the parent's padding box, min and max sizes,
//!   margins, padding and borders (border-box sizing) — and records each node's rectangle
//!   relative to its parent and its content size.
//! - The **measure protocol**: leaves with intrinsic content (text, images) answer
//!   [`LayoutHost::measure`]; results are cached per node and inputs for the pass, so flex's
//!   probes never measure twice.
//! - **Scroll containers**: on an axis with `overflow: scroll` children are laid out unbounded
//!   and [`NodeLayout::content_size`] is their extent; offsets are the runtime's (`f64`,
//!   DECISIONS.md #43).
//! - [`snap`]: rounding to physical pixels so adjacent boxes never gap or overlap, and
//!   [`ScaleMode`] (`Constant` first).
//! - A first fixed-column [`pragma_ui_core::props::LayoutMode::Grid`] subset and an edge-based
//!   [`pragma_ui_core::props::LayoutMode::Anchors`] subset are available for M2's editor vertical slice.
//! - Absolutely positioned nodes support explicit `Clamp` and backward-compatible `Allow`
//!   collision policies for their containing block.
//!
//! Later in M2: CSS-like grid tracks, layout boundaries with incremental relayout, parallel boundaries,
//! RTL, and collision handling for absolute popups. Until then a dirty root is laid out whole —
//! linear in its nodes, with the measure cache keeping text shaping to one per width.
//!
//! ```
//! use pragma_ui_layout::{Layout, LayoutHost};
//! use pragma_ui_layout::pragma_ui_core::geometry::Size;
//! use pragma_ui_layout::pragma_ui_core::id::NodeId;
//! use pragma_ui_layout::pragma_ui_core::length::px;
//! use pragma_ui_layout::pragma_ui_core::limits::UiLimits;
//! use pragma_ui_layout::pragma_ui_core::props::LayoutStyle;
//! use pragma_ui_layout::pragma_ui_core::tree::{NodeDesc, NodeTree};
//!
//! struct Styles(Vec<LayoutStyle>);
//! impl LayoutHost for Styles {
//!     fn style(&self, node: NodeId) -> LayoutStyle {
//!         use pragma_ui_layout::pragma_ui_core::id::UiId;
//!         self.0.get(node.index() as usize).copied().unwrap_or_default()
//!     }
//! }
//!
//! let mut tree = NodeTree::new(UiLimits::default());
//! let root = tree.spawn(None, NodeDesc::element())?;
//! let a = tree.spawn(Some(root), NodeDesc::element())?;
//! let b = tree.spawn(Some(root), NodeDesc::element())?;
//! let mut styles = Styles(vec![LayoutStyle::default().with_gap(px(10.0)); 3]);
//! styles.0[1] = LayoutStyle::default().with_width(px(100.0));
//! styles.0[2] = LayoutStyle::default().with_grow(1.0);
//!
//! let mut layout = Layout::new();
//! layout.compute(&tree, root, Size::new(400.0, 300.0), &mut styles)?;
//! let rb = layout.get(b).map(|l| l.rect);
//! assert_eq!(rb.map(|r| (r.min.x, r.width(), r.height())), Some((110.0, 290.0, 300.0)));
//! # Ok::<(), pragma_ui_layout::pragma_ui_core::UiError>(())
//! ```
#![forbid(unsafe_code)]
// Layout is `f32` arithmetic on sizes, which cannot overflow or panic; the lint fires on the
// `Vec2` operator impls and on the bounded integer bookkeeping below.
#![allow(clippy::arithmetic_side_effects)]

mod engine;
mod snap;

pub use engine::{Layout, LayoutHost, NodeLayout};
pub use snap::{ReferenceMatch, ScaleMode, snap, snap_rect};

/// The crate this one is built on.
pub use pragma_ui_core;
