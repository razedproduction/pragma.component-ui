//! [`UiBridge`]: the UI's mesh and texture pages as commands of the renderer's UI path.

use std::collections::BTreeMap;

use pragma_renderer::core::{ImageData, RenderTarget};
use pragma_renderer::d2::{
    UiBatch as RBatch, UiCommands, UiFilter, UiFrame, UiTexture, UiTextureDesc, UiTextureFormat,
    UiTextureId, UiVertex as RVertex,
};
use pragma_renderer::pragma_math::{Rect, Vec2};
use pragma_ui_core::id::UiId;
use pragma_ui_core::mesh::{ClipRect, TextureRef, UiMesh};
use pragma_ui_core::output::UiOutput;
use pragma_ui_core::texture::{ExternalTexture, TextureFormat, TexturePage};

use crate::BridgeError;

/// A UI texture page as the renderer has it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Page {
    id: UiTextureId,
    desc: UiTextureDesc,
    /// The UI page's generation when it was last uploaded.
    generation: u64,
}

/// What was sent last, to skip a frame that did not change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Sent {
    mesh_hash: u64,
    layout: (u32, u32),
    empty: bool,
}

/// What one [`UiBridge::update`] recorded.
///
/// ```
/// use pragma_ui_renderer::BridgeReport;
///
/// let r = BridgeReport::default();
/// assert!(!r.frame_sent && r.bytes_uploaded == 0);
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct BridgeReport {
    /// Whether the layer was set (or cleared, for an empty mesh); `false` when the mesh and the
    /// page mapping were unchanged, so the renderer keeps drawing the previous frame.
    pub frame_sent: bool,
    /// Renderer batches in the frame sent.
    pub batches: u32,
    /// UI batches left out: an empty clip, an empty index range, or a texture the bridge has no
    /// page for (an atlas page or image missing from the output, or a format it does not map).
    pub skipped_batches: u32,
    /// Pages created this update.
    pub pages_created: u32,
    /// Pages re-created with a new size or format.
    pub pages_recreated: u32,
    /// Partial updates (dirty rectangles) recorded.
    pub pages_updated: u32,
    /// Pages freed.
    pub pages_freed: u32,
    /// Texel bytes recorded for upload: whole pages created or re-created, and dirty rectangles.
    pub bytes_uploaded: u64,
}

/// The bridge from one [`Ui`](https://docs.rs/pragma_ui)'s output to one layer of one surface of
/// the renderer's UI path (DECISIONS.md #63).
///
/// Every frame, [`update`](Self::update) records, in this order:
///
/// 1. **Texture pages.** The output's glyph atlas pages and images are mapped to renderer
///    pages: a page seen for the first time is created with its whole CPU copy; one whose size or
///    format changed is re-created under the same id (the atlas grew); one whose
///    [`generation`](TexturePage::generation) changed is updated with exactly its dirty
///    rectangle — or whole, if the change has no dirty rectangle (an update was skipped); atlas
///    pages beyond the atlas's length and removed images are freed.
/// 2. **The frame.** When the mesh's [`content_hash`](UiMesh::content_hash), the layout size or
///    the page mapping changed, the mesh becomes one [`UiFrame`] (an empty mesh clears the layer
///    instead); otherwise nothing is sent and the renderer keeps the layer.
///
/// Positions are the UI's physical pixels, so the frame's scale is 1 and its layout size is the
/// framebuffer size the UI was laid out for: after a resize the renderer stretches the old frame
/// until the UI lays out again.
///
/// **A lost device** needs nothing here: `Renderer::recover` restores the pages and the layers
/// under their ids, and the next update goes on as before (DECISIONS.md #52, #71). To send
/// everything again to the same renderer, [`release`](Self::release) and update. For another
/// renderer, [`invalidate`](Self::invalidate) forgets the state of the one before.
#[derive(Debug)]
pub struct UiBridge {
    target: RenderTarget,
    layer: i32,
    atlas_filter: UiFilter,
    image_filter: UiFilter,
    atlas: Vec<Option<Page>>,
    images: BTreeMap<u64, Page>,
    externals: BTreeMap<ExternalTexture, UiTexture>,
    externals_changed: bool,
    sent: Option<Sent>,
}

