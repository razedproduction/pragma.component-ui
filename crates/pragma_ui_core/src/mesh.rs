//! The draw data a frame produces (`docs/architecture.md` §10, DECISIONS.md #12, #23, #49).
//!
//! A [`UiMesh`] is renderer-neutral: one vertex buffer, one `u32` index buffer, and batches
//! (an index range with a texture, a scissor clip in physical pixels and a kind), in painter's
//! order, plus the damage list — the rectangles that changed since the previous frame. The format
//! carries a version, and its kinds and vertex attributes are `#[non_exhaustive]`, so new batch
//! kinds (text, MSDF, materials) arrive without breaking renderers that match with a wildcard.
//!
//! The paint crate fills it (roadmap M2, editor slice U2). A renderer needs only indexed,
//! textured, vertex-colored triangles with one texture and a scissor rectangle per batch — the
//! renderer's UI path (renderer R2): [`TextureRef::None`] is its white texture,
//! [`TextureRef::Atlas`] a `Coverage` page, [`TextureRef::Image`] an `Rgba8Srgb` premultiplied
//! texture. Every vertex of a batch samples the batch's texture the same way; the vertex
//! [`kind`](UiVertex::kind) repeats it for renderers that merge batches (DECISIONS.md #59).

use core::ops::Range;

use crate::geometry::{Rect, Vec2};
use crate::hash::StableHasher;
use crate::id::{ImageId, UiId};
use crate::texture::ExternalTexture;

/// The version of the [`UiMesh`] format.
pub const UI_MESH_VERSION: u32 = 2;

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

/// One deterministic UI frame recorded for replay comparison.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct RecordedUiFrame {
    /// Frame number.
    pub frame: u64,
    /// Input time.
    pub time: f64,
    /// Stable mesh content hash.
    pub mesh_hash: u64,
    /// Stable report content hash.
    pub report_hash: u64,
}

/// A bounded, in-order sequence of UI frames.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct UiRecorder {
    frames: Vec<RecordedUiFrame>,
}

impl UiRecorder {
    /// An empty recorder.
    #[must_use]
    pub const fn new() -> Self {
        Self { frames: Vec::new() }
    }

    /// Records one frame.
    pub fn record(
        &mut self,
        frame: u64,
        time: f64,
        mesh_hash: u64,
        report_hash: u64,
    ) -> Result<(), crate::UiError> {
        self.frames
            .try_reserve(1)
            .map_err(|_| crate::UiError::out_of_memory("the UI recorder"))?;
        self.frames.push(RecordedUiFrame {
            frame,
            time,
            mesh_hash,
            report_hash,
        });
        Ok(())
    }

    /// The recorded frames.
    #[must_use]
    pub fn frames(&self) -> &[RecordedUiFrame] {
        &self.frames
    }

    /// Clears the recording, keeping its allocation.
    pub fn clear(&mut self) {
        self.frames.clear();
    }

    /// Compares two recordings frame by frame.
    #[must_use]
    pub fn matches(&self, other: &Self) -> bool {
        self.frames.len() == other.frames.len()
            && self.frames.iter().zip(other.frames.iter()).all(|(a, b)| {
                a.frame == b.frame
                    && a.time.to_bits() == b.time.to_bits()
                    && a.mesh_hash == b.mesh_hash
                    && a.report_hash == b.report_hash
            })
    }
}

impl UiVertex {
    /// [`kind`](Self::kind): the color alone; the texture is not sampled.
    pub const SOLID: u8 = 0;
    /// [`kind`](Self::kind): the color times the texture's premultiplied RGBA.
    pub const IMAGE: u8 = 1;
    /// [`kind`](Self::kind): the color times the coverage in the texture's red channel.
    pub const COVERAGE: u8 = 2;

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

