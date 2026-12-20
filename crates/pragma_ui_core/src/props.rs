//! Property values shared by the layer-1 crates (`docs/architecture.md` §7–§9, DECISIONS.md #59).
//!
//! The style crate computes them, the layout crate consumes [`LayoutStyle`], the text crate
//! consumes [`TextStyle`]: layer-1 crates never depend on each other, so the values they meet on
//! live here. Every type is plain `Copy` data with a builder-style API; enums are
//! `#[non_exhaustive]` where CSS has more values than the editor slice implements (DECISIONS.md
//! #55).

use crate::color::Color;
use crate::geometry::Edges;
use crate::id::FontId;
use crate::length::{Length, LengthContext};

/// A size that is either automatic (from content or the container) or a [`Length`].
///
/// ```
/// use pragma_ui_core::length::px;
/// use pragma_ui_core::props::Dimension;
///
/// assert_eq!(Dimension::from(px(10.0)), Dimension::Length(px(10.0)));
/// assert!(Dimension::Auto.is_auto());
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq)]
#[non_exhaustive]
pub enum Dimension {
    /// From content, or stretched by the container.
    #[default]
    Auto,
    /// A length; percentages resolve against the containing block's size on the same axis.
    Length(Length),
}

impl Dimension {
    /// Whether this is [`Dimension::Auto`].
    #[must_use]
    pub const fn is_auto(self) -> bool {
        matches!(self, Self::Auto)
    }

    /// The value in logical pixels, or `None` when automatic or when a percentage has no
    /// definite reference.
    #[must_use]
    pub fn resolve(self, reference: Option<f32>, cx: &LengthContext) -> Option<f32> {
        match self {
            Self::Auto => None,
            Self::Length(Length::Percent(p)) => reference.map(|r| finite(p * r / 100.0)),
            Self::Length(l) => Some(l.resolve(cx)),
        }
    }
}

impl From<Length> for Dimension {
    fn from(l: Length) -> Self {
        Self::Length(l)
    }
}

impl From<f32> for Dimension {
    /// Logical pixels.
    fn from(v: f32) -> Self {
        Self::Length(Length::Px(v))
    }
}

fn finite(v: f32) -> f32 {
    if v.is_finite() { v } else { 0.0 }
}

/// Whether a node takes part in layout and painting.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Display {
    /// Laid out and painted.
    #[default]
    Visible,
    /// Neither laid out nor painted, nor hit-tested; its subtree is skipped.
    None,
}

/// How a container places its children (`docs/architecture.md` §8). `grid` and `anchors` join
/// in roadmap M2.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum LayoutMode {
    /// CSS flexbox: direction, wrap, grow and shrink, justify, align, gap.
    #[default]
    Flex,
    /// Children on top of each other, each aligned in the container by `align_items` (or its
    /// `align_self`) on both axes.
    Stack,
    /// Fixed-column row-major grid.
    Grid,
    /// HUD-style placement against one or more edges.
    Anchors,
}

/// Whether a node is placed by its container or positioned against it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Position {
    /// Placed by the container's layout mode.
    #[default]
    Relative,
    /// Out of flow: placed by `inset` against the parent's padding box, on top of in-flow
    /// siblings.
    Absolute,
}

/// What an absolutely positioned node does when its box crosses the containing block.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum AbsoluteCollision {
    /// Clamp the final box to the containing block.
    Clamp,
    /// Keep the authored position even when it crosses the containing block.
    #[default]
    Allow,
}

/// Horizontal writing direction used to mirror layout placement.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum WritingDirection {
    /// Left-to-right placement.
    #[default]
    Ltr,
    /// Right-to-left mirror placement.
    Rtl,
}

/// The main axis of a flex container.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum FlexDirection {
    /// Left to right.
    #[default]
    Row,
    /// Top to bottom.
    Column,
    /// Right to left.
    RowReverse,
    /// Bottom to top.
    ColumnReverse,
}

impl FlexDirection {
    /// Whether the main axis is horizontal.
    #[must_use]
    pub const fn is_row(self) -> bool {
        matches!(self, Self::Row | Self::RowReverse)
    }

    /// Whether items are placed from the end of the main axis.
    #[must_use]
    pub const fn is_reverse(self) -> bool {
        matches!(self, Self::RowReverse | Self::ColumnReverse)
    }
}

