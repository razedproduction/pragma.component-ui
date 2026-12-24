//! The layout engine: flex, stack, absolute; the measure protocol and its cache.

use pragma_ui_core::UiError;
use pragma_ui_core::geometry::{Edges, Rect, Size, Vec2};
use pragma_ui_core::id::{NodeId, UiId};
use pragma_ui_core::length::{Length, LengthContext};
use pragma_ui_core::props::{
    AbsoluteCollision, Align, Dimension, Display, FlexWrap, Justify, LayoutMode, LayoutStyle,
    Overflow, Position, WritingDirection,
};
use pragma_ui_core::tree::NodeTree;

/// What the engine needs from its owner: each node's style and, for leaves with intrinsic
/// content, a measurement.
///
/// The runtime implements it with the computed styles and the text system; tests implement it
/// with tables.
pub trait LayoutHost {
    /// The layout style of a node.
    fn style(&self, node: NodeId) -> LayoutStyle;

    /// The content size of a leaf with intrinsic content (text, an image), given the width
    /// available for its content (`None`: unbounded, the max-content size). `None` for a node
    /// without intrinsic content: its size comes from its children.
    fn measure(&mut self, node: NodeId, available_width: Option<f32>) -> Option<Size> {
        let _ = (node, available_width);
        None
    }

    /// The node's font size, for `em` lengths.
    fn font_size(&self, node: NodeId) -> f32 {
        let _ = node;
        16.0
    }
}

/// The layout of one node.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
#[non_exhaustive]
pub struct NodeLayout {
    /// The border box relative to the parent's border box (to the viewport for a root), before
    /// the parent's scroll offset.
    pub rect: Rect,
    /// The extent of the content (children's margin boxes plus padding), at least the padding
    /// box: what a scroll container scrolls over.
    pub content_size: Size,
    /// The padding box relative to the node's own border box.
    pub padding_box: Rect,
    /// The content box relative to the node's own border box.
    pub content_box: Rect,
    /// `display: none` (or inside such a node): not laid out, painted or hit.
    pub hidden: bool,
    owner: Option<NodeId>,
}

#[derive(Debug, Clone, Copy, Default)]
struct CacheEntry {
    pass: u32,
    key: [u32; 6],
    size: Size,
}

const CACHE_WAYS: usize = 4;

/// The inputs of sizing one box. Index 0 is the horizontal axis, 1 the vertical.
#[derive(Debug, Clone, Copy)]
struct BoxInput {
    /// Sizes fixed by the parent (flex results, stretch), border box.
    known: [Option<f32>; 2],
    /// Space available for the border box, if bounded.
    avail: [Option<f32>; 2],
    /// The containing block for percentages.
    reference: [Option<f32>; 2],
    /// Whether to place the children (and record rectangles), or only to measure.
    perform: bool,
}

/// The layout engine. Keeps per-node results between frames and memory between passes.
///
/// See the crate documentation for an example.
#[derive(Debug, Default)]
pub struct Layout {
    nodes: Vec<NodeLayout>,
    cache: Vec<[CacheEntry; CACHE_WAYS]>,
    pass: u32,
    viewport: Size,
    measures: u32,
    items: Vec<Item>,
}

/// A flex item during a pass.
#[derive(Debug, Clone, Copy, Default)]
struct Item {
    node: Option<NodeId>,
    style: LayoutStyleLite,
    margin: [f32; 4],
    basis: f32,
    min_main: f32,
    max_main: f32,
    main: f32,
    cross: f32,
    frozen: bool,
    line: u32,
}

/// The parts of an item's style the flex loop needs, copied to keep `Item` small.
#[derive(Debug, Clone, Copy, Default)]
struct LayoutStyleLite {
    grow: f32,
    shrink: f32,
    align: Option<Align>,
    cross_auto: bool,
}

fn ix(id: NodeId) -> usize {
    id.index() as usize
}

fn finite(v: f32) -> f32 {
    if v.is_finite() { v } else { 0.0 }
}

fn bits(v: Option<f32>) -> u32 {
    v.map_or(u32::MAX, f32::to_bits)
}

fn clamp_size(v: f32, min: Option<f32>, max: Option<f32>) -> f32 {
    let mut v = finite(v);
    if let Some(max) = max {
        v = v.min(max);
    }
    if let Some(min) = min {
        v = v.max(min);
    }
    v.max(0.0)
}

impl Layout {
    /// An empty engine.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The layout of a node from the last pass that reached it.
    #[must_use]
    pub fn get(&self, node: NodeId) -> Option<&NodeLayout> {
        self.nodes.get(ix(node)).filter(|l| l.owner == Some(node))
    }

    /// How many times the last [`compute`](Self::compute) called [`LayoutHost::measure`].
    #[must_use]
    pub const fn measure_calls(&self) -> u32 {
        self.measures
    }

    /// Lays out the subtree of `root` in a viewport of `viewport` logical pixels. A root's
    /// automatic sizes fill the viewport.
    ///
    /// # Errors
    ///
    /// [`UiError::StaleId`] for a root not in the tree; out of memory growing the tables.
    pub fn compute(
        &mut self,
        tree: &NodeTree,
        root: NodeId,
        viewport: Size,
        host: &mut impl LayoutHost,
    ) -> Result<(), UiError> {
        if !tree.contains(root) {
            return Err(UiError::stale(root));
        }
        self.pass = self.pass.wrapping_add(1).max(1);
        self.measures = 0;
        self.viewport = viewport.sanitized();
        let slots = tree.iter().map(|n| ix(n) + 1).max().unwrap_or(0);
        if self.nodes.len() < slots {
            let grow = slots - self.nodes.len();
            self.nodes
                .try_reserve(grow)
                .map_err(|_| UiError::out_of_memory("layout results"))?;
            self.cache
                .try_reserve(grow)
                .map_err(|_| UiError::out_of_memory("layout caches"))?;
            self.nodes.resize(slots, NodeLayout::default());
            self.cache
                .resize(slots, [CacheEntry::default(); CACHE_WAYS]);
        }
        let style = host.style(root);
        let vw = Some(self.viewport.width);
        let vh = Some(self.viewport.height);
        let cx = self.length_cx(host, root, 0.0);
        let margin = style.margin.map(|l| resolve(l, vw, &cx));
        let known = [
            style
                .width
                .resolve(vw, &cx)
                .or(vw.map(|w| w - margin.horizontal())),
            style
                .height
                .resolve(vh, &cx)
                .or(vh.map(|h| h - margin.vertical())),
        ];
        let input = BoxInput {
            known,
            avail: [vw, vh],
            reference: [vw, vh],
            perform: true,
        };
        let size = self.compute_box(tree, host, root, input);
        self.set_rect(
            root,
            Rect::from_origin_size(Vec2::new(margin.left, margin.top), size),
        );
        Ok(())
    }

    fn length_cx(&self, host: &impl LayoutHost, node: NodeId, reference: f32) -> LengthContext {
        LengthContext::new(
            reference,
            host.font_size(node),
            16.0,
            (self.viewport.width, self.viewport.height),
        )
    }

    fn slot(&mut self, node: NodeId) -> Option<&mut NodeLayout> {
        let l = self.nodes.get_mut(ix(node))?;
        if l.owner != Some(node) {
            *l = NodeLayout {
                owner: Some(node),
                ..NodeLayout::default()
            };
        }
        Some(l)
    }

