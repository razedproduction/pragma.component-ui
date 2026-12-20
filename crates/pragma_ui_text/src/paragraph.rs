//! Paragraph layout: line breaking, alignment, truncation with an ellipsis, measurement, caret
//! positions and hit testing (`docs/architecture.md` §9).

use core::ops::Range;

use pragma_ui_core::geometry::{Size, Vec2};
use pragma_ui_core::id::FontId;
use pragma_ui_core::props::{TextAlign, TextOverflow, TextStyle, TextWrap};
use unicode_bidi::BidiInfo;
use unicode_linebreak::{BreakOpportunity, linebreaks};
use unicode_segmentation::UnicodeSegmentation;

use crate::font::FontStore;
use crate::shape::Shaper;

/// The longest text laid out, in bytes; the rest is cut with a warning by the caller
/// (DECISIONS.md #42).
pub const MAX_TEXT_BYTES: usize = 1 << 20;
/// The maximum grapheme clusters accepted from untrusted text.
pub const MAX_TEXT_CLUSTERS: usize = 64 << 10;

/// One grapheme cluster itemized for shaping.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextItem {
    /// Byte range in the paragraph.
    pub bytes: Range<usize>,
    /// Resolved font, if one exists.
    pub font: Option<FontId>,
    /// Bidi embedding level for the cluster.
    pub bidi_level: u8,
}

/// A rich-text span with either text style overrides or an inline image.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum TextSpan {
    /// Text over byte range with an optional style override.
    Text {
        /// Byte range in the source paragraph.
        bytes: Range<usize>,
        /// Style overrides; `None` keeps the paragraph style.
        style: Option<TextStyle>,
    },
    /// An inline image at a byte range.
    Image {
        /// Byte range reserved for the inline image.
        bytes: Range<usize>,
        /// Decoded image id.
        image: pragma_ui_core::id::ImageId,
        /// Destination size in logical pixels.
        size: pragma_ui_core::geometry::Size,
    },
}

/// The result of sanitizing untrusted text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SanitizedText {
    /// Text with unsafe control formatting removed.
    pub text: String,
    /// Whether text was truncated by the byte or cluster limit.
    pub truncated: bool,
}

/// Sanitizes untrusted user text with bounded bytes and grapheme clusters.
#[must_use]
pub fn sanitize_text(text: &str) -> SanitizedText {
    let mut out = String::new();
    let mut truncated = text.len() > MAX_TEXT_BYTES;
    let mut clusters = 0usize;
    for cluster in text.grapheme_indices(true).take(MAX_TEXT_CLUSTERS) {
        if out.len().saturating_add(cluster.1.len()) > MAX_TEXT_BYTES {
            truncated = true;
            break;
        }
        for c in cluster.1.chars() {
            if c == '\n' || c == '\t' {
                let _ = out.try_reserve(c.len_utf8());
                out.push(c);
            } else if c.is_control()
                || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
            {
                truncated = true;
            } else if c != '\r' {
                let _ = out.try_reserve(c.len_utf8());
                out.push(c);
            }
        }
        clusters = clusters.saturating_add(1);
    }
    if text.grapheme_indices(true).count() > clusters {
        truncated = true;
    }
    SanitizedText {
        text: out,
        truncated,
    }
}

/// A glyph placed in a paragraph, in logical pixels relative to the paragraph's top-left.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
#[non_exhaustive]
pub struct PositionedGlyph {
    /// Font face for this glyph.
    pub font: Option<FontId>,
    /// The glyph in the font.
    pub glyph: u16,
    /// The pen position plus the glyph's offset.
    pub x: f32,
    /// The baseline, plus the glyph's vertical offset.
    pub y: f32,
    /// The byte offset of its cluster in the laid-out text.
    pub cluster: u32,
}

/// One line of a paragraph.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct TextLine {
    /// The glyphs, in [`TextLayout::glyphs`].
    pub glyphs: Range<u32>,
    /// The bytes of the text the line shows (without its line break).
    pub bytes: Range<u32>,
    /// The left edge after alignment.
    pub x: f32,
    /// The width of the visible glyphs (trailing spaces excluded).
    pub width: f32,
    /// The top edge.
    pub top: f32,
    /// The baseline.
    pub baseline: f32,
    /// The height (the line height).
    pub height: f32,
    /// The pen position of each glyph boundary, for carets: `(byte, x)` in byte order.
    carets: Range<u32>,
}

