//! The owner's API for node styles, content, state, fonts and images.

use std::sync::Arc;

use crate::Ui;
use crate::core::UiError;
use crate::core::geometry::{Rect, Size};
use crate::core::id::{FontId, ImageId, NodeId};
use crate::core::tree::DirtyFlags;
use crate::nodes::{Content, NodeFlags, NodeStore, TextSelection};
use crate::style::{StateFlags, StyleRules};
use crate::text::TextSystem;

impl Ui {
    fn data_mut(&mut self, node: NodeId) -> Result<&mut crate::nodes::NodeData, UiError> {
        if !self.tree.contains(node) {
            return Err(UiError::stale(node));
        }
        self.nodes
            .ensure(node)
            .ok_or(UiError::out_of_memory("node data"))
    }

    /// Sets a node's style rules. Equal rules (by pointer or by value) change nothing, so an
    /// immediate-mode frame that sets the same style does no work.
    ///
    /// # Errors
    ///
    /// [`UiError::StaleId`] for a node not in the tree.
    pub fn set_style(
        &mut self,
        node: NodeId,
        rules: impl Into<Arc<StyleRules>>,
    ) -> Result<(), UiError> {
        let rules = rules.into();
        let d = self.data_mut(node)?;
        if let Some(old) = &d.rules
            && (Arc::ptr_eq(old, &rules) || **old == *rules)
        {
            return Ok(());
        }
        let relayout = d
            .rules
            .as_ref()
            .is_none_or(|old| old.base.layout != rules.base.layout);
        d.rules = Some(rules);
        let flags = if relayout {
            DirtyFlags::STYLE | DirtyFlags::LAYOUT | DirtyFlags::PAINT
        } else {
            DirtyFlags::STYLE | DirtyFlags::PAINT
        };
        self.tree.mark_dirty(node, flags)
    }

    /// A node's style rules.
    #[must_use]
    pub fn style(&self, node: NodeId) -> Option<&Arc<StyleRules>> {
        self.nodes.get(node)?.rules.as_ref()
    }

    /// Makes a node show text (or changes it). The same text changes nothing.
    ///
    /// # Errors
    ///
    /// [`UiError::StaleId`] for a node not in the tree.
    pub fn set_text(
        &mut self,
        node: NodeId,
        text: impl AsRef<str> + Into<String>,
    ) -> Result<(), UiError> {
        let d = self.data_mut(node)?;
        if let Content::Text(old) = &mut d.content {
            if old.as_str() == text.as_ref() {
                return Ok(());
            }
            old.clear();
            old.push_str(text.as_ref());
        } else {
            d.content = Content::Text(text.into());
        }
        d.measure.clear();
        d.text_layout = None;
        self.tree
            .mark_dirty(node, DirtyFlags::LAYOUT | DirtyFlags::PAINT)
    }

    /// A node's text.
    #[must_use]
    pub fn text(&self, node: NodeId) -> Option<&str> {
        self.nodes.text(node)
    }

    /// Makes a node show an image at its natural size (one image pixel per logical pixel).
    ///
    /// # Errors
    ///
    /// [`UiError::StaleId`] for a node not in the tree.
    pub fn set_image(&mut self, node: NodeId, image: ImageId) -> Result<(), UiError> {
        let d = self.data_mut(node)?;
        if d.content == Content::Image(image) {
            return Ok(());
        }
        d.content = Content::Image(image);
        d.measure.clear();
        self.tree
            .mark_dirty(node, DirtyFlags::LAYOUT | DirtyFlags::PAINT)
    }

    /// Makes a node show an external texture — a renderer's view, a texture asset — stretched
    /// over its content box (viewport nodes, DECISIONS.md #64). The node has no natural size:
    /// give it one by style. `None` shows nothing.
    ///
    /// ```
    /// use pragma_ui_runtime::{Ui, UiSettings};
    /// use pragma_ui_runtime::core::texture::ExternalTexture;
    /// use pragma_ui_runtime::core::tree::{NodeDesc, NodeKind};
    ///
    /// let mut ui = Ui::new(UiSettings::default())?;
    /// let view = ui.spawn(None, NodeDesc::new(NodeKind::Element))?;
    /// ui.set_external_texture(view, Some(ExternalTexture(1)))?;
    /// assert_eq!(ui.external_texture(view), Some(ExternalTexture(1)));
    /// # Ok::<(), pragma_ui_runtime::core::UiError>(())
    /// ```
    ///
    /// # Errors
    ///
    /// [`UiError::StaleId`] for a node not in the tree.
    pub fn set_external_texture(
        &mut self,
        node: NodeId,
        texture: Option<crate::core::texture::ExternalTexture>,
    ) -> Result<(), UiError> {
        let d = self.data_mut(node)?;
        let content = texture.map_or(Content::None, Content::External);
        if d.content == content {
            return Ok(());
        }
        d.content = content;
        d.measure.clear();
        self.tree
            .mark_dirty(node, DirtyFlags::LAYOUT | DirtyFlags::PAINT)
    }

    /// The external texture a node shows.
    #[must_use]
    pub fn external_texture(&self, node: NodeId) -> Option<crate::core::texture::ExternalTexture> {
        match self.nodes.get(node)?.content {
            Content::External(t) => Some(t),
            _ => None,
        }
    }

    /// Sets the selection and caret an editable text node draws (`None`: neither).
    ///
    /// # Errors
    ///
    /// [`UiError::StaleId`] for a node not in the tree.
    pub fn set_text_selection(
        &mut self,
        node: NodeId,
        selection: Option<TextSelection>,
    ) -> Result<(), UiError> {
        let d = self.data_mut(node)?;
        if d.selection == selection {
            return Ok(());
        }
        d.selection = selection;
        d.flags = d.flags.with(NodeFlags::REVEAL_CARET, selection.is_some());
        self.geometry_dirty = true;
        self.tree.mark_dirty(node, DirtyFlags::PAINT)
    }

