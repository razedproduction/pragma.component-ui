//! Tessellation of draw lists with feathered anti-aliasing.

use core::f32::consts::{FRAC_PI_2, PI};
use core::ops::Range;

use pragma_ui_core::color::Color;
use pragma_ui_core::draw::{Border, DrawCmd, DrawList, GlyphQuad, GradientAxis};
use pragma_ui_core::geometry::{Corners, Edges, Rect, Size, Vec2};
use pragma_ui_core::id::ImageId;
use pragma_ui_core::mesh::{BatchKind, TextureRef, UiVertex};

/// The width of the anti-aliasing ramp in physical pixels.
const FEATHER: f32 = 1.0;
/// The most segments one rounded corner gets.
const MAX_CORNER_SEGMENTS: u32 = 32;

/// A run of a node's indices with one texture and kind.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct LocalBatch {
    /// The texture (`None` for solid geometry only).
    pub texture: TextureRef,
    /// The kind.
    pub kind: BatchKind,
    /// The range in [`NodeMesh::indices`].
    pub indices: Range<u32>,
    /// Drawn over the node's children.
    pub over_children: bool,
}

/// The tessellated draw list of one node, in its local physical pixels.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NodeMesh {
    vertices: Vec<UiVertex>,
    indices: Vec<u32>,
    batches: Vec<LocalBatch>,
    bounds: Option<Rect>,
    over_children: bool,
}

impl NodeMesh {
    /// An empty mesh.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            vertices: Vec::new(),
            indices: Vec::new(),
            batches: Vec::new(),
            bounds: None,
            over_children: false,
        }
    }

    /// Removes everything, keeping the memory.
    pub fn clear(&mut self) {
        self.vertices.clear();
        self.indices.clear();
        self.batches.clear();
        self.bounds = None;
        self.over_children = false;
    }

    /// The vertices.
    #[must_use]
    pub fn vertices(&self) -> &[UiVertex] {
        &self.vertices
    }

    /// The indices, local to [`vertices`](Self::vertices).
    #[must_use]
    pub fn indices(&self) -> &[u32] {
        &self.indices
    }

    /// The batches in order.
    #[must_use]
    pub fn batches(&self) -> &[LocalBatch] {
        &self.batches
    }

    /// The bounding box of every vertex, if any.
    #[must_use]
    pub const fn bounds(&self) -> Option<Rect> {
        self.bounds
    }

    /// Whether there is nothing to draw.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.indices.is_empty()
    }

    fn begin(&mut self, texture: TextureRef, kind: BatchKind) {
        let at = u32::try_from(self.indices.len()).unwrap_or(u32::MAX);
        let over = self.over_children;
        if let Some(last) = self.batches.last_mut()
            && last.over_children == over
            && last.texture == texture
        {
            return;
        }
        self.batches.push(LocalBatch {
            texture,
            kind,
            indices: at..at,
            over_children: over,
        });
    }

    fn end(&mut self) {
        let end = u32::try_from(self.indices.len()).unwrap_or(u32::MAX);
        if let Some(last) = self.batches.last_mut() {
            last.indices.end = end;
        }
    }

    fn vertex(&mut self, p: Vec2, uv: Vec2, color: [u8; 4], kind: u8) -> u32 {
        let i = u32::try_from(self.vertices.len()).unwrap_or(u32::MAX);
        let r = Rect::new(p, p);
        self.bounds = Some(self.bounds.map_or(r, |b| b.union(r)));
        self.vertices
            .push(UiVertex::new(p.into(), uv.into(), color, kind));
        i
    }

    fn tri(&mut self, a: u32, b: u32, c: u32) {
        self.indices.extend_from_slice(&[a, b, c]);
    }

    fn quad(&mut self, a: u32, b: u32, c: u32, d: u32) {
        self.indices.extend_from_slice(&[a, b, c, a, c, d]);
    }
}