/// A laid-out paragraph: positioned glyphs in lines, and its size.
///
/// ```
/// # #[cfg(feature = "bundled-font")] {
/// use pragma_ui_text::{FontStore, Shaper, bundled, layout_text};
/// use pragma_ui_text::pragma_ui_core::props::TextStyle;
///
/// let mut fonts = FontStore::new();
/// fonts.add(bundled::NOTO_SANS.to_vec(), 0)?;
/// let mut shaper = Shaper::new(1 << 20);
/// let style = TextStyle::default().with_size(16.0);
/// let one = layout_text(&fonts, &mut shaper, "Привет, мир", &style, None, 0);
/// let wrapped = layout_text(&fonts, &mut shaper, "Привет, мир", &style, Some(60.0), 0);
/// assert_eq!(one.lines().len(), 1);
/// assert_eq!(wrapped.lines().len(), 2);
/// assert!(wrapped.size().width <= 60.0 && wrapped.size().height > one.size().height);
/// # }
/// # Ok::<(), pragma_ui_text::TextError>(())
/// ```
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TextLayout {
    font: Option<FontId>,
    font_size: f32,
    glyphs: Vec<PositionedGlyph>,
    lines: Vec<TextLine>,
    carets: Vec<(u32, f32)>,
    size: Size,
    truncated: bool,
    text_len: u32,
}

impl TextLayout {
    /// The font the glyphs are in (`None` when there was no font: nothing is drawn).
    #[must_use]
    pub const fn font(&self) -> Option<FontId> {
        self.font
    }

    /// The font size in logical pixels.
    #[must_use]
    pub const fn font_size(&self) -> f32 {
        self.font_size
    }

    /// The glyphs.
    #[must_use]
    pub fn glyphs(&self) -> &[PositionedGlyph] {
        &self.glyphs
    }

    /// The lines.
    #[must_use]
    pub fn lines(&self) -> &[TextLine] {
        &self.lines
    }

    /// The size: the widest line and the lines' total height.
    #[must_use]
    pub const fn size(&self) -> Size {
        self.size
    }

    /// Whether lines or glyphs were cut (`max_lines`, an ellipsis, or the length limit).
    #[must_use]
    pub const fn is_truncated(&self) -> bool {
        self.truncated
    }

    /// The caret before byte `index` (clamped): its x, its line's top and height.
    #[must_use]
    pub fn caret(&self, index: usize) -> (f32, f32, f32) {
        let index = u32::try_from(index).unwrap_or(u32::MAX).min(self.text_len);
        let line = self
            .lines
            .iter()
            .find(|l| index <= l.bytes.end)
            .or(self.lines.last());
        let Some(line) = line else {
            return (0.0, 0.0, 0.0);
        };
        let carets = self
            .carets
            .get(line.carets.start as usize..line.carets.end as usize)
            .unwrap_or_default();
        let x = carets
            .iter()
            .rev()
            .find(|(b, _)| *b <= index)
            .or(carets.first())
            .map_or(0.0, |(_, x)| *x);
        (line.x + x, line.top, line.height)
    }

    /// The byte index of the caret position nearest to `p`.
    #[must_use]
    pub fn hit(&self, p: Vec2) -> usize {
        let line = self
            .lines
            .iter()
            .find(|l| p.y < l.top + l.height)
            .or(self.lines.last());
        let Some(line) = line else { return 0 };
        let carets = self
            .carets
            .get(line.carets.start as usize..line.carets.end as usize)
            .unwrap_or_default();
        let x = p.x - line.x;
        let mut best = (line.bytes.start, f32::INFINITY);
        for &(b, cx) in carets {
            let d = (cx - x).abs();
            if d < best.1 {
                best = (b, d);
            }
        }
        best.0 as usize
    }
}

fn is_space(c: char) -> bool {
    c.is_whitespace()
}

