//! Painting for the pragma UI: draw lists into a `UiMesh` (`docs/architecture.md` §10,
//! DECISIONS.md #23, #59).
//!
//! **Status: editor slice U2 (part of roadmap M2).** What is here:
//!
//! - [`tessellate`]: a node's [`DrawList`] into a [`NodeMesh`] — triangles with **feathered
//!   anti-aliasing** (a one-physical-pixel alpha ramp along every edge), rounded corners split by
//!   an error bound in pixels, borders as rings, images, 9-slice images, glyph quads, convex
//!   polygons and polylines.
//! - [`MeshAssembler`]: node meshes into the frame's [`UiMesh`] in painter's order — translated
//!   (a moved node is not re-tessellated), culled and clipped by scissor rectangles, with batches
//!   merged while texture, clip and kind agree — and the **damage list**.
//!
//! Shadows, gradients, layers and per-node caches of the assembled mesh follow in M2.
//!
//! ```
//! use pragma_ui_paint::{MeshAssembler, NodeMesh, tessellate};
//! use pragma_ui_paint::pragma_ui_core::color::Color;
//! use pragma_ui_paint::pragma_ui_core::draw::DrawList;
//! use pragma_ui_paint::pragma_ui_core::geometry::{Corners, Rect, Vec2};
//! use pragma_ui_paint::pragma_ui_core::mesh::{ClipRect, UiMesh};
//!
//! let mut list = DrawList::new();
//! list.rect(Rect::new(Vec2::ZERO, Vec2::new(40.0, 20.0)), Corners::all(6.0), Color::WHITE, None);
//! let mut node = NodeMesh::new();
//! tessellate(&list, 0.25, &mut node);
//!
//! let mut mesh = UiMesh::new();
//! let mut asm = MeshAssembler::new(&mut mesh);
//! asm.append(&node, Vec2::new(10.0, 10.0), ClipRect::new(0, 0, 100, 100), false);
//! asm.finish();
//! assert_eq!(mesh.batches().len(), 1);
//! assert!(mesh.vertices().iter().all(|v| v.position[0] >= 9.5 && v.position[0] <= 50.5));
//! ```
#![forbid(unsafe_code)]
// Tessellation is `f32` arithmetic; integer index arithmetic is bounded by the vertex count,
// which `u32` indices hold (meshes over 4·10⁹ vertices are not built).
#![allow(clippy::arithmetic_side_effects)]

mod assemble;
mod tess;

pub use assemble::{MeshAssembler, merge_damage};
pub use tess::{LocalBatch, NodeMesh, tessellate};

/// The crate this one is built on.
pub use pragma_ui_core;

#[doc(no_inline)]
pub use pragma_ui_core::draw::DrawList;
#[doc(no_inline)]
pub use pragma_ui_core::mesh::UiMesh;