    fn set_rect(&mut self, node: NodeId, rect: Rect) {
        if let Some(l) = self.slot(node) {
            l.rect = rect;
            l.hidden = false;
        }
    }

    fn hide_subtree(&mut self, tree: &NodeTree, node: NodeId) {
        for n in tree.subtree(node) {
            if let Some(l) = self.slot(n) {
                l.rect = Rect::ZERO;
                l.content_size = Size::ZERO;
                l.padding_box = Rect::ZERO;
                l.hidden = true;
            }
        }
    }

    fn cached(&self, node: NodeId, key: [u32; 6]) -> Option<Size> {
        self.cache
            .get(ix(node))?
            .iter()
            .find(|e| e.pass == self.pass && e.key == key)
            .map(|e| e.size)
    }

    fn store(&mut self, node: NodeId, key: [u32; 6], size: Size) {
        let pass = self.pass;
        if let Some(ways) = self.cache.get_mut(ix(node)) {
            let victim = ways
                .iter()
                .position(|e| e.pass != pass)
                .unwrap_or_else(|| usize::try_from(key[0] % 4).unwrap_or(0));
            if let Some(e) = ways.get_mut(victim) {
                *e = CacheEntry { pass, key, size };
            }
        }
    }

    /// Sizes a box (and, with `perform`, places its children). Returns the border-box size.
    fn compute_box(
        &mut self,
        tree: &NodeTree,
        host: &mut impl LayoutHost,
        node: NodeId,
        input: BoxInput,
    ) -> Size {
        let key = [
            bits(input.known[0]),
            bits(input.known[1]),
            bits(input.avail[0]),
            bits(input.avail[1]),
            bits(input.reference[0]),
            bits(input.reference[1]),
        ];
        if !input.perform
            && let Some(size) = self.cached(node, key)
        {
            return size;
        }
        let s = host.style(node);
        let cx = self.length_cx(host, node, 0.0);
        let [rw, rh] = input.reference;
        // Padding percentages resolve against the containing block's width, as in CSS.
        let padding = s.padding.map(|l| resolve(l, rw, &cx));
        let border = s.border.map(|v| finite(v).max(0.0));
        let pb = [
            padding.horizontal() + border.horizontal(),
            padding.vertical() + border.vertical(),
        ];
        let min = [s.min_width.resolve(rw, &cx), s.min_height.resolve(rh, &cx)];
        let max = [s.max_width.resolve(rw, &cx), s.max_height.resolve(rh, &cx)];
        let own = [s.width.resolve(rw, &cx), s.height.resolve(rh, &cx)];
        let definite = [
            input.known[0]
                .or(own[0])
                .map(|v| clamp_size(v, min[0], max[0]).max(pb[0])),
            input.known[1]
                .or(own[1])
                .map(|v| clamp_size(v, min[1], max[1]).max(pb[1])),
        ];
        // Space for the content.
        let inner_def = [
            definite[0].map(|v| (v - pb[0]).max(0.0)),
            definite[1].map(|v| (v - pb[1]).max(0.0)),
        ];
        let avail_inner = [
            inner_def[0]
                .or(input.avail[0].map(|a| (clamp_size(a, min[0], max[0]) - pb[0]).max(0.0))),
            inner_def[1]
                .or(input.avail[1].map(|a| (clamp_size(a, min[1], max[1]) - pb[1]).max(0.0))),
        ];

        let leaf = tree.first_child(node).is_none();
        let size =
            if let (Some(w), Some(h), false) = (definite[0], definite[1], input.perform && !leaf) {
                Size::new(w, h)
            } else {
                let content = if leaf
                    && let Some(m) = {
                        self.measures = self.measures.saturating_add(1);
                        host.measure(node, avail_inner[0])
                    } {
                    let m = m.sanitized();
                    if input.perform {
                        self.place_absolute(
                            tree,
                            host,
                            node,
                            &s,
                            padding,
                            border,
                            [
                                inner_def[0].unwrap_or(m.width),
                                inner_def[1].unwrap_or(m.height),
                            ],
                        );
                    }
                    m
                } else {
                    // Scrolling axes lay their content out unbounded (DECISIONS.md #43).
                    let scroll = [
                        s.overflow_x == Overflow::Scroll,
                        s.overflow_y == Overflow::Scroll,
                    ];
                    let child_avail = [
                        if scroll[0] { None } else { avail_inner[0] },
                        if scroll[1] { None } else { avail_inner[1] },
                    ];
                    match s.mode {
                        LayoutMode::Stack => self.stack(
                            tree,
                            host,
                            node,
                            &s,
                            inner_def,
                            child_avail,
                            input.perform,
                            padding,
                            border,
                        ),
                        LayoutMode::Grid => self.grid(
                            tree,
                            host,
                            node,
                            &s,
                            inner_def,
                            child_avail,
                            input.perform,
                            padding,
                            border,
                        ),
                        LayoutMode::Anchors => self.anchors(
                            tree,
                            host,
                            node,
                            &s,
                            inner_def,
                            child_avail,
                            input.perform,
                            padding,
                            border,
                        ),
                        _ => self.flex(
                            tree,
                            host,
                            node,
                            &s,
                            inner_def,
                            child_avail,
                            input.perform,
                            padding,
                            border,
                            scroll,
                        ),
                    }
                };
                Size::new(
                    definite[0].unwrap_or_else(|| {
                        clamp_size(content.width + pb[0], min[0], max[0]).max(pb[0])
                    }),
                    definite[1].unwrap_or_else(|| {
                        clamp_size(content.height + pb[1], min[1], max[1]).max(pb[1])
                    }),
                )
            };

        if input.perform {
            let pad_box = Rect::new(
                Vec2::new(border.left, border.top),
                Vec2::new(size.width - border.right, size.height - border.bottom),
            )
            .sanitized();
            // The content extent: children's margin boxes plus the end padding.
            let mut extent = pad_box.max;
            let mut child = tree.first_child(node);
            while let Some(c) = child {
                if let Some(l) = self.get(c)
                    && !l.hidden
                {
                    let cs = host.style(c);
                    let ccx = self.length_cx(host, c, 0.0);
                    let m = cs.margin.map(|l| resolve(l, inner_def[0], &ccx));
                    extent.x = extent.x.max(l.rect.max.x + m.right + padding.right);
                    extent.y = extent.y.max(l.rect.max.y + m.bottom + padding.bottom);
                }
                child = tree.next_sibling(c);
            }
            let content_box = Rect::new(
                Vec2::new(border.left + padding.left, border.top + padding.top),
                Vec2::new(
                    size.width - border.right - padding.right,
                    size.height - border.bottom - padding.bottom,
                ),
            )
            .sanitized();
            if let Some(l) = self.slot(node) {
                l.padding_box = pad_box;
                l.content_box = content_box;
                l.content_size = Size::new(extent.x - pad_box.min.x, extent.y - pad_box.min.y);
                l.rect = Rect::from_origin_size(l.rect.min, size);
                l.hidden = false;
            }
        } else {
            self.store(node, key, size);
        }
        size
    }

