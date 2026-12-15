//! Frame stages 4, 5 and 7: style, layout with geometry, and paint with assembly
//! (`docs/architecture.md` §3, §8, §10, DECISIONS.md #59).

// Geometry is `f32`/`f64` arithmetic and `Vec2` operators, which cannot overflow or panic;
// integer arithmetic is on indices bounded by the tree.
#![allow(clippy::arithmetic_side_effects)]

use crate::Ui;
use crate::core::color::Color;
use crate::core::draw::{Border, DrawList};
use crate::core::geometry::{Corners, Edges, Rect, Size, Vec2};
use crate::core::id::NodeId;
use crate::core::mesh::ClipRect;
use crate::core::props::{Overflow, TextWrap};
use crate::core::texture::ImageStore;
use crate::core::tree::DirtyFlags;
use crate::layout::{LayoutHost, snap_rect};
use crate::nodes::{Content, NodeData, NodeStore};
use crate::paint::{MeshAssembler, tessellate};
use crate::pragma_core::jobs::{Grain, ThreadPool};
use crate::style::PointerEvents;
use crate::text::TextSystem;

/// The layout engine's view of the UI: styles from the nodes, measures from the text system.
struct Host<'a> {
    nodes: &'a mut NodeStore,
    text: &'a mut TextSystem,
    images: &'a ImageStore,
    measured: u32,
}

impl LayoutHost for Host<'_> {
    fn style(&self, node: NodeId) -> crate::core::props::LayoutStyle {
        self.nodes
            .get(node)
            .map(NodeData::layout)
            .unwrap_or_default()
    }

    fn measure(&mut self, node: NodeId, available_width: Option<f32>) -> Option<Size> {
        let d = self.nodes.get_mut(node)?;
        match &d.content {
            Content::None | Content::External(_) => None,
            Content::Image(id) => self.images.get(*id).map(|p| {
                #[allow(clippy::cast_precision_loss)]
                let s = Size::new(p.width() as f32, p.height() as f32);
                s
            }),
            Content::Text(s) => {
                let style = d.visual.text;
                let width = if style.wrap == TextWrap::Wrap
                    || style.overflow == crate::core::props::TextOverflow::Ellipsis
                {
                    available_width
                } else {
                    None
                };
                let key = width.map_or(u32::MAX, f32::to_bits);
                if let Some(size) = d.measure.get(key) {
                    return Some(size);
                }
                let layout = self.text.layout(s, &style, width);
                let size = layout.size();
                d.measure.put(key, size);
                self.measured = self.measured.saturating_add(1);
                Some(size)
            }
        }
    }

    fn font_size(&self, node: NodeId) -> f32 {
        self.nodes.get(node).map_or(16.0, |d| d.visual.text.size)
    }
}

fn round_width(w: f32, scale: f32) -> f32 {
    if w.is_nan() || w <= 0.0 {
        return 0.0;
    }
    libm::roundf(w * scale).max(1.0)
}

impl Ui {
    /// Stage 4: resolve the paint properties of nodes whose style or state changed.
    pub(crate) fn stage_style(&mut self) -> u32 {
        let mut scratch = core::mem::take(&mut self.scratch);
        scratch.clear();
        let n = self
            .tree
            .visit_dirty(DirtyFlags::STYLE, |id| scratch.push(id));
        for &id in &scratch {
            let Some(d) = self.nodes.ensure(id) else {
                continue;
            };
            let visual = d
                .rules
                .as_ref()
                .map(|r| r.resolve(d.state))
                .unwrap_or_default();
            if visual != d.visual {
                let relayout = !visual.text.same_layout(&d.visual.text);
                d.visual = visual;
                if relayout {
                    d.measure.clear();
                    d.text_layout = None;
                    let _ = self.tree.mark_dirty(id, DirtyFlags::LAYOUT);
                }
                let _ = self.tree.mark_dirty(id, DirtyFlags::PAINT);
            }
        }
        scratch.clear();
        self.scratch = scratch;
        u32::try_from(n).unwrap_or(u32::MAX)
    }

