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
    // Opaque black before the first command, one 32-bit store per pixel.
    let words = unsafe { std::slice::from_raw_parts_mut(out.as_mut_ptr() as *mut u32, len / 4) };
    words.fill(u32::from_ne_bytes([0, 0, 0, 255]));
    raster_into(cmds, images, w, h, false, out);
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
            DrawCmd::GradientRect { x, y, w, h: hh, from, to, direction, rounding } => {
                4u8.hash(&mut h);
                for v in [x, y, w, hh, rounding] {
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


mod engine;
#[cfg(test)]
mod tests;

use engine::Raster;
