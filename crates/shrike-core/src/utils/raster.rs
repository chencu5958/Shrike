//! Software rasterizer: draws a Core draw list ([`DrawCmd`]) into an RGBA8
//! image on the CPU.
//!
//! The phone display path needs one image per frame, not one sprite per glyph:
//! the game allows 400 script sprites a frame across every script. The host
//! adapter rasterizes the phone display's frame with this and uploads the
//! pixels as a single game picture (`picture_rgba`), then draws that picture
//! as one sprite - the sprite budget no longer depends on how much UI there is.
//!
//! The image is opaque black before the first command (the phone glass shows
//! black, not the game's home screen, under a transparent UI).
//!
//! Coverage is analytic (signed distance for rectangles, circles, outlines and
//! lines; bilinear sampling for scaled glyphs and images), source-over blending
//! in sRGB space, straight alpha out.

use crate::ui::{ALIGN_CENTER, ALIGN_RIGHT, Color, DrawCmd, ImageUpload};
use super::font;

/// Rasterize `cmds` into a `w` x `h` RGBA8 image (row-major, straight alpha).
pub fn render(cmds: &[DrawCmd], images: &[ImageUpload], w: u32, h: u32) -> Vec<u8> {
    let mut out = Vec::new();
    render_into(cmds, images, w, h, &mut out);
    out
}

/// Like [`render`], but reuses `out` (the caller's buffer) - one less 3 MB
/// allocation per frame.
pub fn render_into(cmds: &[DrawCmd], images: &[ImageUpload], w: u32, h: u32, out: &mut Vec<u8>) {
    out.clear();
    out.resize((w as usize) * (h as usize) * 4, 0);
    // Opaque black before the first command, in one pass.
    for p in out.chunks_exact_mut(4) {
        p[3] = 255;
    }
    let mut r = Raster {
        w: w as i32,
        h: h as i32,
        px: std::mem::take(out),
        cmds,
        images,
        clip: Vec::new(),
    };
    r.run();
    *out = r.px;
}

/// Cheap content hash of a draw list: an unchanged frame is not rasterized
/// again (a static screen costs nothing per frame).
fn hash_color(h: &mut std::collections::hash_map::DefaultHasher, c: Color) {
    use std::hash::Hasher;
    for v in [c.r, c.g, c.b, c.a] {
        h.write_u32(v.to_bits());
    }
}

pub fn frame_hash(cmds: &[DrawCmd]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    cmds.len().hash(&mut h);
    for cmd in cmds {
        match cmd {
            DrawCmd::Rect { x, y, w, h: hh, color, rounding } => {
                1u8.hash(&mut h);
                for v in [x, y, w, hh, rounding] {
                    v.to_bits().hash(&mut h);
                }
                hash_color(&mut h, *color);
            }
            DrawCmd::RectOutline { x, y, w, h: hh, color, rounding, thickness } => {
                2u8.hash(&mut h);
                for v in [x, y, w, hh, rounding, thickness] {
                    v.to_bits().hash(&mut h);
                }
                hash_color(&mut h, *color);
            }
            DrawCmd::Line { x1, y1, x2, y2, color, thickness } => {
                3u8.hash(&mut h);
                for v in [x1, y1, x2, y2, thickness] {
                    v.to_bits().hash(&mut h);
                }
                hash_color(&mut h, *color);
            }
            DrawCmd::GradientRect { x, y, w, h: hh, from, to, direction } => {
                4u8.hash(&mut h);
                for v in [x, y, w, hh] {
                    v.to_bits().hash(&mut h);
                }
                hash_color(&mut h, *from);
                hash_color(&mut h, *to);
                direction.hash(&mut h);
            }
            DrawCmd::Text { x, y, text, size_px, color, align, weight, max_width } => {
                5u8.hash(&mut h);
                for v in [x, y, size_px, max_width] {
                    v.to_bits().hash(&mut h);
                }
                text.hash(&mut h);
                hash_color(&mut h, *color);
                align.hash(&mut h);
                weight.hash(&mut h);
            }
            DrawCmd::PushClip { x, y, w, h: hh } => {
                6u8.hash(&mut h);
                for v in [x, y, w, hh] {
                    v.to_bits().hash(&mut h);
                }
            }
            DrawCmd::PopClip => 7u8.hash(&mut h),
            DrawCmd::Image { id, x, y, w, h: hh, color } => {
                8u8.hash(&mut h);
                id.hash(&mut h);
                for v in [x, y, w, hh] {
                    v.to_bits().hash(&mut h);
                }
                hash_color(&mut h, *color);
            }
        }
    }
    h.finish()
}