    /// Places the absolutely positioned children of `node` against its padding box.
    #[allow(clippy::too_many_arguments)]
    fn place_absolute(
        &mut self,
        tree: &NodeTree,
        host: &mut impl LayoutHost,
        node: NodeId,
        _style: &LayoutStyle,
        padding: Edges<f32>,
        border: Edges<f32>,
        inner: [f32; 2],
    ) {
        let cb = [
            inner[0] + padding.horizontal(),
            inner[1] + padding.vertical(),
        ];
        let mut child = tree.first_child(node);
        while let Some(c) = child {
            child = tree.next_sibling(c);
            let cs = host.style(c);
            if cs.position != Position::Absolute {
                continue;
            }
            if cs.display == Display::None {
                self.hide_subtree(tree, c);
                continue;
            }
            let cx = self.length_cx(host, c, 0.0);
            let rw = Some(cb[0]);
            let rh = Some(cb[1]);
            let (l, r) = if cs.writing_direction == WritingDirection::Rtl {
                (
                    cs.inset.right.resolve(rw, &cx),
                    cs.inset.left.resolve(rw, &cx),
                )
            } else {
                (
                    cs.inset.left.resolve(rw, &cx),
                    cs.inset.right.resolve(rw, &cx),
                )
            };
            let t = cs.inset.top.resolve(rh, &cx);
            let b = cs.inset.bottom.resolve(rh, &cx);
            let m = cs.margin.map(|v| resolve(v, rw, &cx));
            let known = [
                cs.width.resolve(rw, &cx).or(match (l, r) {
                    (Some(l), Some(r)) => Some((cb[0] - l - r - m.horizontal()).max(0.0)),
                    _ => None,
                }),
                cs.height.resolve(rh, &cx).or(match (t, b) {
                    (Some(t), Some(b)) => Some((cb[1] - t - b - m.vertical()).max(0.0)),
                    _ => None,
                }),
            ];
            let avail = [Some(cb[0]), Some(cb[1])];
            let measured = self.compute_box(
                tree,
                host,
                c,
                BoxInput {
                    known,
                    avail,
                    reference: [rw, rh],
                    perform: false,
                },
            );
            let size = Size::new(
                known[0].unwrap_or(measured.width),
                known[1].unwrap_or(measured.height),
            );
            let x = match (l, r) {
                (Some(l), _) => l + m.left,
                (None, Some(r)) => cb[0] - r - m.right - size.width,
                (None, None) => padding.left + m.left,
            };
            let y = match (t, b) {
                (Some(t), _) => t + m.top,
                (None, Some(b)) => cb[1] - b - m.bottom - size.height,
                (None, None) => padding.top + m.top,
            };
            let size = self.compute_box(
                tree,
                host,
                c,
                BoxInput {
                    known: [Some(size.width), Some(size.height)],
                    avail,
                    reference: [rw, rh],
                    perform: true,
                },
            );
            let mut origin = Vec2::new(border.left + x, border.top + y);
            if cs.absolute_collision == AbsoluteCollision::Clamp {
                let left = border.left + padding.left;
                let top = border.top + padding.top;
                let right = left + inner[0];
                let bottom = top + inner[1];
                origin.x = origin.x.clamp(left, (right - size.width).max(left));
                origin.y = origin.y.clamp(top, (bottom - size.height).max(top));
            }
            if let Some(nl) = self.slot(c) {
                nl.rect = Rect::from_origin_size(origin, size);
            }
        }
    }

    /// The stack mode: children on top of each other, aligned on both axes.
    #[allow(clippy::too_many_arguments)]
    fn stack(
        &mut self,
        tree: &NodeTree,
        host: &mut impl LayoutHost,
        node: NodeId,
        style: &LayoutStyle,
        inner_def: [Option<f32>; 2],
        avail: [Option<f32>; 2],
        perform: bool,
        padding: Edges<f32>,
        border: Edges<f32>,
    ) -> Size {
        let mut content = Size::ZERO;
        // First pass: sizes.
        let mut child = tree.first_child(node);
        while let Some(c) = child {
            child = tree.next_sibling(c);
            let cs = host.style(c);
            if cs.position == Position::Absolute {
                continue;
            }
            if cs.display == Display::None {
                if perform {
                    self.hide_subtree(tree, c);
                }
                continue;
            }
            let align = cs.align_self.unwrap_or(style.align_items);
            let cx = self.length_cx(host, c, 0.0);
            let m = cs.margin.map(|v| resolve(v, inner_def[0], &cx));
            let stretch = |_axis: usize, d: Dimension, def: Option<f32>, msum: f32| {
                if align == Align::Stretch && d.is_auto() {
                    def.map(|v| (v - msum).max(0.0))
                } else {
                    None
                }
            };
            let known = [
                stretch(0, cs.width, inner_def[0], m.horizontal()),
                stretch(1, cs.height, inner_def[1], m.vertical()),
            ];
            let size = self.compute_box(
                tree,
                host,
                c,
                BoxInput {
                    known,
                    avail: [
                        avail[0].map(|a| (a - m.horizontal()).max(0.0)),
                        avail[1].map(|a| (a - m.vertical()).max(0.0)),
                    ],
                    reference: inner_def,
                    perform: false,
                },
            );
            content.width = content.width.max(size.width + m.horizontal());
            content.height = content.height.max(size.height + m.vertical());
            if perform {
                let inner = [
                    inner_def[0].unwrap_or(content.width),
                    inner_def[1].unwrap_or(content.height),
                ];
                let _ = inner;
            }
        }
        if !perform {
            return content;
        }
        let inner = [
            inner_def[0].unwrap_or(content.width),
            inner_def[1].unwrap_or(content.height),
        ];
        let mut child = tree.first_child(node);
        while let Some(c) = child {
            child = tree.next_sibling(c);
            let cs = host.style(c);
            if cs.position == Position::Absolute || cs.display == Display::None {
                continue;
            }
            let align = cs.align_self.unwrap_or(style.align_items);
            let cx = self.length_cx(host, c, 0.0);
            let m = cs.margin.map(|v| resolve(v, Some(inner[0]), &cx));
            let known = [
                (align == Align::Stretch && cs.width.is_auto())
                    .then(|| (inner[0] - m.horizontal()).max(0.0)),
                (align == Align::Stretch && cs.height.is_auto())
                    .then(|| (inner[1] - m.vertical()).max(0.0)),
            ];
            let measured = self.compute_box(
                tree,
                host,
                c,
                BoxInput {
                    known,
                    avail: [
                        Some((inner[0] - m.horizontal()).max(0.0)),
                        Some((inner[1] - m.vertical()).max(0.0)),
                    ],
                    reference: [Some(inner[0]), Some(inner[1])],
                    perform: false,
                },
            );
            let size = self.compute_box(
                tree,
                host,
                c,
                BoxInput {
                    known: [Some(measured.width), Some(measured.height)],
                    avail: [Some(inner[0]), Some(inner[1])],
                    reference: [Some(inner[0]), Some(inner[1])],
                    perform: true,
                },
            );
            let place = |free: f32, start: f32| match align {
                Align::Center => start + free / 2.0,
                Align::End => start + free,
                _ => start,
            };
            let x = place(inner[0] - size.width - m.horizontal(), m.left);
            let y = place(inner[1] - size.height - m.vertical(), m.top);
            let origin = Vec2::new(border.left + padding.left + x, border.top + padding.top + y);
            if let Some(l) = self.slot(c) {
                l.rect = Rect::from_origin_size(origin, size);
            }
        }
        self.place_absolute(tree, host, node, style, padding, border, inner);
        content
    }

