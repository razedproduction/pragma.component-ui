//! Per-node data of the runtime: style, state, content, geometry and paint caches.

// Pointer positions are `Vec2` arithmetic; counters are bounded and wrap-free.
#![allow(clippy::arithmetic_side_effects)]

use std::sync::Arc;

use crate::core::draw::DrawList;
use crate::core::geometry::{Rect, Size};
use crate::core::id::{ImageId, NodeId, UiId};
use crate::core::mesh::ClipRect;
use crate::paint::NodeMesh;
use crate::style::{StateFlags, StyleRules, Visual};
use crate::text::TextLayout;

/// What a node shows besides its box.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) enum Content {
    #[default]
    None,
    Text(String),
    Image(ImageId),
    /// An external texture filling the content box (viewport nodes, DECISIONS.md #64).
    External(crate::core::texture::ExternalTexture),
}

/// A text selection and caret drawn by an editable text node.
///
/// ```
/// use pragma_ui_runtime::TextSelection;
///
/// let s = TextSelection::caret(3);
/// assert!(s.range().is_empty() && s.cursor == 3);
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct TextSelection {
    /// The fixed end of the selection (bytes).
    pub anchor: usize,
    /// The moving end, where the caret is (bytes).
    pub cursor: usize,
    /// Whether the caret is drawn.
    pub caret_visible: bool,
}

impl TextSelection {
    /// A caret at `at` with nothing selected.
    #[must_use]
    pub const fn caret(at: usize) -> Self {
        Self {
            anchor: at,
            cursor: at,
            caret_visible: true,
        }
    }

    /// A selection from `anchor` to `cursor`.
    #[must_use]
    pub const fn new(anchor: usize, cursor: usize, caret_visible: bool) -> Self {
        Self {
            anchor,
            cursor,
            caret_visible,
        }
    }

    /// The selected bytes.
    #[must_use]
    pub fn range(&self) -> core::ops::Range<usize> {
        self.anchor.min(self.cursor)..self.anchor.max(self.cursor)
    }
}

/// Flags of a node set by its owner.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub(crate) struct NodeFlags(u8);

impl NodeFlags {
    pub(crate) const FOCUSABLE: Self = Self(1);
    pub(crate) const IMMEDIATE: Self = Self(1 << 1);
    pub(crate) const TEXT_INPUT: Self = Self(1 << 2);
    pub(crate) const REVEAL_CARET: Self = Self(1 << 3);

    pub(crate) const fn contains(self, o: Self) -> bool {
        self.0 & o.0 == o.0
    }

    pub(crate) const fn with(self, o: Self, on: bool) -> Self {
        if on {
            Self(self.0 | o.0)
        } else {
            Self(self.0 & !o.0)
        }
    }
}

/// Where a node is on screen.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Geom {
    /// The border box in logical pixels of the root, after scroll offsets.
    pub(crate) rect: Rect,
    /// The content box, same space.
    pub(crate) content: Rect,
    /// The padding box, same space.
    pub(crate) padding: Rect,
    /// The border box snapped to physical pixels.
    pub(crate) phys: Rect,
    /// The scissor its own drawing is clipped to (physical).
    pub(crate) clip: ClipRect,
    /// The same clip in logical pixels, for hit testing.
    pub(crate) clip_logical: Rect,
    /// The extent of the content (for scrolling).
    pub(crate) content_size: Size,
    /// The pass that last reached it: visible when equal to the current pass.
    pub(crate) pass: u64,
}

/// A small cache of text measurements by available width.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct MeasureCache {
    entries: [(u32, Size); 4],
    len: u8,
    next: u8,
}

impl MeasureCache {
    pub(crate) fn get(&self, key: u32) -> Option<Size> {
        self.entries
            .iter()
            .take(usize::from(self.len))
            .find(|(k, _)| *k == key)
            .map(|(_, s)| *s)
    }

    pub(crate) fn put(&mut self, key: u32, size: Size) {
        if let Some(e) = self.entries.get_mut(usize::from(self.next)) {
            *e = (key, size);
        }
        self.next = (self.next.saturating_add(1)) % 4;
        self.len = self.len.saturating_add(1).min(4);
    }

    pub(crate) fn clear(&mut self) {
        self.len = 0;
        self.next = 0;
    }
}