/// Itemizes text into grapheme clusters with resolved fonts and bidi levels.
#[must_use]
pub fn itemize_text(fonts: &FontStore, preferred: Option<FontId>, text: &str) -> Vec<TextItem> {
    let text = text
        .get(..text.len().min(MAX_TEXT_BYTES))
        .unwrap_or_default();
    let bidi = BidiInfo::new(text, None);
    let mut items = Vec::new();
    let _ = items.try_reserve(text.grapheme_indices(true).count());
    for (start, cluster) in text.grapheme_indices(true) {
        let end = start.saturating_add(cluster.len());
        let first = cluster
            .chars()
            .find(|c| !c.is_whitespace())
            .or_else(|| cluster.chars().next());
        let font = first.and_then(|c| fonts.resolve_for_char(preferred, c));
        let level = bidi
            .levels
            .get(start)
            .map_or(0, |bidi_level| bidi_level.number());
        items.push(TextItem {
            bytes: start..end,
            font,
            bidi_level: level,
        });
    }
    items
}

/// Reorders itemized clusters to their visual order by reversing adjacent odd-level runs.
#[must_use]
pub fn reorder_text_items(items: &[TextItem]) -> Vec<TextItem> {
    let mut out = items.to_vec();
    let mut base = 0usize;
    while base < out.len() {
        let level = out.get(base).map_or(0, |item| item.bidi_level);
        let mut end = base.saturating_add(1);
        while end < out.len() && out.get(end).is_some_and(|item| item.bidi_level == level) {
            end = end.saturating_add(1);
        }
        if level % 2 == 1
            && let Some(run) = out.get_mut(base..end)
        {
            run.reverse();
        }
        base = end;
    }
    out
}

/// Adds a Unicode bidi isolate around text whose paragraph base level is RTL.
#[must_use]
pub fn bidi_isolate(text: &str) -> String {
    let text = text
        .get(..text.len().min(MAX_TEXT_BYTES))
        .unwrap_or_default();
    let bidi = BidiInfo::new(text, None);
    let rtl = bidi
        .paragraphs
        .first()
        .and_then(|paragraph| bidi.levels.get(paragraph.range.start))
        .is_some_and(|level| level.is_rtl());
    if !rtl {
        return text.to_owned();
    }
    let mut out = String::new();
    let _ = out.try_reserve(text.len().saturating_add(6));
    out.push('\u{2067}');
    out.push_str(text);
    out.push('\u{2069}');
    out
}

/// Splits a paragraph into bounded rich-text spans in source order.
#[must_use]
pub fn rich_text_spans(text: &str, spans: &[TextSpan]) -> Vec<TextSpan> {
    let text_len = text.len().min(MAX_TEXT_BYTES);
    let mut out = Vec::new();
    let _ = out.try_reserve(spans.len().saturating_add(1));
    let mut cursor = 0usize;
    for span in spans {
        let range = match span {
            TextSpan::Text { bytes, .. } => bytes.clone(),
            TextSpan::Image { bytes, .. } => bytes.clone(),
        };
        let start = range.start.min(text_len);
        let end = range.end.min(text_len).max(start);
        if start > cursor {
            out.push(TextSpan::Text {
                bytes: cursor..start,
                style: None,
            });
        }
        match span {
            TextSpan::Text { style, .. } => out.push(TextSpan::Text {
                bytes: start..end,
                style: *style,
            }),
            TextSpan::Image { image, size, .. } => out.push(TextSpan::Image {
                bytes: start..end,
                image: *image,
                size: *size,
            }),
        }
        cursor = end;
    }
    if cursor < text_len {
        out.push(TextSpan::Text {
            bytes: cursor..text_len,
            style: None,
        });
    }
    out
}

