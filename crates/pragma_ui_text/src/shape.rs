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
    features_hash: u64,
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
        self.shape_features(fonts, font, size, text, &[], frame)
    }

    /// Shapes text with an explicit OpenType feature list.
    pub fn shape_features(
        &mut self,
        fonts: &FontStore,
        font: FontId,
        size: f32,
        text: &str,
        features: &[harfrust::Feature],
        frame: u64,
    ) -> Arc<ShapedRun> {
        let mut feature_hash = pragma_ui_core::hash::StableHasher::new();
        for feature in features {
            feature_hash.write_bytes(&feature.tag.to_be_bytes());
            feature_hash.write_u32(feature.value);
            feature_hash.write_u32(feature.start);
            feature_hash.write_u32(feature.end);
        }
        let key = ShapeKey {
            font,
            size: size.to_bits(),
            text: Box::from(text),
            features_hash: feature_hash.finish(),
        };
        if let Some(run) = self.cache.get(&key, frame) {
            return Arc::clone(run);
        }
        let run = Arc::new(shape_uncached(fonts, font, size, text, features));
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

fn shape_uncached(
    fonts: &FontStore,
    font: FontId,
    size: f32,
    text: &str,
    features: &[harfrust::Feature],
) -> ShapedRun {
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
    if harfrust::shape(
        &shaper,
        &mut buffer,
        harfrust::ShapeOptions::new().features(features),
    )
    .is_err()
    {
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

#[cfg(test)]
mod tests {
    use super::*;
    use pragma_ui_core::id::UiId;

    #[test]
    fn feature_lists_separate_cache_entries() {
        let mut shaper = Shaper::new(1 << 20);
        let fonts = FontStore::new();
        let kern = harfrust::Feature::new(harfrust::Tag::new(b"kern"), 1, ..);
        let lig = harfrust::Feature::new(harfrust::Tag::new(b"liga"), 0, ..);
        let missing = FontId::from_parts(0, 1);
        shaper.shape_features(&fonts, missing, 16.0, "AV", &[kern], 1);
        shaper.shape_features(&fonts, missing, 16.0, "AV", &[lig], 1);
        assert_eq!(shaper.counters().misses, 2);
    }
}