/// The runtime's data for one node slot.
#[derive(Debug, Default)]
pub(crate) struct NodeData {
    pub(crate) owner: Option<NodeId>,
    /// Optional PSS name selector (`#name`).
    pub(crate) style_name: Option<String>,
    /// Optional PSS element type overriding the generic node kind.
    pub(crate) style_type: Option<String>,
    /// PSS class selectors (`.class`).
    pub(crate) style_classes: Vec<String>,
    /// Typed values of registered PSS custom properties for this node.
    pub(crate) registered_style_values: crate::style::RegisteredPropertyValues,
    /// Final unanimated registered-property values from the cascade.
    pub(crate) registered_style_targets: crate::style::RegisteredPropertyValues,
    /// Typed Rust overrides for registered PSS custom properties.
    pub(crate) registered_style_overrides: crate::style::RegisteredPropertyValues,
    /// Highest-priority user-origin paint properties, such as accessibility contrast colors.
    pub(crate) user_style_override: crate::style::StylePatch,
    /// Cascaded variables used when resolving this node's keyframe values.
    pub(crate) keyframe_variables: crate::style::StyleVariables,
    /// Validated PSS transitions available to the animate stage.
    pub(crate) style_transitions: Vec<crate::style::StyleTransition>,
    /// Currently running registered-property transitions.
    pub(crate) active_style_transitions: Vec<ActiveStyleTransition>,
    /// Currently matched one-pass `@keyframes` animation, retained for its final fill value.
    pub(crate) keyframe_animation: Option<ActiveKeyframeAnimation>,
    /// Style assigned by Rust, kept as the baseline under stylesheet declarations.
    pub(crate) inline_rules: Option<Arc<StyleRules>>,
    pub(crate) rules: Option<Arc<StyleRules>>,
    pub(crate) state: StateFlags,
    pub(crate) visual: Visual,
    pub(crate) content: Content,
    pub(crate) flags: NodeFlags,
    pub(crate) selection: Option<TextSelection>,
    pub(crate) scroll: [f64; 2],
    pub(crate) measure: MeasureCache,
    pub(crate) text_layout: Option<(u32, TextLayout)>,
    pub(crate) geom: Geom,
    pub(crate) draw: DrawList,
    pub(crate) mesh: NodeMesh,
    pub(crate) pages: u64,
    pub(crate) deferred: bool,
    pub(crate) repaint: bool,
    pub(crate) bounds: ClipRect,
    pub(crate) im_key: Option<(u64, u64, u32)>,
    pub(crate) im_seen: u64,
    pub(crate) im_seen_paint: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ActiveStyleTransition {
    pub(crate) transition: crate::style::RegisteredPropertyTransition,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ActiveKeyframeAnimation {
    pub(crate) spec: crate::style::StyleAnimationSpec,
    pub(crate) start_time: f64,
}

impl NodeData {
    /// The layout style (the default when no rules are set).
    pub(crate) fn layout(&self) -> crate::core::props::LayoutStyle {
        self.rules
            .as_ref()
            .map(|r| r.base.layout)
            .unwrap_or_default()
    }
}

/// The node data of a UI, indexed by node slot and owned by the live id in the slot.
#[derive(Debug, Default)]
pub struct NodeStore {
    pub(crate) data: Vec<NodeData>,
    pub(crate) geom_pass: u64,
}

impl NodeStore {
    pub(crate) fn get(&self, node: NodeId) -> Option<&NodeData> {
        self.data
            .get(node.index() as usize)
            .filter(|d| d.owner == Some(node))
    }

    pub(crate) fn get_mut(&mut self, node: NodeId) -> Option<&mut NodeData> {
        self.data
            .get_mut(node.index() as usize)
            .filter(|d| d.owner == Some(node))
    }

    /// The node's data, created (reset) when the slot belonged to another node.
    pub(crate) fn ensure(&mut self, node: NodeId) -> Option<&mut NodeData> {
        let slot = node.index() as usize;
        if self.data.len() <= slot {
            let grow = slot.saturating_add(1).saturating_sub(self.data.len());
            self.data.try_reserve(grow).ok()?;
            self.data
                .resize_with(slot.saturating_add(1), NodeData::default);
        }
        let d = self.data.get_mut(slot)?;
        if d.owner != Some(node) {
            // Keep the buffers of the previous owner.
            let draw = core::mem::take(&mut d.draw);
            let mesh = core::mem::take(&mut d.mesh);
            *d = NodeData {
                owner: Some(node),
                draw,
                mesh,
                repaint: true,
                ..NodeData::default()
            };
            d.draw.clear();
            d.mesh.clear();
        }
        Some(d)
    }

    /// Whether the node was reached by the last geometry pass (laid out and not hidden).
    pub(crate) fn visible(&self, node: NodeId) -> bool {
        self.get(node)
            .is_some_and(|d| d.geom.pass == self.geom_pass)
    }

    /// The border box in logical pixels of the root, if the node is on screen.
    #[must_use]
    pub fn rect(&self, node: NodeId) -> Option<Rect> {
        self.visible(node)
            .then(|| self.get(node).map(|d| d.geom.rect))
            .flatten()
    }

    /// The content box in logical pixels of the root, if the node is on screen.
    #[must_use]
    pub fn content_rect(&self, node: NodeId) -> Option<Rect> {
        self.visible(node)
            .then(|| self.get(node).map(|d| d.geom.content))
            .flatten()
    }

    /// The node's interaction state.
    #[must_use]
    pub fn state(&self, node: NodeId) -> StateFlags {
        self.get(node).map(|d| d.state).unwrap_or_default()
    }

    /// The node's text, if it shows text.
    #[must_use]
    pub fn text(&self, node: NodeId) -> Option<&str> {
        match &self.get(node)?.content {
            Content::Text(s) => Some(s),
            _ => None,
        }
    }

    /// The scroll offset of a scroll container.
    #[must_use]
    pub fn scroll(&self, node: NodeId) -> [f64; 2] {
        self.get(node).map(|d| d.scroll).unwrap_or_default()
    }

    /// The scroll container's content extent and its viewport (padding box) size.
    #[must_use]
    pub fn scroll_extent(&self, node: NodeId) -> Option<(Size, Size)> {
        let d = self.get(node)?;
        Some((d.geom.content_size, d.geom.padding.size()))
    }

    /// The byte index of the caret position nearest to `p` (logical pixels of the root) in a
    /// text node, from its last layout.
    #[must_use]
    pub fn text_hit(&self, node: NodeId, p: crate::core::geometry::Vec2) -> Option<usize> {
        let d = self.get(node)?;
        let (_, layout) = d.text_layout.as_ref()?;
        Some(layout.hit(p - d.geom.content.min))
    }
}