    /// Stage 5: relayout when anything layout-relevant changed, then place nodes on screen.
    pub(crate) fn stage_layout(&mut self) -> u32 {
        let dirty = self.tree.visit_dirty(DirtyFlags::LAYOUT, |_| {});
        let relayout = dirty > 0 || self.layout_all;
        if relayout {
            self.layout_all = false;
            let viewport = self.viewport;
            let mut host = Host {
                nodes: &mut self.nodes,
                text: &mut self.text,
                images: &self.images,
                measured: 0,
            };
            let mut roots = core::mem::take(&mut self.scratch);
            roots.clear();
            roots.extend(self.tree.roots());
            for &root in &roots {
                // Roots come from the tree itself, so they are live; out of memory leaves the
                // previous layout in place.
                let _ = self.layout.compute(&self.tree, root, viewport, &mut host);
            }
            roots.clear();
            self.scratch = roots;
            let measured = host.measured;
            self.report.counters_mut().measured = measured;
            self.geometry_dirty = true;
        }
        if self.geometry_dirty {
            self.geometry_dirty = false;
            self.update_geometry();
            if self.reveal_carets() {
                self.update_geometry();
            }
        }
        u32::try_from(dirty).unwrap_or(u32::MAX)
    }

    /// Places every visible node: absolute logical rectangles after scroll offsets, physical
    /// snapped rectangles and clips. Iterative, in tree order.
    pub(crate) fn update_geometry(&mut self) {
        self.nodes.geom_pass = self.nodes.geom_pass.wrapping_add(1);
        let pass = self.nodes.geom_pass;
        let scale = self.scale;
        let full = ClipRect::from_rect(Rect::new(
            Vec2::ZERO,
            Vec2::new(self.viewport.width * scale, self.viewport.height * scale),
        ));
        let full_logical = Rect::new(Vec2::ZERO, self.viewport.to_vec2());
        let mut stack = core::mem::take(&mut self.geo_stack);
        stack.clear();
        // Roots in reverse so that they pop in order.
        let mut roots = core::mem::take(&mut self.scratch);
        roots.clear();
        roots.extend(self.tree.roots());
        for &r in roots.iter().rev() {
            stack.push(GeoItem {
                node: r,
                origin: [0.0, 0.0],
                clip: full,
                clip_logical: full_logical,
            });
        }
        roots.clear();
        self.scratch = roots;
        while let Some(item) = stack.pop() {
            let Some(l) = self.layout.get(item.node).copied() else {
                continue;
            };
            if l.hidden {
                continue;
            }
            let Some(d) = self.nodes.ensure(item.node) else {
                continue;
            };
            let min = [
                item.origin[0] + f64::from(l.rect.min.x),
                item.origin[1] + f64::from(l.rect.min.y),
            ];
            // Window-relative `f32` after the `f64` sum (DECISIONS.md #43).
            #[allow(clippy::cast_possible_truncation)]
            let origin = Vec2::new(min[0] as f32, min[1] as f32);
            let rect = Rect::from_origin_size(origin, l.rect.size());
            let phys = snap_rect(rect, scale);
            if phys.size() != d.geom.phys.size() {
                d.repaint = true;
            }
            let style = d.layout();
            let padding = Rect::new(origin + l.padding_box.min, origin + l.padding_box.max);
            let content = Rect::new(origin + l.content_box.min, origin + l.content_box.max);
            // Clamp the scroll offset to the content.
            let max_scroll = [
                f64::from((l.content_size.width - l.padding_box.width()).max(0.0)),
                f64::from((l.content_size.height - l.padding_box.height()).max(0.0)),
            ];
            let scrolls = [
                style.overflow_x == Overflow::Scroll,
                style.overflow_y == Overflow::Scroll,
            ];
            for axis in 0..2 {
                let (Some(s), Some(&m), Some(&on)) = (
                    d.scroll.get_mut(axis),
                    max_scroll.get(axis),
                    scrolls.get(axis),
                ) else {
                    continue;
                };
                *s = if on && s.is_finite() {
                    s.clamp(0.0, m)
                } else {
                    0.0
                };
            }
            d.geom.rect = rect;
            d.geom.padding = padding;
            d.geom.content = content;
            d.geom.phys = phys;
            d.geom.clip = item.clip;
            d.geom.clip_logical = item.clip_logical;
            d.geom.content_size = l.content_size;
            d.geom.pass = pass;
            let (child_clip, child_clip_logical) = if style.clips() {
                let p = snap_rect(padding, scale);
                (
                    item.clip.intersect(ClipRect::from_rect(p)),
                    item.clip_logical.intersect(padding).unwrap_or(Rect::ZERO),
                )
            } else {
                (item.clip, item.clip_logical)
            };
            let child_origin = [min[0] - d.scroll[0], min[1] - d.scroll[1]];
            // Children in reverse so that they pop in tree order.
            let mut child = self.tree.last_child(item.node);
            while let Some(c) = child {
                stack.push(GeoItem {
                    node: c,
                    origin: child_origin,
                    clip: child_clip,
                    clip_logical: child_clip_logical,
                });
                child = self.tree.prev_sibling(c);
            }
        }
        self.geo_stack = stack;
        self.assemble_needed = true;
    }