/// Whether flex items wrap onto several lines.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum FlexWrap {
    /// One line; items shrink.
    #[default]
    NoWrap,
    /// As many lines as needed.
    Wrap,
}

/// Alignment on the cross axis (`align-items`, `align-self`), and on both axes in a stack.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Align {
    /// Fill the line (when the cross size is automatic).
    #[default]
    Stretch,
    /// At the start.
    Start,
    /// Centered.
    Center,
    /// At the end.
    End,
}

/// Distribution on the main axis (`justify-content`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Justify {
    /// Packed at the start.
    #[default]
    Start,
    /// Centered.
    Center,
    /// Packed at the end.
    End,
    /// Free space between items.
    SpaceBetween,
    /// Free space around items (half at the edges).
    SpaceAround,
    /// Free space evenly, edges included.
    SpaceEvenly,
}

/// What happens to content larger than its box.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Overflow {
    /// Content may paint outside the box.
    #[default]
    Visible,
    /// Content is clipped to the padding box.
    Hidden,
    /// Content is clipped and scrolls; on this axis it is laid out unbounded (DECISIONS.md #43).
    Scroll,
}

impl Overflow {
    /// Whether children are clipped.
    #[must_use]
    pub const fn clips(self) -> bool {
        !matches!(self, Self::Visible)
    }
}

/// The layout properties of a node: the input of the layout engine (`docs/architecture.md` §8).
///
/// Lengths are logical pixels or other units resolved against the root (`em` against the
/// node's text size). `border` is the border width, part of the box like CSS's
/// `box-sizing: border-box`, which every size here uses.
///
/// ```
/// use pragma_ui_core::length::px;
/// use pragma_ui_core::props::{Align, FlexDirection, LayoutStyle};
///
/// let s = LayoutStyle::default()
///     .with_direction(FlexDirection::Column)
///     .with_gap(px(4.0))
///     .with_padding_all(px(8.0))
///     .with_align_items(Align::Start);
/// assert!(!s.direction.is_row());
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct LayoutStyle {
    /// Visible or not laid out at all.
    pub display: Display,
    /// How children are placed.
    pub mode: LayoutMode,
    /// In flow or absolutely positioned.
    pub position: Position,
    /// Offsets of an absolutely positioned node from the parent's padding box.
    pub inset: Edges<Dimension>,
    /// The width.
    pub width: Dimension,
    /// The height.
    pub height: Dimension,
    /// The minimum width.
    pub min_width: Dimension,
    /// The minimum height.
    pub min_height: Dimension,
    /// The maximum width.
    pub max_width: Dimension,
    /// The maximum height.
    pub max_height: Dimension,
    /// Outer spacing.
    pub margin: Edges<Length>,
    /// Inner spacing.
    pub padding: Edges<Length>,
    /// Border widths in logical pixels.
    pub border: Edges<f32>,
    /// The flex main axis.
    pub direction: FlexDirection,
    /// Wrapping onto lines.
    pub wrap: FlexWrap,
    /// Main-axis distribution.
    pub justify: Justify,
    /// Cross-axis alignment of the children.
    pub align_items: Align,
    /// This node's cross-axis alignment in its flex parent, overriding the parent's
    /// `align_items`.
    pub align_self: Option<Align>,
    /// The gap between items on the main axis (`column-gap` in a row).
    pub gap: Length,
    /// The gap between lines when wrapping.
    pub row_gap: Length,
    /// Flex grow factor.
    pub grow: f32,
    /// Flex shrink factor.
    pub shrink: f32,
    /// Flex basis.
    pub basis: Dimension,
    /// Horizontal overflow.
    pub overflow_x: Overflow,
    /// Vertical overflow.
    pub overflow_y: Overflow,
    /// Collision behavior for [`Position::Absolute`] children.
    pub absolute_collision: AbsoluteCollision,
    /// Horizontal writing direction used to mirror grid and edge placement.
    pub writing_direction: WritingDirection,
    /// Number of columns in a [`LayoutMode::Grid`] container.
    pub grid_columns: u32,
    /// Number of rows in a [`LayoutMode::Grid`] container (`0`: implicit).
    pub grid_rows: u32,
    /// Edge offsets used by [`LayoutMode::Anchors`] children.
    pub anchor: Edges<Dimension>,
}