    /// The smallest whole-pixel rectangle covering `rect` (physical pixels), clamped to
    /// non-negative coordinates. NaN counts as zero.
    ///
    /// ```
    /// use pragma_ui_core::geometry::{Rect, Vec2};
    /// use pragma_ui_core::mesh::ClipRect;
    ///
    /// let r = ClipRect::from_rect(Rect::new(Vec2::new(-2.0, 1.5), Vec2::new(10.2, 4.0)));
    /// assert_eq!(r, ClipRect::new(0, 1, 11, 3));
    /// ```
    #[must_use]
    pub fn from_rect(rect: Rect) -> Self {
        let r = rect.sanitized();
        let to_u = |v: f32| {
            let v = v.clamp(0.0, 16_777_216.0);
            // In range and whole after the clamp and rounding; the cast is exact.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let u = v as u32;
            u
        };
        let x0 = to_u(libm::floorf(r.min.x));
        let y0 = to_u(libm::floorf(r.min.y));
        let x1 = to_u(libm::ceilf(r.max.x)).max(x0);
        let y1 = to_u(libm::ceilf(r.max.y)).max(y0);
        Self::new(x0, y0, x1.saturating_sub(x0), y1.saturating_sub(y0))
    }

    /// The right edge.
    #[must_use]
    pub const fn right(self) -> u32 {
        self.x.saturating_add(self.width)
    }

    /// The bottom edge.
    #[must_use]
    pub const fn bottom(self) -> u32 {
        self.y.saturating_add(self.height)
    }

    /// Whether it covers no pixel.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.width == 0 || self.height == 0
    }

    /// The common part (empty when they do not overlap).
    #[must_use]
    pub fn intersect(self, other: Self) -> Self {
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        let r = self.right().min(other.right());
        let b = self.bottom().min(other.bottom());
        Self::new(x, y, r.saturating_sub(x), b.saturating_sub(y))
    }

    /// The smallest rectangle covering both (an empty one is ignored).
    #[must_use]
    pub fn union(self, other: Self) -> Self {
        if self.is_empty() {
            return other;
        }
        if other.is_empty() {
            return self;
        }
        let x = self.x.min(other.x);
        let y = self.y.min(other.y);
        let r = self.right().max(other.right());
        let b = self.bottom().max(other.bottom());
        Self::new(x, y, r.saturating_sub(x), b.saturating_sub(y))
    }

    /// Whether the two share a pixel.
    #[must_use]
    pub fn overlaps(self, other: Self) -> bool {
        !self.intersect(other).is_empty()
    }

    /// The rectangle in `f32` physical pixels.
    #[must_use]
    pub fn to_rect(self) -> Rect {
        #[allow(clippy::cast_precision_loss)]
        let f = |v: u32| v as f32;
        Rect::new(
            Vec2::new(f(self.x), f(self.y)),
            Vec2::new(f(self.right()), f(self.bottom())),
        )
    }
}

/// The texture a batch samples.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum TextureRef {
    /// No texture: every vertex is [`UiVertex::SOLID`].
    #[default]
    None,
    /// A glyph atlas page: [`UiTextures::atlas`](crate::texture::UiTextures::atlas)`[i]`.
    Atlas(u32),
    /// An image added to the UI.
    Image(ImageId),
    /// A texture the UI does not own — a renderer's render target or asset, named by an
    /// opaque handle the engine chose; the renderer bridge maps it to the renderer's texture
    /// (viewport nodes, DECISIONS.md #64).
    External(ExternalTexture),
}

impl TextureRef {
    fn hash_into(self, h: &mut StableHasher) {
        match self {
            Self::None => h.write_u8(0),
            Self::Atlas(page) => {
                h.write_u8(1);
                h.write_u32(page);
            }
            Self::Image(id) => {
                h.write_u8(2);
                h.write_u64(id.to_bits());
            }
            Self::External(t) => {
                h.write_u8(3);
                h.write_u64(t.0);
            }
        }
    }
}