struct Raster<'a> {
    w: i32,
    h: i32,
    px: Vec<u8>,
    cmds: &'a [DrawCmd],
    images: &'a [ImageUpload],
    clip: Vec<[f32; 4]>,
}

impl<'a> Raster<'a> {
    fn run(&mut self) {
        for cmd in self.cmds {
            match cmd {
                DrawCmd::Rect {
                    x,
                    y,
                    w,
                    h,
                    color,
                    rounding,
                } => self.rect(*x, *y, *w, *h, *color, *rounding),
                DrawCmd::RectOutline {
                    x,
                    y,
                    w,
                    h,
                    color,
                    rounding,
                    thickness,
                } => self.outline(*x, *y, *w, *h, *color, *rounding, *thickness),
                DrawCmd::Line {
                    x1,
                    y1,
                    x2,
                    y2,
                    color,
                    thickness,
                } => self.line(*x1, *y1, *x2, *y2, *color, *thickness),
                DrawCmd::GradientRect {
                    x,
                    y,
                    w,
                    h,
                    from,
                    to,
                    direction,
                } => self.gradient(*x, *y, *w, *h, *from, *to, *direction),
                DrawCmd::Text {
                    x,
                    y,
                    text,
                    size_px,
                    color,
                    align,
                    weight,
                    max_width,
                } => self.text(*x, *y, text, *size_px, *color, *align, *weight, *max_width),
                DrawCmd::PushClip { x, y, w, h } => {
                    let next = [*x, *y, *w, *h];
                    let r = match self.clip.last() {
                        Some(c) => intersect(*c, next),
                        None => next,
                    };
                    self.clip.push(r);
                }
                DrawCmd::PopClip => {
                    self.clip.pop();
                }
                DrawCmd::Image { id, x, y, w, h, color } => self.image(*id, *x, *y, *w, *h, *color),
            }
        }
    }

    /// The clip rectangle in pixels, clamped to the image.
    fn clip_box(&self) -> [f32; 4] {
        match self.clip.last() {
            Some(c) => *c,
            None => [0.0, 0.0, self.w as f32, self.h as f32],
        }
    }

    /// Source-over one pixel: `color` with `coverage` (0..1) over the pixel.
    #[inline]
    fn blend(&mut self, x: i32, y: i32, color: Color, coverage: f32) {
        if x < 0 || y < 0 || x >= self.w || y >= self.h {
            return;
        }
        let a = (color.a * coverage).clamp(0.0, 1.0);
        if a <= 0.0 {
            return;
        }
        let i = ((y * self.w + x) * 4) as usize;
        if a >= 1.0 {
            // Opaque: a plain store.
            self.px[i] = (color.r * 255.0 + 0.5) as u8;
            self.px[i + 1] = (color.g * 255.0 + 0.5) as u8;
            self.px[i + 2] = (color.b * 255.0 + 0.5) as u8;
            return;
        }
        let inv = 1.0 - a;
        self.px[i] = (color.r * 255.0 * a + self.px[i] as f32 * inv + 0.5) as u8;
        self.px[i + 1] = (color.g * 255.0 * a + self.px[i + 1] as f32 * inv + 0.5) as u8;
        self.px[i + 2] = (color.b * 255.0 * a + self.px[i + 2] as f32 * inv + 0.5) as u8;
    }

    /// Per-pixel loop over the pixels of `x0..x1`, `y0..y1` inside the clip.
    fn pixels(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, mut shade: impl FnMut(f32, f32) -> (Color, f32)) {
        let c = self.clip_box();
        let bx0 = x0.floor().max(c[0].floor()).max(0.0) as i32;
        let by0 = y0.floor().max(c[1].floor()).max(0.0) as i32;
        let bx1 = x1.ceil().min(c[0] + c[2]).min(self.w as f32) as i32;
        let by1 = y1.ceil().min(c[1] + c[3]).min(self.h as f32) as i32;
        for py in by0..by1 {
            for px in bx0..bx1 {
                let (color, cov) = shade(px as f32 + 0.5, py as f32 + 0.5);
                if cov > 0.0 {
                    self.blend(px, py, color, cov);
                }
            }
        }
    }