impl Default for LayoutStyle {
    fn default() -> Self {
        Self::DEFAULT
    }
}

macro_rules! setter {
    ($(#[$m:meta])* $name:ident, $field:ident: $ty:ty) => {
        $(#[$m])*
        #[must_use]
        pub fn $name(mut self, v: impl Into<$ty>) -> Self {
            self.$field = v.into();
            self
        }
    };
}

impl LayoutStyle {
    /// The initial values: a visible flex row, sizes automatic, no spacing, `shrink = 1`.
    pub const DEFAULT: Self = Self {
        display: Display::Visible,
        mode: LayoutMode::Flex,
        position: Position::Relative,
        inset: Edges::all(Dimension::Auto),
        width: Dimension::Auto,
        height: Dimension::Auto,
        min_width: Dimension::Auto,
        min_height: Dimension::Auto,
        max_width: Dimension::Auto,
        max_height: Dimension::Auto,
        margin: Edges::all(Length::Px(0.0)),
        padding: Edges::all(Length::Px(0.0)),
        border: Edges::all(0.0),
        direction: FlexDirection::Row,
        wrap: FlexWrap::NoWrap,
        justify: Justify::Start,
        align_items: Align::Stretch,
        align_self: None,
        gap: Length::Px(0.0),
        row_gap: Length::Px(0.0),
        grow: 0.0,
        shrink: 1.0,
        basis: Dimension::Auto,
        overflow_x: Overflow::Visible,
        overflow_y: Overflow::Visible,
        absolute_collision: AbsoluteCollision::Allow,
        writing_direction: WritingDirection::Ltr,
        grid_columns: 1,
        grid_rows: 0,
        anchor: Edges::all(Dimension::Auto),
    };

    setter!(
        /// Sets [`display`](Self::display).
        with_display, display: Display
    );
    setter!(
        /// Sets [`mode`](Self::mode).
        with_mode, mode: LayoutMode
    );
    setter!(
        /// Sets [`position`](Self::position).
        with_position, position: Position
    );
    setter!(
        /// Sets [`width`](Self::width).
        with_width, width: Dimension
    );
    setter!(
        /// Sets [`height`](Self::height).
        with_height, height: Dimension
    );
    setter!(
        /// Sets [`min_width`](Self::min_width).
        with_min_width, min_width: Dimension
    );
    setter!(
        /// Sets [`min_height`](Self::min_height).
        with_min_height, min_height: Dimension
    );
    setter!(
        /// Sets [`max_width`](Self::max_width).
        with_max_width, max_width: Dimension
    );
    setter!(
        /// Sets [`max_height`](Self::max_height).
        with_max_height, max_height: Dimension
    );
    setter!(
        /// Sets [`direction`](Self::direction).
        with_direction, direction: FlexDirection
    );
    setter!(
        /// Sets [`wrap`](Self::wrap).
        with_wrap, wrap: FlexWrap
    );
    setter!(
        /// Sets [`justify`](Self::justify).
        with_justify, justify: Justify
    );
    setter!(
        /// Sets [`align_items`](Self::align_items).
        with_align_items, align_items: Align
    );
    setter!(
        /// Sets [`gap`](Self::gap).
        with_gap, gap: Length
    );
    setter!(
        /// Sets [`row_gap`](Self::row_gap).
        with_row_gap, row_gap: Length
    );
    setter!(
        /// Sets [`basis`](Self::basis).
        with_basis, basis: Dimension
    );
    setter!(
        /// Sets [`grid_columns`](Self::grid_columns).
        with_grid_columns, grid_columns: u32
    );
    setter!(
        /// Sets [`grid_rows`](Self::grid_rows).
        with_grid_rows, grid_rows: u32
    );
    setter!(
        /// Sets [`anchor`](Self::anchor).
        with_anchor, anchor: Edges<Dimension>
    );
    setter!(
        /// Sets [`absolute_collision`](Self::absolute_collision).
        with_absolute_collision, absolute_collision: AbsoluteCollision
    );
    setter!(
        /// Sets [`writing_direction`](Self::writing_direction).
        with_writing_direction, writing_direction: WritingDirection
    );

    /// Sets [`align_self`](Self::align_self).
    #[must_use]
    pub const fn with_align_self(mut self, v: Align) -> Self {
        self.align_self = Some(v);
        self
    }

    /// Sets [`grow`](Self::grow).
    #[must_use]
    pub const fn with_grow(mut self, v: f32) -> Self {
        self.grow = v;
        self
    }

    /// Sets [`shrink`](Self::shrink).
    #[must_use]
    pub const fn with_shrink(mut self, v: f32) -> Self {
        self.shrink = v;
        self
    }

    /// Sets [`margin`](Self::margin).
    #[must_use]
    pub const fn with_margin(mut self, v: Edges<Length>) -> Self {
        self.margin = v;
        self
    }

    /// Sets [`padding`](Self::padding).
    #[must_use]
    pub const fn with_padding(mut self, v: Edges<Length>) -> Self {
        self.padding = v;
        self
    }

    /// Sets every side of [`padding`](Self::padding).
    #[must_use]
    pub const fn with_padding_all(mut self, v: Length) -> Self {
        self.padding = Edges::all(v);
        self
    }

    /// Sets [`border`](Self::border).
    #[must_use]
    pub const fn with_border(mut self, v: Edges<f32>) -> Self {
        self.border = v;
        self
    }

    /// Sets [`inset`](Self::inset).
    #[must_use]
    pub const fn with_inset(mut self, v: Edges<Dimension>) -> Self {
        self.inset = v;
        self
    }

    /// Sets both overflow axes.
    #[must_use]
    pub const fn with_overflow(mut self, v: Overflow) -> Self {
        self.overflow_x = v;
        self.overflow_y = v;
        self
    }

    /// Sets [`overflow_x`](Self::overflow_x) and [`overflow_y`](Self::overflow_y).
    #[must_use]
    pub const fn with_overflow_xy(mut self, x: Overflow, y: Overflow) -> Self {
        self.overflow_x = x;
        self.overflow_y = y;
        self
    }

    /// Whether the node clips its children on either axis.
    #[must_use]
    pub const fn clips(&self) -> bool {
        self.overflow_x.clips() || self.overflow_y.clips()
    }

    /// Whether the node scrolls on either axis.
    #[must_use]
    pub const fn scrolls(&self) -> bool {
        matches!(self.overflow_x, Overflow::Scroll) || matches!(self.overflow_y, Overflow::Scroll)
    }
}

/// Horizontal alignment of text lines.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum TextAlign {
    /// At the start (left).
    #[default]
    Start,
    /// Centered.
    Center,
    /// At the end (right).
    End,
}

/// Whether text wraps at the box's width.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum TextWrap {
    /// Lines break at break opportunities (UAX #14) to fit the width.
    #[default]
    Wrap,
    /// One line per paragraph.
    NoWrap,
}

