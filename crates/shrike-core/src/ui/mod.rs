//! Host-agnostic UI primitives: a per-tick draw list replayed by the host's
//! overlay callback.
//!
//! Core and its extensions push commands into a [`UiFrame`]; the host adapter
//! replays the frame on its overlay render thread every frame. The frame's
//! commands are cleared at the start of every
//! `Engine::tick` and rebuilt, so commands never accumulate. Uploaded images
//! ([`UiFrame::upload_image`]) are not per-frame: they stay until replaced.
//!
//! Coordinates are overlay pixels (origin top-left); the frame carries the
//! viewport size the host last reported, so a caller can anchor to a corner.

use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    pub const fn rgba(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }
}

pub const ALIGN_LEFT: i32 = 0;
pub const ALIGN_CENTER: i32 = 1;
pub const ALIGN_RIGHT: i32 = 2;

pub const WEIGHT_REGULAR: i32 = 0;
pub const WEIGHT_SEMIBOLD: i32 = 1;
pub const WEIGHT_BOLD: i32 = 2;

/// Left to right (the host's horizontal gradient direction).
pub const GRADIENT_HORIZONTAL: i32 = 0;
/// Top to bottom (the host's vertical gradient direction).
pub const GRADIENT_VERTICAL: i32 = 1;

/// One RGBA8 bitmap referenced by `DrawCmd::Image` (see
/// [`UiFrame::upload_image`]).
#[derive(Clone, Debug, PartialEq)]
pub struct ImageUpload {
    pub id: u64,
    pub width: u32,
    pub height: u32,
    /// `width * height * 4` bytes, row-major, straight RGBA. Shared (a video
    /// frame changes every tick: cloning 675 KiB per tick just to hand it to
    /// the host is waste — the host reads the same allocation).
    pub rgba: std::sync::Arc<[u8]>,
    /// A video frame: the host draws it as its own game picture over the
    /// screen picture instead of compositing it into that picture (the frame
    /// changes every tick, so compositing it would re-upload the whole screen
    /// each time). See [`UiFrame::upload_video_image`].
    pub video: bool,
    /// Version of this video image: bumped by every
    /// [`UiFrame::upload_video_image`] of the same id, so the host can skip
    /// an upload when this image did not advance (other videos on the same
    /// screen must not force this one up).
    pub serial: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum DrawCmd {
    Rect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        color: Color,
        rounding: f32,
    },
    /// Rounded rectangle border (`thickness` pixels wide).
    RectOutline {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        color: Color,
        rounding: f32,
        thickness: f32,
    },
    Line {
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        color: Color,
        thickness: f32,
    },
    /// Linear gradient from `from` (left/top) to `to` (right/bottom), with
    /// rounded corners of `rounding` pixels (0 = square).
    GradientRect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        from: Color,
        to: Color,
        direction: i32,
        rounding: f32,
    },
    Text {
        x: f32,
        y: f32,
        text: String,
        size_px: f32,
        color: Color,
        align: i32,
        weight: i32,
        /// When > 0, the text is cut (with a trailing `…`) to fit this width.
        max_width: f32,
        /// Extra advance after every character, in px (CSS `letter-spacing`).
        letter_spacing: f32,
    },
    /// Clip subsequent commands to this rectangle; pair with `PopClip`.
    PushClip {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    },
    PopClip,
    /// Draw an uploaded image (`UiFrame::upload_image`) tinted by `color`
    /// (`Color::rgba(1,1,1,1)` = as uploaded).
    Image {
        id: u64,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        color: Color,
    },
}