/// Tessellates a draw list into `out` (cleared first). `tolerance` is the largest distance in
/// physical pixels between a rounded corner and its polygon.
pub fn tessellate(list: &DrawList, tolerance: f32, out: &mut NodeMesh) {
    out.clear();
    let tolerance = if tolerance.is_finite() && tolerance > 0.01 {
        tolerance
    } else {
        0.25
    };
    let mut scratch = Scratch::default();
    for (i, cmd) in list.commands().iter().enumerate() {
        out.over_children = list.children_at().is_some_and(|at| i >= at);
        match cmd {
            DrawCmd::Rect {
                rect,
                radii,
                fill,
                border,
            } => rounded_rect(out, &mut scratch, *rect, *radii, *fill, *border, tolerance),
            DrawCmd::LinearGradient {
                rect,
                start,
                end,
                axis,
            } => linear_gradient(out, *rect, *start, *end, *axis),
            DrawCmd::Shadow {
                rect,
                radii,
                color,
                offset,
                blur,
            } => shadow(
                out,
                &mut scratch,
                *rect,
                *radii,
                *color,
                *offset,
                *blur,
                tolerance,
            ),
            DrawCmd::Image {
                rect,
                image,
                uv,
                tint,
            } => image_quad(out, *rect, *uv, TextureRef::Image(*image), *tint),
            DrawCmd::External {
                rect,
                texture,
                uv,
                tint,
            } => image_quad(out, *rect, *uv, TextureRef::External(*texture), *tint),
            DrawCmd::NineSlice {
                rect,
                image,
                image_size,
                insets,
                scale,
                tint,
            } => nine_slice(out, *rect, *image, *image_size, *insets, *scale, *tint),
            DrawCmd::Glyphs { page, color, quads } => {
                let quads = list
                    .quads()
                    .get(quads.start as usize..quads.end as usize)
                    .unwrap_or_default();
                glyphs(out, *page, *color, quads);
            }
            DrawCmd::MsdfGlyphs { page, color, quads } => {
                let quads = list
                    .quads()
                    .get(quads.start as usize..quads.end as usize)
                    .unwrap_or_default();
                msdf_glyphs(out, *page, *color, quads);
            }
            DrawCmd::Polygon { points, color } => {
                let pts = list
                    .points()
                    .get(points.start as usize..points.end as usize)
                    .unwrap_or_default();
                out.begin(TextureRef::None, BatchKind::Solid);
                fill_convex(out, &mut scratch.normals, pts, color.to_premultiplied());
                out.end();
            }
            DrawCmd::Polyline {
                points,
                width,
                color,
                closed,
            } => {
                let pts = list
                    .points()
                    .get(points.start as usize..points.end as usize)
                    .unwrap_or_default();
                out.begin(TextureRef::None, BatchKind::Solid);
                polyline(out, &mut scratch.normals, pts, *width, *color, *closed);
                out.end();
            }
            _ => {}
        }
    }
    // Drop batches that ended up empty.
    out.batches.retain(|b| !b.indices.is_empty());
}

#[derive(Default)]
struct Scratch {
    outer: Vec<Vec2>,
    inner: Vec<Vec2>,
    normals: Vec<Vec2>,
    normals2: Vec<Vec2>,
}

fn sane(r: Rect) -> Option<Rect> {
    let r = r.sanitized();
    (!r.is_empty()).then_some(r)
}

/// The number of segments of a quarter circle of radius `r` within `tolerance`.
fn segments(r: f32, tolerance: f32) -> u32 {
    if r <= tolerance {
        return 1;
    }
    let step = 2.0 * libm::acosf((1.0 - tolerance / r).clamp(-1.0, 1.0));
    if step.is_nan() || step <= 0.0 {
        return MAX_CORNER_SEGMENTS;
    }
    let n = libm::ceilf(FRAC_PI_2 / step);
    // `n` is a small positive whole number here.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let n = n as u32;
    n.clamp(1, MAX_CORNER_SEGMENTS)
}