    /// Fill the whole pixels `x0..x1` of row `y`: one store per pixel when
    /// opaque, source-over otherwise. The caller clips `x0..x1` to the image.
    fn fill_span(&mut self, y: i32, x0: i32, x1: i32, color: Color) {
        if x1 <= x0 {
            return;
        }
        let i = ((y * self.w + x0) * 4) as usize;
        let n = (x1 - x0) as usize;
        if color.a >= 1.0 {
            let texel = [
                (color.r * 255.0 + 0.5) as u8,
                (color.g * 255.0 + 0.5) as u8,
                (color.b * 255.0 + 0.5) as u8,
                255u8,
            ];
            let word = u32::from_ne_bytes(texel);
            // SAFETY: RGBA8 pixels, so the span is 4-byte aligned and holds a
            // whole number of u32 words.
            let words = unsafe { std::slice::from_raw_parts_mut(self.px.as_mut_ptr().add(i) as *mut u32, n) };
            words.fill(word);
            return;
        }
        let (cr, cg, cb, a) = (color.r * 255.0, color.g * 255.0, color.b * 255.0, color.a);
        let inv = 1.0 - a;
        let span = &mut self.px[i..i + n * 4];
        for p in span.chunks_exact_mut(4) {
            p[0] = (cr * a + p[0] as f32 * inv + 0.5) as u8;
            p[1] = (cg * a + p[1] as f32 * inv + 0.5) as u8;
            p[2] = (cb * a + p[2] as f32 * inv + 0.5) as u8;
        }
    }

    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: Color, rounding: f32) {
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let r = rounding.min(w * 0.5).min(h * 0.5).max(0.0);
        if r < 0.5 {
            // Axis-aligned: exact area coverage, no square roots.
            let c = self.clip_box();
            let bx0 = x.floor().max(c[0].floor()).max(0.0) as i32;
            let by0 = y.floor().max(c[1].floor()).max(0.0) as i32;
            let bx1 = (x + w).ceil().min(c[0] + c[2]).min(self.w as f32) as i32;
            let by1 = (y + h).ceil().min(c[1] + c[3]).min(self.h as f32) as i32;
            // Interior pixels: one solid span per row.
            let ix0 = x.ceil().max(bx0 as f32) as i32;
            let ix1 = (x + w).floor().min(bx1 as f32) as i32;
            let iy0 = y.ceil().max(by0 as f32) as i32;
            let iy1 = (y + h).floor().min(by1 as f32) as i32;
            if ix1 > ix0 && iy1 > iy0 && color.a >= 1.0 {
                for py in iy0..iy1 {
                    self.fill_span(py, ix0, ix1, color);
                }
            }
            for py in by0..by1 {
                let fy = py as f32;
                let cy = ((y + h).min(fy + 1.0) - y.max(fy)).clamp(0.0, 1.0);
                if cy <= 0.0 {
                    continue;
                }
                let interior_row = py >= iy0 && py < iy1 && ix1 > ix0 && color.a >= 1.0;
                for px in bx0..bx1 {
                    if interior_row && px >= ix0 && px < ix1 {
                        continue;
                    }
                    let fx = px as f32;
                    let cx = ((x + w).min(fx + 1.0) - x.max(fx)).clamp(0.0, 1.0);
                    if cx > 0.0 {
                        self.blend(px, py, color, cx * cy);
                    }
                }
            }
            return;
        }
        self.pixels(x - 1.0, y - 1.0, x + w + 1.0, y + h + 1.0, |px, py| {
            let d = sdf_round_rect(px, py, x, y, w, h, r);
            (color, (0.5 - d).clamp(0.0, 1.0))
        });
    }

    fn outline(&mut self, x: f32, y: f32, w: f32, h: f32, color: Color, rounding: f32, t: f32) {
        if w <= 0.0 || h <= 0.0 || t <= 0.0 {
            return;
        }
        let r = rounding.min(w * 0.5).min(h * 0.5).max(0.0);
        // Only the pixels near the boundary: per row, a zone around the left
        // and the right boundary (as wide as the boundary moves across this
        // row plus `reach`), plus the top/bottom straight edges between the
        // caps. The old full-box loop made a big card outline cost as much as
        // its area (a 660 x 540 ring is 356k pixels of square roots).
        let reach = t * 0.5 + 1.5;
        let c = self.clip_box();
        let cx = x + w * 0.5;
        let cy = y + h * 0.5;
        let outer_h = h + reach * 2.0;
        let outer_r = r + reach;
        let outer_w = w + reach * 2.0;
        let by0 = (y - reach).floor().max(c[1].floor()).max(0.0) as i32;
        let by1 = (y + h + reach).ceil().min(c[1] + c[3]).min(self.h as f32) as i32;
        let x_min = c[0].floor().max(0.0) as i32;
        let x_max = (c[0] + c[2]).min(self.w as f32).ceil() as i32;
        let mut span = |lo: f32, hi: f32, py: i32| {
            let lo = lo.floor().max(x_min as f32) as i32;
            let hi = hi.ceil().min(x_max as f32) as i32;
            for px in lo..hi {
                let d = sdf_round_rect(px as f32 + 0.5, py as f32 + 0.5, x, y, w, h, r);
                let cov = (0.5 - (d + t * 0.5).abs() + t * 0.5).clamp(0.0, 1.0);
                if cov > 0.0 {
                    self.blend(px, py, color, cov);
                }
            }
        };
        for py in by0..by1 {
            let dy = (py as f32 + 0.5 - cy).abs();
            if dy >= outer_h * 0.5 {
                continue;
            }
            // Half width of the shape (grown by `reach`) at height `d`.
            let half = |d: f32| -> f32 {
                let d = d.clamp(0.0, outer_h * 0.5);
                if d > outer_h * 0.5 - outer_r {
                    let k = outer_h * 0.5 - outer_r;
                    let q = d - k;
                    outer_w * 0.5 - outer_r + (outer_r * outer_r - q * q).max(0.0).sqrt()
                } else {
                    outer_w * 0.5
                }
            };
            let outer = half(dy - reach);
            let inner = half(dy + reach);
            span(cx - outer, cx - inner + reach, py);
            span(cx + inner - reach, cx + outer, py);
            // The straight top / bottom edge, between the caps.
            if dy >= h * 0.5 - reach && dy <= h * 0.5 + reach {
                let a = cx - (w * 0.5 - r);
                let b = cx + (w * 0.5 - r);
                if b > a {
                    span(a, b, py);
                }
            }
        }
    }

    fn line(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, color: Color, t: f32) {
        if t <= 0.0 {
            return;
        }
        let (dx, dy) = (x2 - x1, y2 - y1);
        let len2 = (dx * dx + dy * dy).max(1e-6);
        let shade = |px: f32, py: f32| -> (Color, f32) {
            let k = (((px - x1) * dx + (py - y1) * dy) / len2).clamp(0.0, 1.0);
            let (nx, ny) = (x1 + k * dx, y1 + k * dy);
            let d = ((px - nx).powi(2) + (py - ny).powi(2)).sqrt();
            (color, (0.5 + t * 0.5 - d).clamp(0.0, 1.0))
        };
        // Only the pixels within reach of the segment: per row, the x range
        // the segment can touch (its own slope included), not its whole
        // bounding box (a long diagonal line would cover a big square).
        let reach = t * 0.5 + 1.5;
        let c = self.clip_box();
        let by0 = (y1.min(y2) - reach).floor().max(c[1].floor()).max(0.0) as i32;
        let by1 = (y1.max(y2) + reach).ceil().min(c[1] + c[3]).min(self.h as f32) as i32;
        let x_min = c[0].floor().max(0.0) as i32;
        let x_max = (c[0] + c[2]).min(self.w as f32).ceil() as i32;
        for py in by0..by1 {
            let cy = py as f32 + 0.5;
            let (k0, k1) = if dy.abs() > 1e-6 {
                let a = (cy - reach - y1) / dy;
                let b = (cy + reach - y1) / dy;
                (a.min(b).max(0.0), a.max(b).min(1.0))
            } else if (cy - y1).abs() <= reach {
                (0.0, 1.0)
            } else {
                continue;
            };
            if k0 > k1 {
                continue;
            }
            let xa = x1 + k0 * dx;
            let xb = x1 + k1 * dx;
            let lo = (xa.min(xb) - reach).floor().max(x_min as f32) as i32;
            let hi = (xa.max(xb) + reach).ceil().min(x_max as f32) as i32;
            for px in lo..hi {
                let (col, cov) = shade(px as f32 + 0.5, cy);
                if cov > 0.0 {
                    self.blend(px, py, col, cov);
                }
            }
        }
    }

    fn gradient(&mut self, x: f32, y: f32, w: f32, h: f32, from: Color, to: Color, dir: i32) {
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let lerp = |t: f32| {
            Color::rgba(
                from.r + (to.r - from.r) * t,
                from.g + (to.g - from.g) * t,
                from.b + (to.b - from.b) * t,
                from.a + (to.a - from.a) * t,
            )
        };
        // Axis-aligned rectangle: one colour per row (vertical) or per column
        // (horizontal) inside, exact area coverage on the border pixels only.
        let c = self.clip_box();
        let (x1, y1) = (x + w, y + h);
        let bx0 = (x - 1.0).floor().max(c[0].floor()).max(0.0) as i32;
        let by0 = (y - 1.0).floor().max(c[1].floor()).max(0.0) as i32;
        let bx1 = (x1 + 1.0).ceil().min(c[0] + c[2]).min(self.w as f32) as i32;
        let by1 = (y1 + 1.0).ceil().min(c[1] + c[3]).min(self.h as f32) as i32;
        let ix0 = x.ceil().max(bx0 as f32) as i32;
        let ix1 = x1.floor().min(bx1 as f32) as i32;
        let iy0 = y.ceil().max(by0 as f32) as i32;
        let iy1 = y1.floor().min(by1 as f32) as i32;
        let vertical = dir == crate::ui::GRADIENT_VERTICAL;
        for py in by0..by1 {
            let fy = py as f32;
            let cy = (y1.min(fy + 1.0) - y.max(fy)).clamp(0.0, 1.0);
            if cy <= 0.0 {
                continue;
            }
            let row_interior = py >= iy0 && py < iy1 && ix1 > ix0;
            if row_interior && vertical {
                self.fill_span(py, ix0, ix1, lerp(((py as f32 + 0.5 - y) / h).clamp(0.0, 1.0)));
            }
            for px in bx0..bx1 {
                if row_interior && px >= ix0 && px < ix1 {
                    continue;
                }
                let fx = px as f32;
                let cx = (x1.min(fx + 1.0) - x.max(fx)).clamp(0.0, 1.0);
                if cx <= 0.0 {
                    continue;
                }
                let t = if vertical {
                    ((py as f32 + 0.5 - y) / h).clamp(0.0, 1.0)
                } else {
                    ((px as f32 + 0.5 - x) / w).clamp(0.0, 1.0)
                };
                self.blend(px, py, lerp(t), cx * cy);
            }
        }
        // Horizontal interior: per column, the same colour all the way down.
        if !vertical && ix1 > ix0 && iy1 > iy0 {
            for px in ix0..ix1 {
                let col = lerp(((px as f32 + 0.5 - x) / w).clamp(0.0, 1.0));
                for py in iy0..iy1 {
                    self.blend(px, py, col, 1.0);
                }
            }
        }
    }

    /// Draw one line of text with the face's TrueType font (see
    /// [`font`]): `y` is the top of capital letters, the pen starts at `x`.
    #[allow(clippy::too_many_arguments)]
    fn text(
        &mut self,
        x: f32,
        y: f32,
        text: &str,
        size_px: f32,
        color: Color,
        align: i32,
        weight: i32,
        max_width: f32,
    ) {
        if text.is_empty() || !size_px.is_finite() || size_px <= 0.0 {
            return;
        }
        let style = font::Style::from_weight(weight);
        let advance = |code: u32| -> f32 { font::advance(style, code, size_px) };
        // Cut to max_width with a trailing ellipsis when asked.
        let mut shown: Vec<char> = text.chars().collect();
        if max_width > 0.0 {
            let width = |cs: &[char]| cs.iter().map(|c| advance(*c as u32)).sum::<f32>();
            if width(&shown) > max_width {
                let ell = advance('…' as u32);
                let mut keep = 0usize;
                let mut acc = 0.0f32;
                for (i, c) in shown.iter().enumerate() {
                    let a = advance(*c as u32);
                    if acc + a + ell > max_width {
                        break;
                    }
                    acc += a;
                    keep = i + 1;
                }
                shown.truncate(keep);
                shown.push('…');
            }
        }
        let width: f32 = shown.iter().map(|c| advance(*c as u32)).sum();
        let mut pen = if align == ALIGN_CENTER {
            x - width * 0.5
        } else if align == ALIGN_RIGHT {
            x - width
        } else {
            x
        };
        let baseline = (y + font::cap_ratio() * size_px).round() as i32;
        for ch in shown {
            let code = ch as u32;
            if ch != ' ' {
                if let Some(g) = font::glyph(style, code, size_px) {
                    let gx = (pen + g.xoff as f32).round() as i32;
                    self.glyph(gx, baseline + g.yoff, &g, color);
                }
            }
            pen += advance(code);
        }
    }

    /// Blit one coverage mask, tinted `color`, at (x0, y0).
    fn glyph(&mut self, x0: i32, y0: i32, g: &font::Glyph, color: Color) {
        let (gw, gh) = (g.w as i32, g.h as i32);
        if gw <= 0 || gh <= 0 {
            return;
        }
        let c = self.clip_box();
        let bx0 = x0.max(c[0].floor() as i32).max(0);
        let by0 = y0.max(c[1].floor() as i32).max(0);
        let bx1 = (x0 + gw).min((c[0] + c[2]) as i32).min(self.w as i32);
        let by1 = (y0 + gh).min((c[1] + c[3]) as i32).min(self.h as i32);
        if bx0 >= bx1 || by0 >= by1 {
            return;
        }
        let cr = color.r * 255.0;
        let cg = color.g * 255.0;
        let cb = color.b * 255.0;
        let ca = color.a;
        let stride = self.w as i32;
        for py in by0..by1 {
            let row = (py - y0) as usize * gw as usize;
            let base = (py * stride + bx0) as usize * 4;
            for px in bx0..bx1 {
                let a = g.mask[row + (px - x0) as usize] as f32 / 255.0 * ca;
                if a <= 0.0 {
                    continue;
                }
                let i = base + (px - bx0) as usize * 4;
                let inv_a = 1.0 - a;
                self.px[i] = (cr * a + self.px[i] as f32 * inv_a + 0.5) as u8;
                self.px[i + 1] = (cg * a + self.px[i + 1] as f32 * inv_a + 0.5) as u8;
                self.px[i + 2] = (cb * a + self.px[i + 2] as f32 * inv_a + 0.5) as u8;
            }
        }
    }

    /// An uploaded image (`UiFrame::upload_image`), scaled to the rectangle
    /// and tinted by `color`.
    fn image(&mut self, id: u64, x: f32, y: f32, w: f32, h: f32, color: Color) {
        let Some(img) = self.images.iter().find(|i| i.id == id) else {
            return;
        };
        if w <= 0.0 || h <= 0.0 || img.width == 0 || img.height == 0 {
            return;
        }
        let (iw, ih) = (img.width as i32, img.height as i32);
        let data = &img.rgba;
        let c = self.clip_box();
        let bx0 = x.floor().max(c[0].floor()).max(0.0) as i32;
        let by0 = y.floor().max(c[1].floor()).max(0.0) as i32;
        let bx1 = (x + w).ceil().min(c[0] + c[2]).min(self.w as f32) as i32;
        let by1 = (y + h).ceil().min(c[1] + c[3]).min(self.h as f32) as i32;
        for py in by0..by1 {
            for px in bx0..bx1 {
                let u = ((px as f32 + 0.5 - x) / w * iw as f32) as i32;
                let v = ((py as f32 + 0.5 - y) / h * ih as f32) as i32;
                if u < 0 || v < 0 || u >= iw || v >= ih {
                    continue;
                }
                let i = ((v * iw + u) * 4) as usize;
                let tex = Color::rgba(
                    data[i] as f32 / 255.0,
                    data[i + 1] as f32 / 255.0,
                    data[i + 2] as f32 / 255.0,
                    data[i + 3] as f32 / 255.0,
                );
                let tinted = Color::rgba(
                    tex.r * color.r,
                    tex.g * color.g,
                    tex.b * color.b,
                    tex.a * color.a,
                );
                self.blend(px, py, tinted, 1.0);
            }
        }
    }
}

