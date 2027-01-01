//! The UI kit atlas fallback: when the host refuses a screen picture, the
//! draw list is replayed as one script sprite per rectangle piece or glyph.

use super::*;

// ---------------------------------------------------------------------------
// Drawing
// ---------------------------------------------------------------------------

/// Draw `cmds` into render target `rt` and restore the default one.
pub(super) fn draw(host: &ViseHost, atlas: &GameAtlas, rt: i32, cmds: &[DrawCmd]) -> GlassStats {
    if rt < 0 {
        return GlassStats::default();
    }
    let _ = native::call(
        host,
        native::SET_SCRIPT_GFX_DRAW_ORDER,
        NativeCall::new().i32(DRAW_ORDER),
    );
    let _ = native::call(host, native::SET_TEXT_RENDER_ID, NativeCall::new().i32(rt));
    let mut painter = Painter {
        host,
        atlas,
        count: 0,
        dropped: 0,
        clip: None,
    };
    for cmd in cmds {
        match cmd {
            DrawCmd::Rect {
                x,
                y,
                w,
                h,
                color,
                rounding,
            } => painter.rect(*x, *y, *w, *h, *color, *rounding),
            DrawCmd::RectOutline {
                x,
                y,
                w,
                h,
                color,
                rounding,
                thickness,
            } => painter.outline(*x, *y, *w, *h, *color, *rounding, *thickness),
            DrawCmd::Line {
                x1,
                y1,
                x2,
                y2,
                color,
                thickness,
            } => painter.line(*x1, *y1, *x2, *y2, *color, *thickness),
            DrawCmd::GradientRect {
                x,
                y,
                w,
                h,
                from,
                direction,
                rounding,
                ..
            } => {
                // No gradient in the sprite path: the top/left colour fills it.
                let _ = direction;
                painter.rect(*x, *y, *w, *h, *from, *rounding);
            }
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
            } => painter.text(*x, *y, text, *size_px, *color, *align, *weight, *max_width, *letter_spacing),
            DrawCmd::PushClip { x, y, w, h } => painter.push_clip(*x, *y, *w, *h),
            DrawCmd::PopClip => painter.clip = None,
            // Pixel canvases are an overlay feature (uploaded RGBA8); the
            // sprite path has no canvas.
            DrawCmd::Image { .. } => {}
        }
    }
    let _ = native::call(host, native::SET_TEXT_RENDER_ID, NativeCall::new().i32(0));
    GlassStats {
        sprites: painter.count,
        dropped: painter.dropped,
    }
}

#[derive(Clone, Copy)]
struct Clip {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

struct Painter<'a> {
    host: &'a ViseHost,
    atlas: &'a GameAtlas,
    count: u32,
    dropped: u32,
    clip: Option<Clip>,
}

fn rgba(color: Color) -> [i32; 4] {
    let c = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as i32;
    [c(color.r), c(color.g), c(color.b), c(color.a)]
}

