//! The glyph atlas: coverage glyphs packed into `R8` pages under a budget (`docs/architecture.md`
//! §9, DECISIONS.md #40, #41).
//!
//! Pages are packed with a skyline packer. When no page has room and the page budget is
//! reached, the least recently used page not used in the current frame is cleared — its glyphs
//! are rasterized again when next needed — and the caller is told which page was recycled, so
//! that meshes using it are rebuilt. When every page is in use this frame, or the per-frame
//! rasterization budget is spent, the glyph is **deferred**: drawn in a later frame, never waited
//! for (DECISIONS.md #30).

use std::collections::HashMap;

use pragma_ui_core::UiError;
use pragma_ui_core::hash::StableBuildHasher;
use pragma_ui_core::id::FontId;
use pragma_ui_core::texture::{TextureFormat, TexturePage};

use crate::raster::{GlyphBitmap, MsdfBitmap};

/// What identifies a rasterized glyph.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct GlyphKey {
    /// The font.
    pub font: FontId,
    /// The glyph.
    pub glyph: u16,
    /// The size in physical pixels per em, in 1/64 px.
    pub size: u32,
    /// The horizontal subpixel position, `0..SUBPIXELS`.
    pub subpixel: u8,
    /// Coverage or MSDF mode.
    pub kind: GlyphKind,
}

/// A glyph atlas raster mode.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum GlyphKind {
    /// R8 coverage glyph.
    #[default]
    Coverage,
    /// RGBA signed-distance glyph.
    Msdf,
}

/// Horizontal subpixel positions per pixel (DECISIONS.md #20).
pub const SUBPIXELS: u8 = 4;

/// A glyph's place in the atlas.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct AtlasGlyph {
    /// The page.
    pub page: u32,
    /// The left edge in the page.
    pub x: u32,
    /// The top edge in the page.
    pub y: u32,
    /// The width (0 for an empty glyph).
    pub width: u32,
    /// The height.
    pub height: u32,
    /// Offset of the bitmap's left edge from the pen.
    pub left: i32,
    /// Offset of the bitmap's top edge above the baseline.
    pub top: i32,
}

/// The answer of [`GlyphAtlas::get`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Lookup {
    /// In the atlas (an empty glyph has a zero size).
    Ready(AtlasGlyph),
    /// Not drawn this frame; ask again next frame.
    Deferred,
}

/// Counters of the atlas for the report.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct AtlasCounters {
    /// Glyphs rasterized this frame.
    pub rasterized: u32,
    /// Glyphs deferred to a later frame.
    pub deferred: u32,
    /// Pages cleared to make room this frame.
    pub pages_recycled: u32,
    /// Pages in use.
    pub pages: u32,
}

#[derive(Debug, Clone, Default)]
struct Skyline {
    /// Segments `(x, y, width)` covering the page's width, left to right.
    segments: Vec<(u32, u32, u32)>,
}

impl Skyline {
    fn new(width: u32) -> Self {
        Self {
            segments: vec![(0, 0, width)],
        }
    }

    /// The lowest place for a `w × h` rectangle, bottom-left first.
    fn place(&mut self, w: u32, h: u32, page_w: u32, page_h: u32) -> Option<(u32, u32)> {
        let mut best: Option<(u32, u32, usize)> = None;
        for i in 0..self.segments.len() {
            let Some(&(x, _, _)) = self.segments.get(i) else {
                break;
            };
            if x.saturating_add(w) > page_w {
                break;
            }
            // The top of the span [x, x + w) is the highest segment under it.
            let mut y = 0;
            let mut covered = 0;
            let mut j = i;
            while covered < w {
                let Some(&(_, sy, sw)) = self.segments.get(j) else {
                    break;
                };
                y = y.max(sy);
                covered = covered.saturating_add(sw);
                j += 1;
            }
            if covered < w || y.saturating_add(h) > page_h {
                continue;
            }
            if best.is_none_or(|(_, by, _)| y < by) {
                best = Some((x, y, i));
            }
        }
        let (x, y, i) = best?;
        // Raise the skyline over [x, x + w).
        let top = y.saturating_add(h);
        let mut rest = Vec::new();
        let mut remaining = w;
        let mut j = i;
        while let Some(&(sx, sy, sw)) = self.segments.get(j) {
            if remaining == 0 {
                break;
            }
            if sw <= remaining {
                remaining -= sw;
                j += 1;
            } else {
                rest.push((sx.saturating_add(remaining), sy, sw - remaining));
                remaining = 0;
                j += 1;
            }
        }
        let tail: Vec<_> = self.segments.get(j..).unwrap_or_default().to_vec();
        self.segments.truncate(i);
        self.segments.push((x, top, w));
        self.segments.extend(rest);
        self.segments.extend(tail);
        // Merge neighbours of equal height.
        self.segments.dedup_by(|b, a| {
            if a.1 == b.1 {
                a.2 = a.2.saturating_add(b.2);
                true
            } else {
                false
            }
        });
        Some((x, y))
    }
}