    /// Fixed-column grid: children fill equal cells in row-major order.
    #[allow(clippy::too_many_arguments)]
    fn grid(
        &mut self,
        tree: &NodeTree,
        host: &mut impl LayoutHost,
        node: NodeId,
        style: &LayoutStyle,
        inner_def: [Option<f32>; 2],
        child_avail: [Option<f32>; 2],
        perform: bool,
        padding: Edges<f32>,
        border: Edges<f32>,
    ) -> Size {
        let columns = style.grid_columns.max(1) as usize;
        let cx = self.length_cx(host, node, inner_def[0].unwrap_or(0.0));
        let gap = resolve(style.gap, inner_def[0], &cx).max(0.0);
        let row_gap = resolve(style.row_gap, inner_def[1], &cx).max(0.0).max(
            if style.row_gap == pragma_ui_core::length::Length::Px(0.0) {
                gap
            } else {
                0.0
            },
        );
        let width = inner_def[0].or(child_avail[0]).unwrap_or(0.0).max(0.0);
        let cell = if columns == 0 {
            width
        } else {
            ((width - gap * (columns.saturating_sub(1) as f32)) / columns as f32).max(0.0)
        };

        let mut child = tree.first_child(node);
        let mut index = 0_usize;
        let mut row_height = 0.0_f32;
        let mut row_y = 0.0_f32;
        let mut previous_row = 0_usize;
        let mut content = Size::ZERO;
        if perform {
            self.place_absolute(
                tree,
                host,
                node,
                style,
                padding,
                border,
                [
                    inner_def[0].unwrap_or(width),
                    inner_def[1].or(child_avail[1]).unwrap_or(0.0),
                ],
            );
        }
        while let Some(child_id) = child {
            child = tree.next_sibling(child_id);
            let cs = host.style(child_id);
            if cs.display == Display::None {
                if perform {
                    self.hide_subtree(tree, child_id);
                }
                continue;
            }
            if cs.position == Position::Absolute {
                continue;
            }

            let column = index % columns;
            let row = index / columns;
            let placed_column = if style.writing_direction == WritingDirection::Rtl {
                columns.saturating_sub(1).saturating_sub(column)
            } else {
                column
            };
            if row != previous_row {
                row_y = row_y + row_height + row_gap;
                row_height = 0.0;
                previous_row = row;
            }
            let ccx = self.length_cx(host, child_id, cell);
            let margin = cs.margin.map(|length| resolve(length, Some(cell), &ccx));
            let known_width = cs
                .width
                .resolve(Some(cell), &ccx)
                .unwrap_or(cell - margin.horizontal());
            let input = BoxInput {
                known: [Some(known_width), cs.height.resolve(child_avail[1], &ccx)],
                avail: [Some(cell), child_avail[1]],
                reference: [Some(cell), inner_def[1]],
                perform,
            };
            let size = self.compute_box(tree, host, child_id, input);
            if perform {
                let x =
                    padding.left + placed_column as f32 * (cell + gap) + margin.left + border.left;
                let y = padding.top + row_y + margin.top + border.top;
                self.set_rect(child_id, Rect::from_origin_size(Vec2::new(x, y), size));
            }
            row_height = row_height.max(size.height + margin.vertical());
            content.width = content
                .width
                .max((column as f32 + 1.0) * (cell + gap) - gap + padding.horizontal());
            content.height = content
                .height
                .max(row_y + row_height + row_gap + padding.vertical());
            index = index.saturating_add(1);
        }
        content
    }

    /// HUD-style edge anchors: left/right/top/bottom offsets define the child box.
    #[allow(clippy::too_many_arguments)]
    fn anchors(
        &mut self,
        tree: &NodeTree,
        host: &mut impl LayoutHost,
        node: NodeId,
        _style: &LayoutStyle,
        inner_def: [Option<f32>; 2],
        child_avail: [Option<f32>; 2],
        perform: bool,
        padding: Edges<f32>,
        border: Edges<f32>,
    ) -> Size {
        let width = inner_def[0].or(child_avail[0]).unwrap_or(0.0).max(0.0);
        let height = inner_def[1].or(child_avail[1]).unwrap_or(0.0).max(0.0);
        let mut content = Size::ZERO;
        let mut child = tree.first_child(node);
        while let Some(child_id) = child {
            child = tree.next_sibling(child_id);
            let cs = host.style(child_id);
            if cs.display == Display::None {
                if perform {
                    self.hide_subtree(tree, child_id);
                }
                continue;
            }
            if cs.position == Position::Absolute {
                continue;
            }
            let ccx = self.length_cx(host, child_id, width);
            let (left, right) = if cs.writing_direction == WritingDirection::Rtl {
                (
                    cs.anchor.right.resolve(Some(width), &ccx),
                    cs.anchor.left.resolve(Some(width), &ccx),
                )
            } else {
                (
                    cs.anchor.left.resolve(Some(width), &ccx),
                    cs.anchor.right.resolve(Some(width), &ccx),
                )
            };
            let top = cs.anchor.top.resolve(Some(height), &ccx);
            let bottom = cs.anchor.bottom.resolve(Some(height), &ccx);
            let known_width = match (left, right) {
                (Some(l), Some(r)) => Some((width - l - r).max(0.0)),
                _ => cs.width.resolve(Some(width), &ccx),
            };
            let known_height = match (top, bottom) {
                (Some(t), Some(b)) => Some((height - t - b).max(0.0)),
                _ => cs.height.resolve(Some(height), &ccx),
            };
            let input = BoxInput {
                known: [known_width, known_height],
                avail: [Some(width), Some(height)],
                reference: [Some(width), Some(height)],
                perform,
            };
            let size = self.compute_box(tree, host, child_id, input);
            if perform {
                let x = match (left, right) {
                    (Some(l), _) => padding.left + border.left + l,
                    (None, Some(r)) => padding.left + border.left + width - r - size.width,
                    _ => padding.left + border.left,
                };
                let y = match (top, bottom) {
                    (Some(t), _) => padding.top + border.top + t,
                    (None, Some(b)) => padding.top + border.top + height - b - size.height,
                    _ => padding.top + border.top,
                };
                self.set_rect(child_id, Rect::from_origin_size(Vec2::new(x, y), size));
            }
            content.width = content.width.max(size.width);
            content.height = content.height.max(size.height);
        }
        content
    }

