//! `TextSystem`: fonts, the shaper, the atlas, and glyph quads for draw lists.

use pragma_ui_core::color::Color;
use pragma_ui_core::draw::{DrawList, GlyphQuad};
use pragma_ui_core::geometry::{Rect, Vec2};
use pragma_ui_core::id::FontId;
use pragma_ui_core::props::TextStyle;

use crate::TextError;
use crate::atlas::{AtlasCounters, GlyphAtlas, GlyphKey, Lookup, SUBPIXELS};
use crate::font::FontStore;
use crate::paragraph::{TextLayout, layout_text};
use crate::raster::rasterize;
use crate::shape::Shaper;

/// Budgets of the text system (DECISIONS.md #40, #41).
///
/// ```
/// use pragma_ui_text::TextSettings;
///
/// let s = TextSettings::default().with_atlas_pages(2);
/// assert_eq!(s.atlas_pages, 2);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct TextSettings {
    /// Bytes of shaped runs kept.
    pub shape_cache_bytes: u64,
    /// The side of an atlas page in pixels.
    pub atlas_page_size: u32,
    /// The most atlas pages.
    pub atlas_pages: u32,
    /// The most glyphs rasterized per frame; the rest are drawn in later frames.
    pub glyphs_per_frame: u32,
}

impl Default for TextSettings {
    fn default() -> Self {
        Self {
            shape_cache_bytes: 4 << 20,
            atlas_page_size: 1024,
            atlas_pages: 4,
            glyphs_per_frame: 1024,
        }
    }
}

impl TextSettings {
    /// Sets [`atlas_pages`](Self::atlas_pages).
    #[must_use]
    pub const fn with_atlas_pages(mut self, pages: u32) -> Self {
        self.atlas_pages = pages;
        self
    }

    /// Sets [`atlas_page_size`](Self::atlas_page_size).
    #[must_use]
    pub const fn with_atlas_page_size(mut self, size: u32) -> Self {
        self.atlas_page_size = size;
        self
    }

    /// Sets [`glyphs_per_frame`](Self::glyphs_per_frame).
    #[must_use]
    pub const fn with_glyphs_per_frame(mut self, n: u32) -> Self {
        self.glyphs_per_frame = n;
        self
    }

    /// Sets [`shape_cache_bytes`](Self::shape_cache_bytes).
    #[must_use]
    pub const fn with_shape_cache_bytes(mut self, bytes: u64) -> Self {
        self.shape_cache_bytes = bytes;
        self
    }
}

/// What painting a text layout did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct PaintedText {
    /// Some glyphs are not in the atlas yet: paint again next frame.
    pub deferred: bool,
    /// The atlas pages used, as bits (page `i` is bit `i % 64`).
    pub pages: u64,
}

/// Fonts, shaping, layout and the glyph atlas of one UI.
///
/// ```
/// # #[cfg(feature = "bundled-font")] {
/// use pragma_ui_text::{TextSettings, TextSystem, bundled};
/// use pragma_ui_text::pragma_ui_core::color::Color;
/// use pragma_ui_text::pragma_ui_core::draw::DrawList;
/// use pragma_ui_text::pragma_ui_core::geometry::Vec2;
/// use pragma_ui_text::pragma_ui_core::props::TextStyle;
///
/// let mut text = TextSystem::new(TextSettings::default());
/// text.add_font(bundled::NOTO_SANS.to_vec())?;
/// text.begin_frame(1);
/// let layout = text.layout("Ёлка", &TextStyle::default(), None);
/// let mut list = DrawList::new();
/// let painted = text.paint(&layout, Vec2::ZERO, 2.0, Color::WHITE, &mut list);
/// assert!(!painted.deferred);
/// assert_eq!(list.quads().len(), 4);
/// assert_eq!(text.atlas_pages().len(), 1);
/// # }
/// # Ok::<(), pragma_ui_text::TextError>(())
/// ```
#[derive(Debug)]
pub struct TextSystem {
    fonts: FontStore,
    shaper: Shaper,
    atlas: GlyphAtlas,
    frame: u64,
    quads: Vec<GlyphQuad>,
}

impl TextSystem {
    /// A text system with no fonts.
    #[must_use]
    pub fn new(settings: TextSettings) -> Self {
        Self {
            fonts: FontStore::new(),
            shaper: Shaper::new(settings.shape_cache_bytes),
            atlas: GlyphAtlas::new(
                settings.atlas_page_size,
                settings.atlas_pages,
                settings.glyphs_per_frame,
            ),
            frame: 0,
            quads: Vec::new(),
        }
    }

    /// The fonts.
    #[must_use]
    pub const fn fonts(&self) -> &FontStore {
        &self.fonts
    }

    /// The fonts, to add, remove or choose the default.
    pub fn fonts_mut(&mut self) -> &mut FontStore {
        &mut self.fonts
    }

    /// Adds face 0 of a font file.
    ///
    /// # Errors
    ///
    /// See [`FontStore::add`].
    pub fn add_font(&mut self, bytes: Vec<u8>) -> Result<FontId, TextError> {
        self.fonts.add(bytes, 0)
    }