    /// Sets or clears interaction state flags (`:checked`, `:disabled`, `:selected`).
    ///
    /// # Errors
    ///
    /// [`UiError::StaleId`] for a node not in the tree.
    pub fn set_state(&mut self, node: NodeId, flags: StateFlags, on: bool) -> Result<(), UiError> {
        if !self.tree.contains(node) {
            return Err(UiError::stale(node));
        }
        self.set_state_flags(node, flags, on);
        Ok(())
    }

    /// A node's interaction state.
    #[must_use]
    pub fn state(&self, node: NodeId) -> StateFlags {
        self.nodes.state(node)
    }

    /// Makes a node focusable (by pointer press and sequential navigation).
    ///
    /// # Errors
    ///
    /// [`UiError::StaleId`] for a node not in the tree.
    pub fn set_focusable(&mut self, node: NodeId, focusable: bool) -> Result<(), UiError> {
        let d = self.data_mut(node)?;
        d.flags = d.flags.with(NodeFlags::FOCUSABLE, focusable);
        Ok(())
    }

    /// Marks a node as taking text input while focused: `UiOutput::consumed.keyboard` is set.
    ///
    /// # Errors
    ///
    /// [`UiError::StaleId`] for a node not in the tree.
    pub fn set_text_input(&mut self, node: NodeId, on: bool) -> Result<(), UiError> {
        let d = self.data_mut(node)?;
        d.flags = d.flags.with(NodeFlags::TEXT_INPUT, on);
        Ok(())
    }

    /// The node data: geometry, state and text as displayed.
    #[must_use]
    pub fn nodes(&self) -> &NodeStore {
        &self.nodes
    }

    /// A node's border box in logical pixels, as displayed.
    #[must_use]
    pub fn rect(&self, node: NodeId) -> Option<Rect> {
        self.nodes.rect(node)
    }

    /// A scroll container's offset in logical pixels (`f64`, DECISIONS.md #43).
    #[must_use]
    pub fn scroll_offset(&self, node: NodeId) -> [f64; 2] {
        self.nodes.scroll(node)
    }

    /// Scrolls a scroll container (clamped to its content at layout).
    ///
    /// # Errors
    ///
    /// [`UiError::StaleId`] for a node not in the tree.
    pub fn set_scroll_offset(&mut self, node: NodeId, offset: [f64; 2]) -> Result<(), UiError> {
        if !self.tree.contains(node) {
            return Err(UiError::stale(node));
        }
        self.apply_scroll_offset(node, offset);
        Ok(())
    }

    /// Adds a font from its bytes (TrueType or OpenType, face 0). The first font becomes the
    /// default; with the `bundled-font` feature, `Ui::new` has already added Noto Sans.
    ///
    /// # Errors
    ///
    /// [`UiError::InvalidData`] for bytes that are not a usable font.
    pub fn add_font(&mut self, bytes: Vec<u8>) -> Result<FontId, UiError> {
        let id = self.text.add_font(bytes)?;
        self.relayout_text();
        Ok(id)
    }

    /// Sets the default font.
    ///
    /// # Errors
    ///
    /// [`UiError::InvalidData`] for an unknown font.
    pub fn set_default_font(&mut self, font: FontId) -> Result<(), UiError> {
        self.text.fonts_mut().set_default(font)?;
        self.relayout_text();
        Ok(())
    }

    fn relayout_text(&mut self) {
        for d in &mut self.nodes.data {
            d.measure.clear();
            d.text_layout = None;
            d.repaint = true;
        }
        self.any_repaint = true;
        self.layout_all = true;
    }

    /// The text system: fonts, shaping and the atlas.
    #[must_use]
    pub fn text_system(&self) -> &TextSystem {
        &self.text
    }

    /// Adds a decoded image (straight-alpha RGBA rows).
    ///
    /// # Errors
    ///
    /// [`UiError::InvalidOperation`] when the length does not match the size.
    pub fn add_image(
        &mut self,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    ) -> Result<ImageId, UiError> {
        self.images.add(width, height, rgba)
    }

    /// Removes an image; nodes showing it draw nothing.
    ///
    /// # Errors
    ///
    /// [`UiError::StaleId`] for an unknown image.
    pub fn remove_image(&mut self, image: ImageId) -> Result<(), UiError> {
        self.images.remove(image)?;
        self.any_repaint = true;
        for d in &mut self.nodes.data {
            if d.content == Content::Image(image)
                || d.visual.background_image.is_some_and(|b| b.image == image)
            {
                d.repaint = true;
            }
        }
        Ok(())
    }

    /// The size of an image in pixels.
    #[must_use]
    pub fn image_size(&self, image: ImageId) -> Option<Size> {
        #[allow(clippy::cast_precision_loss)]
        self.images
            .get(image)
            .map(|p| Size::new(p.width() as f32, p.height() as f32))
    }

    /// The caret rectangle of byte `index` in a text node, in logical pixels, from its last
    /// layout.
    #[must_use]
    pub fn caret_rect(&self, node: NodeId, index: usize) -> Option<Rect> {
        let d = self.nodes.get(node)?;
        let (_, layout) = d.text_layout.as_ref()?;
        let (x, top, h) = layout.caret(index);
        let o = d.geom.content.min;
        Some(Rect::new(
            crate::core::geometry::Vec2::new(o.x + x, o.y + top),
            crate::core::geometry::Vec2::new(o.x + x + 1.0, o.y + top + h),
        ))
    }
}