/// A rounded rectangle's outline, clockwise on screen, with `counts[i]` segments per corner.
fn rounded_path(out: &mut Vec<Vec2>, r: Rect, radii: Corners<f32>, counts: [u32; 4]) {
    out.clear();
    let corners = [
        (
            Vec2::new(r.min.x + radii.top_left, r.min.y + radii.top_left),
            radii.top_left,
            PI,
        ),
        (
            Vec2::new(r.max.x - radii.top_right, r.min.y + radii.top_right),
            radii.top_right,
            PI * 1.5,
        ),
        (
            Vec2::new(r.max.x - radii.bottom_right, r.max.y - radii.bottom_right),
            radii.bottom_right,
            0.0,
        ),
        (
            Vec2::new(r.min.x + radii.bottom_left, r.max.y - radii.bottom_left),
            radii.bottom_left,
            FRAC_PI_2,
        ),
    ];
    for ((center, radius, start), n) in corners.into_iter().zip(counts) {
        for k in 0..=n {
            #[allow(clippy::cast_precision_loss)]
            let t = start + FRAC_PI_2 * (k as f32) / (n as f32);
            out.push(Vec2::new(
                center.x + radius * libm::cosf(t),
                center.y + radius * libm::sinf(t),
            ));
        }
    }
}

fn clamp_radii(r: Rect, radii: Corners<f32>) -> Corners<f32> {
    let max = (r.width().min(r.height()) / 2.0).max(0.0);
    radii.map(|v| {
        if v.is_finite() {
            v.clamp(0.0, max)
        } else {
            0.0
        }
    })
}

/// Outward unit normals at each point of a closed path (miter-scaled), into `normals`.
fn path_normals(normals: &mut Vec<Vec2>, pts: &[Vec2]) {
    normals.clear();
    let n = pts.len();
    if n < 2 {
        normals.resize(n, Vec2::ZERO);
        return;
    }
    // Orientation from the signed area.
    let mut area = 0.0_f32;
    for i in 0..n {
        let a = pts.get(i).copied().unwrap_or_default();
        let b = pts.get((i + 1) % n).copied().unwrap_or_default();
        area += a.x * b.y - b.x * a.y;
    }
    let sign = if area >= 0.0 { 1.0 } else { -1.0 };
    let edge_normal = |a: Vec2, b: Vec2| {
        let d = b - a;
        let len = d.length();
        if len > 1e-2 {
            Vec2::new(d.y, -d.x) * (sign / len)
        } else {
            Vec2::ZERO
        }
    };
    for i in 0..n {
        let cur = pts.get(i).copied().unwrap_or_default();
        // The nearest distinct neighbours: repeated points (a corner of radius 0) share the
        // corner's miter.
        let distinct = |step: usize| {
            (1..n)
                .map(|k| pts.get((i + k * step) % n).copied().unwrap_or_default())
                .find(|p| (*p - cur).dot(*p - cur) > 1e-4)
                .unwrap_or(cur)
        };
        let prev = distinct(n - 1);
        let next = distinct(1);
        let mut n0 = edge_normal(prev, cur);
        let mut n1 = edge_normal(cur, next);
        if n0 == Vec2::ZERO {
            n0 = n1;
        }
        if n1 == Vec2::ZERO {
            n1 = n0;
        }
        normals.push(miter(n0, n1));
    }
}

fn miter(n0: Vec2, n1: Vec2) -> Vec2 {
    let sum = n0 + n1;
    let len2 = sum.dot(sum);
    if len2 < 1e-12 {
        return n0;
    }
    // Scale so that the offset edges stay `1` away; capped for sharp angles.
    let m = sum * (2.0 / len2);
    let l = m.length();
    if l > 2.0 { m * (2.0 / l) } else { m }
}

const CLEAR: [u8; 4] = [0, 0, 0, 0];

/// A filled convex polygon with a feathered edge.
fn fill_convex(out: &mut NodeMesh, normals: &mut Vec<Vec2>, pts: &[Vec2], color: [u8; 4]) {
    let n = pts.len();
    if n < 3 || color[3] == 0 {
        return;
    }
    path_normals(normals, pts);
    let half = FEATHER / 2.0;
    let base = u32::try_from(out.vertices.len()).unwrap_or(u32::MAX);
    for (p, nrm) in pts.iter().zip(normals.iter()) {
        out.vertex(*p - *nrm * half, Vec2::ZERO, color, UiVertex::SOLID);
        out.vertex(*p + *nrm * half, Vec2::ZERO, CLEAR, UiVertex::SOLID);
    }
    let n32 = u32::try_from(n).unwrap_or(u32::MAX);
    for i in 2..n32 {
        out.tri(base, base + 2 * (i - 1), base + 2 * i);
    }
    for i in 0..n32 {
        let j = (i + 1) % n32;
        out.quad(
            base + 2 * i,
            base + 2 * i + 1,
            base + 2 * j + 1,
            base + 2 * j,
        );
    }
}