    /// Ensures a text node's layout at its content width, returning it.
    fn text_layout_for(&mut self, node: NodeId) -> Option<&crate::text::TextLayout> {
        let d = self.nodes.get_mut(node)?;
        let Content::Text(s) = &d.content else {
            return None;
        };
        let width = d.geom.content.width();
        let key = width.to_bits();
        if d.text_layout.as_ref().is_none_or(|(k, _)| *k != key) {
            let wrap = d.visual.text.wrap == TextWrap::Wrap
                || d.visual.text.overflow == crate::core::props::TextOverflow::Ellipsis;
            let layout = self
                .text
                .layout(s, &d.visual.text, wrap.then_some(width + 0.01));
            d.text_layout = Some((key, layout));
        }
        d.text_layout.as_ref().map(|(_, l)| l)
    }

    /// Scrolls the parents of focused editable text so that the caret is visible. Returns
    /// whether a scroll offset changed.
    fn reveal_carets(&mut self) -> bool {
        let mut changed = false;
        let mut nodes = core::mem::take(&mut self.scratch);
        nodes.clear();
        for u in &self.users {
            if let Some(f) = u.focus {
                nodes.push(f);
            }
        }
        for i in 0..nodes.len() {
            let Some(&node) = nodes.get(i) else { break };
            // The focused node or its first text descendant with a caret.
            let target = self.tree.subtree(node).find(|&n| {
                self.nodes.get(n).is_some_and(|d| {
                    d.flags.contains(crate::nodes::NodeFlags::REVEAL_CARET) && d.selection.is_some()
                })
            });
            let Some(target) = target else { continue };
            let Some(cursor) = self
                .nodes
                .get(target)
                .and_then(|d| d.selection)
                .map(|s| s.cursor)
            else {
                continue;
            };
            let Some((x, _, _)) = self.text_layout_for(target).map(|l| l.caret(cursor)) else {
                continue;
            };
            let Some(parent) = self.tree.parent(target) else {
                continue;
            };
            let Some(pd) = self.nodes.get(parent) else {
                continue;
            };
            if pd.layout().overflow_x != Overflow::Scroll {
                continue;
            }
            let Some(td) = self.nodes.get(target) else {
                continue;
            };
            let view = pd.geom.padding;
            let caret_abs = td.geom.content.min.x + x;
            let mut scroll = pd.scroll[0];
            let margin = 2.0_f32;
            if caret_abs > view.max.x - margin {
                scroll += f64::from(caret_abs - (view.max.x - margin));
            } else if caret_abs < view.min.x + margin {
                scroll -= f64::from((view.min.x + margin) - caret_abs);
            }
            let scroll = scroll.max(0.0);
            if let Some(pd) = self.nodes.get_mut(parent)
                && (pd.scroll[0] - scroll).abs() > 1e-6
            {
                pd.scroll[0] = scroll;
                changed = true;
            }
        }
        nodes.clear();
        self.scratch = nodes;
        changed
    }