impl<'a> Painter<'a> {
    /// One script sprite: `(u1, v1, u2, v2)` in atlas fractions.
    #[allow(clippy::too_many_arguments)]
    fn sprite(&mut self, x: f32, y: f32, w: f32, h: f32, color: Color, uv: [f32; 4]) {
        if w <= 0.0 || h <= 0.0 || !x.is_finite() || !y.is_finite() {
            return;
        }
        let [r, g, b, a] = rgba(color);
        if a <= 0 {
            return;
        }
        // Clip: shrink the piece to the intersection and move its UVs with it.
        let (mut x, mut y, mut w, mut h) = (x, y, w, h);
        let [mut u1, mut v1, mut u2, mut v2] = uv;
        if let Some(c) = self.clip {
            if x >= c.x + c.w || y >= c.y + c.h || x + w <= c.x || y + h <= c.y {
                return;
            }
            if x < c.x {
                u1 += (u2 - u1) * (c.x - x) / w;
                w -= c.x - x;
                x = c.x;
            }
            if y < c.y {
                v1 += (v2 - v1) * (c.y - y) / h;
                h -= c.y - y;
                y = c.y;
            }
            if x + w > c.x + c.w {
                u2 -= (u2 - u1) * (x + w - c.x - c.w) / w;
                w = c.x + c.w - x;
            }
            if y + h > c.y + c.h {
                v2 -= (v2 - v1) * (y + h - c.y - c.h) / h;
                h = c.y + c.h - y;
            }
        }
        if self.count >= SPRITE_BUDGET {
            self.dropped += 1;
            return;
        }
        let sw = GLASS_W as f32;
        let sh = GLASS_H as f32;
        let call = NativeCall::new()
            .u64(self.atlas.key)
            .i32(self.atlas.texture_hash as i32)
            .f32((x + w * 0.5) / sw)
            .f32((y + h * 0.5) / sh)
            .f32(w / sw)
            .f32(h / sh)
            .f32(0.0)
            .i32(r)
            .i32(g)
            .i32(b)
            .i32(a)
            .f32(u1)
            .f32(v1)
            .f32(u2)
            .f32(v2);
        if native::call(self.host, native::DRAW_SCRIPT_SPRITE_WITH_UV, call).is_some() {
            self.count += 1;
        }
    }

    /// UV of an atlas rectangle.
    fn uv(&self, r: &crate::bridge::vise::gameui::AtlasRect) -> [f32; 4] {
        let aw = self.atlas.width.max(1) as f32;
        let ah = self.atlas.height.max(1) as f32;
        [
            r.x as f32 / aw,
            r.y as f32 / ah,
            (r.x as f32 + r.w as f32) / aw,
            (r.y as f32 + r.h as f32) / ah,
        ]
    }

    fn white_uv(&self) -> [f32; 4] {
        match self.atlas.shapes.iter().find(|(n, _)| n == "white") {
            Some((_, r)) => {
                // Inset one pixel so filtering never picks up a neighbour.
                let aw = self.atlas.width.max(1) as f32;
                let ah = self.atlas.height.max(1) as f32;
                [
                    (r.x as f32 + 1.0) / aw,
                    (r.y as f32 + 1.0) / ah,
                    (r.x as f32 + r.w as f32 - 1.0) / aw,
                    (r.y as f32 + r.h as f32 - 1.0) / ah,
                ]
            }
            None => [0.0, 0.0, 1.0, 1.0],
        }
    }

    /// A plain (square) rectangle piece.
    fn block(&mut self, x: f32, y: f32, w: f32, h: f32, color: Color) {
        let uv = self.white_uv();
        self.sprite(x, y, w, h, color, uv);
    }

