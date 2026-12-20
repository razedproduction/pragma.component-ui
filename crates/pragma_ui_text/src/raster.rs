//! The coverage rasterizer: glyph outlines into anti-aliased `R8` bitmaps (`docs/architecture.md`
//! §9, DECISIONS.md #20).
//!
//! Outlines are flattened into line segments; each segment adds its exact signed area to the
//! cells it crosses (split at pixel rows and columns), and a running sum along each row turns
//! the area into coverage (the non-zero winding rule; overlapping contours saturate at full
//! coverage). The result equals the analytic coverage of the flattened outline, which the tests
//! check against the polygon's area.

use harfrust::GlyphId;
use harfrust::font::glyph::outline::{DrawMemory, DrawOptions, PathSink};

/// The largest glyph bitmap side in pixels: bigger glyphs (huge sizes, hostile outlines) are not
/// rasterized and draw nothing (MSDF text serves large sizes in roadmap M3).
pub const MAX_GLYPH_SIDE: u32 = 512;

/// A rasterized glyph: coverage rows and the bitmap's offset from the pen position on the
/// baseline (`left` to the right, `top` upwards).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct GlyphBitmap {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Horizontal offset of the left edge from the pen.
    pub left: i32,
    /// Vertical offset of the top edge above the baseline.
    pub top: i32,
    /// Coverage, row by row.
    pub data: Vec<u8>,
}

/// An own four-channel signed-distance glyph bitmap (RGB distance channels, alpha coverage).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct MsdfBitmap {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Horizontal offset of the left edge from the pen.
    pub left: i32,
    /// Vertical offset of the top edge above the baseline.
    pub top: i32,
    /// Four bytes per pixel: RGB signed-distance fields and alpha.
    pub data: Vec<u8>,
}

/// Collects an outline as line segments in pixel space (y down, origin at the bitmap's
/// top-left after `finish`).
struct Flattener {
    scale: f32,
    dx: f32,
    lines: Vec<[f32; 4]>,
    start: (f32, f32),
    last: (f32, f32),
    tolerance: f32,
}

impl Flattener {
    fn pt(&self, x: f32, y: f32) -> (f32, f32) {
        (x * self.scale + self.dx, -y * self.scale)
    }

    fn line(&mut self, to: (f32, f32)) {
        if self.lines.len() < 1 << 20 {
            self.lines.push([self.last.0, self.last.1, to.0, to.1]);
        }
        self.last = to;
    }

    fn segments(&self, d: f32) -> u32 {
        // A curve deviates from its chord by at most ~d/4 per halving; pick segments by the
        // control polygon's size against the tolerance.
        let n = libm::ceilf(libm::sqrtf(d / self.tolerance));
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let n = n.clamp(1.0, 64.0) as u32;
        n
    }
}

fn dist(a: (f32, f32), b: (f32, f32)) -> f32 {
    libm::sqrtf((a.0 - b.0) * (a.0 - b.0) + (a.1 - b.1) * (a.1 - b.1))
}

impl PathSink for Flattener {
    fn move_to(&mut self, x: f32, y: f32) {
        let p = self.pt(x, y);
        self.start = p;
        self.last = p;
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let p = self.pt(x, y);
        self.line(p);
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let p0 = self.last;
        let p1 = self.pt(x1, y1);
        let p2 = self.pt(x, y);
        let n = self.segments(dist(p0, p1) + dist(p1, p2));
        for k in 1..=n {
            #[allow(clippy::cast_precision_loss)]
            let t = k as f32 / n as f32;
            let u = 1.0 - t;
            let q = (
                u * u * p0.0 + 2.0 * u * t * p1.0 + t * t * p2.0,
                u * u * p0.1 + 2.0 * u * t * p1.1 + t * t * p2.1,
            );
            self.line(q);
        }
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let p0 = self.last;
        let p1 = self.pt(x1, y1);
        let p2 = self.pt(x2, y2);
        let p3 = self.pt(x, y);
        let n = self.segments(dist(p0, p1) + dist(p1, p2) + dist(p2, p3));
        for k in 1..=n {
            #[allow(clippy::cast_precision_loss)]
            let t = k as f32 / n as f32;
            let u = 1.0 - t;
            let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
            let q = (
                a * p0.0 + b * p1.0 + c * p2.0 + d * p3.0,
                a * p0.1 + b * p1.1 + c * p2.1 + d * p3.1,
            );
            self.line(q);
        }
    }