    /// Stage 7: rebuild the draw lists of changed nodes, tessellate them on the pool in fixed
    /// chunks, and assemble the frame's mesh with its damage list. Returns the number of
    /// nodes tessellated.
    pub(crate) fn stage_paint(&mut self, pool: &ThreadPool) -> u32 {
        let nodes = &mut self.nodes;
        let painted = self.tree.visit_dirty(DirtyFlags::PAINT, |id| {
            if let Some(d) = nodes.get_mut(id) {
                d.repaint = true;
            }
        });
        let mut dirty = core::mem::take(&mut self.scratch);
        dirty.clear();
        // Every visible node marked for repaint (style, content or size changes, deferred
        // glyphs), plus those drawing from recycled atlas pages.
        let recycled = self
            .text
            .recycled_pages()
            .iter()
            .fold(0_u64, |acc, p| acc | (1_u64 << (p % 64)));
        let paint_all = core::mem::take(&mut self.paint_all);
        let pass = self.nodes.geom_pass;
        if painted > 0 || recycled != 0 || paint_all || self.any_repaint {
            self.any_repaint = false;
            for d in &mut self.nodes.data {
                let Some(id) = d.owner else { continue };
                if d.geom.pass != pass {
                    continue;
                }
                if paint_all || d.repaint || d.deferred || d.pages & recycled != 0 {
                    d.repaint = false;
                    dirty.push(id);
                }
            }
        }
        // Draw lists, in tree order of slots (deterministic), sequentially: text glyphs go
        // through the atlas.
        let mut glyphs_deferred = false;
        for &id in &dirty {
            glyphs_deferred |= self.build_draw_list(id);
        }
        if glyphs_deferred {
            // Ask for another frame: the deferred glyphs come next frame.
            self.any_repaint = true;
        }
        // Tessellation on the pool: each node's list into its own mesh.
        let tolerance = self.settings.tessellation_tolerance;
        let mut jobs: Vec<(&DrawList, &mut crate::paint::NodeMesh)> = Vec::new();
        if !dirty.is_empty() && jobs.try_reserve(dirty.len()).is_ok() {
            let mut k = 0;
            for d in &mut self.nodes.data {
                let Some(id) = d.owner else { continue };
                if dirty.get(k) == Some(&id) {
                    k += 1;
                    jobs.push((&d.draw, &mut d.mesh));
                }
            }
            if pool
                .parallel_for(&mut jobs, Grain::Fixed(16), |(list, mesh)| {
                    tessellate(list, tolerance, mesh);
                })
                .is_err()
            {
                // A panic in tessellation is a bug; draw what could be done, keep going.
                for (list, mesh) in &mut jobs {
                    tessellate(list, tolerance, mesh);
                }
            }
        }
        let tessellated = u32::try_from(jobs.len()).unwrap_or(u32::MAX);
        drop(jobs);
        if tessellated > 0 || self.assemble_needed || paint_all {
            self.assemble_needed = false;
            for &id in &dirty {
                if let Some(d) = self.nodes.get_mut(id) {
                    d.repaint = true; // marks "changed this frame" for damage
                }
            }
            self.assemble(paint_all);
            for &id in &dirty {
                if let Some(d) = self.nodes.get_mut(id) {
                    d.repaint = false;
                }
            }
        }
        dirty.clear();
        self.scratch = dirty;
        let counters = self.report.counters_mut();
        counters.tessellated = tessellated;
        counters.batches = u32::try_from(self.mesh.batches().len()).unwrap_or(u32::MAX);
        counters.vertices = u32::try_from(self.mesh.vertices().len()).unwrap_or(u32::MAX);
        u32::try_from(painted).unwrap_or(u32::MAX)
    }

