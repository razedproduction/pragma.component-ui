//! The owner's API for node styles, content, state, fonts and images.

use std::sync::Arc;

use crate::Ui;
use crate::core::UiError;
use crate::core::geometry::{Rect, Size};
use crate::core::id::{FontId, ImageId, NodeId};
use crate::core::tree::DirtyFlags;
use crate::nodes::{Content, NodeFlags, NodeStore, TextSelection};
use crate::style::{StateFlags, StylePatch, StyleRules};
use crate::text::TextSystem;

/// Failure when setting or clearing a registered custom property on a node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StylePropertyError {
    /// The node id is stale or no longer belongs to this UI.
    Node(UiError),
    /// The property is not registered or the value does not match its syntax.
    Property(crate::style::RegisteredPropertyError),
}

impl core::fmt::Display for StylePropertyError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Node(error) => write!(f, "{error}"),
            Self::Property(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for StylePropertyError {}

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
        let has_style_sheet = self.style_sheet.is_some();
        let d = self.data_mut(node)?;
        if let Some(old) = &d.inline_rules
            && (Arc::ptr_eq(old, &rules) || **old == *rules)
        {
            return Ok(());
        }
        let relayout = d
            .inline_rules
            .as_ref()
            .is_none_or(|old| old.base.layout != rules.base.layout);
        d.inline_rules = Some(Arc::clone(&rules));
        if !has_style_sheet {
            d.rules = Some(rules);
        } else {
            self.style_sheet_dirty = true;
        }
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

    /// Sets the highest-priority user-origin paint override for a node.
    ///
    /// The patch applies after PSS declarations and all state patches, so accessibility colors
    /// remain in force during hover, active, focus, and disabled states. `StylePatch` currently
    /// covers paint properties only; layout and text scaling are not part of this API.
    ///
    /// # Errors
    ///
    /// [`UiError::StaleId`] for a node not in the tree.
    pub fn set_user_style_override(
        &mut self,
        node: NodeId,
        patch: StylePatch,
    ) -> Result<(), UiError> {
        let data = self.data_mut(node)?;
        if data.user_style_override == patch {
            return Ok(());
        }
        data.user_style_override = patch;
        self.tree
            .mark_dirty(node, DirtyFlags::STYLE | DirtyFlags::PAINT)
    }

    /// Clears a node's user-origin paint override.
    ///
    /// # Errors
    ///
    /// [`UiError::StaleId`] for a node not in the tree.
    pub fn clear_user_style_override(&mut self, node: NodeId) -> Result<(), UiError> {
        self.set_user_style_override(node, StylePatch::new())
    }

    /// Assigns a PSS name selector (`#name`) to a node.
    pub fn set_style_name(&mut self, node: NodeId, name: Option<&str>) -> Result<(), UiError> {
        let d = self.data_mut(node)?;
        if d.style_name.as_deref() == name {
            return Ok(());
        }
        d.style_name = name.map(str::to_owned);
        self.style_sheet_dirty = true;
        self.tree.mark_dirty(node, DirtyFlags::STYLE)
    }

    /// Assigns a PSS element type selector (for example `button`) to a node.
    pub fn set_style_type(&mut self, node: NodeId, kind: Option<&str>) -> Result<(), UiError> {
        let d = self.data_mut(node)?;
        if d.style_type.as_deref() == kind {
            return Ok(());
        }
        d.style_type = kind.map(str::to_owned);
        self.style_sheet_dirty = true;
        self.tree.mark_dirty(node, DirtyFlags::STYLE)
    }

    /// Adds a PSS class selector to a node. Re-adding a class changes nothing.
    pub fn add_style_class(&mut self, node: NodeId, class: &str) -> Result<(), UiError> {
        let d = self.data_mut(node)?;
        if d.style_classes.iter().any(|existing| existing == class) {
            return Ok(());
        }
        d.style_classes
            .try_reserve(1)
            .map_err(|_| UiError::out_of_memory("node style classes"))?;
        d.style_classes.push(class.to_owned());
        self.style_sheet_dirty = true;
        self.tree.mark_dirty(node, DirtyFlags::STYLE)
    }

    /// Removes a PSS class selector from a node.
    pub fn remove_style_class(&mut self, node: NodeId, class: &str) -> Result<bool, UiError> {
        let d = self.data_mut(node)?;
        let before = d.style_classes.len();
        d.style_classes.retain(|existing| existing != class);
        let changed = d.style_classes.len() != before;
        if changed {
            self.style_sheet_dirty = true;
            self.tree.mark_dirty(node, DirtyFlags::STYLE)?;
        }
        Ok(changed)
    }

    /// The PSS name selector on a node, if any.
    #[must_use]
    pub fn style_name(&self, node: NodeId) -> Option<&str> {
        self.nodes.get(node)?.style_name.as_deref()
    }

    /// PSS class selectors on a node.
    #[must_use]
    pub fn style_classes(&self, node: NodeId) -> Option<&[String]> {
        Some(&self.nodes.get(node)?.style_classes)
    }

    /// Replaces the active PSS stylesheet. Existing nodes are restyled at the next frame.
    pub fn set_style_sheet(&mut self, sheet: Option<Arc<crate::style::StyleSheet>>) {
        self.style_sheet = sheet;
        self.style_sheet_dirty = true;
    }

    /// Parses and installs a new PSS source. If parsing fails, the active sheet is left intact.
    pub fn reload_style_sheet(
        &mut self,
        source: &str,
    ) -> Result<(), crate::style::StyleSheetError> {
        let sheet = crate::style::StyleSheet::parse(source)?;
        self.set_style_sheet(Some(Arc::new(sheet)));
        Ok(())
    }

    /// Registers a typed PSS custom property and schedules existing nodes for recomputation.
    pub fn register_style_property(
        &mut self,
        property: crate::style::RegisteredProperty,
    ) -> Result<(), crate::style::RegisteredPropertyError> {
        self.registered_style_properties.register(property)?;
        self.style_sheet_dirty = true;
        Ok(())
    }

    /// Gets a node's computed registered custom-property value after a frame has styled it.
    #[must_use]
    pub fn registered_style_property(
        &self,
        node: NodeId,
        name: &str,
    ) -> Option<crate::style::RegisteredPropertyValue> {
        self.nodes.get(node)?.registered_style_values.get(name)
    }

    /// Sets a typed Rust override for a registered property on one node.
    ///
    /// Rust node overrides win over matching PSS declarations for this node. An inheritable
    /// override also becomes the computed value inherited by descendants.
    pub fn set_registered_style_property(
        &mut self,
        node: NodeId,
        name: &str,
        value: crate::style::RegisteredPropertyValue,
    ) -> Result<(), StylePropertyError> {
        let Some(data) = self.nodes.get(node) else {
            return Err(StylePropertyError::Node(UiError::stale(node)));
        };
        let old = data.registered_style_overrides.clone();
        let mut updated = old.clone();
        updated
            .set(&self.registered_style_properties, name, value)
            .map_err(StylePropertyError::Property)?;
        if old == updated {
            return Ok(());
        }
        let Some(data) = self.nodes.get_mut(node) else {
            return Err(StylePropertyError::Node(UiError::stale(node)));
        };
        data.registered_style_overrides = updated;
        self.tree
            .mark_dirty(node, DirtyFlags::STYLE)
            .map_err(|_| StylePropertyError::Node(UiError::stale(node)))
    }

    /// Clears a typed Rust override so the PSS cascade or inherited/initial value applies again.
    pub fn clear_registered_style_property(
        &mut self,
        node: NodeId,
        name: &str,
    ) -> Result<(), StylePropertyError> {
        if self.registered_style_properties.get(name).is_none() {
            return Err(StylePropertyError::Property(
                crate::style::RegisteredPropertyError::Unknown(name.to_owned()),
            ));
        }
        let Some(data) = self.nodes.get_mut(node) else {
            return Err(StylePropertyError::Node(UiError::stale(node)));
        };
        if data.registered_style_overrides.remove(name) {
            self.tree
                .mark_dirty(node, DirtyFlags::STYLE)
                .map_err(|_| StylePropertyError::Node(UiError::stale(node)))?;
        }
        Ok(())
    }

    /// Selects a named PSS theme from the active stylesheet.
    pub fn set_style_theme(&mut self, theme: Option<&str>) {
        let theme = theme.map(str::to_owned);
        if self.style_theme != theme {
            self.style_theme = theme;
            self.style_sheet_dirty = true;
        }
    }

    /// Sets the root input modality used by PSS `@when input(...)` conditions.
    pub fn set_style_input_modality(&mut self, input: Option<crate::style::InputModality>) {
        if self.style_input != input {
            self.style_input = input;
            self.style_sheet_dirty = true;
        }
    }

    /// Enables or disables a named setting flag used by PSS `@when setting(name)`.
    pub fn set_style_setting(&mut self, name: &str, enabled: bool) -> Result<(), UiError> {
        if let Some(index) = self
            .style_settings
            .iter()
            .position(|setting| setting == name)
        {
            if !enabled {
                self.style_settings.remove(index);
                self.style_sheet_dirty = true;
            }
            return Ok(());
        }
        if enabled {
            self.style_settings
                .try_reserve(1)
                .map_err(|_| UiError::out_of_memory("PSS settings"))?;
            self.style_settings.push(name.to_owned());
            self.style_sheet_dirty = true;
        }
        Ok(())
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