/// A ring between two closed paths of the same length, feathered on both edges.
fn ring(out: &mut NodeMesh, s: &mut Scratch, color: [u8; 4]) {
    let n = s.outer.len();
    if n < 3 || s.inner.len() != n || color[3] == 0 {
        return;
    }
    path_normals(&mut s.normals, &s.outer);
    path_normals(&mut s.normals2, &s.inner);
    let half = FEATHER / 2.0;
    let base = u32::try_from(out.vertices.len()).unwrap_or(u32::MAX);
    for k in 0..n {
        let (Some(&o), Some(&on), Some(&i), Some(&inn)) = (
            s.outer.get(k),
            s.normals.get(k),
            s.inner.get(k),
            s.normals2.get(k),
        ) else {
            return;
        };
        out.vertex(o + on * half, Vec2::ZERO, CLEAR, UiVertex::SOLID);
        out.vertex(o - on * half, Vec2::ZERO, color, UiVertex::SOLID);
        out.vertex(i + inn * half, Vec2::ZERO, color, UiVertex::SOLID);
        out.vertex(i - inn * half, Vec2::ZERO, CLEAR, UiVertex::SOLID);
    }
    let n32 = u32::try_from(n).unwrap_or(u32::MAX);
    for k in 0..n32 {
        let a = base + 4 * k;
        let b = base + 4 * ((k + 1) % n32);
        out.quad(a, a + 1, b + 1, b);
        out.quad(a + 1, a + 2, b + 2, b + 1);
        out.quad(a + 2, a + 3, b + 3, b + 2);
    }
}

fn rounded_rect(
    out: &mut NodeMesh,
    s: &mut Scratch,
    rect: Rect,
    radii: Corners<f32>,
    fill: Color,
    border: Option<Border>,
    tolerance: f32,
) {
    let Some(rect) = sane(rect) else { return };
    let radii = clamp_radii(rect, radii);
    let counts = [
        segments(radii.top_left, tolerance),
        segments(radii.top_right, tolerance),
        segments(radii.bottom_right, tolerance),
        segments(radii.bottom_left, tolerance),
    ];
    out.begin(TextureRef::None, BatchKind::Solid);
    if fill.a > 0 {
        rounded_path(&mut s.outer, rect, radii, counts);
        let pts = core::mem::take(&mut s.outer);
        fill_convex(out, &mut s.normals, &pts, fill.to_premultiplied());
        s.outer = pts;
    }
    if let Some(b) = border {
        let w = b
            .widths
            .map(|v| if v.is_finite() { v.max(0.0) } else { 0.0 });
        if w.top + w.right + w.bottom + w.left > 0.0 {
            let inner_rect = rect.inset(w).sanitized();
            let inner_radii = Corners::new(
                (radii.top_left - w.left.max(w.top)).max(0.0),
                (radii.top_right - w.right.max(w.top)).max(0.0),
                (radii.bottom_right - w.right.max(w.bottom)).max(0.0),
                (radii.bottom_left - w.left.max(w.bottom)).max(0.0),
            );
            rounded_path(&mut s.outer, rect, radii, counts);
            rounded_path(
                &mut s.inner,
                inner_rect,
                clamp_radii(inner_rect, inner_radii),
                counts,
            );
            ring(out, s, b.color.to_premultiplied());
        }
    }
    out.end();
}