    /// Builds a node's draw list from its paint properties, content and geometry. Returns
    /// whether some glyphs were deferred.
    fn build_draw_list(&mut self, id: NodeId) -> bool {
        let scale = self.scale;
        // Text layout first (it needs `&mut self`).
        let has_text = matches!(
            self.nodes.get(id).map(|d| &d.content),
            Some(Content::Text(_))
        );
        if has_text {
            let _ = self.text_layout_for(id);
        }
        let Some(d) = self.nodes.get_mut(id) else {
            return false;
        };
        let mut list = core::mem::take(&mut d.draw);
        list.clear();
        let v = d.visual;
        let g = d.geom;
        let style = d.layout();
        let w = g.phys.width();
        let h = g.phys.height();
        let local = Rect::new(Vec2::ZERO, Vec2::new(w, h));
        let radii = v.radius.map(|r| r * scale);
        let border = style.border.map(|b| round_width(b, scale));
        let has_border = border.top + border.right + border.bottom + border.left > 0.0;
        list.rect(
            local,
            radii,
            v.background,
            has_border.then(|| Border::new(border, v.border_color)),
        );
        if let Some(img) = v.background_image {
            match (img.slice, self.images.get(img.image)) {
                (Some(insets), Some(page)) => {
                    #[allow(clippy::cast_precision_loss)]
                    let size = Size::new(page.width() as f32, page.height() as f32);
                    list.nine_slice(local, img.image, size, insets, scale, img.tint);
                }
                (None, Some(_)) => list.image(local, img.image, img.tint),
                _ => {}
            }
        }
        let origin = g.phys.min;
        let to_local = |r: Rect| {
            let s = snap_rect(r, scale);
            Rect::new(s.min - origin, s.max - origin)
        };
        let mut deferred = false;
        let mut pages = 0_u64;
        match &d.content {
            Content::Image(img) => {
                list.image(to_local(g.content), *img, Color::WHITE);
            }
            Content::External(t) => {
                list.external(to_local(g.content), *t, Color::WHITE);
            }
            Content::Text(_) => {
                let content_origin = Vec2::new(
                    g.content.min.x * scale - origin.x,
                    g.content.min.y * scale - origin.y,
                );
                if let Some((_, layout)) = d.text_layout.as_ref() {
                    // Selection behind the glyphs.
                    if let Some(sel) = d.selection {
                        let range = sel.range();
                        if !range.is_empty() {
                            let (x0, top, lh) = layout.caret(range.start);
                            let (x1, top1, _) = layout.caret(range.end);
                            if (top - top1).abs() < 0.5 {
                                let r = Rect::new(
                                    Vec2::new(x0, top) * scale + content_origin,
                                    Vec2::new(x1, top + lh) * scale + content_origin,
                                );
                                list.rect(r, Corners::all(0.0), v.selection, None);
                            }
                        }
                    }
                    let painted =
                        self.text
                            .paint(layout, content_origin, scale, v.text.color, &mut list);
                    deferred = painted.deferred;
                    pages = painted.pages;
                    if let Some(sel) = d.selection
                        && sel.caret_visible
                    {
                        let (x, top, lh) = layout.caret(sel.cursor);
                        let cx = libm::roundf(x * scale + content_origin.x);
                        let r = Rect::new(
                            Vec2::new(cx, libm::roundf(top * scale + content_origin.y)),
                            Vec2::new(
                                cx + round_width(1.0, scale),
                                libm::roundf((top + lh) * scale + content_origin.y),
                            ),
                        );
                        list.rect(r, Corners::all(0.0), v.caret, None);
                    }
                }
            }
            Content::None => {}
        }
        if let Some(icon) = v.icon {
            let c = to_local(g.content);
            let side = c.width().min(c.height());
            let o = c.center() - Vec2::splat(side / 2.0);
            let p = |x: f32, y: f32| o + Vec2::new(x * side, y * side);
            let stroke = (side * 0.14).max(1.5 * scale);
            let color = v.text.color;
            match icon {
                crate::style::Icon::Check => {
                    list.polyline(
                        &[p(0.18, 0.53), p(0.41, 0.75), p(0.84, 0.28)],
                        stroke,
                        color,
                        false,
                    );
                }
                crate::style::Icon::ChevronRight => {
                    list.polyline(
                        &[p(0.38, 0.22), p(0.66, 0.5), p(0.38, 0.78)],
                        stroke,
                        color,
                        false,
                    );
                }
                crate::style::Icon::ChevronDown => {
                    list.polyline(
                        &[p(0.22, 0.38), p(0.5, 0.66), p(0.78, 0.38)],
                        stroke,
                        color,
                        false,
                    );
                }
                crate::style::Icon::TriangleRight => {
                    list.polygon(&[p(0.3, 0.2), p(0.78, 0.5), p(0.3, 0.8)], color);
                }
                crate::style::Icon::TriangleDown => {
                    list.polygon(&[p(0.2, 0.3), p(0.8, 0.3), p(0.5, 0.78)], color);
                }
                crate::style::Icon::Dot => {
                    let r = Rect::new(p(0.25, 0.25), p(0.75, 0.75));
                    list.rect(r, Corners::all(side * 0.25), color, None);
                }
                _ => {}
            }
        }
        list.children();
        // Scroll bars over the children.
        if v.scrollbar.a > 0 {
            let view = g.padding;
            let content = g.content_size;
            let thick = 4.0 * scale;
            let inset = 2.0 * scale;
            if style.overflow_y == Overflow::Scroll && content.height > view.height() + 0.5 {
                let vh = view.height();
                let len = (vh * vh / content.height).max(16.0).min(vh);
                #[allow(clippy::cast_possible_truncation)]
                let t = (d.scroll[1] / f64::from((content.height - vh).max(1.0))) as f32;
                let y = view.min.y + (vh - len) * t.clamp(0.0, 1.0);
                let r = Rect::new(
                    Vec2::new(view.max.x * scale - thick - inset, y * scale + inset) - origin,
                    Vec2::new(view.max.x * scale - inset, (y + len) * scale - inset) - origin,
                );
                list.rect(r, Corners::all(thick / 2.0), v.scrollbar, None);
            }
            if style.overflow_x == Overflow::Scroll
                && content.width > view.width() + 0.5
                && v.scrollbar.a > 0
            {
                let vw = view.width();
                let len = (vw * vw / content.width).max(16.0).min(vw);
                #[allow(clippy::cast_possible_truncation)]
                let t = (d.scroll[0] / f64::from((content.width - vw).max(1.0))) as f32;
                let x = view.min.x + (vw - len) * t.clamp(0.0, 1.0);
                let r = Rect::new(
                    Vec2::new(x * scale + inset, view.max.y * scale - thick - inset) - origin,
                    Vec2::new((x + len) * scale - inset, view.max.y * scale - inset) - origin,
                );
                list.rect(r, Corners::all(thick / 2.0), v.scrollbar, None);
            }
        }
        // The outline (focus ring) over everything.
        if let Some(o) = v.outline
            && o.width > 0.0
        {
            let grow = (o.offset + o.width) * scale;
            let r = Rect::new(local.min - Vec2::splat(grow), local.max + Vec2::splat(grow));
            let radii = v.radius.map(|x| {
                if x > 0.0 {
                    (x + o.offset + o.width) * scale
                } else {
                    0.0
                }
            });
            list.rect(
                r,
                radii,
                Color::TRANSPARENT,
                Some(Border::new(
                    Edges::all(round_width(o.width, scale)),
                    o.color,
                )),
            );
        }
        d.draw = list;
        d.deferred = deferred;
        d.pages = pages;
        deferred
    }

