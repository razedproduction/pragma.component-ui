//! Fonts from bytes (`docs/architecture.md` §9, DECISIONS.md #19).

use pragma_ui_core::id::{FontId, IdAllocator, UiId};

use crate::TextError;

/// The largest font file accepted (64 MiB): a bound on what a hostile file can make the parser
/// and shaper walk (DECISIONS.md #42).
pub const MAX_FONT_BYTES: usize = 64 << 20;

/// Vertical metrics of a face in font units.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
#[non_exhaustive]
pub struct FontMetrics {
    /// Font units per em.
    pub units_per_em: f32,
    /// Distance from the baseline to the top of the line (positive).
    pub ascender: f32,
    /// Distance from the baseline to the bottom of the line (negative).
    pub descender: f32,
    /// Extra space between lines.
    pub line_gap: f32,
}

#[derive(Clone)]
pub(crate) struct FontEntry {
    pub(crate) id: FontId,
    /// The parsed font (shared, cheap to clone).
    pub(crate) font: harfrust::Font,
    pub(crate) metrics: FontMetrics,
}

impl core::fmt::Debug for FontEntry {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("FontEntry")
            .field("id", &self.id)
            .field("metrics", &self.metrics)
            .finish_non_exhaustive()
    }
}

/// The fonts of a UI, added as bytes by the engine (TrueType, OpenType, collections). Parsing
/// happens once on add (`read-fonts`, under HarfRust); shaping and outlines use the parsed
/// font.
///
/// ```
/// use pragma_ui_text::FontStore;
///
/// let mut fonts = FontStore::new();
/// assert!(fonts.add(b"not a font".to_vec(), 0).is_err());
/// assert!(fonts.default_font().is_none());
/// ```
#[derive(Debug, Default)]
pub struct FontStore {
    ids: IdAllocator<FontId>,
    fonts: Vec<Option<FontEntry>>,
    default: Option<FontId>,
    fallbacks: Vec<FontId>,
}