fn linear_gradient(out: &mut NodeMesh, rect: Rect, start: Color, end: Color, axis: GradientAxis) {
    let Some(rect) = sane(rect) else {
        return;
    };
    out.begin(TextureRef::None, BatchKind::Solid);
    let start = start.to_premultiplied();
    let end = end.to_premultiplied();
    let top_left = match axis {
        GradientAxis::Horizontal => start,
        GradientAxis::Vertical => start,
        _ => start,
    };
    let top_right = match axis {
        GradientAxis::Horizontal => end,
        GradientAxis::Vertical => start,
        _ => start,
    };
    let bottom_right = end;
    let bottom_left = match axis {
        GradientAxis::Horizontal => start,
        GradientAxis::Vertical => end,
        _ => start,
    };
    let a = out.vertex(rect.min, Vec2::ZERO, top_left, UiVertex::SOLID);
    let b = out.vertex(
        Vec2::new(rect.max.x, rect.min.y),
        Vec2::ZERO,
        top_right,
        UiVertex::SOLID,
    );
    let c = out.vertex(rect.max, Vec2::ZERO, bottom_right, UiVertex::SOLID);
    let d = out.vertex(
        Vec2::new(rect.min.x, rect.max.y),
        Vec2::ZERO,
        bottom_left,
        UiVertex::SOLID,
    );
    out.quad(a, b, c, d);
    out.end();
}

#[allow(clippy::too_many_arguments)]
fn shadow(
    out: &mut NodeMesh,
    scratch: &mut Scratch,
    rect: Rect,
    radii: Corners<f32>,
    color: Color,
    offset: Vec2,
    blur: f32,
    tolerance: f32,
) {
    let Some(rect) = sane(rect) else {
        return;
    };
    let offset = Vec2::new(
        if offset.x.is_finite() { offset.x } else { 0.0 },
        if offset.y.is_finite() { offset.y } else { 0.0 },
    );
    let blur = if blur.is_finite() { blur.max(0.0) } else { 0.0 };
    let steps = if blur <= 0.0 {
        1_u32
    } else {
        libm::ceilf(blur).clamp(1.0, 16.0) as u32
    };
    for i in 1..=steps {
        let t = i as f32 / steps as f32;
        let expansion = blur * t;
        let alpha =
            libm::roundf(f32::from(color.a) * (1.0 - t) / t.max(1.0)).clamp(0.0, 255.0) as u8;
        let expansion_vec = Vec2::new(expansion, expansion);
        let expanded = Rect::new(
            rect.min - expansion_vec + offset,
            rect.max + expansion_vec + offset,
        );
        let expanded_radii = Corners::all(
            radii
                .top_left
                .max(radii.top_right)
                .max(radii.bottom_right)
                .max(radii.bottom_left)
                + expansion,
        );
        let layer = Color::rgba(color.r, color.g, color.b, alpha);
        rounded_rect(
            out,
            scratch,
            expanded,
            expanded_radii,
            layer,
            None,
            tolerance,
        );
    }
}

fn textured_quad(out: &mut NodeMesh, r: Rect, uv: Rect, color: [u8; 4], kind: u8) {
    let a = out.vertex(r.min, uv.min, color, kind);
    let b = out.vertex(
        Vec2::new(r.max.x, r.min.y),
        Vec2::new(uv.max.x, uv.min.y),
        color,
        kind,
    );
    let c = out.vertex(r.max, uv.max, color, kind);
    let d = out.vertex(
        Vec2::new(r.min.x, r.max.y),
        Vec2::new(uv.min.x, uv.max.y),
        color,
        kind,
    );
    out.quad(a, b, c, d);
}

fn image_quad(out: &mut NodeMesh, rect: Rect, uv: Rect, texture: TextureRef, tint: Color) {
    let Some(rect) = sane(rect) else { return };
    if tint.a == 0 {
        return;
    }
    out.begin(texture, BatchKind::Image);
    textured_quad(
        out,
        rect,
        uv.sanitized(),
        tint.to_premultiplied(),
        UiVertex::IMAGE,
    );
    out.end();
}

