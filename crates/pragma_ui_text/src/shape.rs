//! Shaping with HarfRust and the shape cache (`docs/architecture.md` §9).

use std::sync::Arc;

use pragma_ui_core::cache::BoundedCache;
use pragma_ui_core::id::FontId;

use crate::font::FontStore;

/// One shaped glyph, in logical pixels at the size it was shaped for.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
#[non_exhaustive]
pub struct ShapedGlyph {
    /// The glyph in the font.
    pub glyph: u16,
    /// The byte offset in the shaped text of the cluster the glyph belongs to.
    pub cluster: u32,
    /// The pen advance.
    pub advance: f32,
    /// Horizontal offset from the pen position.
    pub x_offset: f32,
    /// Vertical offset (up is positive, as in fonts).
    pub y_offset: f32,
}

/// The glyphs of a run of text in one font and size, in logical order.
#[derive(Debug, Clone, Default, PartialEq)]
#[non_exhaustive]
pub struct ShapedRun {
    /// The font.
    pub font: Option<FontId>,
    /// The size in logical pixels.
    pub size: f32,
    /// The glyphs.
    pub glyphs: Vec<ShapedGlyph>,
    /// The sum of advances.
    pub width: f32,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct ShapeKey {
    font: FontId,
    size: u32,
    text: Box<str>,
}

/// Shapes runs and caches them by font, size and text under a byte budget (DECISIONS.md #40).
#[derive(Debug)]
pub struct Shaper {
    cache: BoundedCache<ShapeKey, Arc<ShapedRun>>,
    shaped: u32,
}

impl Shaper {
    /// A shaper whose cache holds at most `budget` bytes.
    #[must_use]
    pub fn new(budget: u64) -> Self {
        Self {
            cache: BoundedCache::new(budget),
            shaped: 0,
        }
    }

    /// The cache's counters.
    #[must_use]
    pub fn counters(&self) -> pragma_ui_core::cache::CacheCounters {
        self.cache.counters()
    }

    /// Runs shaped (cache misses) since the last call; resets the count.
    pub fn take_shaped(&mut self) -> u32 {
        core::mem::take(&mut self.shaped)
    }

    /// The glyphs of `text` in `font` at `size` logical pixels, left to right. Empty when the
    /// font is missing.
    pub fn shape(
        &mut self,
        fonts: &FontStore,
        font: FontId,
        size: f32,
        text: &str,
        frame: u64,
    ) -> Arc<ShapedRun> {
        let key = ShapeKey {
            font,
            size: size.to_bits(),
            text: Box::from(text),
        };
        if let Some(run) = self.cache.get(&key, frame) {
            return Arc::clone(run);
        }
        let run = Arc::new(shape_uncached(fonts, font, size, text));
        self.shaped = self.shaped.saturating_add(1);
        let cost = u64::try_from(
            text.len()
                .saturating_add(
                    run.glyphs
                        .len()
                        .saturating_mul(core::mem::size_of::<ShapedGlyph>()),
                )
                .saturating_add(64),
        )
        .unwrap_or(u64::MAX);
        self.cache.insert(key, Arc::clone(&run), cost, frame);
        run
    }
}

fn shape_uncached(fonts: &FontStore, font: FontId, size: f32, text: &str) -> ShapedRun {
    let mut run = ShapedRun {
        font: Some(font),
        size,
        glyphs: Vec::new(),
        width: 0.0,
    };
    let Some(entry) = fonts.entry(font) else {
        return run;
    };
    if text.is_empty() {
        return run;
    }
    let scale = size / entry.metrics.units_per_em;
    let shaper = harfrust::ShaperFont::new(&entry.font);
    let mut buffer = harfrust::Buffer::new();
    buffer.push_str(text);
    // Bidi reordering arrives with roadmap M3; the editor slice shapes left to right.
    buffer.set_direction(harfrust::Direction::LeftToRight);
    buffer.guess_segment_properties();
    if harfrust::shape(&shaper, &mut buffer, harfrust::ShapeOptions::new()).is_err() {
        // A malformed font: nothing is drawn, and the text measures empty (DECISIONS.md #30).
        return run;
    }
    let infos = buffer.glyph_infos();
    let positions = buffer.glyph_positions();
    if run.glyphs.try_reserve(infos.len()).is_err() {
        return run;
    }
    for (info, pos) in infos.iter().zip(positions) {
        // Glyph ids of `glyf`/`CFF` fonts are 16-bit; larger ones (custom glyphs) map to .notdef.
        let glyph = u16::try_from(info.glyph_id).unwrap_or(0);
        #[allow(clippy::cast_precision_loss)]
        let g = ShapedGlyph {
            glyph,
            cluster: info.cluster,
            advance: pos.x_advance as f32 * scale,
            x_offset: pos.x_offset as f32 * scale,
            y_offset: pos.y_offset as f32 * scale,
        };
        run.width += g.advance;
        run.glyphs.push(g);
    }
    run
}
