//! The bundled font (feature `bundled-font`, DECISIONS.md #60).
//!
//! **Noto Sans Regular** by the Noto Project Authors, subset to Latin and Cyrillic, under the
//! SIL Open Font License 1.1 (`fonts/OFL.txt` of this crate; `fonts/README.md` lists the subset).
//! The font is data under its own license; the code of this crate stays under MIT.

/// Noto Sans Regular, Latin and Cyrillic (about 126 KB).
///
/// ```
/// use pragma_ui_text::{FontStore, bundled};
///
/// let mut fonts = FontStore::new();
/// let id = fonts.add(bundled::NOTO_SANS.to_vec(), 0)?;
/// assert!(fonts.has_char(id, 'Ж') && fonts.has_char(id, 'ß'));
/// # Ok::<(), pragma_ui_text::TextError>(())
/// ```
pub const NOTO_SANS: &[u8] = include_bytes!("../fonts/NotoSans-Regular-LatinCyrillic.ttf");

/// The license of [`NOTO_SANS`].
pub const NOTO_SANS_LICENSE: &str = include_str!("../fonts/OFL.txt");
