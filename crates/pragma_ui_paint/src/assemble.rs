//! Assembly of node meshes into the frame's `UiMesh`, and the damage list.

use pragma_ui_core::geometry::{Rect, Vec2};
use pragma_ui_core::mesh::{ClipRect, MeshPartsMut, TextureRef, UiBatch, UiMesh};

use crate::tess::NodeMesh;

/// Builds a [`UiMesh`] from node meshes in painter's order. Creating one clears the mesh's
/// vertices, indices and batches (keeping memory) and leaves the damage list to the caller.
#[derive(Debug)]
pub struct MeshAssembler<'a> {
    parts: MeshPartsMut<'a>,
    appended: u32,
    culled: u32,
}

impl<'a> MeshAssembler<'a> {
    /// Starts assembling into `mesh`.
    pub fn new(mesh: &'a mut UiMesh) -> Self {
        let parts = mesh.parts_mut();
        parts.vertices.clear();
        parts.indices.clear();
        parts.batches.clear();
        Self {
            parts,
            appended: 0,
            culled: 0,
        }
    }

    /// Appends the batches of `node` drawn before its children (`over_children = false`) or
    /// over them, translated by `offset` (physical pixels) and clipped to `clip`. A node whose
    /// bounds miss the clip is culled. Returns whether anything was appended.
    pub fn append(
        &mut self,
        node: &NodeMesh,
        offset: Vec2,
        clip: ClipRect,
        over_children: bool,
    ) -> bool {
        if clip.is_empty()
            || !node
                .batches()
                .iter()
                .any(|b| b.over_children == over_children)
        {
            return false;
        }
        if let Some(b) = node.bounds() {
            let moved = Rect::new(b.min + offset, b.max + offset);
            if !ClipRect::from_rect(moved).overlaps(clip) {
                self.culled = self.culled.saturating_add(1);
                return false;
            }
        }
        let base = u32::try_from(self.parts.vertices.len()).unwrap_or(u32::MAX);
        if self
            .parts
            .vertices
            .try_reserve(node.vertices().len())
            .is_err()
            || self
                .parts
                .indices
                .try_reserve(node.indices().len())
                .is_err()
            || self
                .parts
                .batches
                .try_reserve(node.batches().len())
                .is_err()
        {
            return false;
        }
        self.parts.vertices.extend(node.vertices().iter().map(|v| {
            let mut v = *v;
            v.position = [v.position[0] + offset.x, v.position[1] + offset.y];
            v
        }));
        for b in node
            .batches()
            .iter()
            .filter(|b| b.over_children == over_children)
        {
            let start = u32::try_from(self.parts.indices.len()).unwrap_or(u32::MAX);
            let local = node
                .indices()
                .get(b.indices.start as usize..b.indices.end as usize)
                .unwrap_or_default();
            self.parts.indices.extend(local.iter().map(|&i| i + base));
            let end = u32::try_from(self.parts.indices.len()).unwrap_or(u32::MAX);
            let merged = match self.parts.batches.last_mut() {
                Some(last) if last.clip == clip && last.indices.end == start => {
                    if b.texture == TextureRef::None || last.texture == b.texture {
                        last.indices.end = end;
                        true
                    } else if last.texture == TextureRef::None {
                        last.texture = b.texture;
                        last.kind = b.kind;
                        last.indices.end = end;
                        true
                    } else {
                        false
                    }
                }
                _ => false,
            };
            if !merged {
                self.parts
                    .batches
                    .push(UiBatch::new(start..end, b.texture, clip, b.kind));
            }
        }
        self.appended = self.appended.saturating_add(1);
        true
    }

    /// Appends a damaged rectangle (physical pixels).
    pub fn damage(&mut self, rect: ClipRect) {
        if !rect.is_empty() && self.parts.damage.try_reserve(1).is_ok() {
            self.parts.damage.push(rect);
        }
    }

    /// The number of node appends so far and the number culled.
    #[must_use]
    pub const fn stats(&self) -> (u32, u32) {
        (self.appended, self.culled)
    }

    /// Ends assembly: coalesces the damage list (at most 16 rectangles).
    pub fn finish(self) {
        merge_damage(self.parts.damage, 16);
    }
}

/// Coalesces damage rectangles: overlapping ones merge into their union, and more than `max`
/// become one rectangle covering all.
///
/// ```
/// use pragma_ui_paint::merge_damage;
/// use pragma_ui_paint::pragma_ui_core::mesh::ClipRect;
///
/// let mut d = vec![ClipRect::new(0, 0, 10, 10), ClipRect::new(5, 5, 10, 10), ClipRect::new(50, 50, 1, 1)];
/// merge_damage(&mut d, 16);
/// assert_eq!(d, [ClipRect::new(0, 0, 15, 15), ClipRect::new(50, 50, 1, 1)]);
/// ```
pub fn merge_damage(list: &mut Vec<ClipRect>, max: usize) {
    list.retain(|r| !r.is_empty());
    let mut changed = true;
    while changed {
        changed = false;
        let mut i = 0;
        while i < list.len() {
            let mut j = i + 1;
            while j < list.len() {
                let (Some(&a), Some(&b)) = (list.get(i), list.get(j)) else {
                    break;
                };
                if a.overlaps(b) {
                    if let Some(slot) = list.get_mut(i) {
                        *slot = a.union(b);
                    }
                    list.swap_remove(j);
                    changed = true;
                } else {
                    j += 1;
                }
            }
            i += 1;
        }
    }
    if list.len() > max {
        let all = list
            .iter()
            .fold(ClipRect::default(), |acc, r| acc.union(*r));
        list.clear();
        list.push(all);
    }
    list.sort_by_key(|r| (r.y, r.x, r.width, r.height));
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::tessellate;
    use pragma_ui_core::color::Color;
    use pragma_ui_core::draw::DrawList;
    use pragma_ui_core::geometry::Corners;

    fn node(color: Color) -> NodeMesh {
        let mut list = DrawList::new();
        list.rect(
            Rect::new(Vec2::ZERO, Vec2::splat(10.0)),
            Corners::all(0.0),
            color,
            None,
        );
        let mut m = NodeMesh::new();
        tessellate(&list, 0.25, &mut m);
        m
    }

    #[test]
    fn batches_merge_by_clip_and_cull() {
        let a = node(Color::WHITE);
        let mut mesh = UiMesh::new();
        let mut asm = MeshAssembler::new(&mut mesh);
        let full = ClipRect::new(0, 0, 100, 100);
        assert!(asm.append(&a, Vec2::ZERO, full, false));
        assert!(asm.append(&a, Vec2::new(20.0, 0.0), full, false));
        assert!(asm.append(&a, Vec2::new(40.0, 0.0), ClipRect::new(0, 0, 50, 50), false));
        assert!(!asm.append(&a, Vec2::new(200.0, 0.0), full, false)); // culled
        assert_eq!(asm.stats(), (3, 1));
        asm.finish();
        assert_eq!(mesh.batches().len(), 2);
        assert_eq!(
            mesh.batches()[0].indices.end,
            mesh.batches()[1].indices.start
        );
        let n = mesh.vertices().len() as u32;
        assert!(mesh.indices().iter().all(|&i| i < n));
    }
}