/// Lays out `text` with `style`, wrapping at `max_width` logical pixels when the style wraps.
/// Paragraphs are separated by `\n`. With no font in the store, the layout has the right line
/// height and no glyphs.
#[allow(clippy::too_many_lines)]
pub fn layout_text(
    fonts: &FontStore,
    shaper: &mut Shaper,
    text: &str,
    style: &TextStyle,
    max_width: Option<f32>,
    frame: u64,
) -> TextLayout {
    let size = if style.size.is_finite() && style.size > 0.0 {
        style.size.min(4096.0)
    } else {
        TextStyle::DEFAULT.size
    };
    let mut truncated = false;
    let text = if text.len() > MAX_TEXT_BYTES {
        truncated = true;
        let mut end = MAX_TEXT_BYTES;
        while !text.is_char_boundary(end) {
            end = end.saturating_sub(1);
        }
        text.get(..end).unwrap_or_default()
    } else {
        text
    };
    let max_width = max_width.filter(|w| w.is_finite()).map(|w| w.max(0.0));
    let font = text
        .chars()
        .find(|&c| !c.is_whitespace())
        .and_then(|c| fonts.resolve_for_char(style.font, c))
        .or_else(|| fonts.resolve(style.font));
    let metrics = font.and_then(|f| fonts.metrics(f));
    let (ascent, descent) = metrics.map_or((size * 0.8, size * -0.2), |m| {
        (
            m.ascender * size / m.units_per_em,
            m.descender * size / m.units_per_em,
        )
    });
    let line_height = {
        let lh = if style.line_height.is_finite() && style.line_height > 0.0 {
            style.line_height
        } else {
            1.2
        };
        (lh * size).max(ascent - descent)
    };
    let half_leading = (line_height - (ascent - descent)) / 2.0;
    let wrap_width = (style.wrap == TextWrap::Wrap)
        .then_some(max_width)
        .flatten();
    let max_lines = if style.max_lines == 0 {
        usize::MAX
    } else {
        style.max_lines as usize
    };

    let mut out = TextLayout {
        font,
        font_size: size,
        text_len: u32::try_from(text.len()).unwrap_or(u32::MAX),
        ..TextLayout::default()
    };

    let mut para_start = 0_usize;
    'paragraphs: for para in text.split('\n') {
        let para_offset = para_start;
        para_start = para_start.saturating_add(para.len()).saturating_add(1);
        let run = match font {
            Some(f) => shaper.shape(fonts, f, size, para, frame),
            None => Default::default(),
        };
        let glyphs = &run.glyphs;
        // Pen positions.
        let mut pens = Vec::with_capacity(glyphs.len().saturating_add(1));
        let mut pen = 0.0_f32;
        for g in glyphs {
            pens.push(pen);
            pen += g.advance;
        }
        pens.push(pen);
        // Break opportunities before each byte (allowed ones; mandatory only at the end).
        let mut can_break = vec![false; para.len().saturating_add(1)];
        for (at, op) in linebreaks(para) {
            if op == BreakOpportunity::Allowed
                && let Some(b) = can_break.get_mut(at)
            {
                *b = true;
            }
        }
        let char_at = |cluster: u32| {
            para.get(cluster as usize..)
                .and_then(|s| s.chars().next())
                .unwrap_or(' ')
        };
        // Greedy line filling.
        let n = glyphs.len();
        let mut start = 0_usize;
        loop {
            let mut end = n;
            if let Some(w) = wrap_width {
                let x0 = pens.get(start).copied().unwrap_or(0.0);
                let mut last_break = None;
                for i in start..n {
                    let g = glyphs.get(i).copied().unwrap_or_default();
                    if i > start && can_break.get(g.cluster as usize).copied().unwrap_or(false) {
                        last_break = Some(i);
                    }
                    let right = pens.get(i + 1).copied().unwrap_or(0.0) - x0;
                    if right > w + 0.01 && i > start && !is_space(char_at(g.cluster)) {
                        end = last_break.unwrap_or(i);
                        break;
                    }
                }
            }
            if out.lines.len() >= max_lines {
                truncated = true;
                break 'paragraphs;
            }
            push_line(
                &mut out,
                &run.glyphs,
                &pens,
                start..end,
                para,
                para_offset,
                line_height,
                half_leading,
                ascent,
            );
            if end >= n {
                break;
            }
            start = end;
        }
    }
    if out.lines.is_empty() {
        push_line(
            &mut out,
            &[],
            &[0.0],
            0..0,
            "",
            0,
            line_height,
            half_leading,
            ascent,
        );
    }

    // An ellipsis on the last line when something was cut, or when a single line is too wide.
    if style.overflow == TextOverflow::Ellipsis
        && let Some(f) = font
    {
        let last_too_wide =
            max_width.is_some_and(|w| out.lines.last().is_some_and(|l| l.width > w + 0.01));
        if truncated || last_too_wide {
            ellipsize(&mut out, fonts, shaper, f, size, max_width, frame);
            truncated = true;
        }
    }

    // Alignment and size.
    let widest = out.lines.iter().map(|l| l.width).fold(0.0_f32, f32::max);
    let box_width = max_width.map_or(widest, |w| w.min(widest.max(w)));
    for line in &mut out.lines {
        let free = (box_width - line.width).max(0.0);
        line.x = match style.align {
            TextAlign::Center => free / 2.0,
            TextAlign::End => free,
            _ => 0.0,
        };
    }
    for line in &out.lines {
        for g in out
            .glyphs
            .get_mut(line.glyphs.start as usize..line.glyphs.end as usize)
            .into_iter()
            .flatten()
        {
            g.x += line.x;
        }
    }
    let height = out.lines.last().map_or(0.0, |l| l.top + l.height);
    out.size = Size::new(widest, height);
    out.truncated = truncated;
    out
}