/// One frame of draw commands plus the viewport size last reported by the host.
#[derive(Clone, Debug, Default)]
pub struct UiFrame {
    pub width: f32,
    pub height: f32,
    /// The last complete frame. Readers (the host's overlay, the phone
    /// display, the dev server) only ever see this list: a frame being built
    /// lives in `back` until [`UiFrame::commit`] swaps it in, so nobody can
    /// catch a half-drawn frame or an emptied one.
    pub cmds: Vec<DrawCmd>,
    /// The frame being built between [`UiFrame::begin`] and `commit`.
    pub(crate) back: Vec<DrawCmd>,
    pub(crate) building: bool,
    /// Registered images (persist across frames; see [`UiFrame::upload_image`]).
    pub images: Vec<ImageUpload>,
    /// Bumped on every image change so the host only re-reads the list then.
    pub images_generation: u64,
    /// Retained UI nodes (see DESIGN-retained-ui-tree.md); ids stay valid while
    /// the node lives.
    pub tree: tree::Tree,
}

impl UiFrame {
    /// Start building a frame: draw calls go to a private buffer and the
    /// published [`UiFrame::cmds`] stays the last complete frame until
    /// [`UiFrame::commit`]. Uploaded images stay.
    pub fn begin(&mut self) {
        debug_assert!(!self.building, "UiFrame::begin without commit");
        self.back.clear();
        self.building = true;
    }

    /// Publish the frame [`UiFrame::begin`] built, in one step: readers see
    /// either the previous complete frame or this one, never a mix.
    pub fn commit(&mut self) {
        if !self.building {
            return;
        }
        std::mem::swap(&mut self.cmds, &mut self.back);
        self.back.clear();
        self.building = false;
    }

    /// Throw away the frame being built ([`UiFrame::begin`] without
    /// [`UiFrame::commit`]): the published list stays the last complete frame.
    /// A failed app draw keeps its previous frame on the glass this way
    /// without keeping a second copy of it around.
    pub fn discard(&mut self) {
        if !self.building {
            return;
        }
        self.back.clear();
        self.building = false;
    }

    /// The commands being built: the back buffer while a frame is being built
    /// (`begin` without `commit`), otherwise the published list.
    pub fn cmds_mut(&mut self) -> &mut Vec<DrawCmd> {
        if self.building {
            &mut self.back
        } else {
            &mut self.cmds
        }
    }

    fn push(&mut self, cmd: DrawCmd) {
        self.cmds_mut().push(cmd);
    }