    /// Starts a frame.
    pub fn begin_frame(&mut self, frame: u64) {
        self.frame = frame;
        self.atlas.begin_frame(frame);
    }

    /// The atlas pages.
    #[must_use]
    pub fn atlas_pages(&self) -> &[pragma_ui_core::texture::TexturePage] {
        self.atlas.pages()
    }

    /// Atlas pages recycled this frame.
    #[must_use]
    pub fn recycled_pages(&self) -> &[u32] {
        self.atlas.recycled()
    }

    /// The atlas counters.
    #[must_use]
    pub fn atlas_counters(&self) -> AtlasCounters {
        self.atlas.counters()
    }

    /// Paragraphs shaped since the last call (cache misses).
    pub fn take_shaped(&mut self) -> u32 {
        self.shaper.take_shaped()
    }

    /// The shape cache's counters.
    #[must_use]
    pub fn shape_cache(&self) -> pragma_ui_core::cache::CacheCounters {
        self.shaper.counters()
    }

    /// Marks every atlas page dirty (DECISIONS.md #52).
    pub fn mark_all_dirty(&mut self) {
        self.atlas.mark_all_dirty();
    }

    /// Lays a paragraph out.
    pub fn layout(&mut self, text: &str, style: &TextStyle, max_width: Option<f32>) -> TextLayout {
        layout_text(
            &self.fonts,
            &mut self.shaper,
            text,
            style,
            max_width,
            self.frame,
        )
    }

    /// Appends the glyph quads of `layout` to `list`, with the layout's top-left at `origin`
    /// (physical pixels) and `scale` physical pixels per logical pixel. Glyphs are rasterized
    /// at their physical size and horizontal subpixel position; baselines snap to whole pixels.
    pub fn paint(
        &mut self,
        layout: &TextLayout,
        origin: Vec2,
        scale: f32,
        color: Color,
        list: &mut DrawList,
    ) -> PaintedText {
        let mut result = PaintedText::default();
        let Some(font) = layout.font() else {
            return result;
        };
        let Some(entry) = self.fonts.entry(font) else {
            return result;
        };
        let data = std::sync::Arc::clone(&entry.data);
        let index = entry.index;
        let px_size = layout.font_size() * scale;
        if !(px_size.is_finite() && px_size > 0.0) {
            return result;
        }
        // A positive size under the cap of `layout_text`, times 64: fits a `u32`.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let size_key = libm::roundf(px_size * 64.0) as u32;
        let page_size = self.atlas.pages().first().map_or(1.0, |p| {
            #[allow(clippy::cast_precision_loss)]
            let s = p.width() as f32;
            s
        });
        let _ = page_size;
        let mut face = None;
        self.quads.clear();
        let mut current_page = None;
        for g in layout.glyphs() {
            let x = origin.x + g.x * scale;
            let y = libm::roundf(origin.y + g.y * scale);
            let xf = libm::floorf(x);
            // `0..SUBPIXELS` after the clamp.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let sub = (libm::floorf((x - xf) * f32::from(SUBPIXELS)) as u8).min(SUBPIXELS - 1);
            let key = GlyphKey {
                font,
                glyph: g.glyph,
                size: size_key,
                subpixel: sub,
            };
            let lookup = self.atlas.get(key, || {
                let f = face.get_or_insert_with(|| rustybuzz::Face::from_slice(&data, index));
                let f = f.as_ref()?;
                rasterize(f, g.glyph, px_size, f32::from(sub) / f32::from(SUBPIXELS))
            });
            let ag = match lookup {
                Lookup::Ready(ag) => ag,
                Lookup::Deferred => {
                    result.deferred = true;
                    continue;
                }
            };
            if ag.width == 0 || ag.height == 0 {
                continue;
            }
            if current_page.is_some_and(|p| p != ag.page) {
                self.flush(current_page, color, list);
            }
            current_page = Some(ag.page);
            result.pages |= 1_u64 << (ag.page % 64);
            let Some(page) = self.atlas.pages().get(ag.page as usize) else {
                continue;
            };
            #[allow(clippy::cast_precision_loss)]
            let (pw, ph) = (page.width() as f32, page.height() as f32);
            #[allow(clippy::cast_precision_loss)]
            let (gx, gy, gw, gh) = (ag.x as f32, ag.y as f32, ag.width as f32, ag.height as f32);
            #[allow(clippy::cast_precision_loss)]
            let min = Vec2::new(xf + ag.left as f32, y - ag.top as f32);
            let rect = Rect::new(min, min + Vec2::new(gw, gh));
            let uv = Rect::new(
                Vec2::new(gx / pw, gy / ph),
                Vec2::new((gx + gw) / pw, (gy + gh) / ph),
            );
            if self.quads.try_reserve(1).is_ok() {
                self.quads.push(GlyphQuad::new(rect, uv));
            }
        }
        self.flush(current_page, color, list);
        result
    }

    fn flush(&mut self, page: Option<u32>, color: Color, list: &mut DrawList) {
        if let Some(page) = page
            && !self.quads.is_empty()
        {
            list.glyphs(page, color, self.quads.drain(..));
        }
        self.quads.clear();
    }
}