    /// A filled rectangle; `rounding` is drawn as four corner discs and two
    /// crossing rectangles (six sprites) when the atlas has a "circle" shape.
    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: Color, rounding: f32) {
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let r = rounding.min(w * 0.5).min(h * 0.5);
        let circle = self
            .atlas
            .shapes
            .iter()
            .find(|(n, _)| n == "circle")
            .map(|(_, r)| *r);
        match circle {
            Some(c) if r >= 1.0 => {
                let uv = self.uv(&c);
                let d = r * 2.0;
                self.block(x + r, y, w - d, h, color);
                self.block(x, y + r, w, h - d, color);
                self.sprite(x, y, d, d, color, uv);
                self.sprite(x + w - d, y, d, d, color, uv);
                self.sprite(x, y + h - d, d, d, color, uv);
                self.sprite(x + w - d, y + h - d, d, d, color, uv);
            }
            _ => self.block(x, y, w, h, color),
        }
    }

    fn outline(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        color: Color,
        rounding: f32,
        thickness: f32,
    ) {
        let t = thickness.max(1.0);
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let _ = rounding;
        // Four thin rectangles; they overlap at the corners, which is invisible
        // for an opaque colour and fine for a translucent one.
        self.block(x, y, w, t, color);
        self.block(x, y + h - t, w, t, color);
        self.block(x, y + t, t, h - 2.0 * t, color);
        self.block(x + w - t, y + t, t, h - 2.0 * t, color);
    }

    fn line(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, color: Color, thickness: f32) {
        let t = thickness.max(1.0);
        if (y1 - y2).abs() < 0.5 {
            self.block(x1.min(x2), y1 - t * 0.5, (x2 - x1).abs(), t, color);
        } else if (x1 - x2).abs() < 0.5 {
            self.block(x1 - t * 0.5, y1.min(y2), t, (y2 - y1).abs(), color);
        }
    }

    fn push_clip(&mut self, x: f32, y: f32, w: f32, h: f32) {
        let next = Clip { x, y, w, h };
        self.clip = Some(match self.clip {
            Some(c) => {
                let x0 = c.x.max(next.x);
                let y0 = c.y.max(next.y);
                let x1 = (c.x + c.w).min(next.x + next.w);
                let y1 = (c.y + c.h).min(next.y + next.h);
                Clip {
                    x: x0,
                    y: y0,
                    w: (x1 - x0).max(0.0),
                    h: (y1 - y0).max(0.0),
                }
            }
            None => next,
        });
    }

    /// The atlas face for a text weight.
    fn face(&self, weight: i32) -> Option<&crate::bridge::vise::gameui::AtlasFont> {
        let name = match weight {
            WEIGHT_SEMIBOLD => "bold",
            WEIGHT_BOLD => "condensed",
            _ => "plain",
        };
        self.atlas.fonts.iter().find(|f| f.face == name)
    }

    /// Draw one line of text: `x` is the left edge (or the centre / right edge
    /// with `align`), `y` the top of the line, as in `vise_draw_api_v1`.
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
        // Copied out of the atlas: `sprite` needs `&mut self` while we read
        // the glyph table.
        let Some(font) = self.face(weight).cloned() else {
            return;
        };
        let scale = size_px / font.size.max(1) as f32;
        // One character's step: its glyph advance plus the letter spacing.
        let advance_of = |code: u32| -> f32 {
            let adv = match font.glyphs.binary_search_by_key(&code, |g| g.code) {
                Ok(i) => font.glyphs[i].advance as f32 * scale,
                Err(_) => 0.0,
            };
            adv + letter_spacing
        };
        // Cut the text to max_width with a trailing ellipsis when asked.
        let mut shown: Vec<char> = text.chars().collect();
        if max_width > 0.0 {
            let width = |cs: &[char]| cs.iter().map(|c| advance_of(*c as u32)).sum::<f32>();
            if width(&shown) > max_width {
                let ell = advance_of('…' as u32);
                let mut keep = 0usize;
                let mut acc = 0.0f32;
                for (i, c) in shown.iter().enumerate() {
                    let a = advance_of(*c as u32);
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
        let width: f32 = shown.iter().map(|c| advance_of(*c as u32)).sum();
        let mut pen = if align == ALIGN_CENTER {
            x - width * 0.5
        } else if align == ALIGN_RIGHT {
            x - width
        } else {
            x
        };
        let pad = font.pad as f32 * scale;
        for ch in shown {
            let code = ch as u32;
            let Ok(i) = font.glyphs.binary_search_by_key(&code, |g| g.code) else {
                continue;
            };
            let g = font.glyphs[i];
            if ch != ' ' {
                let aw = self.atlas.width.max(1) as f32;
                let ah = self.atlas.height.max(1) as f32;
                let uv = [
                    g.x as f32 / aw,
                    g.y as f32 / ah,
                    (g.x as f32 + g.w as f32) / aw,
                    (g.y as f32 + g.h as f32) / ah,
                ];
                self.sprite(
                    pen + g.xoff as f32 * scale,
                    y - pad,
                    g.w as f32 * scale,
                    g.h as f32 * scale,
                    color,
                    uv,
                );
            }
            pen += g.advance as f32 * scale + letter_spacing;
        }
    }
}
