//! Draw lists: what painting a node produces (`docs/architecture.md` §10, DECISIONS.md #23, #59).
//!
//! A [`DrawList`] holds primitives in a node's **local physical pixels** (the node's snapped
//! top-left corner is the origin): rounded rectangles with borders, images, 9-slice images,
//! glyph runs (quads into an atlas page), convex polygons and polylines. The paint crate
//! tessellates it into triangles once; when the node only moves, its triangles are translated,
//! not rebuilt. Primitives recorded after [`DrawList::children`] are drawn over the node's
//! children (scroll bars, focus rings).
//!
//! ```
//! use pragma_ui_core::color::Color;
//! use pragma_ui_core::draw::{DrawCmd, DrawList};
//! use pragma_ui_core::geometry::{Corners, Rect, Vec2};
//!
//! let mut list = DrawList::new();
//! list.rect(Rect::new(Vec2::ZERO, Vec2::new(100.0, 30.0)), Corners::all(4.0), Color::BLACK, None);
//! list.children();
//! list.polygon(&[Vec2::new(0.0, 0.0), Vec2::new(8.0, 4.0), Vec2::new(0.0, 8.0)], Color::WHITE);
//! assert_eq!(list.commands().len(), 2);
//! assert_eq!(list.children_at(), Some(1));
//! assert!(matches!(list.commands()[1], DrawCmd::Polygon { .. }));
//! ```

use core::ops::Range;

use crate::color::Color;
use crate::geometry::{Corners, Edges, Rect, Size, Vec2};
use crate::id::ImageId;
use crate::texture::ExternalTexture;

/// A border drawn inside a rectangle's edge.
///
/// ```
/// use pragma_ui_core::color::Color;
/// use pragma_ui_core::draw::Border;
///
/// let b = Border::uniform(1.0, Color::WHITE);
/// assert_eq!(b.widths.left, 1.0);
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct Border {
    /// Widths per side.
    pub widths: Edges<f32>,
    /// The color.
    pub color: Color,
}

impl Border {
    /// A border with every side `width` wide.
    #[must_use]
    pub const fn uniform(width: f32, color: Color) -> Self {
        Self {
            widths: Edges::all(width),
            color,
        }
    }

    /// A border with per-side widths.
    #[must_use]
    pub const fn new(widths: Edges<f32>, color: Color) -> Self {
        Self { widths, color }
    }
}

/// Direction of a linear gradient.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum GradientAxis {
    /// Left to right.
    #[default]
    Horizontal,
    /// Top to bottom.
    Vertical,
}

/// One textured quad of a glyph run: its rectangle and its texture coordinates (normalized).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
#[non_exhaustive]
pub struct GlyphQuad {
    /// Where the glyph's bitmap goes, in local physical pixels.
    pub rect: Rect,
    /// Its texture coordinates in the atlas page, `0..=1`.
    pub uv: Rect,
}

impl GlyphQuad {
    /// A quad from its parts.
    #[must_use]
    pub const fn new(rect: Rect, uv: Rect) -> Self {
        Self { rect, uv }
    }
}