    fn close(&mut self) {
        let s = self.start;
        if self.last != s {
            self.line(s);
        }
    }
}

/// Rasterizes glyph `glyph` of `font` at `size` pixels per em, with the pen at horizontal
/// subpixel offset `dx` (`0..1`). `None` for an empty glyph (a space) or one larger than
/// [`MAX_GLYPH_SIDE`].
#[must_use]
pub fn rasterize(font: &harfrust::Font, glyph: u16, size: f32, dx: f32) -> Option<GlyphBitmap> {
    let upem = f32::from(font.units_per_em());
    if !(size.is_finite() && size > 0.0) || upem <= 0.0 {
        return None;
    }
    let mut f = Flattener {
        scale: size / upem,
        dx: if dx.is_finite() {
            dx.clamp(0.0, 1.0)
        } else {
            0.0
        },
        lines: Vec::new(),
        start: (0.0, 0.0),
        last: (0.0, 0.0),
        tolerance: 0.1,
    };
    let outline = font.outline_glyphs().get(GlyphId::new(u32::from(glyph)))?;
    // Unhinted, in font units: the flattener scales.
    outline
        .draw(&DrawOptions::new(), DrawMemory::Scratch, &mut f)
        .ok()?;
    rasterize_lines(&f.lines)
}

/// Rasterizes closed polygons given as line segments `[x0, y0, x1, y1]` in pixel space (y
/// down) into a bitmap whose `left` and `top` place it relative to the origin.
#[must_use]
pub fn rasterize_lines(lines: &[[f32; 4]]) -> Option<GlyphBitmap> {
    let mut min = (f32::INFINITY, f32::INFINITY);
    let mut max = (f32::NEG_INFINITY, f32::NEG_INFINITY);
    for l in lines {
        let [x0, y0, x1, y1] = *l;
        if !(x0.is_finite() && y0.is_finite() && x1.is_finite() && y1.is_finite()) {
            return None;
        }
        min = (min.0.min(x0).min(x1), min.1.min(y0).min(y1));
        max = (max.0.max(x0).max(x1), max.1.max(y0).max(y1));
    }
    if lines.is_empty() || max.0 <= min.0 || max.1 <= min.1 {
        return None;
    }
    let x0 = libm::floorf(min.0);
    let y0 = libm::floorf(min.1);
    let w = libm::ceilf(max.0) - x0;
    let h = libm::ceilf(max.1) - y0;
    #[allow(clippy::cast_precision_loss)]
    if w > MAX_GLYPH_SIDE as f32 || h > MAX_GLYPH_SIDE as f32 {
        return None;
    }
    // Whole numbers within the side limit (checked above): the casts are exact.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let (wi, hi) = (w as u32, h as u32);
    let (wu, hu) = (wi as usize, hi as usize);
    // One extra column: area that spills right of the last pixel.
    let stride = wu + 2;
    let mut acc = vec![0.0_f32; stride * hu];
    for l in lines {
        let [ax, ay, bx, by] = *l;
        add_line(&mut acc, stride, hu, (ax - x0, ay - y0), (bx - x0, by - y0));
    }
    let mut data = Vec::with_capacity(wu * hu);
    for row in acc.chunks(stride) {
        let mut sum = 0.0_f32;
        for &a in row.iter().take(wu) {
            sum += a;
            let c = sum.abs().min(1.0);
            // In 0..=255 after the clamp.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            data.push(libm::roundf(c * 255.0) as u8);
        }
    }
    #[allow(clippy::cast_possible_truncation)]
    Some(GlyphBitmap {
        width: wi,
        height: hi,
        left: x0 as i32,
        top: -(y0 as i32),
        data,
    })
}