    /// The flex mode.
    #[allow(clippy::too_many_arguments, clippy::too_many_lines)]
    fn flex(
        &mut self,
        tree: &NodeTree,
        host: &mut impl LayoutHost,
        node: NodeId,
        style: &LayoutStyle,
        inner_def: [Option<f32>; 2],
        avail: [Option<f32>; 2],
        perform: bool,
        padding: Edges<f32>,
        border: Edges<f32>,
        scroll: [bool; 2],
    ) -> Size {
        let row = style.direction.is_row();
        let (mi, ci) = if row {
            (Axis::X, Axis::Y)
        } else {
            (Axis::Y, Axis::X)
        };
        let cx = self.length_cx(host, node, 0.0);
        let gap = resolve(style.gap, at(inner_def, mi), &cx).max(0.0);
        let row_gap = resolve(style.row_gap, at(inner_def, ci), &cx).max(0.0);
        let inner_main = at(inner_def, mi);
        let inner_cross = at(inner_def, ci);
        // A scrolling main axis never constrains the items.
        let main_limit = if at(scroll, mi) {
            None
        } else {
            inner_main.or(at(avail, mi))
        };

        // Collect the items, reusing the engine's buffer (items of nested containers are pushed
        // after ours and truncated back).
        let base = self.items.len();
        let mut child = tree.first_child(node);
        while let Some(c) = child {
            child = tree.next_sibling(c);
            let cs = host.style(c);
            if cs.position == Position::Absolute {
                continue;
            }
            if cs.display == Display::None {
                if perform {
                    self.hide_subtree(tree, c);
                }
                continue;
            }
            let ccx = self.length_cx(host, c, 0.0);
            let m = cs.margin.map(|v| resolve(v, inner_def[0], &ccx));
            let margin = [m.left, m.top, m.right, m.bottom];
            let msum = [m.horizontal(), m.vertical()];
            let align = cs.align_self.unwrap_or(style.align_items);
            let cross_dim = if row { cs.height } else { cs.width };
            let main_dim = if row { cs.width } else { cs.height };
            // Measure the basis with the stretched cross size when the line's cross size is
            // known (a column's children wrap their text at the column's width).
            let known_cross = (align == Align::Stretch && cross_dim.is_auto())
                .then_some(inner_cross)
                .flatten()
                .map(|v| (v - at(msum, ci)).max(0.0));
            let basis = match cs
                .basis
                .resolve(inner_main, &ccx)
                .or(main_dim.resolve(inner_main, &ccx))
            {
                Some(b) => b,
                None => {
                    let mut known = [None, None];
                    set(&mut known, ci, known_cross);
                    let mut av = [None, None];
                    set(
                        &mut av,
                        ci,
                        known_cross.or(at(avail, ci).map(|a| (a - at(msum, ci)).max(0.0))),
                    );
                    let s = self.compute_box(
                        tree,
                        host,
                        c,
                        BoxInput {
                            known,
                            avail: av,
                            reference: inner_def,
                            perform: false,
                        },
                    );
                    if row { s.width } else { s.height }
                }
            };
            let (min_d, max_d) = if row {
                (cs.min_width, cs.max_width)
            } else {
                (cs.min_height, cs.max_height)
            };
            // The automatic minimum is 0 here (CSS uses the min-content size), so items shrink
            // to fit; text truncates or wraps instead of overflowing (DECISIONS.md #59).
            let min_main = min_d.resolve(inner_main, &ccx).unwrap_or(0.0);
            let max_main = max_d.resolve(inner_main, &ccx).unwrap_or(f32::INFINITY);
            let item = Item {
                node: Some(c),
                style: LayoutStyleLite {
                    grow: finite(cs.grow).max(0.0),
                    shrink: finite(cs.shrink).max(0.0),
                    align: Some(align),
                    cross_auto: cross_dim.is_auto(),
                },
                margin,
                basis: finite(basis).max(0.0),
                min_main,
                max_main,
                main: finite(basis).clamp(min_main, max_main.max(min_main)),
                cross: 0.0,
                frozen: false,
                line: 0,
            };
            if self.items.try_reserve(1).is_err() {
                break;
            }
            self.items.push(item);
        }
        let end = self.items.len();

        // Lines.
        let mut lines = 1_u32;
        if style.wrap == FlexWrap::Wrap
            && let Some(limit) = main_limit
        {
            let mut used = 0.0_f32;
            let mut first = true;
            for it in self.items.get_mut(base..end).into_iter().flatten() {
                let outer = it.main + it.margin_main(mi);
                if !first && used + gap + outer > limit + 0.001 {
                    lines += 1;
                    used = outer;
                } else {
                    used += if first { outer } else { gap + outer };
                }
                first = false;
                it.line = lines - 1;
            }
        }

        // Flexible lengths, line by line.
        let mut content_main = 0.0_f32;
        for line in 0..lines {
            let count = self
                .items
                .get(base..end)
                .into_iter()
                .flatten()
                .filter(|i| i.line == line)
                .count();
            let gaps = gap * count.saturating_sub(1) as f32;
            if let Some(target) = if at(scroll, mi) { None } else { inner_main } {
                resolve_flexible(
                    self.items.get_mut(base..end).unwrap_or_default(),
                    line,
                    mi,
                    target - gaps,
                );
            }
            let used: f32 = self
                .items
                .get(base..end)
                .into_iter()
                .flatten()
                .filter(|i| i.line == line)
                .map(|i| i.main + i.margin_main(mi))
                .sum::<f32>()
                + gaps;
            content_main = content_main.max(used);
        }

        // Cross sizes.
        for k in base..end {
            let Some(it) = self.items.get(k).copied() else {
                continue;
            };
            let Some(c) = it.node else { continue };
            let cs = host.style(c);
            let ccx = self.length_cx(host, c, 0.0);
            let cross_dim = if row { cs.height } else { cs.width };
            let stretched = lines == 1
                && !at(scroll, ci)
                && it.style.cross_auto
                && it.style.align == Some(Align::Stretch);
            let cross = match cross_dim.resolve(inner_cross, &ccx) {
                Some(v) => v,
                None if stretched && inner_cross.is_some() => {
                    inner_cross.map_or(0.0, |v| (v - it.margin_cross(ci)).max(0.0))
                }
                None => {
                    let mut known = [None, None];
                    set(&mut known, mi, Some(it.main));
                    let mut av = [None, None];
                    set(&mut av, mi, Some(it.main));
                    set(
                        &mut av,
                        ci,
                        inner_cross
                            .or(at(avail, ci))
                            .map(|a| (a - it.margin_cross(ci)).max(0.0)),
                    );
                    let s = self.compute_box(
                        tree,
                        host,
                        c,
                        BoxInput {
                            known,
                            avail: av,
                            reference: inner_def,
                            perform: false,
                        },
                    );
                    if row { s.height } else { s.width }
                }
            };
            if let Some(it) = self.items.get_mut(k) {
                it.cross = cross;
            }
        }
        let mut line_cross = [0.0_f32; 64];
        let mut content_cross = 0.0_f32;
        for line in 0..lines {
            let lc = self
                .items
                .get(base..end)
                .into_iter()
                .flatten()
                .filter(|i| i.line == line)
                .map(|i| i.cross + i.margin_cross(ci))
                .fold(0.0_f32, f32::max);
            let lc = if lines == 1 && !at(scroll, ci) {
                inner_cross.unwrap_or(lc)
            } else {
                lc
            };
            if let Some(slot) = line_cross.get_mut(line as usize) {
                *slot = lc;
            }
            content_cross += lc;
        }
        content_cross += row_gap * lines.saturating_sub(1) as f32;
        let content = if row {
            Size::new(content_main, content_cross)
        } else {
            Size::new(content_cross, content_main)
        };

        if perform {
            let inner = [
                inner_def[0].unwrap_or(content.width),
                inner_def[1].unwrap_or(content.height),
            ];
            let main_size = at(inner, mi);
            let mut cross_pos = 0.0_f32;
            for line in 0..lines {
                let lc = line_cross.get(line as usize).copied().unwrap_or(0.0);
                let lc = if lines == 1 && !at(scroll, ci) {
                    at(inner, ci)
                } else {
                    lc
                };
                let count = self
                    .items
                    .get(base..end)
                    .into_iter()
                    .flatten()
                    .filter(|i| i.line == line)
                    .count();
                let used: f32 = self
                    .items
                    .get(base..end)
                    .into_iter()
                    .flatten()
                    .filter(|i| i.line == line)
                    .map(|i| i.main + i.margin_main(mi))
                    .sum::<f32>()
                    + gap * count.saturating_sub(1) as f32;
                let free = (main_size - used).max(0.0);
                let n = count as f32;
                let (mut pos, between) = match style.justify {
                    Justify::Start => (0.0, 0.0),
                    Justify::Center => (free / 2.0, 0.0),
                    Justify::End => (free, 0.0),
                    Justify::SpaceBetween if count > 1 => (0.0, free / (n - 1.0)),
                    Justify::SpaceBetween => (0.0, 0.0),
                    Justify::SpaceAround => (free / n / 2.0, free / n),
                    _ => (free / (n + 1.0), free / (n + 1.0)),
                };
                for k in base..end {
                    let Some(it) = self.items.get(k).copied() else {
                        continue;
                    };
                    if it.line != line {
                        continue;
                    }
                    let Some(c) = it.node else { continue };
                    let align = it.style.align.unwrap_or(Align::Stretch);
                    let cross = if align == Align::Stretch && it.style.cross_auto {
                        (lc - it.margin_cross(ci)).max(0.0)
                    } else {
                        it.cross
                    };
                    let free_cross = lc - cross - it.margin_cross(ci);
                    let cross_off = match align {
                        Align::Center => free_cross / 2.0,
                        Align::End => free_cross,
                        _ => 0.0,
                    } + it.margin_start(ci);
                    let mut known = [None, None];
                    set(&mut known, mi, Some(it.main));
                    set(&mut known, ci, Some(cross));
                    let size = self.compute_box(
                        tree,
                        host,
                        c,
                        BoxInput {
                            known,
                            avail: known,
                            reference: [Some(inner[0]), Some(inner[1])],
                            perform: true,
                        },
                    );
                    let main_pos = pos + it.margin_start(mi);
                    let main_pos = if style.direction.is_reverse() {
                        main_size - main_pos - if row { size.width } else { size.height }
                    } else {
                        main_pos
                    };
                    let (x, y) = if row {
                        (main_pos, cross_pos + cross_off)
                    } else {
                        (cross_pos + cross_off, main_pos)
                    };
                    let origin =
                        Vec2::new(border.left + padding.left + x, border.top + padding.top + y);
                    if let Some(l) = self.slot(c) {
                        l.rect = Rect::from_origin_size(origin, size);
                    }
                    pos += it.main + it.margin_main(mi) + gap + between;
                }
                cross_pos += lc + row_gap;
            }
            self.place_absolute(tree, host, node, style, padding, border, inner);
        }
        self.items.truncate(base);
        content
    }
}

