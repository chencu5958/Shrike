//! Software rasterizer: draws a Core draw list ([`DrawCmd`]) into an RGBA8
//! image on the CPU.
//!
//! The phone display path needs one image per frame, not one sprite per glyph:
//! the game allows 400 script sprites a frame across every script. The host
//! adapter rasterizes the phone display's frame with this and uploads the
//! pixels as a single game picture (`picture_rgba`), then draws that picture
//! as one sprite - the sprite budget no longer depends on how much UI there is.
//!
//! [`render`] starts from opaque black (the phone glass shows black, not the
//! game's home screen, under a transparent UI); [`render_transparent`] starts
//! from fully transparent pixels, for a card that is drawn over the game
//! (the overlay toast, which carries Core's own font and its CJK fallback).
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
    let len = (w as usize) * (h as usize) * 4;
    out.clear();
    out.reserve(len);
    // SAFETY: u8 has no invalid values; every byte is written just below.
    unsafe {
        out.set_len(len);
    }
    // Opaque black before the first command, one 32-bit store per pixel —
    // skipped when the first command is itself a full-screen opaque
    // rectangle (every phone page opens with one): painting it replaces the
    // prefill byte for byte.
    let full_screen_fill = match cmds.first() {
        Some(DrawCmd::Rect { x, y, w: rw, h: rh, color, rounding }) => {
            *x <= 0.0
                && *y <= 0.0
                && *x + *rw >= w as f32
                && *y + *rh >= h as f32
                && color.a >= 1.0
                && *rounding < 0.5
        }
        _ => false,
    };
    if !full_screen_fill {
        // SAFETY: u8 has no invalid values; every byte is written just below.
        unsafe {
            out.set_len(len);
        }
        let words = unsafe { std::slice::from_raw_parts_mut(out.as_mut_ptr() as *mut u32, len / 4) };
        words.fill(u32::from_ne_bytes([0, 0, 0, 255]));
    } else {
        // SAFETY: as above; the raster pass writes every pixel this frame.
        unsafe {
            out.set_len(len);
        }
    }
    raster_into(cmds, images, w, h, false, out);
}

/// Like [`render_into`], but repaints only `box`: the region is cleared to
/// the opaque background and the commands are rasterized clipped to it, so
/// everything outside keeps the buffer's previous content (the caller passes
/// the buffer that still holds the last uploaded frame). Use
/// [`dirty_box`] to compute a safe region; the full picture is still
/// uploaded afterwards (one atomic texture swap).
pub fn render_into_partial(
    cmds: &[DrawCmd],
    images: &[ImageUpload],
    w: u32,
    h: u32,
    box_: DirtyBox,
    out: &mut Vec<u8>,
) {
    let len = (w as usize) * (h as usize) * 4;
    if out.len() != len {
        // The buffer does not hold a previous frame (an empty one, or not
        // this size): there is nothing to keep outside the box, and
        // leaving it as it is would show uninitialised memory there.
        render_into(cmds, images, w, h, out);
        return;
    }
    out.clear();
    out.reserve(len);
    // SAFETY: u8 has no invalid values; every pixel inside the box is
    // written right below, and outside it the caller's previous content
    // stays (nothing changed there — see [`dirty_box`]).
    unsafe {
        out.set_len(len);
    }
    let (bx0, by0, bx1, by1) = box_.pixels(w, h);
    let clear_word = u32::from_ne_bytes([0, 0, 0, 255]);
    for py in by0..by1 {
        let start = ((py * w as i32 + bx0) * 4) as usize;
        let n = (bx1 - bx0) as usize;
        if n > 0 {
            // SAFETY: as above; the span is 4-byte aligned.
            let words = unsafe {
                std::slice::from_raw_parts_mut(out.as_mut_ptr().add(start) as *mut u32, n)
            };
            words.fill(clear_word);
        }
    }
    // The clip must cover EXACTLY the cleared integer region. The raw float
    // box would leave the edge column/row cleared but unpainted when box_.x1
    // is fractional: engine bounds truncate the clip edge (`as i32`) while
    // the clear ceil()s it, so a 1px black line survived at the box's right
    // and bottom edges — and stayed there on every later frame the box
    // didn't cover (the accumulating "black stripe" artifact). Integral
    // clip == integral clear: every cleared pixel is repainted, so the
    // region matches a full repaint pixel for pixel.
    let mut r = Raster {
        w: w as i32,
        h: h as i32,
        px: std::mem::take(out),
        cmds,
        images,
        clip: vec![[bx0 as f32, by0 as f32, (bx1 - bx0) as f32, (by1 - by0) as f32]],
        transparent: false,
    };
    r.run();
    *out = r.px;
}