fn nine_slice(
    out: &mut NodeMesh,
    rect: Rect,
    image: ImageId,
    size: Size,
    insets: Edges<f32>,
    scale: f32,
    tint: Color,
) {
    let Some(rect) = sane(rect) else { return };
    let size = size.sanitized();
    if size.width <= 0.0 || size.height <= 0.0 || tint.a == 0 {
        return;
    }
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let ins = insets.map(|v| if v.is_finite() { v.max(0.0) } else { 0.0 });
    // Destination borders, shrunk together if the rectangle is too small for them.
    let fit = |a: f32, b: f32, room: f32| {
        let total = (a + b) * scale;
        if total > room && total > 0.0 {
            (a * scale * room / total, b * scale * room / total)
        } else {
            (a * scale, b * scale)
        }
    };
    let (dl, dr) = fit(ins.left, ins.right, rect.width());
    let (dt, db) = fit(ins.top, ins.bottom, rect.height());
    let xs = [rect.min.x, rect.min.x + dl, rect.max.x - dr, rect.max.x];
    let ys = [rect.min.y, rect.min.y + dt, rect.max.y - db, rect.max.y];
    let us = [
        0.0,
        ins.left / size.width,
        1.0 - ins.right / size.width,
        1.0,
    ];
    let vs = [
        0.0,
        ins.top / size.height,
        1.0 - ins.bottom / size.height,
        1.0,
    ];
    let color = tint.to_premultiplied();
    out.begin(TextureRef::Image(image), BatchKind::Image);
    for row in 0..3 {
        for col in 0..3 {
            let (Some(&x0), Some(&x1), Some(&y0), Some(&y1)) =
                (xs.get(col), xs.get(col + 1), ys.get(row), ys.get(row + 1))
            else {
                continue;
            };
            if x1 <= x0 || y1 <= y0 {
                continue;
            }
            let (Some(&u0), Some(&u1), Some(&v0), Some(&v1)) =
                (us.get(col), us.get(col + 1), vs.get(row), vs.get(row + 1))
            else {
                continue;
            };
            textured_quad(
                out,
                Rect::new(Vec2::new(x0, y0), Vec2::new(x1, y1)),
                Rect::new(Vec2::new(u0, v0), Vec2::new(u1, v1)),
                color,
                UiVertex::IMAGE,
            );
        }
    }
    out.end();
}

fn glyphs(out: &mut NodeMesh, page: u32, color: Color, quads: &[GlyphQuad]) {
    if quads.is_empty() || color.a == 0 {
        return;
    }
    let color = color.to_premultiplied();
    out.begin(TextureRef::Atlas(page), BatchKind::CoverageText);
    for q in quads {
        if let Some(r) = sane(q.rect) {
            textured_quad(out, r, q.uv, color, UiVertex::COVERAGE);
        }
    }
    out.end();
}

fn msdf_glyphs(out: &mut NodeMesh, page: u32, color: Color, quads: &[GlyphQuad]) {
    if quads.is_empty() || color.a == 0 {
        return;
    }
    let color = color.to_premultiplied();
    out.begin(TextureRef::Atlas(page), BatchKind::Msdf);
    for q in quads {
        if let Some(r) = sane(q.rect) {
            textured_quad(out, r, q.uv, color, UiVertex::IMAGE);
        }
    }
    out.end();
}

fn scale_alpha(c: [u8; 4], f: f32) -> [u8; 4] {
    let f = f.clamp(0.0, 1.0);
    c.map(|v| {
        // In 0..=255 after the clamp.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let s = libm::roundf(f32::from(v) * f) as u8;
        s
    })
}