    /// Clear the per-frame commands being built. Uploaded images stay.
    pub fn clear(&mut self) {
        self.cmds_mut().clear();
    }

    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: Color, rounding: f32) {
        self.push(DrawCmd::Rect {
            x,
            y,
            w,
            h,
            color,
            rounding,
        });
    }

    pub fn rect_outline(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        color: Color,
        rounding: f32,
        thickness: f32,
    ) {
        self.push(DrawCmd::RectOutline {
            x,
            y,
            w,
            h,
            color,
            rounding,
            thickness,
        });
    }

    pub fn line(
        &mut self,
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        color: Color,
        thickness: f32,
    ) {
        self.push(DrawCmd::Line {
            x1,
            y1,
            x2,
            y2,
            color,
            thickness,
        });
    }

    pub fn gradient_rect(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        from: Color,
        to: Color,
        direction: i32,
        rounding: f32,
    ) {
        self.push(DrawCmd::GradientRect {
            x,
            y,
            w,
            h,
            from,
            to,
            direction,
            rounding,
        });
    }

    pub fn text(
        &mut self,
        x: f32,
        y: f32,
        text: impl Into<String>,
        size_px: f32,
        color: Color,
        align: i32,
        weight: i32,
    ) {
        self.push(DrawCmd::Text {
            x,
            y,
            text: text.into(),
            size_px,
            color,
            align,
            weight,
            max_width: 0.0,
            letter_spacing: 0.0,
        });
    }

    /// Like [`UiFrame::text`] but cut to `max_width` pixels (trailing `…`).
    #[allow(clippy::too_many_arguments)]
    pub fn text_max(
        &mut self,
        x: f32,
        y: f32,
        text: impl Into<String>,
        size_px: f32,
        color: Color,
        align: i32,
        weight: i32,
        max_width: f32,
    ) {
        self.push(DrawCmd::Text {
            x,
            y,
            text: text.into(),
            size_px,
            color,
            align,
            weight,
            max_width,
            letter_spacing: 0.0,
        });
    }

    /// Like [`UiFrame::text_max`], with extra space between the characters
    /// (`letter_spacing` px after each one). `max_width` 0 = no cut.
    #[allow(clippy::too_many_arguments)]
    pub fn text_spaced(
        &mut self,
        x: f32,
        y: f32,
        text: impl Into<String>,
        size_px: f32,
        color: Color,
        align: i32,
        weight: i32,
        max_width: f32,
        letter_spacing: f32,
    ) {
        self.push(DrawCmd::Text {
            x,
            y,
            text: text.into(),
            size_px,
            color,
            align,
            weight,
            max_width,
            letter_spacing,
        });
    }

    pub fn push_clip(&mut self, x: f32, y: f32, w: f32, h: f32) {
        self.push(DrawCmd::PushClip { x, y, w, h });
    }

    pub fn pop_clip(&mut self) {
        self.push(DrawCmd::PopClip);
    }

    /// Draw an image registered with [`UiFrame::upload_image`].
    pub fn image(&mut self, id: u64, x: f32, y: f32, w: f32, h: f32, color: Color) {
        self.push(DrawCmd::Image {
            id,
            x,
            y,
            w,
            h,
            color,
        });
    }

    /// Register (or replace) an RGBA8 bitmap under `id`. Persists across
    /// frames until replaced; the host uploads it once.
    pub fn upload_image(&mut self, id: u64, width: u32, height: u32, rgba: Vec<u8>) {
        debug_assert_eq!(rgba.len(), (width as usize) * (height as usize) * 4);
        // Every upload bumps the image's serial (video or not): the host's
        // dirty-box diff must repaint an image op whose pixels changed even
        // though the command itself is identical (a cover image finishing
        // its download, say).
        let serial = match self.images.iter().find(|i| i.id == id) {
            Some(prev) => prev.serial.wrapping_add(1),
            None => 1,
        };
        let img = ImageUpload {
            id,
            width,
            height,
            rgba: rgba.into(),
            video: false,
            serial,
        };
        match self.images.iter_mut().find(|i| i.id == id) {
            Some(slot) => *slot = img,
            None => self.images.push(img),
        }
        self.images_generation = self.images_generation.wrapping_add(1);
    }

    /// Register (or replace) a video frame under `id`. Like `upload_image`,
    /// but the image is flagged as a video layer (`ImageUpload::video`) and
    /// only this image's [`ImageUpload::serial`] moves: the screen picture the
    /// host keeps stays valid while the video advances.
    pub fn upload_video_image(&mut self, id: u64, width: u32, height: u32, rgba: Vec<u8>) {
        debug_assert_eq!(rgba.len(), (width as usize) * (height as usize) * 4);
        // The image's own version: only THIS image's host picture follows it.
        let serial = match self.images.iter().find(|i| i.id == id) {
            Some(prev) => prev.serial.wrapping_add(1),
            None => 1,
        };
        let img = ImageUpload {
            id,
            width,
            height,
            rgba: rgba.into(),
            video: true,
            serial,
        };
        match self.images.iter_mut().find(|i| i.id == id) {
            Some(slot) => *slot = img,
            None => self.images.push(img),
        }
    }
}

/// Handle shared between Core (tick side) and the host overlay callback
/// (render thread).
pub type SharedUi = Arc<Mutex<UiFrame>>;

pub fn shared() -> SharedUi {
    Arc::new(Mutex::new(UiFrame::default()))
}
pub mod tree;
mod toast;
pub use toast::*;

#[cfg(test)]
mod tests {
    use super::*;