/// Rasterize `cmds` into a `w` x `h` RGBA8 image (row-major, straight alpha)
/// that starts fully transparent, so it can be drawn over other content.
pub fn render_transparent(cmds: &[DrawCmd], images: &[ImageUpload], w: u32, h: u32) -> Vec<u8> {
    let mut out = Vec::new();
    render_transparent_into(cmds, images, w, h, &mut out);
    out
}

/// Like [`render_transparent`], but reuses `out`.
pub fn render_transparent_into(
    cmds: &[DrawCmd],
    images: &[ImageUpload],
    w: u32,
    h: u32,
    out: &mut Vec<u8>,
) {
    out.clear();
    out.resize((w as usize) * (h as usize) * 4, 0);
    raster_into(cmds, images, w, h, true, out);
}

/// Run the rasterizer over `out` (already sized and cleared): `transparent`
/// keeps the alpha channel of the destination (source-over on straight
/// alpha), otherwise the pixels stay opaque.
fn raster_into(
    cmds: &[DrawCmd],
    images: &[ImageUpload],
    w: u32,
    h: u32,
    transparent: bool,
    out: &mut Vec<u8>,
) {
    let mut r = Raster {
        w: w as i32,
        h: h as i32,
        px: std::mem::take(out),
        cmds,
        images,
        clip: Vec::new(),
        transparent,
    };
    r.run();
    *out = r.px;
}

/// Cheap content hash of a draw list: an unchanged frame is not rasterized
/// again (a static screen costs nothing per frame).
fn hash_color(h: &mut FnvHasher, c: Color) {
    use std::hash::Hasher;
    for v in [c.r, c.g, c.b, c.a] {
        h.write_u32(v.to_bits());
    }
}

/// One video layer the host draws as its own game picture over the screen
/// picture: a video frame changes every tick, so compositing it into the
/// screen picture would re-upload the whole screen each time (see
/// [`split_video`]).
pub struct VideoLayer {
    /// The image's frame id (`UiFrame::upload_video_image` key): the host
    /// derives a stable game picture name from it.
    pub image_id: u64,
    pub width: u32,
    pub height: u32,
    /// `width * height * 4` RGBA bytes, shared with the frame's image entry
    /// (a video frame is 675 KiB: cloning it per tick is waste).
    pub rgba: std::sync::Arc<[u8]>,
    /// Destination rect in glass pixels.
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// The draw op's tint alpha (0..1); 1 draws the frame as uploaded.
    pub alpha: f32,
    /// The image's version (`ImageUpload::serial`): the host skips the
    /// upload when this did not advance.
    pub serial: u64,
}

/// Split a frame's commands into the screen picture part and its video
/// layers. Every [`DrawCmd::Image`] that references a video-flagged image
/// (`UiFrame::upload_video_image`) is removed from the returned commands (so
/// the screen picture does not embed the frame and only changes when the
/// chrome around it changes) and reported as a layer with its destination
/// rect. Layers keep draw order; a video frame drawn twice yields two layers.
/// An Image op without a matching image in `images` is left alone (the
/// raster skips it like any missing image).
pub fn split_video(cmds: &[DrawCmd], images: &[ImageUpload]) -> (Vec<DrawCmd>, Vec<VideoLayer>) {
    let is_video = |id: u64| images.iter().any(|i| i.id == id && i.video);
    let mut base = Vec::with_capacity(cmds.len());
    let mut layers = Vec::new();
    for cmd in cmds {
        if let DrawCmd::Image { id, x, y, w, h, color } = cmd {
            if is_video(*id) {
                if let Some(img) = images.iter().find(|i| i.id == *id) {
                    layers.push(VideoLayer {
                        image_id: *id,
                        width: img.width,
                        height: img.height,
                        rgba: img.rgba.clone(),
                        x: *x,
                        y: *y,
                        w: *w,
                        h: *h,
                        alpha: color.a,
                        serial: img.serial,
                    });
                }
                continue;
            }
        }
        base.push(cmd.clone());
    }
    (base, layers)
}