#[allow(clippy::too_many_arguments)]
fn push_line(
    out: &mut TextLayout,
    glyphs: &[crate::shape::ShapedGlyph],
    pens: &[f32],
    range: Range<usize>,
    para: &str,
    para_offset: usize,
    line_height: f32,
    half_leading: f32,
    ascent: f32,
) {
    let top = out.lines.last().map_or(0.0, |l| l.top + l.height);
    let baseline = top + half_leading + ascent;
    let x0 = pens.get(range.start).copied().unwrap_or(0.0);
    let off = u32::try_from(para_offset).unwrap_or(u32::MAX);
    let first_glyph = u32::try_from(out.glyphs.len()).unwrap_or(u32::MAX);
    let first_caret = u32::try_from(out.carets.len()).unwrap_or(u32::MAX);
    let byte_start = glyphs
        .get(range.start)
        .map_or(if range.start == 0 { 0 } else { para.len() }, |g| {
            g.cluster as usize
        });
    let byte_end = glyphs
        .get(range.end)
        .map_or(para.len(), |g| g.cluster as usize);
    let mut visible = 0.0_f32;
    let mut last_cluster = None;
    for i in range.clone() {
        let Some(g) = glyphs.get(i) else { continue };
        let pen = pens.get(i).copied().unwrap_or(0.0) - x0;
        if last_cluster != Some(g.cluster) {
            out.carets.push((g.cluster.saturating_add(off), pen));
            last_cluster = Some(g.cluster);
        }
        out.glyphs.push(PositionedGlyph {
            font: None,
            glyph: g.glyph,
            x: pen + g.x_offset,
            y: baseline - g.y_offset,
            cluster: g.cluster.saturating_add(off),
        });
        let c = para
            .get(g.cluster as usize..)
            .and_then(|s| s.chars().next())
            .unwrap_or(' ');
        if !is_space(c) {
            visible = pens.get(i + 1).copied().unwrap_or(0.0) - x0;
        }
    }
    // Carets between the clusters of one char sequence (a ligature): the start of each char.
    let end_pen = pens.get(range.end).copied().unwrap_or(0.0) - x0;
    out.carets.push((
        u32::try_from(byte_end)
            .unwrap_or(u32::MAX)
            .saturating_add(off),
        end_pen,
    ));
    out.lines.push(TextLine {
        glyphs: first_glyph..u32::try_from(out.glyphs.len()).unwrap_or(u32::MAX),
        bytes: u32::try_from(byte_start)
            .unwrap_or(u32::MAX)
            .saturating_add(off)
            ..u32::try_from(byte_end)
                .unwrap_or(u32::MAX)
                .saturating_add(off),
        x: 0.0,
        width: visible,
        top,
        baseline,
        height: line_height,
        carets: first_caret..u32::try_from(out.carets.len()).unwrap_or(u32::MAX),
    });
}

