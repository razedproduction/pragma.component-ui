//! Textures the UI hands to the renderer: glyph atlas pages and images (`docs/architecture.md`
//! §9, §10, §17, DECISIONS.md #52, #59).
//!
//! A [`TexturePage`] is a plain image with a CPU copy and a dirty rectangle: the renderer bridge
//! uploads the dirty part after each frame, and everything after a device loss
//! (`Ui::invalidate_output`). Atlas pages are owned by the text system and named in batches by
//! [`TextureRef::Atlas`](crate::mesh::TextureRef::Atlas); images are added by the engine as
//! decoded RGBA ([`ImageStore`]) and named by [`TextureRef::Image`](crate::mesh::TextureRef::Image).

// Pixel offsets: products of coordinates already clamped to the page, whose byte size was
// checked with `checked_mul` when it was allocated, so they cannot overflow.
#![allow(clippy::arithmetic_side_effects)]

use crate::UiError;
use crate::id::{IdAllocator, ImageId, UiId};
use crate::mesh::ClipRect;

/// The pixel format of a [`TexturePage`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum TextureFormat {
    /// One byte of coverage per pixel (coverage glyphs).
    #[default]
    R8,
    /// Four bytes per pixel: premultiplied sRGB with alpha.
    Rgba8,
}

impl TextureFormat {
    /// Bytes per pixel.
    #[must_use]
    pub const fn bytes_per_pixel(self) -> usize {
        match self {
            Self::R8 => 1,
            Self::Rgba8 => 4,
        }
    }
}

/// A texture with a CPU copy, a dirty rectangle and a generation that changes with every write.
///
/// ```
/// use pragma_ui_core::texture::{TextureFormat, TexturePage};
///
/// let mut page = TexturePage::new(8, 8, TextureFormat::R8)?;
/// assert_eq!(page.dirty().map(|d| d.width), Some(8)); // a new page is uploaded whole
/// page.clear_dirty();
/// page.write(2, 2, 2, 1, &[255, 128]);
/// assert_eq!(page.pixel(3, 2), Some(&[128][..]));
/// assert_eq!(page.dirty().map(|d| (d.x, d.y, d.width, d.height)), Some((2, 2, 2, 1)));
/// # Ok::<(), pragma_ui_core::UiError>(())
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TexturePage {
    width: u32,
    height: u32,
    format: TextureFormat,
    data: Vec<u8>,
    dirty: Option<ClipRect>,
    generation: u64,
}