/// Coverage glyph atlas pages with LRU page recycling under a budget.
#[derive(Debug)]
pub struct GlyphAtlas {
    page_size: u32,
    max_pages: u32,
    max_per_frame: u32,
    pages: Vec<TexturePage>,
    page_formats: Vec<TextureFormat>,
    packers: Vec<Skyline>,
    page_used: Vec<u64>,
    glyphs: HashMap<GlyphKey, AtlasGlyph, StableBuildHasher>,
    frame: u64,
    counters: AtlasCounters,
    recycled: Vec<u32>,
}

impl GlyphAtlas {
    /// An atlas of square pages of `page_size` pixels, at most `max_pages` of them, rasterizing
    /// at most `max_per_frame` glyphs per frame.
    #[must_use]
    pub fn new(page_size: u32, max_pages: u32, max_per_frame: u32) -> Self {
        Self {
            page_size: page_size.clamp(64, 4096),
            max_pages: max_pages.max(1),
            max_per_frame: max_per_frame.max(1),
            pages: Vec::new(),
            page_formats: Vec::new(),
            packers: Vec::new(),
            page_used: Vec::new(),
            glyphs: HashMap::with_hasher(StableBuildHasher),
            frame: 0,
            counters: AtlasCounters::default(),
            recycled: Vec::new(),
        }
    }

    /// Starts a frame: resets the per-frame counters and the dirty rectangles of the pages
    /// (the renderer has uploaded them).
    pub fn begin_frame(&mut self, frame: u64) {
        self.frame = frame;
        self.counters.rasterized = 0;
        self.counters.deferred = 0;
        self.counters.pages_recycled = 0;
        self.recycled.clear();
        for p in &mut self.pages {
            p.clear_dirty();
        }
    }

    /// The pages, indexed by `TextureRef::Atlas`.
    #[must_use]
    pub fn pages(&self) -> &[TexturePage] {
        &self.pages
    }

    /// The counters of the current frame.
    #[must_use]
    pub fn counters(&self) -> AtlasCounters {
        AtlasCounters {
            pages: u32::try_from(self.pages.len()).unwrap_or(u32::MAX),
            ..self.counters
        }
    }

    /// Pages cleared this frame: meshes that use them must be rebuilt.
    #[must_use]
    pub fn recycled(&self) -> &[u32] {
        &self.recycled
    }

    /// Marks every page dirty (DECISIONS.md #52).
    pub fn mark_all_dirty(&mut self) {
        for p in &mut self.pages {
            p.mark_all_dirty();
        }
    }

    /// Looks a glyph up, rasterizing it with `raster` on a miss.
    pub fn get(&mut self, key: GlyphKey, raster: impl FnOnce() -> Option<GlyphBitmap>) -> Lookup {
        if let Some(g) = self.glyphs.get(&key).copied() {
            if g.width > 0
                && let Some(u) = self.page_used.get_mut(g.page as usize)
            {
                *u = self.frame;
            }
            return Lookup::Ready(g);
        }
        if self.counters.rasterized >= self.max_per_frame {
            self.counters.deferred = self.counters.deferred.saturating_add(1);
            return Lookup::Deferred;
        }
        self.counters.rasterized = self.counters.rasterized.saturating_add(1);
        let Some(bitmap) = raster() else {
            let empty = AtlasGlyph::default();
            if self.glyphs.try_reserve(1).is_ok() {
                self.glyphs.insert(key, empty);
            }
            return Lookup::Ready(empty);
        };
        match self.allocate(bitmap.width, bitmap.height) {
            Some((page, x, y)) => {
                if let Some(p) = self.pages.get_mut(page as usize) {
                    p.write(x, y, bitmap.width, bitmap.height, &bitmap.data);
                }
                let g = AtlasGlyph {
                    page,
                    x,
                    y,
                    width: bitmap.width,
                    height: bitmap.height,
                    left: bitmap.left,
                    top: bitmap.top,
                };
                if self.glyphs.try_reserve(1).is_ok() {
                    self.glyphs.insert(key, g);
                }
                Lookup::Ready(g)
            }
            None => {
                self.counters.deferred = self.counters.deferred.saturating_add(1);
                Lookup::Deferred
            }
        }
    }