/// A draw primitive. `#[non_exhaustive]`: shadows, gradients and custom meshes join in roadmap
/// M2 (DECISIONS.md #55).
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum DrawCmd {
    /// A rectangle with rounded corners, filled, with an optional border inside its edge.
    Rect {
        /// The outer edge.
        rect: Rect,
        /// Corner radii.
        radii: Corners<f32>,
        /// The fill (transparent for none).
        fill: Color,
        /// The border.
        border: Option<Border>,
    },
    /// Two-color linear gradient.
    LinearGradient {
        /// The destination rectangle.
        rect: Rect,
        /// Start color.
        start: Color,
        /// End color.
        end: Color,
        /// Gradient direction.
        axis: GradientAxis,
    },
    /// A feathered blurred shadow behind a rounded rectangle.
    Shadow {
        /// The shadowed rectangle.
        rect: Rect,
        /// Corner radii.
        radii: Corners<f32>,
        /// Shadow color.
        color: Color,
        /// Pixel offset.
        offset: Vec2,
        /// Feather radius.
        blur: f32,
    },
    /// An image stretched over a rectangle.
    Image {
        /// The destination.
        rect: Rect,
        /// The image.
        image: ImageId,
        /// The source part in normalized coordinates.
        uv: Rect,
        /// Multiplied with the image.
        tint: Color,
    },
    /// An external texture (a renderer's view) stretched over a rectangle (DECISIONS.md #64).
    External {
        /// The destination.
        rect: Rect,
        /// The texture.
        texture: ExternalTexture,
        /// The source part in normalized coordinates.
        uv: Rect,
        /// Multiplied with the texture.
        tint: Color,
    },
    /// An image cut into nine parts: corners keep their size, edges stretch along one axis, the
    /// center stretches on both.
    NineSlice {
        /// The destination.
        rect: Rect,
        /// The image.
        image: ImageId,
        /// The image's size in pixels.
        image_size: Size,
        /// The source insets in image pixels.
        insets: Edges<f32>,
        /// Destination pixels per source pixel for the borders.
        scale: f32,
        /// Multiplied with the image.
        tint: Color,
    },
    /// Glyph quads into one coverage atlas page.
    Glyphs {
        /// The atlas page.
        page: u32,
        /// The text color.
        color: Color,
        /// The quads, in [`DrawList::quads`].
        quads: Range<u32>,
    },
    /// MSDF glyph quads into one RGBA atlas page.
    MsdfGlyphs {
        /// The atlas page.
        page: u32,
        /// The text color.
        color: Color,
        /// The quads, in [`DrawList::quads`].
        quads: Range<u32>,
    },
    /// A convex polygon, filled with anti-aliased edges.
    Polygon {
        /// The points, in [`DrawList::points`], in either winding.
        points: Range<u32>,
        /// The fill.
        color: Color,
    },
    /// A stroked line through points.
    Polyline {
        /// The points, in [`DrawList::points`].
        points: Range<u32>,
        /// The stroke width.
        width: f32,
        /// The color.
        color: Color,
        /// Whether the last point connects to the first.
        closed: bool,
    },
}

/// The primitives of one node, in local physical pixels.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DrawList {
    cmds: Vec<DrawCmd>,
    quads: Vec<GlyphQuad>,
    points: Vec<Vec2>,
    children_at: Option<usize>,
}

fn range(start: usize, end: usize) -> Range<u32> {
    let s = u32::try_from(start).unwrap_or(u32::MAX);
    let e = u32::try_from(end).unwrap_or(u32::MAX);
    s..e
}