impl TexturePage {
    /// A page of zeros.
    ///
    /// # Errors
    ///
    /// [`UiError::OutOfMemory`] when the pixels cannot be allocated.
    pub fn new(width: u32, height: u32, format: TextureFormat) -> Result<Self, UiError> {
        let len = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(format.bytes_per_pixel()))
            .ok_or(UiError::out_of_memory("a texture page"))?;
        let mut data = Vec::new();
        data.try_reserve_exact(len)
            .map_err(|_| UiError::out_of_memory("a texture page"))?;
        data.resize(len, 0);
        Ok(Self {
            width,
            height,
            format,
            data,
            dirty: Some(ClipRect::new(0, 0, width, height)),
            generation: 1,
        })
    }

    /// A page from pixels; `data` must hold exactly `width * height` pixels of `format`.
    ///
    /// # Errors
    ///
    /// [`UiError::InvalidOperation`] when the length does not match.
    pub fn from_pixels(
        width: u32,
        height: u32,
        format: TextureFormat,
        data: Vec<u8>,
    ) -> Result<Self, UiError> {
        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(format.bytes_per_pixel()));
        if expected != Some(data.len()) {
            return Err(UiError::invalid_operation(
                "the pixel data does not match the size and format",
            ));
        }
        Ok(Self {
            width,
            height,
            format,
            data,
            dirty: Some(ClipRect::new(0, 0, width, height)),
            generation: 1,
        })
    }

    /// The width in pixels.
    #[must_use]
    pub const fn width(&self) -> u32 {
        self.width
    }

    /// The height in pixels.
    #[must_use]
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// The pixel format.
    #[must_use]
    pub const fn format(&self) -> TextureFormat {
        self.format
    }

    /// The pixels, row by row.
    #[must_use]
    pub fn data(&self) -> &[u8] {
        &self.data
    }

    /// The bytes of one pixel.
    #[must_use]
    pub fn pixel(&self, x: u32, y: u32) -> Option<&[u8]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let bpp = self.format.bytes_per_pixel();
        let start = (y as usize * self.width as usize + x as usize) * bpp;
        self.data.get(start..start.saturating_add(bpp))
    }

    /// The part written since [`clear_dirty`](Self::clear_dirty), if any.
    #[must_use]
    pub const fn dirty(&self) -> Option<ClipRect> {
        self.dirty
    }

    /// Increases with every write; a renderer can compare it to skip uploads.
    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.generation
    }

    /// Forgets the dirty rectangle (after the renderer uploaded it).
    pub fn clear_dirty(&mut self) {
        self.dirty = None;
    }

    /// Marks the whole page dirty (after a device loss, DECISIONS.md #52).
    pub fn mark_all_dirty(&mut self) {
        self.dirty = Some(ClipRect::new(0, 0, self.width, self.height));
        self.generation = self.generation.wrapping_add(1);
    }

    /// Copies `width × height` pixels from `src` (tightly packed rows) to `(x, y)`, clipped to
    /// the page, and grows the dirty rectangle.
    pub fn write(&mut self, x: u32, y: u32, width: u32, height: u32, src: &[u8]) {
        let bpp = self.format.bytes_per_pixel();
        let w = width.min(self.width.saturating_sub(x));
        let h = height.min(self.height.saturating_sub(y));
        if w == 0 || h == 0 {
            return;
        }
        let row_bytes = w as usize * bpp;
        let src_stride = width as usize * bpp;
        for row in 0..h as usize {
            let s = row * src_stride;
            let d = ((y as usize + row) * self.width as usize + x as usize) * bpp;
            if let (Some(src_row), Some(dst_row)) = (
                src.get(s..s.saturating_add(row_bytes)),
                self.data.get_mut(d..d.saturating_add(row_bytes)),
            ) {
                dst_row.copy_from_slice(src_row);
            }
        }
        let r = ClipRect::new(x, y, w, h);
        self.dirty = Some(self.dirty.map_or(r, |d| d.union(r)));
        self.generation = self.generation.wrapping_add(1);
    }

    /// Sets every pixel to zero and marks the page dirty.
    pub fn clear(&mut self) {
        self.data.fill(0);
        self.mark_all_dirty();
    }
}

/// An image added to the UI.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ImageEntry {
    /// The image's id.
    pub id: ImageId,
    /// The pixels (`Rgba8`, premultiplied).
    pub page: TexturePage,
}

/// The images of a UI: decoded RGBA added by the engine (the UI decodes no files, DECISIONS.md
/// #1).
///
/// ```
/// use pragma_ui_core::texture::ImageStore;
///
/// let mut images = ImageStore::new();
/// let id = images.add(2, 1, vec![255, 0, 0, 255, 0, 0, 255, 128])?;
/// assert_eq!(images.get(id).map(|p| (p.width(), p.height())), Some((2, 1)));
/// // Stored premultiplied: the second pixel's blue is halved with its alpha.
/// assert_eq!(images.get(id).and_then(|p| p.pixel(1, 0)), Some(&[0, 0, 128, 128][..]));
/// images.remove(id)?;
/// assert!(images.get(id).is_none());
/// assert_eq!(images.removed(), [id]);
/// # Ok::<(), pragma_ui_core::UiError>(())
/// ```
#[derive(Debug, Default)]
pub struct ImageStore {
    ids: IdAllocator<ImageId>,
    entries: Vec<ImageEntry>,
    removed: Vec<ImageId>,
}