    /// Looks up or rasterizes an MSDF glyph into an RGBA atlas page.
    pub fn get_msdf(
        &mut self,
        key: GlyphKey,
        raster: impl FnOnce() -> Option<MsdfBitmap>,
    ) -> Lookup {
        if let Some(g) = self.glyphs.get(&key).copied() {
            if g.width > 0
                && let Some(u) = self.page_used.get_mut(g.page as usize)
            {
                *u = self.frame;
            }
            return Lookup::Ready(g);
        }
        if self.counters.rasterized >= self.max_per_frame {
            self.counters.deferred = self.counters.deferred.saturating_add(1);
            return Lookup::Deferred;
        }
        self.counters.rasterized = self.counters.rasterized.saturating_add(1);
        let Some(bitmap) = raster() else {
            let empty = AtlasGlyph::default();
            if self.glyphs.try_reserve(1).is_ok() {
                self.glyphs.insert(key, empty);
            }
            return Lookup::Ready(empty);
        };
        match self.allocate_kind(bitmap.width, bitmap.height, GlyphKind::Msdf) {
            Some((page, x, y)) => {
                if let Some(p) = self.pages.get_mut(page as usize) {
                    p.write(x, y, bitmap.width, bitmap.height, &bitmap.data);
                }
                let g = AtlasGlyph {
                    page,
                    x,
                    y,
                    width: bitmap.width,
                    height: bitmap.height,
                    left: bitmap.left,
                    top: bitmap.top,
                };
                if self.glyphs.try_reserve(1).is_ok() {
                    self.glyphs.insert(key, g);
                }
                Lookup::Ready(g)
            }
            None => {
                self.counters.deferred = self.counters.deferred.saturating_add(1);
                Lookup::Deferred
            }
        }
    }

    /// Finds room for a `w × h` glyph (with a one-pixel gutter), adding or recycling a page.
    fn allocate(&mut self, w: u32, h: u32) -> Option<(u32, u32, u32)> {
        self.allocate_kind(w, h, GlyphKind::Coverage)
    }

    fn allocate_kind(&mut self, w: u32, h: u32, kind: GlyphKind) -> Option<(u32, u32, u32)> {
        let (pw, ph) = (w.saturating_add(1), h.saturating_add(1));
        if pw > self.page_size || ph > self.page_size {
            return None;
        }
        let size = self.page_size;
        for (i, packer) in self.packers.iter_mut().enumerate() {
            let format = match kind {
                GlyphKind::Coverage => TextureFormat::R8,
                GlyphKind::Msdf => TextureFormat::Rgba8,
            };
            if self.page_formats.get(i).copied() != Some(format) {
                continue;
            }
            if let Some((x, y)) = packer.place(pw, ph, size, size) {
                let page = u32::try_from(i).ok()?;
                if let Some(u) = self.page_used.get_mut(i) {
                    *u = self.frame;
                }
                return Some((page, x, y));
            }
        }
        let page = if u32::try_from(self.pages.len()).unwrap_or(u32::MAX) < self.max_pages {
            let format = match kind {
                GlyphKind::Coverage => TextureFormat::R8,
                GlyphKind::Msdf => TextureFormat::Rgba8,
            };
            let p = new_page(size, format).ok()?;
            self.pages.try_reserve(1).ok()?;
            self.packers.try_reserve(1).ok()?;
            self.page_used.try_reserve(1).ok()?;
            self.page_formats.try_reserve(1).ok()?;
            self.pages.push(p);
            self.packers.push(Skyline::new(size));
            self.page_used.push(self.frame);
            self.page_formats.push(format);
            u32::try_from(self.pages.len().saturating_sub(1)).ok()?
        } else {
            // Recycle the least recently used page not used this frame.
            let frame = self.frame;
            let format = match kind {
                GlyphKind::Coverage => TextureFormat::R8,
                GlyphKind::Msdf => TextureFormat::Rgba8,
            };
            let (i, _) = self
                .page_used
                .iter()
                .enumerate()
                .filter(|(i, u)| **u < frame && self.page_formats.get(*i).copied() == Some(format))
                .min_by_key(|(i, u)| (**u, *i))?;
            let page = u32::try_from(i).ok()?;
            self.glyphs.retain(|_, g| g.page != page || g.width == 0);
            if let Some(p) = self.pages.get_mut(i) {
                p.clear();
            }
            if let Some(k) = self.packers.get_mut(i) {
                *k = Skyline::new(size);
            }
            self.counters.pages_recycled = self.counters.pages_recycled.saturating_add(1);
            if self.recycled.try_reserve(1).is_ok() {
                self.recycled.push(page);
            }
            page
        };
        let (x, y) = self
            .packers
            .get_mut(page as usize)?
            .place(pw, ph, size, size)?;
        if let Some(u) = self.page_used.get_mut(page as usize) {
            *u = self.frame;
        }
        Some((page, x, y))
    }
}