fn ellipsize(
    out: &mut TextLayout,
    fonts: &FontStore,
    shaper: &mut Shaper,
    font: FontId,
    size: f32,
    max_width: Option<f32>,
    frame: u64,
) {
    let ell_text = if fonts.has_char(font, '…') {
        "…"
    } else {
        "..."
    };
    let ell = shaper.shape(fonts, font, size, ell_text, frame);
    let Some(line) = out.lines.last_mut() else {
        return;
    };
    let limit = max_width.unwrap_or(f32::INFINITY);
    // Drop glyphs from the end until the line plus the ellipsis fits.
    let start = line.glyphs.start as usize;
    let mut end = line.glyphs.end as usize;
    let right = |glyphs: &[PositionedGlyph], e: usize, pens_end: f32| {
        if e > start {
            glyphs.get(e - 1).map_or(0.0, |g| g.x) + pens_end
        } else {
            0.0
        }
    };
    let _ = right;
    loop {
        // The pen position after glyph `end - 1` is the caret at the next cluster.
        let width = if end > start {
            let next_cluster = out.glyphs.get(end).map_or(line.bytes.end, |g| g.cluster);
            let carets = out
                .carets
                .get(line.carets.start as usize..line.carets.end as usize)
                .unwrap_or_default();
            carets
                .iter()
                .find(|(b, _)| *b >= next_cluster)
                .map_or(line.width, |(_, x)| *x)
        } else {
            0.0
        };
        if end == start || width + ell.width <= limit + 0.01 {
            // Trim trailing spaces before the ellipsis.
            let x = width;
            out.glyphs.truncate(end);
            let mut pen = x;
            let cluster = out.glyphs.last().map_or(line.bytes.start, |g| g.cluster);
            for g in &ell.glyphs {
                out.glyphs.push(PositionedGlyph {
                    font: Some(font),
                    glyph: g.glyph,
                    x: pen + g.x_offset,
                    y: line.baseline - g.y_offset,
                    cluster,
                });
                pen += g.advance;
            }
            line.glyphs.end = u32::try_from(out.glyphs.len()).unwrap_or(u32::MAX);
            line.width = pen;
            return;
        }
        end -= 1;
    }
}