/// The region of the screen picture that changed between two frames: the
/// union of the bounds of the draw commands that differ (old and new
/// position, padded). `render_into_partial` repaints exactly this region —
/// the upload stays the whole picture (one atomic swap), so the frame
/// generation tile tearing that killed the 4 x 6 grid cannot come back.
#[derive(Clone, Copy, Debug)]
pub struct DirtyBox {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

impl DirtyBox {
    /// Pixel bounds (i32, clamped to the picture).
    fn pixels(&self, w: u32, h: u32) -> (i32, i32, i32, i32) {
        let x0 = self.x0.floor().max(0.0) as i32;
        let y0 = self.y0.floor().max(0.0) as i32;
        let x1 = self.x1.ceil().min(w as f32) as i32;
        let y1 = self.y1.ceil().min(h as f32) as i32;
        (x0, y0, x1.min(w as i32), y1.min(h as i32))
    }
}

/// The paint bounds of one command (conservative, a couple of pixels wide:
/// antialiased coverage reaches just past the geometry).
fn op_box(cmd: &DrawCmd) -> (f32, f32, f32, f32) {
    const PAD: f32 = 2.0;
    let r = |x0: f32, y0: f32, x1: f32, y1: f32| (x0 - PAD, y0 - PAD, x1 + PAD, y1 + PAD);
    match cmd {
        DrawCmd::Rect { x, y, w, h, .. } | DrawCmd::GradientRect { x, y, w, h, .. } => {
            r(*x, *y, *x + *w, *y + *h)
        }
        DrawCmd::RectOutline { x, y, w, h, thickness, .. } => {
            r(*x - *thickness, *y - *thickness, *x + *w + *thickness, *y + *h + *thickness)
        }
        DrawCmd::Line { x1, y1, x2, y2, thickness, .. } => {
            let t = *thickness;
            r(x1.min(*x2) - t, y1.min(*y2) - t, x1.max(*x2) + t, y1.max(*y2) + t)
        }
        DrawCmd::Text { x, y, text, size_px, align, weight, max_width, letter_spacing, .. } => {
            // The engine lays the text out with the same per-character
            // advances `font::measure` sums, then places the pen so the line
            // is centered on `x` or ENDS at `x` (right-aligned): the painted
            // region extends LEFT of x. Bound the laid-out width exactly and
            // add a glyph-ink margin for bearings that spill past the
            // advances (j, quotes, CJK brackets). Assuming the pen starts at
            // x leaves the leftmost old glyphs unpainted — ghosts.
            let style = font::Style::from_weight(*weight);
            let mut wide = font::measure(style, text, *size_px) + *letter_spacing * text.chars().count() as f32;
            if *max_width > 0.0 {
                // The engine cuts to max_width, ellipsis included within it.
                wide = wide.min(*max_width);
            }
            let ink = PAD + size_px * 0.3;
            let (px0, px1) = match *align {
                ALIGN_CENTER => (*x - wide * 0.5, *x + wide * 0.5),
                ALIGN_RIGHT => (*x - wide, *x),
                _ => (*x, *x + wide),
            };
            (px0 - ink, *y - size_px * 0.3 - PAD, px1 + ink, *y + size_px * 1.6 + PAD)
        }
        DrawCmd::PushClip { x, y, w, h } | DrawCmd::Image { x, y, w, h, .. } => {
            r(*x, *y, *x + *w, *y + *h)
        }
        DrawCmd::PopClip => (f32::MAX, f32::MAX, f32::MIN, f32::MIN),
    }
}

/// What part of the screen picture changed between `prev` and `cmds`:
/// `None` when the whole picture must be repainted (different command
/// counts — a safe full redraw), or the padded union box of the commands
/// that differ (old and new bounds). Commands compared per index: the kit
/// re-renders the same tree shape every tick, so equal indices mean equal
/// content; any structural change falls back to a full repaint.
pub fn dirty_box(
    cmds: &[DrawCmd],
    prev: &[DrawCmd],
    images: &[ImageUpload],
    prev_images: &[ImageUpload],
    w: u32,
    h: u32,
) -> Option<DirtyBox> {
    if cmds.len() != prev.len() {
        return None;
    }
    // An image whose serial advanced has new pixels even though its draw
    // command is identical: its ops must be repainted.
    let serial = |list: &[ImageUpload], id: u64| -> Option<u64> {
        list.iter().find(|i| i.id == id).map(|i| i.serial)
    };
    let image_changed = |id: u64| -> bool {
        serial(images, id) != serial(prev_images, id)
    };
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for (a, b) in prev.iter().zip(cmds.iter()) {
        if a != b {
            for op in [a, b] {
                let (ox0, oy0, ox1, oy1) = op_box(op);
                if ox1 < ox0 || oy1 < oy0 {
                    continue; // PopClip has no bounds
                }
                x0 = x0.min(ox0);
                y0 = y0.min(oy0);
                x1 = x1.max(ox1);
                y1 = y1.max(oy1);
            }
        } else if let DrawCmd::Image { id, .. } = b {
            if image_changed(*id) {
                let (ox0, oy0, ox1, oy1) = op_box(b);
                if ox1 >= ox0 && oy1 >= oy0 {
                    x0 = x0.min(ox0);
                    y0 = y0.min(oy0);
                    x1 = x1.max(ox1);
                    y1 = y1.max(oy1);
                }
            }
        }
    }
    if x1 < x0 || y1 < y0 {
        return None;
    }
    Some(DirtyBox {
        x0: (x0 - 2.0).max(0.0),
        y0: (y0 - 2.0).max(0.0),
        x1: (x1 + 2.0).min(w as f32),
        y1: (y1 + 2.0).min(h as f32),
    })
}

/// FNV-1a `std::hash::Hasher` for the frame hash: the whole draw list is
/// hashed every tick and only equality matters, so the cheaper hasher beats
/// SipHash (the default) with identical skip semantics.
pub(crate) struct FnvHasher(pub(crate) u64);

impl FnvHasher {
    const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;