impl UiBridge {
    /// A bridge drawing on layer 0 of `target`; glyph atlas pages are sampled with nearest
    /// filtering (glyph quads are pixel-aligned, so the texels map one to one), images
    /// bilinearly.
    #[must_use]
    pub const fn new(target: RenderTarget) -> Self {
        Self {
            target,
            layer: 0,
            atlas_filter: UiFilter::Nearest,
            image_filter: UiFilter::Linear,
            atlas: Vec::new(),
            images: BTreeMap::new(),
            externals: BTreeMap::new(),
            externals_changed: false,
            sent: None,
        }
    }

    /// The bridge on `layer` of its surface (layers draw in ascending order).
    #[must_use]
    pub const fn with_layer(mut self, layer: i32) -> Self {
        self.layer = layer;
        self
    }

    /// The filtering of glyph atlas pages created from now on.
    #[must_use]
    pub const fn with_atlas_filter(mut self, filter: UiFilter) -> Self {
        self.atlas_filter = filter;
        self
    }

    /// The filtering of image pages created from now on.
    #[must_use]
    pub const fn with_image_filter(mut self, filter: UiFilter) -> Self {
        self.image_filter = filter;
        self
    }

    /// The target.
    #[must_use]
    pub const fn target(&self) -> RenderTarget {
        self.target
    }

    /// The layer.
    #[must_use]
    pub const fn layer(&self) -> i32 {
        self.layer
    }

    /// The renderer texture a batch of the last update's textures draws with, or `None` when the
    /// bridge has no page for it.
    ///
    /// ```
    /// use pragma_renderer::core::{IdSpace, RenderTarget};
    /// use pragma_renderer::d2::UiTexture;
    /// use pragma_ui_core::mesh::TextureRef;
    /// use pragma_ui_renderer::UiBridge;
    ///
    /// let bridge = UiBridge::new(RenderTarget::Surface(IdSpace::new().reserve()));
    /// assert_eq!(bridge.texture(TextureRef::None), Some(UiTexture::White));
    /// assert_eq!(bridge.texture(TextureRef::Atlas(0)), None);
    /// ```
    #[must_use]
    pub fn texture(&self, texture: TextureRef) -> Option<UiTexture> {
        match texture {
            TextureRef::None => Some(UiTexture::White),
            TextureRef::Atlas(page) => {
                let page = usize::try_from(page).ok()?;
                self.atlas
                    .get(page)
                    .copied()
                    .flatten()
                    .map(|p| UiTexture::Page(p.id))
            }
            TextureRef::Image(id) => self
                .images
                .get(&id.to_bits())
                .map(|p| UiTexture::Page(p.id)),
            TextureRef::External(t) => self.externals.get(&t).copied(),
            _ => None,
        }
    }

    /// Maps an [`ExternalTexture`] the UI draws (viewport nodes, DECISIONS.md #64) to a texture of
    /// the renderer: a texture asset (`UiTexture::Asset`, a render target's view) or a page the
    /// caller owns. The next [`update`](Self::update) sends the frame again when the mapping
    /// changed. Batches of an unmapped handle are skipped.
    ///
    /// ```
    /// use pragma_renderer::core::{IdSpace, RenderTarget};
    /// use pragma_renderer::d2::UiTexture;
    /// use pragma_ui_core::mesh::TextureRef;
    /// use pragma_ui_core::texture::ExternalTexture;
    /// use pragma_ui_renderer::UiBridge;
    ///
    /// let mut bridge = UiBridge::new(RenderTarget::Surface(IdSpace::new().reserve()));
    /// let scene = ExternalTexture(1);
    /// assert_eq!(bridge.texture(TextureRef::External(scene)), None);
    /// bridge.set_external(scene, Some(UiTexture::White));
    /// assert_eq!(bridge.texture(TextureRef::External(scene)), Some(UiTexture::White));
    /// ```
    pub fn set_external(&mut self, handle: ExternalTexture, texture: Option<UiTexture>) {
        let old = match texture {
            Some(t) => self.externals.insert(handle, t),
            None => self.externals.remove(&handle),
        };
        if old != texture {
            self.externals_changed = true;
        }
    }