impl ImageStore {
    /// No images.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            ids: IdAllocator::new(),
            entries: Vec::new(),
            removed: Vec::new(),
        }
    }

    /// Adds an image from straight-alpha RGBA rows; it is stored premultiplied.
    ///
    /// # Errors
    ///
    /// [`UiError::InvalidOperation`] when the length does not match the size, or out of memory.
    pub fn add(&mut self, width: u32, height: u32, mut rgba: Vec<u8>) -> Result<ImageId, UiError> {
        for [r, g, b, a] in rgba.as_chunks_mut::<4>().0 {
            let alpha = u16::from(*a);
            for c in [r, g, b] {
                *c = u8::try_from((u16::from(*c) * alpha + 127) / 255).unwrap_or(u8::MAX);
            }
        }
        let page = TexturePage::from_pixels(width, height, TextureFormat::Rgba8, rgba)?;
        self.entries
            .try_reserve(1)
            .map_err(|_| UiError::out_of_memory("the image store"))?;
        let id = self.ids.allocate()?;
        let at = self.entries.partition_point(|e| e.id.index() < id.index());
        self.entries.insert(at, ImageEntry { id, page });
        Ok(id)
    }

    /// Removes an image; it is listed in [`removed`](Self::removed) until
    /// [`clear_frame`](Self::clear_frame).
    ///
    /// # Errors
    ///
    /// [`UiError::StaleId`] for an unknown image.
    pub fn remove(&mut self, id: ImageId) -> Result<(), UiError> {
        let at = self
            .entries
            .iter()
            .position(|e| e.id == id)
            .ok_or(UiError::stale(id))?;
        self.entries.remove(at);
        self.ids.free(id)?;
        self.removed
            .try_reserve(1)
            .map_err(|_| UiError::out_of_memory("the image store"))?;
        self.removed.push(id);
        Ok(())
    }

    /// The pixels of an image.
    #[must_use]
    pub fn get(&self, id: ImageId) -> Option<&TexturePage> {
        let at = self
            .entries
            .binary_search_by_key(&id.index(), |e| e.id.index())
            .ok()?;
        self.entries.get(at).filter(|e| e.id == id).map(|e| &e.page)
    }

    /// The live images in id order.
    #[must_use]
    pub fn entries(&self) -> &[ImageEntry] {
        &self.entries
    }

    /// Images removed since the last [`clear_frame`](Self::clear_frame).
    #[must_use]
    pub fn removed(&self) -> &[ImageId] {
        &self.removed
    }

    /// Clears dirty rectangles and the removed list (at the start of a frame).
    pub fn clear_frame(&mut self) {
        self.removed.clear();
        for e in &mut self.entries {
            e.page.clear_dirty();
        }
    }

    /// Marks every image dirty (DECISIONS.md #52).
    pub fn mark_all_dirty(&mut self) {
        for e in &mut self.entries {
            e.page.mark_all_dirty();
        }
    }
}

/// A texture the UI shows but does not own: a renderer's render target, a texture asset, a
/// page of another UI — a scene view inside an editor panel (viewport nodes, DECISIONS.md #64).
///
/// The handle is opaque and chosen by the engine; the UI only carries it into
/// [`TextureRef::External`](crate::mesh::TextureRef::External) batches. The renderer bridge maps
/// it to the renderer's texture (`UiBridge::set_external`); a handle it does not know is
/// skipped. There are no pixels on the CPU side, so the UI never uploads or measures it.
///
/// ```
/// use pragma_ui_core::texture::ExternalTexture;
///
/// let scene_view = ExternalTexture(7);
/// assert_eq!(scene_view.0, 7);
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ExternalTexture(pub u64);

/// The textures of a frame's output, borrowed from the UI.
///
/// ```
/// use pragma_ui_core::texture::UiTextures;
///
/// let t = UiTextures::EMPTY;
/// assert!(t.atlas.is_empty() && t.images.is_empty());
/// ```
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub struct UiTextures<'a> {
    /// Glyph atlas pages, indexed by [`TextureRef::Atlas`](crate::mesh::TextureRef::Atlas).
    pub atlas: &'a [TexturePage],
    /// Images, named by [`TextureRef::Image`](crate::mesh::TextureRef::Image).
    pub images: &'a [ImageEntry],
    /// Images removed this frame: the renderer may free them.
    pub removed_images: &'a [ImageId],
}

impl<'a> UiTextures<'a> {
    /// No textures.
    pub const EMPTY: UiTextures<'static> = UiTextures {
        atlas: &[],
        images: &[],
        removed_images: &[],
    };

    /// Textures from their parts.
    #[must_use]
    pub const fn new(
        atlas: &'a [TexturePage],
        images: &'a [ImageEntry],
        removed_images: &'a [ImageId],
    ) -> Self {
        Self {
            atlas,
            images,
            removed_images,
        }
    }
}
