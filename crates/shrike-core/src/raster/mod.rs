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
    /// `width * height * 4` RGBA bytes.
    pub rgba: Vec<u8>,
    /// Destination rect in glass pixels.
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// The draw op's tint alpha (0..1); 1 draws the frame as uploaded.
    pub alpha: f32,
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
                    });
                }
                continue;
            }
        }
        base.push(cmd.clone());
    }
    (base, layers)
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