    /// The number of renderer pages the bridge holds.
    #[must_use]
    pub fn page_count(&self) -> usize {
        self.atlas
            .iter()
            .flatten()
            .count()
            .saturating_add(self.images.len())
    }

    /// Records the commands that bring the renderer's pages and the layer up to `output`, laid
    /// out for a framebuffer of `layout_size` physical pixels (zero components: the surface's
    /// size at draw time). See the [type](Self) for what is recorded.
    ///
    /// # Errors
    ///
    /// [`BridgeError::Frame`] when the mesh is not a valid renderer frame (the layer keeps its
    /// previous frame, and the next update tries again); [`BridgeError::Image`] when a page's
    /// pixels do not match its size. Commands recorded before the error stay recorded and the
    /// bridge's state matches them.
    pub fn update<C: UiCommands + ?Sized>(
        &mut self,
        commands: &mut C,
        output: &UiOutput<'_>,
        layout_size: (u32, u32),
    ) -> Result<BridgeReport, BridgeError> {
        let mut report = BridgeReport::default();
        let mut mapping_changed = self.sync_textures(commands, output, &mut report)?;
        mapping_changed |= core::mem::take(&mut self.externals_changed);
        let mesh = output.mesh;
        let sent = Sent {
            mesh_hash: mesh.content_hash(),
            layout: layout_size,
            empty: mesh.is_empty(),
        };
        if self.sent.is_none() {
            mapping_changed = true;
        }
        if !mapping_changed && self.sent == Some(sent) {
            return Ok(report);
        }
        if sent.empty {
            commands.clear_ui_layer(self.target, self.layer);
        } else {
            let frame = self.frame(mesh, layout_size, &mut report)?;
            commands.set_ui(frame);
        }
        report.frame_sent = true;
        self.sent = Some(sent);
        Ok(report)
    }

    /// Forgets the renderer's pages and the last frame without recording anything: when the UI is
    /// attached to **another** renderer. The next [`update`](Self::update) creates every page from
    /// the UI's CPU copies and sends the frame.
    ///
    /// Not after a lost device: the same renderer restores the pages, and nothing would free the
    /// forgotten ones (DECISIONS.md #71). [`release`](Self::release) is for that.
    pub fn invalidate(&mut self) {
        self.atlas.clear();
        self.images.clear();
        self.sent = None;
    }

    /// Frees every page and clears the layer; the bridge starts over afterwards: the next
    /// [`update`](Self::update) sends every page and the frame again.
    pub fn release<C: UiCommands + ?Sized>(&mut self, commands: &mut C) {
        for page in self.atlas.drain(..).flatten() {
            commands.free_ui_texture(page.id);
        }
        for page in std::mem::take(&mut self.images).into_values() {
            commands.free_ui_texture(page.id);
        }
        commands.clear_ui_layer(self.target, self.layer);
        self.sent = None;
    }