#[cfg(test)]
#[cfg(feature = "bundled-font")]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::bundled;
    use pragma_ui_core::id::UiId;

    fn setup() -> (FontStore, Shaper) {
        let mut fonts = FontStore::new();
        fonts.add(bundled::NOTO_SANS.to_vec(), 0).unwrap();
        (fonts, Shaper::new(1 << 20))
    }

    #[test]
    fn sanitizes_controls_and_marks_truncation() {
        let clean = sanitize_text("Hello\nЖЖ\tمرحبا\u{202e}");
        assert_eq!(clean.text, "Hello\nЖЖ\tمرحبا");
        assert!(clean.truncated);

        let long = sanitize_text(&"a".repeat(MAX_TEXT_BYTES + 1));
        assert!(long.truncated);
        assert!(long.text.len() <= MAX_TEXT_BYTES);
    }

    #[test]
    fn itemizes_graphemes_and_mixed_bidi() {
        let (fonts, _) = setup();
        let preferred = fonts.default_font();
        let items = itemize_text(&fonts, preferred, "AЖ\u{0301} مرحبا");
        assert!(!items.is_empty());
        assert_eq!(items.first().map(|i| i.bytes.start), Some(0));
        assert!(items.iter().any(|i| i.bidi_level == 1 || i.bidi_level == 2));
        assert_eq!(
            items.iter().map(|i| i.bytes.len()).sum::<usize>(),
            "AЖ\u{0301} مرحبا".len()
        );
    }

    #[test]
    fn reorder_reverses_adjacent_odd_level_items() {
        let items = [
            TextItem {
                bytes: 0..1,
                font: None,
                bidi_level: 1,
            },
            TextItem {
                bytes: 1..2,
                font: None,
                bidi_level: 1,
            },
            TextItem {
                bytes: 2..3,
                font: None,
                bidi_level: 0,
            },
        ];
        let visual = reorder_text_items(&items);
        assert_eq!(visual[0].bytes, 1..2);
        assert_eq!(visual[1].bytes, 0..1);
        assert_eq!(visual[2].bytes, 2..3);
    }

    #[test]
    fn bidi_isolates_rtl_paragraphs_only() {
        assert_eq!(bidi_isolate("Hello"), "Hello");
        assert_eq!(bidi_isolate("مرحبا"), "\u{2067}مرحبا\u{2069}");
    }

    #[test]
    fn rich_spans_fill_gaps_and_inline_image() {
        let text = "Hello world";
        let image = pragma_ui_core::id::ImageId::from_bits(1_u64 << 32 | 2);
        let spans = rich_text_spans(
            text,
            &[
                TextSpan::Text {
                    bytes: 0..5,
                    style: Some(TextStyle::default().with_size(20.0)),
                },
                TextSpan::Image {
                    bytes: 5..6,
                    image,
                    size: pragma_ui_core::geometry::Size::new(16.0, 16.0),
                },
            ],
        );
        assert_eq!(spans.len(), 3);
        assert!(matches!(&spans[1], TextSpan::Image { image: id, .. } if *id == image));
    }

    #[test]
    fn wraps_at_spaces_and_keeps_lines_within_width() {
        let (fonts, mut shaper) = setup();
        let style = TextStyle::default().with_size(14.0);
        let text = "The quick brown fox jumps over the lazy dog. Съешь же ещё этих мягких булок.";
        for w in [40.0, 80.0, 150.0, 300.0] {
            let l = layout_text(&fonts, &mut shaper, text, &style, Some(w), 0);
            for line in l.lines() {
                // A line wider than the box only when one word is wider than the box.
                let words_fit = text.split(' ').all(|word| {
                    layout_text(&fonts, &mut shaper, word, &style, None, 0)
                        .size()
                        .width
                        <= w
                });
                if words_fit {
                    assert!(line.width <= w + 0.01, "{} > {w}", line.width);
                }
            }
            // Nothing lost: every non-space byte is in some line.
            let shown: usize = l.lines().iter().map(|ln| ln.bytes.len()).sum();
            assert!(shown + l.lines().len() >= text.len() - l.lines().len());
        }
    }

    #[test]
    fn ellipsis_and_max_lines() {
        let (fonts, mut shaper) = setup();
        let style = TextStyle::default()
            .with_wrap(TextWrap::NoWrap)
            .with_overflow(TextOverflow::Ellipsis);
        let l = layout_text(
            &fonts,
            &mut shaper,
            "A long label that does not fit",
            &style,
            Some(80.0),
            0,
        );
        assert!(l.is_truncated());
        assert!(l.size().width <= 80.01, "{}", l.size().width);
        let style = TextStyle::default()
            .with_max_lines(2)
            .with_overflow(TextOverflow::Ellipsis);
        let l = layout_text(
            &fonts,
            &mut shaper,
            "one two three four five six seven",
            &style,
            Some(50.0),
            0,
        );
        assert_eq!(l.lines().len(), 2);
        assert!(l.is_truncated());
    }

    #[test]
    fn carets_and_hits_round_trip() {
        let (fonts, mut shaper) = setup();
        let style = TextStyle::default();
        let text = "Hello, мир";
        let l = layout_text(&fonts, &mut shaper, text, &style, None, 0);
        let mut last = -1.0;
        for (i, _) in text.char_indices().chain([(text.len(), ' ')]) {
            let (x, _, h) = l.caret(i);
            assert!(x > last, "caret {i} at {x} not after {last}");
            assert!(h > 0.0);
            assert_eq!(l.hit(Vec2::new(x + 0.1, 5.0)), i);
            last = x;
        }
    }

    #[test]
    fn empty_and_newlines() {
        let (fonts, mut shaper) = setup();
        let style = TextStyle::default();
        let e = layout_text(&fonts, &mut shaper, "", &style, None, 0);
        assert_eq!(e.lines().len(), 1);
        assert!(e.size().height > 0.0 && e.size().width == 0.0);
        let two = layout_text(&fonts, &mut shaper, "a\nb", &style, None, 0);
        assert_eq!(two.lines().len(), 2);
        assert_eq!(two.caret(2).1, two.lines()[1].top);
    }
}