impl Item {
    fn margin_main(&self, mi: Axis) -> f32 {
        let [left, top, right, bottom] = self.margin;
        if mi == Axis::X {
            left + right
        } else {
            top + bottom
        }
    }

    fn margin_cross(&self, ci: Axis) -> f32 {
        self.margin_main(ci)
    }

    fn margin_start(&self, axis: Axis) -> f32 {
        let [left, top, ..] = self.margin;
        if axis == Axis::X { left } else { top }
    }
}

/// Grows or shrinks the items of a line to fill `target` (CSS flexbox §9.7, with freezing at
/// min and max).
fn resolve_flexible(items: &mut [Item], line: u32, mi: Axis, target: f32) {
    for it in items.iter_mut().filter(|i| i.line == line) {
        it.frozen = false;
        it.main = it.basis.clamp(it.min_main, it.max_main.max(it.min_main));
    }
    let hypothetical: f32 = items
        .iter()
        .filter(|i| i.line == line)
        .map(|i| i.main + i.margin_main(mi))
        .sum();
    let growing = hypothetical < target;
    for it in items.iter_mut().filter(|i| i.line == line) {
        let factor = if growing {
            it.style.grow
        } else {
            it.style.shrink
        };
        if factor == 0.0 {
            it.frozen = true;
        }
    }
    // Each round freezes at least one item or finishes, so `len + 1` rounds suffice.
    for _ in 0..=items.len() {
        let used: f32 = items
            .iter()
            .filter(|i| i.line == line)
            .map(|i| if i.frozen { i.main } else { i.basis } + i.margin_main(mi))
            .sum();
        let free = target - used;
        let active = items.iter().filter(|i| i.line == line && !i.frozen);
        let total: f32 = if growing {
            active.map(|i| i.style.grow).sum()
        } else {
            active.map(|i| i.style.shrink * i.basis).sum()
        };
        if total <= 0.0 {
            break;
        }
        let mut violation = 0.0_f32;
        for it in items.iter_mut().filter(|i| i.line == line && !i.frozen) {
            let share = if growing {
                free * it.style.grow / total
            } else {
                free * it.style.shrink * it.basis / total
            };
            let raw = it.basis + share;
            let clamped = raw.clamp(it.min_main, it.max_main.max(it.min_main));
            violation += clamped - raw;
            it.main = clamped;
        }
        if violation.abs() < 0.001 {
            break;
        }
        for it in items.iter_mut().filter(|i| i.line == line && !i.frozen) {
            let raw_min = it.main <= it.min_main;
            let raw_max = it.main >= it.max_main;
            if (violation > 0.0 && raw_min) || (violation < 0.0 && raw_max) {
                it.frozen = true;
            }
        }
    }
}

/// An axis: index 0 or 1 of the `[_; 2]` pairs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Axis {
    X,
    Y,
}

fn at<T: Copy>(pair: [T; 2], axis: Axis) -> T {
    let [x, y] = pair;
    match axis {
        Axis::X => x,
        Axis::Y => y,
    }
}

fn set<T>(pair: &mut [T; 2], axis: Axis, v: T) {
    let [x, y] = pair;
    match axis {
        Axis::X => *x = v,
        Axis::Y => *y = v,
    }
}