    /// Step 1: the pages. Returns whether a renderer id was created or freed.
    fn sync_textures<C: UiCommands + ?Sized>(
        &mut self,
        commands: &mut C,
        output: &UiOutput<'_>,
        report: &mut BridgeReport,
    ) -> Result<bool, BridgeError> {
        let textures = &output.textures;
        let mut changed = false;

        // Images removed this frame, and any the output no longer lists.
        for id in textures.removed_images {
            if let Some(page) = self.images.remove(&id.to_bits()) {
                commands.free_ui_texture(page.id);
                report.pages_freed = report.pages_freed.saturating_add(1);
                changed = true;
            }
        }
        let live = |bits: u64| textures.images.iter().any(|e| e.id.to_bits() == bits);
        let stale: Vec<u64> = self
            .images
            .keys()
            .copied()
            .filter(|bits| !live(*bits))
            .collect();
        for bits in stale {
            if let Some(page) = self.images.remove(&bits) {
                commands.free_ui_texture(page.id);
                report.pages_freed = report.pages_freed.saturating_add(1);
                changed = true;
            }
        }

        // Atlas pages: index i of the output is slot i; slots past the atlas are freed.
        while self.atlas.len() > textures.atlas.len() {
            if let Some(page) = self.atlas.pop().flatten() {
                commands.free_ui_texture(page.id);
                report.pages_freed = report.pages_freed.saturating_add(1);
                changed = true;
            }
        }
        for (i, page) in textures.atlas.iter().enumerate() {
            if self.atlas.len() <= i {
                self.atlas.push(None);
            }
            let filter = self.atlas_filter;
            if let Some(slot) = self.atlas.get_mut(i) {
                changed |= sync_page(commands, slot, page, filter, report)?;
            }
        }

        for entry in textures.images {
            let key = entry.id.to_bits();
            let mut slot = self.images.remove(&key);
            changed |= sync_page(commands, &mut slot, &entry.page, self.image_filter, report)?;
            if let Some(page) = slot {
                self.images.insert(key, page);
            }
        }
        Ok(changed)
    }

    /// Step 2: the mesh as a renderer frame.
    fn frame(
        &self,
        mesh: &UiMesh,
        layout_size: (u32, u32),
        report: &mut BridgeReport,
    ) -> Result<UiFrame, BridgeError> {
        let vertices: Vec<RVertex> = mesh
            .vertices()
            .iter()
            .map(|v| {
                let [x, y] = v.position;
                let [u, w] = v.uv;
                RVertex::new(Vec2::new(x, y), Vec2::new(u, w), v.color)
            })
            .collect();
        let mut batches = Vec::with_capacity(mesh.batches().len());
        for b in mesh.batches() {
            let count = b.indices.end.saturating_sub(b.indices.start);
            let texture = self.texture(b.texture);
            match texture {
                Some(texture) if count > 0 && !b.clip.is_empty() => {
                    batches.push(RBatch {
                        texture,
                        scissor: Some(scissor(b.clip)),
                        first_index: b.indices.start,
                        index_count: count,
                        base_vertex: 0,
                    });
                }
                _ => report.skipped_batches = report.skipped_batches.saturating_add(1),
            }
        }
        report.batches = u32::try_from(batches.len()).unwrap_or(u32::MAX);
        let frame = UiFrame::from_parts(self.target, vertices, mesh.indices().to_vec(), batches)?
            .with_layer(self.layer)
            .with_layout_size(layout_size.0, layout_size.1);
        Ok(frame)
    }
}

/// The renderer scissor of a UI clip (both in physical pixels).
fn scissor(clip: ClipRect) -> Rect {
    let r = clip.to_rect();
    Rect::from_min_max(Vec2::new(r.min.x, r.min.y), Vec2::new(r.max.x, r.max.y))
}

/// The renderer description of a UI page, `None` for an empty page or an unknown format.
fn describe(page: &TexturePage, filter: UiFilter) -> Option<UiTextureDesc> {
    if page.width() == 0 || page.height() == 0 {
        return None;
    }
    let format = match page.format() {
        TextureFormat::R8 => UiTextureFormat::Coverage,
        TextureFormat::Rgba8 => UiTextureFormat::Rgba8Srgb,
        _ => return None,
    };
    Some(UiTextureDesc::new(format, page.width(), page.height()).with_filter(filter))
}