/// A polyline stroked with miter joins and feathered edges; lines thinner than a pixel fade
/// instead of thinning.
fn polyline(
    out: &mut NodeMesh,
    normals: &mut Vec<Vec2>,
    pts: &[Vec2],
    width: f32,
    color: Color,
    closed: bool,
) {
    let n = pts.len();
    if n < 2 {
        return;
    }
    let (core_half, color) = if width >= FEATHER {
        ((width - FEATHER) / 2.0, color.to_premultiplied())
    } else {
        (0.0, scale_alpha(color.to_premultiplied(), width / FEATHER))
    };
    let half = FEATHER / 2.0;
    normals.clear();
    let seg_normal = |a: Vec2, b: Vec2| {
        let d = b - a;
        let len = d.length();
        if len > 1e-6 {
            Vec2::new(-d.y / len, d.x / len)
        } else {
            Vec2::ZERO
        }
    };
    for i in 0..n {
        let cur = pts.get(i).copied().unwrap_or_default();
        let prev = if i > 0 {
            pts.get(i - 1).copied()
        } else if closed {
            pts.get(n - 1).copied()
        } else {
            None
        };
        let next = if i + 1 < n {
            pts.get(i + 1).copied()
        } else if closed {
            pts.first().copied()
        } else {
            None
        };
        let n0 = prev.map(|p| seg_normal(p, cur));
        let n1 = next.map(|q| seg_normal(cur, q));
        let nrm = match (n0, n1) {
            (Some(a), Some(b)) => miter(a, b),
            (Some(a), None) => a,
            (None, Some(b)) => b,
            (None, None) => Vec2::ZERO,
        };
        normals.push(nrm);
    }
    let base = u32::try_from(out.vertices.len()).unwrap_or(u32::MAX);
    for (p, nrm) in pts.iter().zip(normals.iter()) {
        out.vertex(
            *p + *nrm * (core_half + half),
            Vec2::ZERO,
            CLEAR,
            UiVertex::SOLID,
        );
        out.vertex(
            *p + *nrm * core_half.max(0.0),
            Vec2::ZERO,
            color,
            UiVertex::SOLID,
        );
        out.vertex(
            *p - *nrm * core_half.max(0.0),
            Vec2::ZERO,
            color,
            UiVertex::SOLID,
        );
        out.vertex(
            *p - *nrm * (core_half + half),
            Vec2::ZERO,
            CLEAR,
            UiVertex::SOLID,
        );
    }
    let n32 = u32::try_from(n).unwrap_or(u32::MAX);
    let segs = if closed { n32 } else { n32 - 1 };
    for k in 0..segs {
        let a = base + 4 * k;
        let b = base + 4 * ((k + 1) % n32);
        out.quad(a, a + 1, b + 1, b);
        out.quad(a + 1, a + 2, b + 2, b + 1);
        out.quad(a + 2, a + 3, b + 3, b + 2);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::cast_precision_loss)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    /// The signed area covered by the opaque part of solid triangles, weighted by alpha.
    fn coverage(m: &NodeMesh) -> f32 {
        m.indices()
            .chunks(3)
            .map(|t| {
                let v: Vec<_> = t.iter().map(|&i| m.vertices()[i as usize]).collect();
                let p: Vec<Vec2> = v.iter().map(|v| Vec2::from(v.position)).collect();
                let a = ((p[1].x - p[0].x) * (p[2].y - p[0].y)
                    - (p[2].x - p[0].x) * (p[1].y - p[0].y))
                    .abs()
                    / 2.0;
                let alpha = v.iter().map(|v| f32::from(v.color[3]) / 255.0).sum::<f32>() / 3.0;
                a * alpha
            })
            .sum()
    }

    #[test]
    fn rect_coverage_matches_its_area() {
        let mut list = DrawList::new();
        list.rect(
            Rect::new(Vec2::ZERO, Vec2::new(100.0, 50.0)),
            Corners::all(0.0),
            Color::WHITE,
            None,
        );
        let mut m = NodeMesh::new();
        tessellate(&list, 0.25, &mut m);
        assert!((coverage(&m) - 5000.0).abs() < 1.0, "{}", coverage(&m));
        assert_eq!(m.batches().len(), 1);
    }

    #[test]
    fn gradient_and_shadow_are_tessellated() {
        let mut list = DrawList::new();
        list.linear_gradient(
            Rect::new(Vec2::ZERO, Vec2::new(100.0, 20.0)),
            Color::rgb(255, 0, 0),
            Color::rgb(0, 0, 255),
            GradientAxis::Horizontal,
        );
        list.shadow(
            Rect::new(Vec2::new(10.0, 10.0), Vec2::new(50.0, 30.0)),
            Corners::all(4.0),
            Color::BLACK,
            Vec2::new(2.0, 3.0),
            6.0,
        );
        let mut m = NodeMesh::new();
        tessellate(&list, 0.25, &mut m);
        assert!(!m.is_empty());
        assert!(m.vertices().len() >= 8);
        assert!(m.bounds().is_some());
    }

    #[test]
    fn circle_coverage_within_tolerance() {
        let mut list = DrawList::new();
        list.rect(
            Rect::new(Vec2::ZERO, Vec2::splat(40.0)),
            Corners::all(20.0),
            Color::WHITE,
            None,
        );
        let mut m = NodeMesh::new();
        tessellate(&list, 0.25, &mut m);
        // Within the error bound: the polygon is at most `tolerance` inside the circle.
        let ideal = PI * 400.0;
        let bound = 2.0 * PI * 20.0 * 0.25;
        assert!(
            (coverage(&m) - ideal).abs() < bound,
            "{} vs {ideal}",
            coverage(&m)
        );
    }

    #[test]
    fn batches_split_by_texture_and_children() {
        let mut list = DrawList::new();
        list.rect(
            Rect::new(Vec2::ZERO, Vec2::splat(10.0)),
            Corners::all(0.0),
            Color::WHITE,
            None,
        );
        list.glyphs(
            0,
            Color::WHITE,
            [GlyphQuad::new(
                Rect::new(Vec2::ZERO, Vec2::ONE),
                Rect::new(Vec2::ZERO, Vec2::ONE),
            )],
        );
        list.rect(
            Rect::new(Vec2::ZERO, Vec2::splat(10.0)),
            Corners::all(0.0),
            Color::BLACK,
            None,
        );
        list.glyphs(
            1,
            Color::WHITE,
            [GlyphQuad::new(
                Rect::new(Vec2::ZERO, Vec2::ONE),
                Rect::new(Vec2::ZERO, Vec2::ONE),
            )],
        );
        list.children();
        list.rect(
            Rect::new(Vec2::ZERO, Vec2::splat(10.0)),
            Corners::all(0.0),
            Color::WHITE,
            None,
        );
        let mut m = NodeMesh::new();
        tessellate(&list, 0.25, &mut m);
        let kinds: Vec<_> = m
            .batches()
            .iter()
            .map(|b| (b.texture, b.over_children))
            .collect();
        assert_eq!(
            kinds,
            [
                (TextureRef::None, false),
                (TextureRef::Atlas(0), false),
                (TextureRef::None, false),
                (TextureRef::Atlas(1), false),
                (TextureRef::None, true),
            ]
        );
    }

    proptest! {
        /// Every index names a vertex, triangles are whole, batches tile the index buffer, and
        /// every vertex is finite, whatever the input (NaN, huge radii, zero sizes).
        #[test]
        fn tessellation_invariants(
            x in -1e3_f32..1e3, y in -1e3_f32..1e3, w in -10.0_f32..500.0, h in -10.0_f32..500.0,
            r in prop_oneof![Just(f32::NAN), -5.0_f32..300.0], bw in prop_oneof![Just(f32::INFINITY), 0.0_f32..20.0],
            lw in prop_oneof![Just(0.2_f32), 0.0_f32..10.0],
        ) {
            let mut list = DrawList::new();
            let rect = Rect::new(Vec2::new(x, y), Vec2::new(x + w, y + h));
            list.rect(rect, Corners::all(r), Color::rgba(10, 20, 30, 200), Some(Border::uniform(bw, Color::WHITE)));
            list.polyline(&[Vec2::new(x, y), Vec2::new(x + w, y), Vec2::new(x + w, y + h)], lw, Color::WHITE, false);
            list.polygon(&[Vec2::new(x, y), Vec2::new(x + w, y), Vec2::new(x, y + h)], Color::WHITE);
            list.nine_slice(rect, ImageId::from_parts_for_tests(), Size::new(16.0, 16.0), Edges::all(4.0), 2.0, Color::WHITE);
            let mut m = NodeMesh::new();
            tessellate(&list, 0.25, &mut m);
            prop_assert_eq!(m.indices().len() % 3, 0);
            let nv = m.vertices().len() as u32;
            prop_assert!(m.indices().iter().all(|&i| i < nv));
            prop_assert!(m.vertices().iter().all(|v| v.position.iter().all(|c| c.is_finite())));
            let mut at = 0;
            for b in m.batches() {
                prop_assert!(!b.indices.is_empty());
                prop_assert_eq!(b.indices.start, at);
                at = b.indices.end;
            }
            prop_assert_eq!(at as usize, m.indices().len());
        }
    }

    trait ForTests {
        fn from_parts_for_tests() -> Self;
    }
    impl ForTests for ImageId {
        fn from_parts_for_tests() -> Self {
            use pragma_ui_core::id::UiId;
            ImageId::from_parts(0, 1)
        }
    }
}