fn resolve(l: Length, reference: Option<f32>, cx: &LengthContext) -> f32 {
    match l {
        Length::Percent(p) => finite(p * reference.unwrap_or(0.0) / 100.0),
        other => other.resolve(cx),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use pragma_ui_core::length::{pct, px};
    use pragma_ui_core::limits::UiLimits;
    use pragma_ui_core::props::{FlexDirection, Overflow};
    use pragma_ui_core::tree::NodeDesc;

    #[derive(Default)]
    struct Host {
        styles: Vec<LayoutStyle>,
        text: Vec<Option<f32>>, // a "word" width: wraps into lines of 20 px height
    }

    impl Host {
        fn set(&mut self, n: NodeId, s: LayoutStyle) {
            let i = ix(n);
            if self.styles.len() <= i {
                self.styles.resize(i + 1, LayoutStyle::default());
                self.text.resize(i + 1, None);
            }
            self.styles[i] = s;
        }
        fn text(&mut self, n: NodeId, width: f32) {
            self.set(n, LayoutStyle::default());
            self.text[ix(n)] = Some(width);
        }
    }

    impl LayoutHost for Host {
        fn style(&self, node: NodeId) -> LayoutStyle {
            self.styles.get(ix(node)).copied().unwrap_or_default()
        }
        fn measure(&mut self, node: NodeId, avail: Option<f32>) -> Option<Size> {
            let w = (*self.text.get(ix(node))?)?;
            let lines = avail.map_or(1.0, |a| (w / a.max(1.0)).ceil().max(1.0));
            Some(Size::new(avail.map_or(w, |a| a.min(w)), 20.0 * lines))
        }
    }

    fn setup() -> (NodeTree, Host, Layout) {
        (
            NodeTree::new(UiLimits::default()),
            Host::default(),
            Layout::new(),
        )
    }

    fn rect(l: &Layout, n: NodeId) -> (f32, f32, f32, f32) {
        let r = l.get(n).unwrap().rect;
        (r.min.x, r.min.y, r.width(), r.height())
    }

    #[test]
    fn column_with_padding_gap_and_text() {
        let (mut t, mut h, mut l) = setup();
        let root = t.spawn(None, NodeDesc::element()).unwrap();
        let col = t.spawn(Some(root), NodeDesc::element()).unwrap();
        let a = t.spawn(Some(col), NodeDesc::element()).unwrap();
        let b = t.spawn(Some(col), NodeDesc::element()).unwrap();
        h.set(root, LayoutStyle::default().with_align_items(Align::Start));
        h.set(
            col,
            LayoutStyle::default()
                .with_direction(FlexDirection::Column)
                .with_width(px(100.0))
                .with_padding_all(px(5.0))
                .with_gap(px(4.0)),
        );
        h.text(a, 50.0);
        h.text(b, 180.0); // wraps into 2 lines at 90 px
        l.compute(&t, root, Size::new(800.0, 600.0), &mut h)
            .unwrap();
        assert_eq!(
            rect(&l, col),
            (0.0, 0.0, 100.0, 5.0 + 20.0 + 4.0 + 40.0 + 5.0)
        );
        assert_eq!(rect(&l, a), (5.0, 5.0, 90.0, 20.0));
        assert_eq!(rect(&l, b), (5.0, 29.0, 90.0, 40.0));
    }

    #[test]
    fn row_grow_shrink_and_justify() {
        let (mut t, mut h, mut l) = setup();
        let root = t.spawn(None, NodeDesc::element()).unwrap();
        let kids: Vec<_> = (0..3)
            .map(|_| t.spawn(Some(root), NodeDesc::element()).unwrap())
            .collect();
        h.set(root, LayoutStyle::default());
        h.set(kids[0], LayoutStyle::default().with_width(px(100.0)));
        h.set(kids[1], LayoutStyle::default().with_grow(1.0));
        h.set(kids[2], LayoutStyle::default().with_grow(3.0));
        l.compute(&t, root, Size::new(500.0, 100.0), &mut h)
            .unwrap();
        assert_eq!(rect(&l, kids[1]), (100.0, 0.0, 100.0, 100.0));
        assert_eq!(rect(&l, kids[2]), (200.0, 0.0, 300.0, 100.0));

        // Shrinking in proportion to basis.
        h.set(kids[0], LayoutStyle::default().with_width(px(300.0)));
        h.set(kids[1], LayoutStyle::default().with_width(px(300.0)));
        h.set(
            kids[2],
            LayoutStyle::default()
                .with_width(px(400.0))
                .with_shrink(0.0),
        );
        l.compute(&t, root, Size::new(500.0, 100.0), &mut h)
            .unwrap();
        assert_eq!(rect(&l, kids[0]).2, 50.0);
        assert_eq!(rect(&l, kids[2]), (100.0, 0.0, 400.0, 100.0));

        // Justify and align.
        h.set(
            root,
            LayoutStyle::default()
                .with_justify(Justify::SpaceBetween)
                .with_align_items(Align::Center),
        );
        for &k in &kids {
            h.set(
                k,
                LayoutStyle::default()
                    .with_width(px(50.0))
                    .with_height(px(10.0)),
            );
        }
        l.compute(&t, root, Size::new(500.0, 100.0), &mut h)
            .unwrap();
        assert_eq!(rect(&l, kids[1]), (225.0, 45.0, 50.0, 10.0));
        assert_eq!(rect(&l, kids[2]), (450.0, 45.0, 50.0, 10.0));
    }

    #[test]
    fn wrap_min_max_and_percent() {
        let (mut t, mut h, mut l) = setup();
        let root = t.spawn(None, NodeDesc::element()).unwrap();
        let kids: Vec<_> = (0..5)
            .map(|_| t.spawn(Some(root), NodeDesc::element()).unwrap())
            .collect();
        h.set(
            root,
            LayoutStyle::default()
                .with_wrap(FlexWrap::Wrap)
                .with_gap(px(10.0))
                .with_row_gap(px(5.0))
                .with_align_items(Align::Start),
        );
        for &k in &kids {
            h.set(
                k,
                LayoutStyle::default()
                    .with_width(pct(30.0))
                    .with_height(px(10.0))
                    .with_min_width(px(110.0)),
            );
        }
        l.compute(&t, root, Size::new(400.0, 300.0), &mut h)
            .unwrap();
        // 120 px each (30 %), three fit per line: 120 + 10 + 120 + 10 + 120 = 380.
        assert_eq!(rect(&l, kids[2]), (260.0, 0.0, 120.0, 10.0));
        assert_eq!(rect(&l, kids[3]), (0.0, 15.0, 120.0, 10.0));
    }

    #[test]
    fn grid_and_anchor_modes() {
        let (mut t, mut h, mut l) = setup();
        let root = t.spawn(None, NodeDesc::element()).unwrap();
        let a = t.spawn(Some(root), NodeDesc::element()).unwrap();
        let b = t.spawn(Some(root), NodeDesc::element()).unwrap();
        let c = t.spawn(Some(root), NodeDesc::element()).unwrap();
        h.set(
            root,
            LayoutStyle::default()
                .with_mode(LayoutMode::Grid)
                .with_grid_columns(2_u32)
                .with_gap(px(10.0)),
        );
        h.set(
            a,
            LayoutStyle::default()
                .with_width(px(40.0))
                .with_height(px(20.0)),
        );
        h.set(
            b,
            LayoutStyle::default()
                .with_width(px(40.0))
                .with_height(px(30.0)),
        );
        h.set(
            c,
            LayoutStyle::default()
                .with_width(px(40.0))
                .with_height(px(10.0)),
        );
        l.compute(&t, root, Size::new(200.0, 100.0), &mut h)
            .unwrap();
        assert_eq!(rect(&l, a), (0.0, 0.0, 40.0, 20.0));
        assert_eq!(rect(&l, b), (105.0, 0.0, 40.0, 30.0));
        assert_eq!(rect(&l, c), (0.0, 40.0, 40.0, 10.0));

        let anchored = t.spawn(None, NodeDesc::element()).unwrap();
        let top_right = t.spawn(Some(anchored), NodeDesc::element()).unwrap();
        h.set(
            anchored,
            LayoutStyle::default().with_mode(LayoutMode::Anchors),
        );
        h.set(
            top_right,
            LayoutStyle::default()
                .with_width(px(20.0))
                .with_height(px(10.0))
                .with_anchor(Edges::new(
                    Dimension::Length(px(5.0)),
                    Dimension::Length(px(5.0)),
                    Dimension::Auto,
                    Dimension::Auto,
                )),
        );
        l.compute(&t, anchored, Size::new(100.0, 60.0), &mut h)
            .unwrap();
        assert_eq!(rect(&l, top_right), (75.0, 5.0, 20.0, 10.0));
    }

    #[test]
    fn rtl_grid_mirrors_columns() {
        let (mut t, mut h, mut l) = setup();
        let root = t.spawn(None, NodeDesc::element()).unwrap();
        let left = t.spawn(Some(root), NodeDesc::element()).unwrap();
        let right = t.spawn(Some(root), NodeDesc::element()).unwrap();
        h.set(
            root,
            LayoutStyle::default()
                .with_mode(LayoutMode::Grid)
                .with_grid_columns(2_u32)
                .with_gap(px(10.0))
                .with_writing_direction(WritingDirection::Rtl),
        );
        h.set(
            left,
            LayoutStyle::default()
                .with_width(px(40.0))
                .with_height(px(10.0)),
        );
        h.set(
            right,
            LayoutStyle::default()
                .with_width(px(40.0))
                .with_height(px(10.0)),
        );
        l.compute(&t, root, Size::new(200.0, 100.0), &mut h)
            .unwrap();
        assert_eq!(rect(&l, left), (105.0, 0.0, 40.0, 10.0));
        assert_eq!(rect(&l, right), (0.0, 0.0, 40.0, 10.0));
    }

    #[test]
    fn absolute_collision_clamps_to_padding_box() {
        let (mut t, mut h, mut l) = setup();
        let root = t.spawn(None, NodeDesc::element()).unwrap();
        let clamped = t.spawn(Some(root), NodeDesc::element()).unwrap();
        let allowed = t.spawn(Some(root), NodeDesc::element()).unwrap();
        h.set(
            root,
            LayoutStyle::default()
                .with_width(px(100.0))
                .with_height(px(80.0))
                .with_padding(Edges::new(px(5.0), px(5.0), px(5.0), px(5.0))),
        );
        h.set(
            clamped,
            LayoutStyle::default()
                .with_position(Position::Absolute)
                .with_width(px(40.0))
                .with_height(px(20.0))
                .with_absolute_collision(AbsoluteCollision::Clamp)
                .with_inset(Edges::new(
                    Dimension::Length(px(100.0)),
                    Dimension::Length(px(-20.0)),
                    Dimension::Auto,
                    Dimension::Auto,
                )),
        );
        h.set(
            allowed,
            LayoutStyle::default()
                .with_position(Position::Absolute)
                .with_width(px(20.0))
                .with_height(px(10.0))
                .with_absolute_collision(AbsoluteCollision::Allow)
                .with_inset(Edges::new(
                    Dimension::Length(px(-10.0)),
                    Dimension::Auto,
                    Dimension::Auto,
                    Dimension::Length(px(-10.0)),
                )),
        );
        l.compute(&t, root, Size::new(100.0, 80.0), &mut h).unwrap();
        assert_eq!(rect(&l, clamped), (55.0, 55.0, 40.0, 20.0));
        assert_eq!(rect(&l, allowed), (-10.0, -10.0, 20.0, 10.0));
    }

    #[test]
    fn stack_absolute_and_hidden() {
        let (mut t, mut h, mut l) = setup();
        let root = t.spawn(None, NodeDesc::element()).unwrap();
        let a = t.spawn(Some(root), NodeDesc::element()).unwrap();
        let b = t.spawn(Some(root), NodeDesc::element()).unwrap();
        let abs = t.spawn(Some(root), NodeDesc::element()).unwrap();
        let gone = t.spawn(Some(root), NodeDesc::element()).unwrap();
        let inner = t.spawn(Some(gone), NodeDesc::element()).unwrap();
        h.set(
            root,
            LayoutStyle::default()
                .with_mode(LayoutMode::Stack)
                .with_align_items(Align::Center)
                .with_padding_all(px(10.0)),
        );
        h.set(
            a,
            LayoutStyle::default()
                .with_width(px(40.0))
                .with_height(px(20.0)),
        );
        h.set(b, LayoutStyle::default().with_align_self(Align::Stretch));
        h.set(
            abs,
            LayoutStyle::default()
                .with_position(Position::Absolute)
                .with_inset(Edges::new(
                    Dimension::Auto,
                    px(5.0).into(),
                    px(5.0).into(),
                    Dimension::Auto,
                ))
                .with_width(px(30.0))
                .with_height(px(30.0)),
        );
        h.set(gone, LayoutStyle::default().with_display(Display::None));
        l.compute(&t, root, Size::new(200.0, 100.0), &mut h)
            .unwrap();
        assert_eq!(rect(&l, a), (80.0, 40.0, 40.0, 20.0));
        assert_eq!(rect(&l, b), (10.0, 10.0, 180.0, 80.0));
        // Right and bottom insets against the padding box.
        assert_eq!(rect(&l, abs), (165.0, 65.0, 30.0, 30.0));
        assert!(l.get(gone).unwrap().hidden && l.get(inner).unwrap().hidden);
    }

    #[test]
    fn scroll_content_is_unbounded_and_measured_once_per_input() {
        let (mut t, mut h, mut l) = setup();
        let root = t.spawn(None, NodeDesc::element()).unwrap();
        let scroll = t.spawn(Some(root), NodeDesc::element()).unwrap();
        h.set(root, LayoutStyle::default().with_align_items(Align::Start));
        h.set(
            scroll,
            LayoutStyle::default()
                .with_direction(FlexDirection::Column)
                .with_width(px(100.0))
                .with_height(px(50.0))
                .with_overflow_xy(Overflow::Hidden, Overflow::Scroll),
        );
        let rows: Vec<_> = (0..10)
            .map(|_| t.spawn(Some(scroll), NodeDesc::element()).unwrap())
            .collect();
        for &r in &rows {
            h.text(r, 40.0);
        }
        l.compute(&t, root, Size::new(400.0, 400.0), &mut h)
            .unwrap();
        let s = l.get(scroll).unwrap();
        assert_eq!(s.rect.height(), 50.0);
        assert_eq!(s.content_size, Size::new(100.0, 200.0));
        assert_eq!(rect(&l, rows[9]), (0.0, 180.0, 100.0, 20.0));
        // Each row is measured for its basis once and for its cross size once.
        assert!(
            l.measure_calls() <= 20,
            "{} measure calls",
            l.measure_calls()
        );
    }

    #[test]
    fn nan_and_negative_inputs_are_contained() {
        let (mut t, mut h, mut l) = setup();
        let root = t.spawn(None, NodeDesc::element()).unwrap();
        let a = t.spawn(Some(root), NodeDesc::element()).unwrap();
        h.set(
            a,
            LayoutStyle::default()
                .with_width(px(f32::NAN))
                .with_height(px(-5.0))
                .with_grow(f32::INFINITY),
        );
        l.compute(&t, root, Size::new(f32::NAN, 100.0), &mut h)
            .unwrap();
        let r = l.get(a).unwrap().rect;
        assert!(r.min.is_finite() && r.max.is_finite() && r.width() >= 0.0 && r.height() >= 0.0);
    }
}