/// Brings one renderer page up to `page`. Returns whether a renderer id was created or freed.
fn sync_page<C: UiCommands + ?Sized>(
    commands: &mut C,
    slot: &mut Option<Page>,
    page: &TexturePage,
    filter: UiFilter,
    report: &mut BridgeReport,
) -> Result<bool, BridgeError> {
    let Some(desc) = describe(page, filter) else {
        // Nothing to draw with: a page the renderer had is freed.
        if let Some(old) = slot.take() {
            commands.free_ui_texture(old.id);
            report.pages_freed = report.pages_freed.saturating_add(1);
            return Ok(true);
        }
        return Ok(false);
    };
    let generation = page.generation();
    match slot {
        None => {
            let image = whole(page, desc)?;
            let id = commands.create_ui_texture(desc, Some(image));
            *slot = Some(Page {
                id,
                desc,
                generation,
            });
            report.pages_created = report.pages_created.saturating_add(1);
            report.bytes_uploaded = report.bytes_uploaded.saturating_add(bytes(page));
            Ok(true)
        }
        Some(old)
            if old.desc.format != desc.format
                || (old.desc.width, old.desc.height) != (desc.width, desc.height) =>
        {
            // Keeps the filter the page was created with: only size and format follow the UI.
            let desc = desc.with_filter(old.desc.filter);
            let image = whole(page, desc)?;
            commands.recreate_ui_texture(old.id, desc, Some(image));
            old.desc = desc;
            old.generation = generation;
            report.pages_recreated = report.pages_recreated.saturating_add(1);
            report.bytes_uploaded = report.bytes_uploaded.saturating_add(bytes(page));
            Ok(false)
        }
        Some(old) if old.generation != generation => {
            let full = ClipRect::new(0, 0, page.width(), page.height());
            // Without a dirty rectangle the bridge missed the frame that wrote it: the whole
            // page.
            let rect = page.dirty().map_or(full, |d| d.intersect(full));
            if !rect.is_empty() {
                let image = region(page, desc, rect)?;
                report.bytes_uploaded = report
                    .bytes_uploaded
                    .saturating_add(u64::try_from(image.bytes().len()).unwrap_or(u64::MAX));
                commands.update_ui_texture(old.id, rect.x, rect.y, image);
                report.pages_updated = report.pages_updated.saturating_add(1);
            }
            old.generation = generation;
            Ok(false)
        }
        Some(_) => Ok(false),
    }
}

/// A page's byte size.
fn bytes(page: &TexturePage) -> u64 {
    u64::try_from(page.data().len()).unwrap_or(u64::MAX)
}

/// The whole page as a renderer image.
fn whole(page: &TexturePage, desc: UiTextureDesc) -> Result<ImageData, BridgeError> {
    Ok(ImageData::new(
        desc.format.image_format(),
        page.width(),
        page.height(),
        page.data().to_vec(),
    )?)
}

/// The texels of `rect` (inside the page) as a renderer image.
fn region(
    page: &TexturePage,
    desc: UiTextureDesc,
    rect: ClipRect,
) -> Result<ImageData, BridgeError> {
    let bpp = page.format().bytes_per_pixel();
    let to_usize = |v: u32| usize::try_from(v).unwrap_or(usize::MAX);
    let stride = to_usize(page.width()).saturating_mul(bpp);
    let row = to_usize(rect.width).saturating_mul(bpp);
    let mut texels = Vec::with_capacity(row.saturating_mul(to_usize(rect.height)));
    let data = page.data();
    for y in rect.y..rect.bottom() {
        let start = to_usize(y)
            .saturating_mul(stride)
            .saturating_add(to_usize(rect.x).saturating_mul(bpp));
        if let Some(src) = data.get(start..start.saturating_add(row)) {
            texels.extend_from_slice(src);
        }
    }
    Ok(ImageData::new(
        desc.format.image_format(),
        rect.width,
        rect.height,
        texels,
    )?)
}