/// What happens to text that does not fit.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum TextOverflow {
    /// It is clipped by the box (or overflows it).
    #[default]
    Clip,
    /// The last visible line ends with `…`.
    Ellipsis,
}

/// The text properties of a node (`docs/architecture.md` §9).
///
/// ```
/// use pragma_ui_core::color::Color;
/// use pragma_ui_core::props::{TextOverflow, TextStyle, TextWrap};
///
/// let s = TextStyle::default()
///     .with_size(14.0)
///     .with_color(Color::WHITE)
///     .with_wrap(TextWrap::NoWrap)
///     .with_overflow(TextOverflow::Ellipsis);
/// assert_eq!(s.size, 14.0);
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct TextStyle {
    /// The font face; `None` is the UI's default font.
    pub font: Option<FontId>,
    /// The size in logical pixels (the em square).
    pub size: f32,
    /// The line height as a multiple of the size.
    pub line_height: f32,
    /// The text color.
    pub color: Color,
    /// Line alignment.
    pub align: TextAlign,
    /// Wrapping.
    pub wrap: TextWrap,
    /// Overflow handling.
    pub overflow: TextOverflow,
    /// The maximum number of lines; `0` is unlimited.
    pub max_lines: u32,
    /// Glyph raster mode override (`Automatic`, `Coverage`, or `Msdf`).
    pub glyph_mode: GlyphMode,
}