fn intersect(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    let x0 = a[0].max(b[0]);
    let y0 = a[1].max(b[1]);
    let x1 = (a[0] + a[2]).min(b[0] + b[2]);
    let y1 = (a[1] + a[3]).min(b[1] + b[3]);
    [x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0)]
}

/// Signed distance from a point to a rounded rectangle (negative inside).
fn sdf_round_rect(px: f32, py: f32, x: f32, y: f32, w: f32, h: f32, r: f32) -> f32 {
    let cx = x + w * 0.5;
    let cy = y + h * 0.5;
    let qx = (px - cx).abs() - (w * 0.5 - r);
    let qy = (py - cy).abs() - (h * 0.5 - r);
    let ox = qx.max(0.0);
    let oy = qy.max(0.0);
    (ox * ox + oy * oy).sqrt() + qx.max(qy).min(0.0) - r
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::{GRADIENT_HORIZONTAL, GRADIENT_VERTICAL};

    fn px(img: &[u8], w: u32, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * w + x) * 4) as usize;
        [img[i], img[i + 1], img[i + 2], img[i + 3]]
    }

    #[test]
    fn fills_rectangles_rounding_and_gradients() {
        let cmds = vec![
            DrawCmd::Rect {
                x: 2.0,
                y: 2.0,
                w: 10.0,
                h: 10.0,
                color: Color::rgba(1.0, 0.0, 0.0, 1.0),
                rounding: 0.0,
            },
            DrawCmd::Rect {
                x: 20.0,
                y: 0.0,
                w: 20.0,
                h: 20.0,
                color: Color::rgba(0.0, 1.0, 0.0, 1.0),
                rounding: 10.0,
            },
            DrawCmd::GradientRect {
                x: 0.0,
                y: 30.0,
                w: 20.0,
                h: 10.0,
                from: Color::rgba(0.0, 0.0, 0.0, 1.0),
                to: Color::rgba(1.0, 1.0, 1.0, 1.0),
                direction: GRADIENT_HORIZONTAL,
            },
            DrawCmd::GradientRect {
                x: 30.0,
                y: 30.0,
                w: 10.0,
                h: 20.0,
                from: Color::rgba(0.0, 0.0, 1.0, 1.0),
                to: Color::rgba(1.0, 1.0, 0.0, 1.0),
                direction: GRADIENT_VERTICAL,
            },
        ];
        let img = render(&cmds, &[], 64, 64);
        // Opaque black before the first command.
        assert_eq!(px(&img, 64, 60, 60), [0, 0, 0, 255]);
        // Plain rectangle, interior and outside.
        assert_eq!(px(&img, 64, 6, 6), [255, 0, 0, 255]);
        assert_eq!(px(&img, 64, 1, 6), [0, 0, 0, 255]);
        // The rounded square: centre filled, corner empty, edge anti-aliased.
        assert_eq!(px(&img, 64, 30, 10), [0, 255, 0, 255]);
        assert_eq!(px(&img, 64, 20, 0), [0, 0, 0, 255]);
        // Horizontal gradient: black at the left, white at the right.
        assert!(px(&img, 64, 0, 35)[0] <= 8);
        assert!(px(&img, 64, 10, 35)[0] > 110 && px(&img, 64, 10, 35)[0] < 145);
        assert!(px(&img, 64, 19, 35)[0] >= 247);
        // Vertical gradient: blue at the top, yellow at the bottom.
        let top = px(&img, 64, 35, 30);
        assert!(top[2] >= 247 && top[0] <= 8 && top[1] <= 8, "{top:?}");
        let bottom = px(&img, 64, 35, 49);
        assert!(bottom[0] >= 247 && bottom[1] >= 247 && bottom[2] <= 8, "{bottom:?}");
    }

    #[test]
    fn clips_to_the_clip_rectangle() {
        let cmds = vec![
            DrawCmd::PushClip { x: 4.0, y: 4.0, w: 8.0, h: 8.0 },
            DrawCmd::Rect {
                x: 0.0,
                y: 0.0,
                w: 20.0,
                h: 20.0,
                color: Color::rgba(1.0, 1.0, 1.0, 1.0),
                rounding: 0.0,
            },
            DrawCmd::PopClip,
            DrawCmd::Rect {
                x: 30.0,
                y: 0.0,
                w: 5.0,
                h: 5.0,
                color: Color::rgba(1.0, 1.0, 1.0, 1.0),
                rounding: 0.0,
            },
        ];
        let img = render(&cmds, &[], 40, 20);
        assert_eq!(px(&img, 40, 6, 6), [255, 255, 255, 255]);
        assert_eq!(px(&img, 40, 2, 6), [0, 0, 0, 255]);
        assert_eq!(px(&img, 40, 15, 6), [0, 0, 0, 255]);
        assert_eq!(px(&img, 40, 32, 2), [255, 255, 255, 255]);
    }

    #[test]
    fn text_is_drawn_with_the_baked_font_at_the_pen_position() {
        let cmds = vec![
            DrawCmd::Text {
                x: 2.0,
                y: 2.0,
                text: "II".into(),
                size_px: 30.0,
                color: Color::rgba(1.0, 1.0, 1.0, 1.0),
                align: 0,
                weight: 0,
                max_width: 0.0,
            },
            DrawCmd::Text {
                x: 60.0,
                y: 2.0,
                text: "II".into(),
                size_px: 30.0,
                color: Color::rgba(1.0, 0.0, 0.0, 1.0),
                align: ALIGN_CENTER,
                weight: 0,
                max_width: 0.0,
            },
        ];
        let img = render(&cmds, &[], 120, 48);
        // Ink somewhere in the left text, none to its left or right of the
        // centred copy's centre.
        let lit = |x0: u32, x1: u32| (x0..x1).any(|x| (0..40).any(|y| px(&img, 120, x, y)[0] > 0));
        assert!(lit(0, 40), "the left text drew something");
        assert!(lit(40, 80), "the centred text drew something");
        assert!(!lit(80, 120), "nothing past the centred text");
        // The second copy is red: only red channel lit there.
        let red = (40..80).any(|x| (0..40).any(|y| {
            let p = px(&img, 120, x, y);
            p[0] > 0 && p[1] == 0 && p[2] == 0
        }));
        assert!(red);
    }

    #[test]
    fn images_are_tinted_and_clipped() {
        let images = vec![ImageUpload {
            id: 7,
            width: 2,
            height: 1,
            rgba: vec![255, 255, 255, 255, 0, 0, 255, 255],
        }];
        let cmds = vec![
            DrawCmd::Image {
                id: 7,
                x: 0.0,
                y: 0.0,
                w: 20.0,
                h: 10.0,
                color: Color::rgba(1.0, 0.5, 0.0, 1.0),
            },
            DrawCmd::Image {
                id: 7,
                x: 30.0,
                y: 0.0,
                w: 10.0,
                h: 10.0,
                color: Color::rgba(1.0, 1.0, 1.0, 1.0),
            },
            DrawCmd::Image {
                id: 99,
                x: 42.0,
                y: 0.0,
                w: 8.0,
                h: 10.0,
                color: Color::rgba(1.0, 1.0, 1.0, 1.0),
            },
        ];
        let img = render(&cmds, &images, 50, 12);
        assert_eq!(px(&img, 50, 3, 5), [255, 128, 0, 255], "white texel, orange tint");
        assert_eq!(px(&img, 50, 15, 5), [0, 0, 0, 255], "blue texel times a zero blue tint");
        assert_eq!(px(&img, 50, 33, 5), [255, 255, 255, 255]);
        assert_eq!(px(&img, 50, 38, 5), [0, 0, 255, 255]);
        assert_eq!(px(&img, 50, 46, 5), [0, 0, 0, 255], "unknown image id draws nothing");
    }
}