    #[test]
    fn commands_land_in_order() {
        let mut f = UiFrame::default();
        let white = Color::rgba(1.0, 1.0, 1.0, 1.0);
        f.push_clip(0.0, 0.0, 100.0, 50.0);
        f.rect_outline(1.0, 2.0, 3.0, 4.0, white, 2.0, 1.0);
        f.line(0.0, 0.0, 10.0, 10.0, white, 1.5);
        f.gradient_rect(0.0, 0.0, 10.0, 10.0, white, white, GRADIENT_VERTICAL, 0.0);
        f.text_max(5.0, 5.0, "hello", 14.0, white, ALIGN_LEFT, WEIGHT_REGULAR, 80.0);
        f.pop_clip();
        assert_eq!(f.cmds.len(), 6);
        assert!(matches!(f.cmds[0], DrawCmd::PushClip { .. }));
        assert!(matches!(f.cmds[5], DrawCmd::PopClip));
        assert!(matches!(
            f.cmds[4],
            DrawCmd::Text { max_width, .. } if max_width == 80.0
        ));
    }

    #[test]
    fn video_images_do_not_invalidate_the_screen_picture() {
        let mut f = UiFrame::default();
        f.upload_image(7, 2, 2, vec![0u8; 16]);
        let screen_gen = f.images_generation;
        f.upload_video_image(9, 2, 2, vec![1u8; 16]);
        assert_eq!(f.images_generation, screen_gen, "the screen picture stays valid while the video advances");
        assert!(f.images.iter().find(|i| i.id == 9).unwrap().video);
        assert_eq!(f.images.iter().find(|i| i.id == 9).unwrap().serial, 1);
        assert!(!f.images.iter().find(|i| i.id == 7).unwrap().video);
        // The image's serial follows only its own frames.
        f.upload_video_image(9, 2, 2, vec![3u8; 16]);
        assert_eq!(f.images.iter().find(|i| i.id == 9).unwrap().serial, 2);
        f.upload_video_image(11, 2, 2, vec![4u8; 16]);
        assert_eq!(f.images.iter().find(|i| i.id == 9).unwrap().serial, 2, "another video does not move this one");
        // Re-uploading the plain image still moves the screen generation.
        f.upload_image(7, 2, 2, vec![2u8; 16]);
        assert!(f.images_generation > screen_gen);
    }

    #[test]
    fn upload_image_replaces_in_place_and_clear_keeps_it() {
        let mut f = UiFrame::default();
        f.upload_image(7, 2, 2, vec![0u8; 16]);
        let gen1 = f.images_generation;
        f.upload_image(7, 2, 2, vec![255u8; 16]);
        assert_eq!(f.images.len(), 1);
        assert!(f.images_generation > gen1);
        assert_eq!(f.images[0].rgba[0], 255);
        f.clear();
        assert!(f.cmds.is_empty());
        assert_eq!(f.images.len(), 1);
    }

    #[test]
    fn a_frame_is_published_in_one_step() {
        // Readers only ever see a complete frame: while the next one is being
        // built the previous one stays published, and `commit` swaps it in.
        let mut f = UiFrame::default();
        f.begin();
        f.rect(0.0, 0.0, 10.0, 10.0, Color::rgba(1.0, 1.0, 1.0, 1.0), 0.0);
        assert!(f.cmds.is_empty(), "nothing is published before commit");
        f.commit();
        assert_eq!(f.cmds.len(), 1);
        // The next frame starts empty in the back buffer; the published list
        // is untouched until commit, even though drawing has begun.
        f.begin();
        assert_eq!(f.cmds.len(), 1, "the previous frame is still what readers see");
        f.text(0.0, 0.0, "next", 12.0, Color::rgba(1.0, 1.0, 1.0, 1.0), 0, 0);
        f.text(0.0, 20.0, "frame", 12.0, Color::rgba(1.0, 1.0, 1.0, 1.0), 0, 0);
        assert_eq!(f.cmds.len(), 1);
        f.commit();
        assert_eq!(f.cmds.len(), 2, "the new frame replaced it in one step");
        // An app that draws nothing closes its screen: commit publishes an
        // empty frame (not a leftover one).
        f.begin();
        f.commit();
        assert!(f.cmds.is_empty());
        // Drawing without begin() still goes straight to the published list
        // (tests and direct callers).
        f.rect(0.0, 0.0, 1.0, 1.0, Color::rgba(1.0, 1.0, 1.0, 1.0), 0.0);
        assert_eq!(f.cmds.len(), 1);
    }
}