/// How text glyphs are rasterized.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum GlyphMode {
    /// Coverage below the large-text threshold, MSDF at/above it.
    #[default]
    Automatic,
    /// Exact coverage glyphs for pixel-size text.
    Coverage,
    /// Signed-distance glyphs for scalable text.
    Msdf,
}

impl GlyphMode {
    /// Resolves automatic mode for a logical text size.
    #[must_use]
    pub const fn resolve(self, logical_size: f32) -> Self {
        match self {
            Self::Automatic => {
                if logical_size.is_finite() && logical_size >= 48.0 {
                    Self::Msdf
                } else {
                    Self::Coverage
                }
            }
            mode => mode,
        }
    }
}

impl Default for TextStyle {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl TextStyle {
    /// The initial values: 14 px, line height 1.3, white, wrapping, clipped.
    pub const DEFAULT: Self = Self {
        font: None,
        size: 14.0,
        line_height: 1.3,
        color: Color::WHITE,
        align: TextAlign::Start,
        wrap: TextWrap::Wrap,
        overflow: TextOverflow::Clip,
        max_lines: 0,
        glyph_mode: GlyphMode::Automatic,
    };

    /// Sets [`font`](Self::font).
    #[must_use]
    pub const fn with_font(mut self, font: FontId) -> Self {
        self.font = Some(font);
        self
    }

    /// Sets [`size`](Self::size).
    #[must_use]
    pub const fn with_size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }

    /// Sets [`line_height`](Self::line_height).
    #[must_use]
    pub const fn with_line_height(mut self, line_height: f32) -> Self {
        self.line_height = line_height;
        self
    }

    /// Sets [`color`](Self::color).
    #[must_use]
    pub const fn with_color(mut self, color: Color) -> Self {
        self.color = color;
        self
    }

    /// Sets [`align`](Self::align).
    #[must_use]
    pub const fn with_align(mut self, align: TextAlign) -> Self {
        self.align = align;
        self
    }

    /// Sets [`wrap`](Self::wrap).
    #[must_use]
    pub const fn with_wrap(mut self, wrap: TextWrap) -> Self {
        self.wrap = wrap;
        self
    }

    /// Sets [`overflow`](Self::overflow).
    #[must_use]
    pub const fn with_overflow(mut self, overflow: TextOverflow) -> Self {
        self.overflow = overflow;
        self
    }

    /// Sets [`max_lines`](Self::max_lines).
    #[must_use]
    pub const fn with_max_lines(mut self, max_lines: u32) -> Self {
        self.max_lines = max_lines;
        self
    }

    /// Sets [`glyph_mode`](Self::glyph_mode).
    #[must_use]
    pub const fn with_glyph_mode(mut self, glyph_mode: GlyphMode) -> Self {
        self.glyph_mode = glyph_mode;
        self
    }

    /// Whether two styles shape and break text the same way (everything but the color).
    #[must_use]
    pub fn same_layout(&self, other: &Self) -> bool {
        self.font == other.font
            && self.size.to_bits() == other.size.to_bits()
            && self.line_height.to_bits() == other.line_height.to_bits()
            && self.align == other.align
            && self.wrap == other.wrap
            && self.overflow == other.overflow
            && self.max_lines == other.max_lines
            && self.glyph_mode == other.glyph_mode
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::length::{pct, px};

    #[test]
    fn dimension_resolves_percentages_only_with_a_reference() {
        let cx = LengthContext::new(0.0, 16.0, 16.0, (800.0, 600.0));
        assert_eq!(
            Dimension::from(pct(50.0)).resolve(Some(200.0), &cx),
            Some(100.0)
        );
        assert_eq!(Dimension::from(pct(50.0)).resolve(None, &cx), None);
        assert_eq!(Dimension::from(px(7.0)).resolve(None, &cx), Some(7.0));
        assert_eq!(Dimension::Auto.resolve(Some(1.0), &cx), None);
    }

    #[test]
    fn same_layout_ignores_color() {
        let a = TextStyle::default();
        let b = a.with_color(Color::rgb(1, 2, 3));
        assert!(a.same_layout(&b));
        assert!(!a.same_layout(&a.with_size(20.0)));
    }
}