impl FontStore {
    /// No fonts.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            ids: IdAllocator::new(),
            fonts: Vec::new(),
            default: None,
            fallbacks: Vec::new(),
        }
    }

    /// Adds face `index` of a font file. The first font added becomes the default.
    ///
    /// # Errors
    ///
    /// [`TextError::InvalidFont`] when the bytes do not parse as a font with the tables text
    /// needs, [`TextError::FontTooLarge`] over [`MAX_FONT_BYTES`].
    pub fn add(&mut self, bytes: Vec<u8>, index: u32) -> Result<FontId, TextError> {
        if bytes.len() > MAX_FONT_BYTES {
            return Err(TextError::FontTooLarge {
                bytes: bytes.len(),
                limit: MAX_FONT_BYTES,
            });
        }
        let font = harfrust::Font::new(bytes, index).ok_or(TextError::InvalidFont {
            reason: "not a TrueType or OpenType face",
        })?;
        let upem = font.units_per_em();
        if upem == 0 {
            return Err(TextError::InvalidFont {
                reason: "zero units per em",
            });
        }
        if font.num_glyphs() == 0 {
            return Err(TextError::InvalidFont {
                reason: "no glyphs",
            });
        }
        let line = font.metrics().h_line().unwrap_or_default();
        // Font units: well within `f32`.
        #[allow(clippy::cast_possible_truncation)]
        let units = |v: f64| v as f32;
        let metrics = FontMetrics {
            units_per_em: f32::from(upem),
            ascender: units(line.ascender.to_f64()),
            descender: units(line.descender.to_f64()),
            line_gap: units(line.line_gap.to_f64()),
        };
        self.fonts
            .try_reserve(1)
            .map_err(|_| TextError::OutOfMemory { what: "font store" })?;
        let id = self
            .ids
            .allocate()
            .map_err(|_| TextError::OutOfMemory { what: "font ids" })?;
        let slot = id.index() as usize;
        if self.fonts.len() <= slot {
            self.fonts.resize(slot.saturating_add(1), None);
        }
        if let Some(s) = self.fonts.get_mut(slot) {
            *s = Some(FontEntry { id, font, metrics });
        }
        if self.default.is_none() {
            self.default = Some(id);
        }
        Ok(id)
    }

    /// Removes a font. Text using it falls back to the default font.
    ///
    /// # Errors
    ///
    /// [`TextError::UnknownFont`] for a font not in the store.
    pub fn remove(&mut self, id: FontId) -> Result<(), TextError> {
        if self.entry(id).is_none() {
            return Err(TextError::UnknownFont);
        }
        if let Some(s) = self.fonts.get_mut(id.index() as usize) {
            *s = None;
        }
        let _ = self.ids.free(id);
        if self.default == Some(id) {
            self.default = self.ids.iter().next();
        }
        Ok(())
    }

    /// The default font: the first added, until [`set_default`](Self::set_default).
    #[must_use]
    pub const fn default_font(&self) -> Option<FontId> {
        self.default
    }

    /// Sets the default font.
    ///
    /// # Errors
    ///
    /// [`TextError::UnknownFont`] for a font not in the store.
    pub fn set_default(&mut self, id: FontId) -> Result<(), TextError> {
        if self.entry(id).is_none() {
            return Err(TextError::UnknownFont);
        }
        self.default = Some(id);
        Ok(())
    }

    /// The metrics of a font.
    #[must_use]
    pub fn metrics(&self, id: FontId) -> Option<FontMetrics> {
        self.entry(id).map(|e| e.metrics)
    }

    /// The font for a style's choice: the font if present, else the default.
    #[must_use]
    pub fn resolve(&self, id: Option<FontId>) -> Option<FontId> {
        id.filter(|&i| self.entry(i).is_some()).or(self.default)
    }

    /// Replaces the ordered fallback chain used by `resolve_for_char`.
    pub fn set_fallbacks(&mut self, fallbacks: impl IntoIterator<Item = FontId>) {
        self.fallbacks.clear();
        for id in fallbacks {
            if self.entry(id).is_some() && !self.fallbacks.contains(&id) {
                let _ = self.fallbacks.try_reserve(1);
                self.fallbacks.push(id);
            }
        }
    }

    /// Resolves a font that covers `c`, starting at `preferred` and then the fallback chain.
    #[must_use]
    pub fn resolve_for_char(&self, preferred: Option<FontId>, c: char) -> Option<FontId> {
        let primary = self.resolve(preferred);
        if let Some(id) = primary
            && self.has_char(id, c)
        {
            return Some(id);
        }
        for &id in &self.fallbacks {
            if primary != Some(id) && self.has_char(id, c) {
                return Some(id);
            }
        }
        primary
    }

    pub(crate) fn entry(&self, id: FontId) -> Option<&FontEntry> {
        self.fonts
            .get(id.index() as usize)?
            .as_ref()
            .filter(|e| e.id == id)
    }

    /// Whether a font maps a character to a glyph.
    #[must_use]
    pub fn has_char(&self, id: FontId, c: char) -> bool {
        self.entry(id)
            .and_then(|e| e.font.charmap().map_unicode(c))
            .is_some()
    }
}

#[cfg(feature = "bundled-font")]
#[cfg(test)]
mod tests {
    use super::*;
    use crate::bundled;

    #[test]
    fn fallback_chain_resolves_covered_cyrillic() {
        let mut fonts = FontStore::new();
        let primary = fonts.add(bundled::NOTO_SANS.to_vec(), 0).unwrap();
        let fallback = fonts.add(bundled::NOTO_SANS.to_vec(), 0).unwrap();
        fonts.set_fallbacks([fallback]);
        assert_eq!(fonts.resolve_for_char(Some(primary), 'Ж'), Some(primary));
    }
}
