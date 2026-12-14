//! Fonts from bytes (`docs/architecture.md` §9, DECISIONS.md #19).

use std::sync::Arc;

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

#[derive(Debug, Clone)]
pub(crate) struct FontEntry {
    pub(crate) id: FontId,
    pub(crate) data: Arc<[u8]>,
    pub(crate) index: u32,
    pub(crate) metrics: FontMetrics,
}

/// The fonts of a UI, added as bytes by the engine (TrueType, OpenType, collections). Parsing
/// is checked once on add; the shaper and rasterizer parse table directories again per use,
/// which `ttf-parser` does without allocating.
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
}

impl FontStore {
    /// No fonts.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            ids: IdAllocator::new(),
            fonts: Vec::new(),
            default: None,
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
        let data: Arc<[u8]> = Arc::from(bytes);
        let metrics = {
            let face = rustybuzz::Face::from_slice(&data, index).ok_or(TextError::InvalidFont {
                reason: "not a TrueType or OpenType face",
            })?;
            let upem = u16::try_from(face.units_per_em()).unwrap_or(0);
            if upem == 0 {
                return Err(TextError::InvalidFont {
                    reason: "zero units per em",
                });
            }
            if face.number_of_glyphs() == 0 {
                return Err(TextError::InvalidFont {
                    reason: "no glyphs",
                });
            }
            FontMetrics {
                units_per_em: f32::from(upem),
                ascender: f32::from(face.ascender()),
                descender: f32::from(face.descender()),
                line_gap: f32::from(face.line_gap()),
            }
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
            *s = Some(FontEntry {
                id,
                data,
                index,
                metrics,
            });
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
            .and_then(|e| rustybuzz::Face::from_slice(&e.data, e.index))
            .and_then(|f| f.glyph_index(c))
            .is_some()
    }
}