fn new_page(size: u32, format: TextureFormat) -> Result<TexturePage, UiError> {
    TexturePage::new(size, size, format)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use pragma_ui_core::id::UiId;
    use proptest::prelude::*;

    fn key(g: u16) -> GlyphKey {
        GlyphKey {
            font: FontId::from_parts(0, 1),
            glyph: g,
            size: 14 * 64,
            subpixel: 0,
            kind: GlyphKind::Coverage,
        }
    }

    fn bitmap(w: u32, h: u32) -> GlyphBitmap {
        GlyphBitmap {
            width: w,
            height: h,
            left: 0,
            top: 0,
            data: vec![255; (w * h) as usize],
        }
    }

    proptest! {
        /// The packer oracle: placed rectangles never overlap and stay inside the page.
        #[test]
        fn skyline_never_overlaps(sizes in proptest::collection::vec((1_u32..40, 1_u32..40), 1..200)) {
            let mut s = Skyline::new(128);
            let mut placed: Vec<(u32, u32, u32, u32)> = Vec::new();
            for (w, h) in sizes {
                if let Some((x, y)) = s.place(w, h, 128, 128) {
                    prop_assert!(x + w <= 128 && y + h <= 128);
                    for &(px, py, pw, ph) in &placed {
                        let overlap = x < px + pw && px < x + w && y < py + ph && py < y + h;
                        prop_assert!(!overlap, "({x},{y},{w},{h}) overlaps ({px},{py},{pw},{ph})");
                    }
                    placed.push((x, y, w, h));
                }
            }
        }
    }

    #[test]
    fn msdf_glyph_uses_rgba_page() {
        let mut atlas = GlyphAtlas::new(64, 1, 100);
        atlas.begin_frame(1);
        let bitmap = MsdfBitmap {
            width: 8,
            height: 8,
            left: 0,
            top: 0,
            data: vec![128; 8 * 8 * 4],
        };
        let mut msdf_key = key(1);
        msdf_key.kind = GlyphKind::Msdf;
        assert!(matches!(
            atlas.get_msdf(msdf_key, || Some(bitmap)),
            Lookup::Ready(_)
        ));
        assert_eq!(atlas.pages()[0].format(), TextureFormat::Rgba8);
    }

    #[test]
    fn budget_defers_and_recycles_lru_pages() {
        // Pages of 64 px hold four 31 × 31 glyphs (32 with the gutter).
        let mut atlas = GlyphAtlas::new(64, 2, 100);
        atlas.begin_frame(1);
        for g in 0..8 {
            assert!(matches!(
                atlas.get(key(g), || Some(bitmap(31, 31))),
                Lookup::Ready(_)
            ));
        }
        // Both pages are full and used this frame: deferred.
        assert_eq!(atlas.get(key(8), || Some(bitmap(31, 31))), Lookup::Deferred);
        atlas.begin_frame(2);
        // Use page 1 only; page 0 is the least recently used and gets recycled.
        let Lookup::Ready(g) = atlas.get(key(5), || None) else {
            panic!()
        };
        assert_eq!(g.page, 1);
        assert!(
            matches!(atlas.get(key(8), || Some(bitmap(31, 31))), Lookup::Ready(g) if g.page == 0)
        );
        assert_eq!(atlas.recycled(), [0]);
        // Glyph 0 was on the recycled page: it is rasterized again.
        let mut again = false;
        let _ = atlas.get(key(0), || {
            again = true;
            Some(bitmap(31, 31))
        });
        assert!(again);
        // The per-frame budget.
        let mut small = GlyphAtlas::new(256, 1, 2);
        small.begin_frame(1);
        assert!(matches!(
            small.get(key(0), || Some(bitmap(4, 4))),
            Lookup::Ready(_)
        ));
        assert!(matches!(
            small.get(key(1), || Some(bitmap(4, 4))),
            Lookup::Ready(_)
        ));
        assert_eq!(small.get(key(2), || Some(bitmap(4, 4))), Lookup::Deferred);
        assert_eq!(small.counters().deferred, 1);
    }
}