impl DrawList {
    /// An empty list.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            cmds: Vec::new(),
            quads: Vec::new(),
            points: Vec::new(),
            children_at: None,
        }
    }

    /// Removes everything, keeping the memory.
    pub fn clear(&mut self) {
        self.cmds.clear();
        self.quads.clear();
        self.points.clear();
        self.children_at = None;
    }

    /// Whether nothing is drawn.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.cmds.is_empty()
    }

    /// The commands in painter's order.
    #[must_use]
    pub fn commands(&self) -> &[DrawCmd] {
        &self.cmds
    }

    /// The glyph quads that [`DrawCmd::Glyphs`] ranges index.
    #[must_use]
    pub fn quads(&self) -> &[GlyphQuad] {
        &self.quads
    }

    /// The points that polygons and polylines index.
    #[must_use]
    pub fn points(&self) -> &[Vec2] {
        &self.points
    }

    /// The command index where the node's children are drawn; commands from it on cover them.
    #[must_use]
    pub const fn children_at(&self) -> Option<usize> {
        self.children_at
    }

    /// Marks the place of the children: later commands are drawn over them.
    pub fn children(&mut self) {
        self.children_at = Some(self.cmds.len());
    }

    /// Appends a command.
    pub fn push(&mut self, cmd: DrawCmd) {
        self.cmds.push(cmd);
    }

    /// A rounded rectangle; skipped when invisible.
    pub fn rect(&mut self, rect: Rect, radii: Corners<f32>, fill: Color, border: Option<Border>) {
        let border = border.filter(|b| b.color.a > 0);
        if fill.a == 0 && border.is_none() {
            return;
        }
        self.cmds.push(DrawCmd::Rect {
            rect,
            radii,
            fill,
            border,
        });
    }

    /// Appends a two-color linear gradient.
    pub fn linear_gradient(&mut self, rect: Rect, start: Color, end: Color, axis: GradientAxis) {
        if rect.width() > 0.0 && rect.height() > 0.0 && (start.a > 0 || end.a > 0) {
            self.cmds.push(DrawCmd::LinearGradient {
                rect,
                start,
                end,
                axis,
            });
        }
    }

    /// Appends a feathered shadow.
    pub fn shadow(
        &mut self,
        rect: Rect,
        radii: Corners<f32>,
        color: Color,
        offset: Vec2,
        blur: f32,
    ) {
        if rect.width() > 0.0
            && rect.height() > 0.0
            && color.a > 0
            && blur.is_finite()
            && blur >= 0.0
        {
            self.cmds.push(DrawCmd::Shadow {
                rect,
                radii,
                color,
                offset,
                blur,
            });
        }
    }

    /// An image over a rectangle.
    pub fn image(&mut self, rect: Rect, image: ImageId, tint: Color) {
        self.cmds.push(DrawCmd::Image {
            rect,
            image,
            uv: Rect::new(Vec2::ZERO, Vec2::ONE),
            tint,
        });
    }

    /// An external texture over a rectangle.
    pub fn external(&mut self, rect: Rect, texture: ExternalTexture, tint: Color) {
        self.cmds.push(DrawCmd::External {
            rect,
            texture,
            uv: Rect::new(Vec2::ZERO, Vec2::ONE),
            tint,
        });
    }

    /// A 9-slice image.
    pub fn nine_slice(
        &mut self,
        rect: Rect,
        image: ImageId,
        image_size: Size,
        insets: Edges<f32>,
        scale: f32,
        tint: Color,
    ) {
        self.cmds.push(DrawCmd::NineSlice {
            rect,
            image,
            image_size,
            insets,
            scale,
            tint,
        });
    }

    /// A run of glyph quads on one atlas page.
    pub fn glyphs(&mut self, page: u32, color: Color, quads: impl IntoIterator<Item = GlyphQuad>) {
        let start = self.quads.len();
        self.quads.extend(quads);
        let end = self.quads.len();
        if end > start {
            self.cmds.push(DrawCmd::Glyphs {
                page,
                color,
                quads: range(start, end),
            });
        }
    }

    /// A run of MSDF glyph quads on one RGBA atlas page.
    pub fn msdf_glyphs(
        &mut self,
        page: u32,
        color: Color,
        quads: impl IntoIterator<Item = GlyphQuad>,
    ) {
        let start = self.quads.len();
        self.quads.extend(quads);
        let end = self.quads.len();
        if end > start {
            self.cmds.push(DrawCmd::MsdfGlyphs {
                page,
                color,
                quads: range(start, end),
            });
        }
    }

    /// A filled convex polygon.
    pub fn polygon(&mut self, points: &[Vec2], color: Color) {
        if points.len() < 3 || color.a == 0 {
            return;
        }
        let start = self.points.len();
        self.points.extend_from_slice(points);
        self.cmds.push(DrawCmd::Polygon {
            points: range(start, self.points.len()),
            color,
        });
    }

    /// A stroked polyline.
    pub fn polyline(&mut self, points: &[Vec2], width: f32, color: Color, closed: bool) {
        if points.len() < 2 || color.a == 0 || width.is_nan() || width <= 0.0 {
            return;
        }
        let start = self.points.len();
        self.points.extend_from_slice(points);
        self.cmds.push(DrawCmd::Polyline {
            points: range(start, self.points.len()),
            width,
            color,
            closed,
        });
    }
}
