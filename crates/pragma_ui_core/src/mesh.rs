//! The draw data a frame produces (`docs/architecture.md` §10, DECISIONS.md #12, #23, #49).
//!
//! A [`UiMesh`] is renderer-neutral: one vertex buffer, one `u32` index buffer, and batches
//! (an index range with a texture, a scissor clip in physical pixels and a kind), in painter's
//! order, plus the damage list — the rectangles that changed since the previous frame. The format
//! carries a version, and its kinds and vertex attributes are `#[non_exhaustive]`, so new batch
//! kinds (text, MSDF, materials) arrive without breaking renderers that match with a wildcard.
//!
//! Tessellation fills it from roadmap M2; until then frames produce an empty mesh, whose
//! [`content_hash`](UiMesh::content_hash) is already what replays compare.

use core::ops::Range;

use crate::hash::StableHasher;

/// The version of the [`UiMesh`] format.
pub const UI_MESH_VERSION: u32 = 1;

/// One vertex: position in physical pixels, texture coordinates, premultiplied sRGB color and
/// a per-vertex kind byte (for shaders that mix solid and textured triangles).
///
/// ```
/// use pragma_ui_core::color::Color;
/// use pragma_ui_core::mesh::UiVertex;
///
/// let v = UiVertex::new([10.0, 20.0], [0.0, 0.0], Color::WHITE.to_premultiplied(), 0);
/// assert_eq!(v.color, [255; 4]);
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq)]
#[non_exhaustive]
pub struct UiVertex {
    /// The position in physical pixels of the root.
    pub position: [f32; 2],
    /// The texture coordinates.
    pub uv: [f32; 2],
    /// The color: premultiplied sRGB.
    pub color: [u8; 4],
    /// The vertex kind.
    pub kind: u8,
}

impl UiVertex {
    /// A vertex from its attributes.
    #[must_use]
    pub const fn new(position: [f32; 2], uv: [f32; 2], color: [u8; 4], kind: u8) -> Self {
        Self {
            position,
            uv,
            color,
            kind,
        }
    }
}

/// A scissor rectangle in physical pixels.
///
/// ```
/// use pragma_ui_core::mesh::ClipRect;
///
/// let c = ClipRect::new(0, 0, 1920, 1080);
/// assert_eq!(c.width, 1920);
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct ClipRect {
    /// The left edge.
    pub x: u32,
    /// The top edge.
    pub y: u32,
    /// The width.
    pub width: u32,
    /// The height.
    pub height: u32,
}

impl ClipRect {
    /// A rectangle from its position and size.
    #[must_use]
    pub const fn new(x: u32, y: u32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }
}

/// The texture a batch samples.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum TextureRef {
    /// No texture: solid color.
    #[default]
    None,
}

/// How a batch is drawn. Text, image, color-glyph and material kinds join with the milestones
/// that produce them (roadmap M2, M3, M6).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum BatchKind {
    /// Solid, vertex-colored triangles (optionally textured by `TextureRef`).
    #[default]
    Solid,
}

/// A run of indices drawn with one texture, clip and kind.
///
/// ```
/// use pragma_ui_core::mesh::{BatchKind, ClipRect, TextureRef, UiBatch};
///
/// let b = UiBatch::new(0..6, TextureRef::None, ClipRect::new(0, 0, 64, 64), BatchKind::Solid);
/// assert_eq!(b.indices.len(), 6);
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct UiBatch {
    /// The range in the index buffer.
    pub indices: Range<u32>,
    /// The texture.
    pub texture: TextureRef,
    /// The scissor rectangle.
    pub clip: ClipRect,
    /// The kind.
    pub kind: BatchKind,
}

impl UiBatch {
    /// A batch from its parts.
    #[must_use]
    pub const fn new(
        indices: Range<u32>,
        texture: TextureRef,
        clip: ClipRect,
        kind: BatchKind,
    ) -> Self {
        Self {
            indices,
            texture,
            clip,
            kind,
        }
    }
}

/// The triangles of a frame, in batches, with a damage list.
///
/// ```
/// use pragma_ui_core::mesh::{UiMesh, UI_MESH_VERSION};
///
/// let mesh = UiMesh::new();
/// assert_eq!(mesh.version(), UI_MESH_VERSION);
/// assert!(mesh.is_empty());
/// // The hash replays compare: equal for equal content, on every platform.
/// assert_eq!(mesh.content_hash(), UiMesh::new().content_hash());
/// ```
#[derive(Debug, Clone, Default, PartialEq)]
pub struct UiMesh {
    vertices: Vec<UiVertex>,
    indices: Vec<u32>,
    batches: Vec<UiBatch>,
    damage: Vec<ClipRect>,
}

impl UiMesh {
    /// An empty mesh.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            vertices: Vec::new(),
            indices: Vec::new(),
            batches: Vec::new(),
            damage: Vec::new(),
        }
    }

    /// The format version, [`UI_MESH_VERSION`].
    #[must_use]
    pub const fn version(&self) -> u32 {
        UI_MESH_VERSION
    }

    /// The vertices.
    #[must_use]
    pub fn vertices(&self) -> &[UiVertex] {
        &self.vertices
    }

    /// The indices.
    #[must_use]
    pub fn indices(&self) -> &[u32] {
        &self.indices
    }

    /// The batches, in painter's order.
    #[must_use]
    pub fn batches(&self) -> &[UiBatch] {
        &self.batches
    }

    /// The rectangles that changed since the previous frame's mesh.
    #[must_use]
    pub fn damage(&self) -> &[ClipRect] {
        &self.damage
    }

    /// Whether there is nothing to draw.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.batches.is_empty()
    }

    /// Removes everything, keeping the memory.
    pub fn clear(&mut self) {
        self.vertices.clear();
        self.indices.clear();
        self.batches.clear();
        self.damage.clear();
    }

    /// Removes the damage list only (after a frame was presented), keeping the content.
    pub fn clear_damage(&mut self) {
        self.damage.clear();
    }

    /// A stable 64-bit hash of the content (version, vertices, indices, batches; not the
    /// damage), equal on every platform and worker count (DECISIONS.md #31, #53).
    #[must_use]
    pub fn content_hash(&self) -> u64 {
        let mut h = StableHasher::new();
        h.write_u32(UI_MESH_VERSION);
        h.write_u64(u64::try_from(self.vertices.len()).unwrap_or(u64::MAX));
        for v in &self.vertices {
            for c in v.position.into_iter().chain(v.uv) {
                h.write_f32(c);
            }
            h.write_bytes(&v.color);
            h.write_u8(v.kind);
        }
        h.write_u64(u64::try_from(self.indices.len()).unwrap_or(u64::MAX));
        for &i in &self.indices {
            h.write_u32(i);
        }
        h.write_u64(u64::try_from(self.batches.len()).unwrap_or(u64::MAX));
        for b in &self.batches {
            h.write_u32(b.indices.start);
            h.write_u32(b.indices.end);
            h.write_u8(match b.texture {
                TextureRef::None => 0,
            });
            for c in [b.clip.x, b.clip.y, b.clip.width, b.clip.height] {
                h.write_u32(c);
            }
            h.write_u8(match b.kind {
                BatchKind::Solid => 0,
            });
        }
        h.finish()
    }
}