    fn mix_u64(&mut self, v: u64) {
        // Four independent FNV steps so byte order inside the word matters.
        for b in v.to_le_bytes() {
            self.0 ^= u64::from(b);
            self.0 = self.0.wrapping_mul(Self::PRIME);
        }
    }
}

impl std::hash::Hasher for FnvHasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 ^= u64::from(b);
            self.0 = self.0.wrapping_mul(Self::PRIME);
        }
    }

    fn write_u8(&mut self, v: u8) {
        self.0 ^= u64::from(v);
        self.0 = self.0.wrapping_mul(Self::PRIME);
    }

    fn write_u32(&mut self, v: u32) {
        self.mix_u64(u64::from(v));
    }

    fn write_u64(&mut self, v: u64) {
        self.mix_u64(v);
    }
}

pub fn frame_hash(cmds: &[DrawCmd]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = FnvHasher(FnvHasher::OFFSET);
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
            DrawCmd::GradientRect { x, y, w, h: hh, from, to, direction, rounding } => {
                4u8.hash(&mut h);
                for v in [x, y, w, hh, rounding] {
                    v.to_bits().hash(&mut h);
                }
                hash_color(&mut h, *from);
                hash_color(&mut h, *to);
                direction.hash(&mut h);
            }
            DrawCmd::Text { x, y, text, size_px, color, align, weight, max_width, letter_spacing } => {
                5u8.hash(&mut h);
                for v in [x, y, size_px, max_width, letter_spacing] {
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


mod engine;
mod lerp;
#[cfg(test)]
mod tests;

use engine::Raster;
pub use lerp::lerp_cmds;
