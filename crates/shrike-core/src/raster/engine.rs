//! The pixel pusher behind [`render_into`](super::render_into): one
//! `Raster` pass over the draw list (rects, rounded corners, gradients,
//! lines, clipped glyphs and images, source-over blending).

use super::*;

pub(super) struct Raster<'a> {
    pub(super) w: i32,
    pub(super) h: i32,
    pub(super) px: Vec<u8>,
    pub(super) cmds: &'a [DrawCmd],
    pub(super) images: &'a [ImageUpload],
    pub(super) clip: Vec<[f32; 4]>,
    /// Keep the destination's alpha (a transparent background): blend
    /// source-over on straight alpha instead of assuming an opaque target.
    pub(super) transparent: bool,
}

impl<'a> Raster<'a> {
    pub(super) fn run(&mut self) {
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
                    rounding,
                } => self.gradient(*x, *y, *w, *h, *from, *to, *direction, *rounding),
                DrawCmd::Text {
                    x,
                    y,
                    text,
                    size_px,
                    color,
                    align,
                    weight,
                    max_width,
                    letter_spacing,
                } => self.text(*x, *y, text, *size_px, *color, *align, *weight, *max_width, *letter_spacing),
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
            self.px[i + 3] = 255;
            return;
        }
        over(&mut self.px[i..i + 4], color, a, self.transparent);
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
        if self.transparent {
            let span = &mut self.px[i..i + n * 4];
            for p in span.chunks_exact_mut(4) {
                over(p, color, color.a, true);
            }
            return;
        }
        // Opaque target: integer source-over, one multiply per channel (the
        // rounded cards are all translucent, this is their inner fill).
        let a = (color.a * 255.0 + 0.5) as i32;
        let inv = 255 - a;
        let sr = (color.r * 255.0 + 0.5) as i32 * a;
        let sg = (color.g * 255.0 + 0.5) as i32 * a;
        let sb = (color.b * 255.0 + 0.5) as i32 * a;
        let span = &mut self.px[i..i + n * 4];
        for p in span.chunks_exact_mut(4) {
            let r = p[0] as i32 * inv + sr + 128;
            let g = p[1] as i32 * inv + sg + 128;
            let b = p[2] as i32 * inv + sb + 128;
            p[0] = ((r + (r >> 8)) >> 8) as u8;
            p[1] = ((g + (g >> 8)) >> 8) as u8;
            p[2] = ((b + (b >> 8)) >> 8) as u8;
            p[3] = 255;
        }
    }

    /// Rounded rectangle: straight middle rows are spans, only the four
    /// corner squares go through the signed-distance coverage.
    fn rounded_rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: Color, r: f32) {
        let c = self.clip_box();
        let bx0 = (x - 1.0).floor().max(c[0].floor()).max(0.0) as i32;
        let by0 = (y - 1.0).floor().max(c[1].floor()).max(0.0) as i32;
        let bx1 = (x + w + 1.0).ceil().min(c[0] + c[2]).min(self.w as f32) as i32;
        let by1 = (y + h + 1.0).ceil().min(c[1] + c[3]).min(self.h as f32) as i32;
        if bx0 >= bx1 || by0 >= by1 {
            return;
        }
        let x1 = x + w;
        let y1 = y + h;
        let split = ((x + w * 0.5) as i32).clamp(bx0, bx1);
        let lx1 = ((x + r).ceil() as i32).min(split).clamp(bx0, bx1);
        let rx0 = ((x1 - r).floor() as i32).max(split).clamp(bx0, bx1);
        let top1 = (y + r).ceil() as i32;
        let bot0 = (y1 - r).floor() as i32;
        let sx0 = (x.ceil() as i32).clamp(bx0, bx1);
        let sx1 = (x1.floor() as i32).clamp(bx0, bx1);
        for py in by0..by1 {
            let fy = py as f32;
            if py < top1 || py >= bot0 {
                // Corner row: signed distance on the left and right zones.
                let pyc = fy + 0.5;
                for px in bx0..lx1 {
                    let cov = (0.5 - sdf_round_rect(px as f32 + 0.5, pyc, x, y, w, h, r)).clamp(0.0, 1.0);
                    if cov > 0.0 {
                        self.blend(px, py, color, cov);
                    }
                }
                for px in rx0..bx1 {
                    let cov = (0.5 - sdf_round_rect(px as f32 + 0.5, pyc, x, y, w, h, r)).clamp(0.0, 1.0);
                    if cov > 0.0 {
                        self.blend(px, py, color, cov);
                    }
                }
                let a0 = lx1.max(sx0);
                let a1 = rx0.min(sx1);
                if a1 > a0 {
                    // The span is only the part of the row the box covers: a
                    // pill (r = h / 2) has no straight rows at all, and the
                    // rows just above / below it must not get the middle
                    // filled (that left a notch at the top and bottom edge).
                    let cy = (y1.min(fy + 1.0) - y.max(fy)).clamp(0.0, 1.0);
                    if cy >= 1.0 {
                        self.fill_span(py, a0, a1, color);
                    } else if cy > 0.0 {
                        for px in a0..a1 {
                            self.blend(px, py, color, cy);
                        }
                    }
                }
            } else {
                // Straight row: exact area coverage on the two edge columns,
                // one span in between.
                if sx1 > sx0 {
                    self.fill_span(py, sx0, sx1, color);
                }
                let cy = (y1.min(fy + 1.0) - y.max(fy)).clamp(0.0, 1.0);
                if cy > 0.0 {
                    let left = x.floor() as i32;
                    if left >= bx0 && left < bx1 && left < sx0 {
                        let cov = (x1.min(left as f32 + 1.0) - x.max(left as f32)).clamp(0.0, 1.0) * cy;
                        if cov > 0.0 {
                            self.blend(left, py, color, cov);
                        }
                    }
                    let right = x1.floor() as i32;
                    if right >= bx0 && right < bx1 && right >= sx1 {
                        let cov = (x1.min(right as f32 + 1.0) - x.max(right as f32)).clamp(0.0, 1.0) * cy;
                        if cov > 0.0 {
                            self.blend(right, py, color, cov);
                        }
                    }
                }
            }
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
            let interior_cols = ix1 > ix0;
            for py in by0..by1 {
                let fy = py as f32;
                let cy = ((y + h).min(fy + 1.0) - y.max(fy)).clamp(0.0, 1.0);
                if cy <= 0.0 {
                    continue;
                }
                // Fully covered pixels of a row: one span fill (opaque store
                // or integer source-over), whatever the colour's alpha — a
                // translucent full-screen scrim must not go through the
                // per-pixel coverage math of the edge columns.
                let interior_row = interior_cols && py >= iy0 && py < iy1;
                if interior_row {
                    self.fill_span(py, ix0, ix1, color);
                    for px in bx0..ix0.min(bx1) {
                        let fx = px as f32;
                        let cx = ((x + w).min(fx + 1.0) - x.max(fx)).clamp(0.0, 1.0);
                        if cx > 0.0 {
                            self.blend(px, py, color, cx * cy);
                        }
                    }
                    for px in ix1.max(bx0)..bx1 {
                        let fx = px as f32;
                        let cx = ((x + w).min(fx + 1.0) - x.max(fx)).clamp(0.0, 1.0);
                        if cx > 0.0 {
                            self.blend(px, py, color, cx * cy);
                        }
                    }
                } else {
                    for px in bx0..bx1 {
                        let fx = px as f32;
                        let cx = ((x + w).min(fx + 1.0) - x.max(fx)).clamp(0.0, 1.0);
                        if cx > 0.0 {
                            self.blend(px, py, color, cx * cy);
                        }
                    }
                }
            }
            return;
        }
        self.rounded_rect(x, y, w, h, color, r);
    }

    fn outline(&mut self, x: f32, y: f32, w: f32, h: f32, color: Color, rounding: f32, t: f32) {
        if w <= 0.0 || h <= 0.0 || t <= 0.0 {
            return;
        }
        let r = rounding.min(w * 0.5).min(h * 0.5).max(0.0);
        // The ring is the band between the shape and the shape shrunk by `t`.
        // Both are rounded rectangles, so their half width on a row has a
        // closed form: per row only the two bands (left and right of the
        // hole) are shaded with the signed distance; a circle's top and
        // bottom arcs are covered like any other row (the hole simply ends
        // and the two bands meet in the middle).
        let c = self.clip_box();
        let cx = x + w * 0.5;
        let cy = y + h * 0.5;
        let half_width = |w: f32, h: f32, r: f32, dy: f32| -> f32 {
            let half_h = h * 0.5;
            if dy >= half_h {
                return 0.0;
            }
            if dy <= half_h - r {
                return w * 0.5;
            }
            let q = dy - (half_h - r);
            w * 0.5 - r + (r * r - q * q).max(0.0).sqrt()
        };
        let (w1, h1, r1) = ((w - 2.0 * t).max(0.0), (h - 2.0 * t).max(0.0), (r - t).max(0.0));
        let by0 = (y - 1.0).floor().max(c[1].floor()).max(0.0) as i32;
        let by1 = (y + h + 1.0).ceil().min(c[1] + c[3]).min(self.h as f32) as i32;
        let x_min = c[0].floor().max(0.0) as i32;
        let x_max = (c[0] + c[2]).min(self.w as f32).ceil() as i32;
        let mut paint = |lo: i32, hi: i32, py: i32| {
            for px in lo.max(x_min)..hi.min(x_max) {
                let d = sdf_round_rect(px as f32 + 0.5, py as f32 + 0.5, x, y, w, h, r);
                let cov = (0.5 - (d + t * 0.5).abs() + t * 0.5).clamp(0.0, 1.0);
                if cov > 0.0 {
                    self.blend(px, py, color, cov);
                }
            }
        };
        for py in by0..by1 {
            let dy = (py as f32 + 0.5 - cy).abs();
            if dy >= h * 0.5 + 0.5 {
                continue;
            }
            // A row whose centre is just outside the top or bottom edge (the
            // shape edge falls between two pixel centres) still gets partial
            // coverage from the signed distance. That coverage belongs to the
            // whole flat edge, not to the centre: half_width is 0 outside the
            // shape, so the range there is the full width of the box.
            let outer = if dy >= h * 0.5 {
                w * 0.5
            } else {
                half_width(w, h, r, dy)
            };
            let inner = if h1 <= 0.0 || w1 <= 0.0 {
                0.0
            } else {
                half_width(w1, h1, r1, dy)
            };
            // Half a pixel of anti-alias margin on both sides of each band.
            // The two bands are converted to whole pixels once and never
            // overlap: where the hole is narrower than a pixel (the top and
            // bottom of a border, where the two bands meet) the row is one
            // range, otherwise a pixel near the centre was blended twice and
            // showed up as a brighter dot in the middle of the border.
            let lo_l = (cx - outer - 0.5).floor() as i32;
            let hi_l = (cx - inner + 0.5).ceil() as i32;
            let lo_r = (cx + inner - 0.5).floor() as i32;
            let hi_r = (cx + outer + 0.5).ceil() as i32;
            if lo_r < hi_l {
                paint(lo_l, hi_r, py);
            } else {
                paint(lo_l, hi_l, py);
                paint(lo_r, hi_r, py);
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

    fn gradient(&mut self, x: f32, y: f32, w: f32, h: f32, from: Color, to: Color, dir: i32, rounding: f32) {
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
        let r = rounding.min(w * 0.5).min(h * 0.5).max(0.0);
        if r >= 0.5 {
            // Rounded corners: signed-distance coverage, the colour follows the
            // gradient at the pixel centre.
            let vertical = dir == crate::ui::GRADIENT_VERTICAL;
            self.pixels(x - 1.0, y - 1.0, x + w + 1.0, y + h + 1.0, |px, py| {
                let d = sdf_round_rect(px, py, x, y, w, h, r);
                let t = if vertical {
                    ((py - y) / h).clamp(0.0, 1.0)
                } else {
                    ((px - x) / w).clamp(0.0, 1.0)
                };
                (lerp(t), (0.5 - d).clamp(0.0, 1.0))
            });
            return;
        }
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
        // Horizontal interior: the colour varies along the row only, so
        // precompute one colour per column (a LUT the size of the interior)
        // and reuse it for every row — sequential memory, no per-pixel lerp.
        if !vertical && ix1 > ix0 && iy1 > iy0 {
            let mut colors = Vec::with_capacity((ix1 - ix0) as usize);
            for px in ix0..ix1 {
                colors.push(lerp(((px as f32 + 0.5 - x) / w).clamp(0.0, 1.0)));
            }
            for py in iy0..iy1 {
                for (i, px) in (ix0..ix1).enumerate() {
                    self.blend(px, py, colors[i], 1.0);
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
        letter_spacing: f32,
    ) {
        if text.is_empty() || !size_px.is_finite() || size_px <= 0.0 {
            return;
        }
        let style = font::Style::from_weight(weight);
        // One character's step: its glyph advance plus the letter spacing.
        let advance = |code: u32| -> f32 { font::advance(style, code, size_px) + letter_spacing };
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
        let ca = color.a;
        let keep = self.transparent;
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
                over(&mut self.px[i..i + 4], color, a, keep);
            }
        }
    }

    /// An uploaded image (`UiFrame::upload_image`), scaled to the rectangle
    /// and tinted by `color`.
    fn image(&mut self, id: u64, x: f32, y: f32, w: f32, h: f32, color: Color) {
        let images = self.images;
        let Some(img) = images.iter().find(|i| i.id == id) else {
            return;
        };
        if w <= 0.0 || h <= 0.0 || img.width == 0 || img.height == 0 {
            return;
        }
        let (iw, ih) = (img.width as i32, img.height as i32);
        let data: &[u8] = &img.rgba;
        let c = self.clip_box();
        let bx0 = x.floor().max(c[0].floor()).max(0.0) as i32;
        let by0 = y.floor().max(c[1].floor()).max(0.0) as i32;
        let bx1 = (x + w).ceil().min(c[0] + c[2]).min(self.w as f32) as i32;
        let by1 = (y + h).ceil().min(c[1] + c[3]).min(self.h as f32) as i32;
        if bx0 >= bx1 || by0 >= by1 {
            return;
        }
        // The source column of every destination column only depends on the
        // column: compute it once per draw, not once per pixel (a full
        // screen picture is ~800k pixels; the per-pixel float divisions were
        // the whole cost of a background picture).
        let cols = (bx1 - bx0) as usize;
        let mut ux: Vec<i32> = Vec::with_capacity(cols);
        let sx = iw as f32 / w;
        for px in bx0..bx1 {
            let u = ((px as f32 + 0.5 - x) * sx) as i32;
            ux.push(if u >= 0 && u < iw { u } else { -1 });
        }
        let sy = ih as f32 / h;
        let stride = self.w as i32;
        let (cr, cg, cb, ca) = (color.r, color.g, color.b, color.a);
        let plain_tint = cr >= 1.0 && cg >= 1.0 && cb >= 1.0 && ca >= 1.0;
        let keep = self.transparent;
        let src_stride = iw as usize * 4;
        for py in by0..by1 {
            let v = ((py as f32 + 0.5 - y) * sy) as i32;
            if v < 0 || v >= ih {
                continue;
            }
            let src_row = v as usize * src_stride;
            let dst_row = (py * stride + bx0) as usize * 4;
            for (k, &u) in ux.iter().enumerate() {
                if u < 0 {
                    continue;
                }
                let si = src_row + u as usize * 4;
                let a = data[si + 3];
                if a == 0 {
                    continue;
                }
                let di = dst_row + k * 4;
                if a == 255 && ca >= 1.0 && !keep {
                    // An opaque texel under an opaque tint: a plain store, no
                    // blending math (the common case of a screen picture).
                    if plain_tint {
                        self.px[di..di + 4].copy_from_slice(&data[si..si + 4]);
                    } else {
                        self.px[di] = (data[si] as f32 * cr + 0.5) as u8;
                        self.px[di + 1] = (data[si + 1] as f32 * cg + 0.5) as u8;
                        self.px[di + 2] = (data[si + 2] as f32 * cb + 0.5) as u8;
                        self.px[di + 3] = 255;
                    }
                    continue;
                }
                let tinted = Color::rgba(
                    data[si] as f32 / 255.0 * cr,
                    data[si + 1] as f32 / 255.0 * cg,
                    data[si + 2] as f32 / 255.0 * cb,
                    a as f32 / 255.0 * ca,
                );
                let i = di;
                let alpha = tinted.a.clamp(0.0, 1.0);
                if alpha <= 0.0 {
                    continue;
                }
                if alpha >= 1.0 && !keep {
                    self.px[i] = (tinted.r * 255.0 + 0.5) as u8;
                    self.px[i + 1] = (tinted.g * 255.0 + 0.5) as u8;
                    self.px[i + 2] = (tinted.b * 255.0 + 0.5) as u8;
                    self.px[i + 3] = 255;
                } else {
                    over(&mut self.px[i..i + 4], tinted, alpha, keep);
                }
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

/// Blend `color` with alpha `a` (0..1) over the RGBA8 pixel `dst`. On an
/// opaque target (`keep_alpha == false`) the alpha channel stays 255; on a
/// transparent one the result is source-over on straight alpha, so pixels
/// nobody drew on stay fully transparent.
#[inline]
fn over(dst: &mut [u8], color: Color, a: f32, keep_alpha: bool) {
    if !keep_alpha {
        let inv = 1.0 - a;
        dst[0] = (color.r * 255.0 * a + dst[0] as f32 * inv + 0.5) as u8;
        dst[1] = (color.g * 255.0 * a + dst[1] as f32 * inv + 0.5) as u8;
        dst[2] = (color.b * 255.0 * a + dst[2] as f32 * inv + 0.5) as u8;
        // The opaque target's alpha is 255 everywhere (it used to come from
        // the clear prefill; keep writing it so a skipped prefill — first
        // command is a full-screen fill — still uploads an opaque picture).
        dst[3] = 255;
        return;
    }
    let da = dst[3] as f32 / 255.0;
    let oa = a + da * (1.0 - a);
    if oa <= 0.0 {
        return;
    }
    let sw = a / oa;
    let dw = da * (1.0 - a) / oa;
    dst[0] = (color.r * 255.0 * sw + dst[0] as f32 * dw + 0.5) as u8;
    dst[1] = (color.g * 255.0 * sw + dst[1] as f32 * dw + 0.5) as u8;
    dst[2] = (color.b * 255.0 * sw + dst[2] as f32 * dw + 0.5) as u8;
    dst[3] = (oa * 255.0 + 0.5) as u8;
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