/// Generates an own RGBA signed-distance glyph field from flattened outline segments.
/// RGB stores bounded horizontal, vertical and Euclidean edge distances; alpha stores coverage.
#[must_use]
pub fn generate_msdf(lines: &[[f32; 4]], padding: u32) -> Option<MsdfBitmap> {
    let coverage = rasterize_lines(lines)?;
    let padding = padding.min(16);
    let width = coverage.width.saturating_add(padding.saturating_mul(2));
    let height = coverage.height.saturating_add(padding.saturating_mul(2));
    let len = (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(4)?;
    let mut data = Vec::new();
    data.try_reserve_exact(len).ok()?;
    data.resize(len, 0);

    for y in 0..height {
        for x in 0..width {
            let px = x as f32 - padding as f32;
            let py = y as f32 - padding as f32;
            let mut nearest = f32::INFINITY;
            let mut sx = 0.0_f32;
            let mut sy = 0.0_f32;
            for segment in lines {
                let [ax, ay, bx, by] = *segment;
                let vx = bx - ax;
                let vy = by - ay;
                let len2 = vx * vx + vy * vy;
                let t = if len2 > 1e-6 {
                    ((px - ax) * vx + (py - ay) * vy) / len2
                } else {
                    0.0
                };
                let t = t.clamp(0.0, 1.0);
                let cx = ax + t * vx;
                let cy = ay + t * vy;
                let dx = px - cx;
                let dy = py - cy;
                let d = libm::sqrtf(dx * dx + dy * dy);
                if d < nearest {
                    nearest = d;
                    sx = dx;
                    sy = dy;
                }
            }
            let encode = |d: f32| {
                let d = d.clamp(-16.0, 16.0);
                libm::roundf(128.0 + d * 8.0).clamp(0.0, 255.0) as u8
            };
            let cx = x as usize;
            let cy = y as usize;
            let i = (cy * width as usize + cx).saturating_mul(4);
            if let Some(pixel) = data.get_mut(i..i.saturating_add(4)) {
                if let Some(v) = pixel.get_mut(0) {
                    *v = encode(sx);
                }
                if let Some(v) = pixel.get_mut(1) {
                    *v = encode(sy);
                }
                if let Some(v) = pixel.get_mut(2) {
                    *v = encode(nearest);
                }
                let coverage_x = x.saturating_sub(padding);
                let coverage_y = y.saturating_sub(padding);
                let coverage_i =
                    coverage_y as usize * coverage.width as usize + coverage_x as usize;
                if let Some(v) = pixel.get_mut(3) {
                    *v = coverage.data.get(coverage_i).copied().unwrap_or(0);
                }
            }
        }
    }
    Some(MsdfBitmap {
        width,
        height,
        left: coverage.left - padding as i32,
        top: coverage.top + padding as i32,
        data,
    })
}

/// Adds the signed area of a segment to the accumulation buffer: for each piece of the segment
/// inside one cell, `dy` goes to the cell, split between it and the next cell by the piece's
/// mean horizontal position, so that the running sum along the row is the covered fraction.
fn add_line(acc: &mut [f32], stride: usize, rows: usize, p0: (f32, f32), p1: (f32, f32)) {
    if (p0.1 - p1.1).abs() < 1e-9 {
        return;
    }
    let (dir, a, b) = if p0.1 < p1.1 {
        (1.0, p0, p1)
    } else {
        (-1.0, p1, p0)
    };
    let dxdy = (b.0 - a.0) / (b.1 - a.1);
    let y_start = a.1.max(0.0);
    #[allow(clippy::cast_precision_loss)]
    let y_end = b.1.min(rows as f32);
    if y_end <= y_start {
        return;
    }
    // Rows touched: whole numbers in 0..rows.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let (r0, r1) = (libm::floorf(y_start) as usize, libm::ceilf(y_end) as usize);
    for row in r0..r1.min(rows) {
        #[allow(clippy::cast_precision_loss)]
        let (top, bottom) = ((row as f32).max(y_start), ((row + 1) as f32).min(y_end));
        if bottom <= top {
            continue;
        }
        let xa = a.0 + (top - a.1) * dxdy;
        let xb = a.0 + (bottom - a.1) * dxdy;
        let line = row * stride;
        // Split the row's piece at whole x.
        let (left, right) = if xa < xb { (xa, xb) } else { (xb, xa) };
        let dy = (bottom - top) * dir;
        if right - left < 1e-6 {
            deposit(acc, line, stride, left, dy);
            continue;
        }
        let mut x = left;
        while x < right {
            let next = (libm::floorf(x) + 1.0).min(right);
            let share = (next - x) / (right - left);
            deposit(acc, line, stride, (x + next) / 2.0, dy * share);
            x = next;
        }
    }
}

/// Puts `d` of signed height at mean horizontal position `xm` into a row.
fn deposit(acc: &mut [f32], line: usize, stride: usize, xm: f32, d: f32) {
    let xm = xm.max(0.0);
    let xf = libm::floorf(xm);
    let frac = xm - xf;
    // Non-negative after the clamp; capped by the stride below.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let xi = (xf as usize).min(stride.saturating_sub(2));
    if let Some(c) = acc.get_mut(line + xi) {
        *c += d * (1.0 - frac);
    }
    if let Some(c) = acc.get_mut(line + xi + 1) {
        *c += d * frac;
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::cast_precision_loss)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn polygon(pts: &[(f32, f32)]) -> Vec<[f32; 4]> {
        (0..pts.len())
            .map(|i| {
                let a = pts[i];
                let b = pts[(i + 1) % pts.len()];
                [a.0, a.1, b.0, b.1]
            })
            .collect()
    }

    #[test]
    fn square_is_exact() {
        let b =
            rasterize_lines(&polygon(&[(1.0, 1.0), (4.0, 1.0), (4.0, 3.0), (1.0, 3.0)])).unwrap();
        assert_eq!((b.width, b.height, b.left, b.top), (3, 2, 1, -1));
        assert!(b.data.iter().all(|&c| c == 255));
        // Half-pixel edges give half coverage.
        let b =
            rasterize_lines(&polygon(&[(0.5, 0.0), (2.5, 0.0), (2.5, 1.0), (0.5, 1.0)])).unwrap();
        assert_eq!(b.data, [128, 255, 128]);
    }

    #[test]
    fn msdf_has_rgba_distance_channels() {
        let lines = polygon(&[(1.0, 1.0), (5.0, 1.0), (5.0, 5.0), (1.0, 5.0)]);
        let msdf = generate_msdf(&lines, 2).unwrap();
        assert_eq!(
            msdf.data.len(),
            msdf.width as usize * msdf.height as usize * 4
        );
        assert!(msdf.width >= 8 && msdf.height >= 8);
    }

    proptest! {
        /// The coverage sum equals the polygon's area (an oracle for the rasterizer).
        #[test]
        fn coverage_sums_to_area(
            pts in proptest::collection::vec((0.0_f32..40.0, 0.0_f32..40.0), 3..3 + 1)
        ) {
            let area = {
                let n = pts.len();
                (0..n).map(|i| pts[i].0 * pts[(i + 1) % n].1 - pts[(i + 1) % n].0 * pts[i].1).sum::<f32>().abs() / 2.0
            };
            if let Some(b) = rasterize_lines(&polygon(&pts)) {
                let sum: f32 = b.data.iter().map(|&c| f32::from(c) / 255.0).sum();
                prop_assert!((sum - area).abs() <= 0.5 + area * 0.01 + b.data.len() as f32 / 510.0,
                    "sum {sum} area {area}");
            }
        }
    }
}