    /// Assembles the mesh from the node meshes in tree order, collects the hit list and the
    /// damage.
    fn assemble(&mut self, full_damage: bool) {
        let pass = self.nodes.geom_pass;
        self.assembly = self.assembly.wrapping_add(1);
        let assembly = self.assembly;
        let mut stack = core::mem::take(&mut self.paint_stack);
        stack.clear();
        self.hit_list.clear();
        let damage_full = ClipRect::from_rect(Rect::new(
            Vec2::ZERO,
            Vec2::new(
                self.viewport.width * self.scale,
                self.viewport.height * self.scale,
            ),
        ));
        let mut removed = core::mem::take(&mut self.removed_bounds);
        let mut asm = MeshAssembler::new(&mut self.mesh);
        if full_damage {
            asm.damage(damage_full);
        }
        for r in removed.drain(..) {
            asm.damage(r);
        }
        let mut roots = core::mem::take(&mut self.scratch);
        roots.clear();
        roots.extend(self.tree.roots());
        for &r in roots.iter().rev() {
            stack.push((r, false));
        }
        roots.clear();
        self.scratch = roots;
        while let Some((node, exit)) = stack.pop() {
            let Some(d) = self.nodes.get_mut(node) else {
                continue;
            };
            if d.geom.pass != pass {
                continue;
            }
            let offset = d.geom.phys.min;
            if exit {
                asm.append(&d.mesh, offset, d.geom.clip, true);
                continue;
            }
            asm.append(&d.mesh, offset, d.geom.clip, false);
            let bounds = d.mesh.bounds().map_or(ClipRect::default(), |b| {
                ClipRect::from_rect(Rect::new(b.min + offset, b.max + offset))
                    .intersect(d.geom.clip)
            });
            if d.repaint || bounds != d.bounds {
                asm.damage(d.bounds);
                asm.damage(bounds);
                d.bounds = bounds;
            }
            d.im_seen_paint = assembly;
            let hittable = d.visual.pointer_events != PointerEvents::None
                && (d.layout().scrolls()
                    || d.flags.contains(crate::nodes::NodeFlags::FOCUSABLE)
                    || self
                        .behaviors
                        .get(node.index_usize())
                        .is_some_and(|l| l.node == Some(node) && !l.entries.is_empty()));
            if hittable && self.hit_list.try_reserve(1).is_ok() {
                self.hit_list.push(node);
            }
            stack.push((node, true));
            let mut child = self.tree.last_child(node);
            while let Some(c) = child {
                stack.push((c, false));
                child = self.tree.prev_sibling(c);
            }
        }
        // Nodes that were drawn before but not now (hidden, moved out): their area is damaged.
        for d in &mut self.nodes.data {
            if d.owner.is_some() && d.im_seen_paint != assembly && !d.bounds.is_empty() {
                asm.damage(d.bounds);
                d.bounds = ClipRect::default();
            }
        }
        asm.finish();
        self.removed_bounds = removed;
        self.paint_stack = stack;
    }
}

/// A node waiting in the geometry traversal.
#[derive(Debug, Clone, Copy)]
pub(crate) struct GeoItem {
    node: NodeId,
    origin: [f64; 2],
    clip: ClipRect,
    clip_logical: Rect,
}

/// `NodeId::index` as a `usize`.
pub(crate) trait IndexUsize {
    fn index_usize(self) -> usize;
}

impl IndexUsize for NodeId {
    fn index_usize(self) -> usize {
        use crate::core::id::UiId;
        self.index() as usize
    }
}