/// How a batch is drawn: the fragment path a renderer selects. Color-glyph, MSDF and material
/// kinds join with the milestones that produce them (roadmap M3, M6).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum BatchKind {
    /// Vertex-colored triangles; the texture, if any, is sampled per vertex kind.
    #[default]
    Solid,
    /// Coverage text from an `R8` atlas page, mixed with solid geometry.
    CoverageText,
    /// An RGBA image, mixed with solid geometry.
    Image,
    /// A custom UI material identified by an opaque registered id.
    Material(u32),
    /// MSDF glyph field from an RGBA atlas page.
    Msdf,
}

impl BatchKind {
    const fn code(self) -> u8 {
        match self {
            Self::Solid => 0,
            Self::CoverageText => 1,
            Self::Image => 2,
            Self::Material(_) => 3,
            Self::Msdf => 4,
        }
    }

    fn hash_into(self, h: &mut StableHasher) {
        h.write_u8(self.code());
        if let Self::Material(id) = self {
            h.write_u32(id);
        }
    }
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

    /// Mutable access to every buffer, for the code that builds the mesh (the paint crate).
    pub fn parts_mut(&mut self) -> MeshPartsMut<'_> {
        MeshPartsMut {
            vertices: &mut self.vertices,
            indices: &mut self.indices,
            batches: &mut self.batches,
            damage: &mut self.damage,
        }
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
            b.texture.hash_into(&mut h);
            for c in [b.clip.x, b.clip.y, b.clip.width, b.clip.height] {
                h.write_u32(c);
            }
            b.kind.hash_into(&mut h);
        }
        h.finish()
    }
}

/// The buffers of a [`UiMesh`], borrowed for building it.
#[derive(Debug)]
#[non_exhaustive]
pub struct MeshPartsMut<'a> {
    /// The vertices.
    pub vertices: &'a mut Vec<UiVertex>,
    /// The indices.
    pub indices: &'a mut Vec<u32>,
    /// The batches.
    pub batches: &'a mut Vec<UiBatch>,
    /// The damage list.
    pub damage: &'a mut Vec<ClipRect>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recorder_replays_in_order() {
        let mut one = UiRecorder::new();
        one.record(1, 1.0 / 60.0, 10, 20).unwrap();
        one.record(2, 2.0 / 60.0, 11, 21).unwrap();
        let mut two = UiRecorder::new();
        two.record(1, 1.0 / 60.0, 10, 20).unwrap();
        two.record(2, 2.0 / 60.0, 11, 21).unwrap();
        assert!(one.matches(&two));
        assert_eq!(one.frames().len(), 2);
    }

    #[test]
    fn material_id_changes_content_hash() {
        let mut one = UiMesh::new();
        let parts = one.parts_mut();
        parts.vertices.extend([
            UiVertex::new([0.0, 0.0], [0.0, 0.0], [255; 4], UiVertex::SOLID),
            UiVertex::new([1.0, 0.0], [0.0, 0.0], [255; 4], UiVertex::SOLID),
            UiVertex::new([0.0, 1.0], [0.0, 0.0], [255; 4], UiVertex::SOLID),
        ]);
        parts.indices.extend([0, 1, 2]);
        parts.batches.push(UiBatch::new(
            0..3,
            TextureRef::None,
            ClipRect::new(0, 0, 1, 1),
            BatchKind::Material(7),
        ));
        let one_hash = one.content_hash();

        let mut two = UiMesh::new();
        let parts = two.parts_mut();
        parts.vertices.extend([
            UiVertex::new([0.0, 0.0], [0.0, 0.0], [255; 4], UiVertex::SOLID),
            UiVertex::new([1.0, 0.0], [0.0, 0.0], [255; 4], UiVertex::SOLID),
            UiVertex::new([0.0, 1.0], [0.0, 0.0], [255; 4], UiVertex::SOLID),
        ]);
        parts.indices.extend([0, 1, 2]);
        parts.batches.push(UiBatch::new(
            0..3,
            TextureRef::None,
            ClipRect::new(0, 0, 1, 1),
            BatchKind::Material(8),
        ));
        assert_ne!(one_hash, two.content_hash());
    }
}
