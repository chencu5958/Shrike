//! Host-agnostic UI primitives: a per-tick draw list replayed by the host's
//! overlay callback.
//!
//! Core and its extensions push commands into a [`UiFrame`]; the host adapter
//! (`bridge::vise::hud`) replays the frame on its overlay render
//! thread every frame. The frame's commands are cleared at the start of every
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

/// Left to right (`VISE_GRADIENT_HORIZONTAL`).
pub const GRADIENT_HORIZONTAL: i32 = 0;
/// Top to bottom (`VISE_GRADIENT_VERTICAL`).
pub const GRADIENT_VERTICAL: i32 = 1;

/// One RGBA8 bitmap referenced by `DrawCmd::Image` (see
/// [`UiFrame::upload_image`]).
#[derive(Clone, Debug, PartialEq)]
pub struct ImageUpload {
    pub id: u64,
    pub width: u32,
    pub height: u32,
    /// `width * height * 4` bytes, row-major, straight RGBA.
    pub rgba: Vec<u8>,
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
    /// Linear gradient from `from` (left/top) to `to` (right/bottom).
    GradientRect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        from: Color,
        to: Color,
        direction: i32,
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
    pub cmds: Vec<DrawCmd>,
    /// Registered images (persist across frames; see [`UiFrame::upload_image`]).
    pub images: Vec<ImageUpload>,
    /// Bumped on every image change so the host only re-reads the list then.
    pub images_generation: u64,
}

impl UiFrame {
    /// Clear the per-frame commands. Uploaded images stay.
    pub fn clear(&mut self) {
        self.cmds.clear();
    }

    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: Color, rounding: f32) {
        self.cmds.push(DrawCmd::Rect {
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
        self.cmds.push(DrawCmd::RectOutline {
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
        self.cmds.push(DrawCmd::Line {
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
    ) {
        self.cmds.push(DrawCmd::GradientRect {
            x,
            y,
            w,
            h,
            from,
            to,
            direction,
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
        self.cmds.push(DrawCmd::Text {
            x,
            y,
            text: text.into(),
            size_px,
            color,
            align,
            weight,
            max_width: 0.0,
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
        self.cmds.push(DrawCmd::Text {
            x,
            y,
            text: text.into(),
            size_px,
            color,
            align,
            weight,
            max_width,
        });
    }

    pub fn push_clip(&mut self, x: f32, y: f32, w: f32, h: f32) {
        self.cmds.push(DrawCmd::PushClip { x, y, w, h });
    }

    pub fn pop_clip(&mut self) {
        self.cmds.push(DrawCmd::PopClip);
    }

    /// Draw an image registered with [`UiFrame::upload_image`].
    pub fn image(&mut self, id: u64, x: f32, y: f32, w: f32, h: f32, color: Color) {
        self.cmds.push(DrawCmd::Image {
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
        let img = ImageUpload {
            id,
            width,
            height,
            rgba,
        };
        match self.images.iter_mut().find(|i| i.id == id) {
            Some(slot) => *slot = img,
            None => self.images.push(img),
        }
        self.images_generation = self.images_generation.wrapping_add(1);
    }
}

/// Handle shared between Core (tick side) and the host overlay callback
/// (render thread).
pub type SharedUi = Arc<Mutex<UiFrame>>;

pub fn shared() -> SharedUi {
    Arc::new(Mutex::new(UiFrame::default()))
}

/// Toast severity: accent colour and badge glyph.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Success,
    Warning,
    Error,
}

impl ToastKind {
    /// Accent colour of the bar, badge and glyph.
    pub fn accent(self) -> Color {
        match self {
            ToastKind::Info => Color::rgba(0.35, 0.65, 1.00, 1.0),
            ToastKind::Success => Color::rgba(0.20, 0.85, 0.45, 1.0),
            ToastKind::Warning => Color::rgba(1.00, 0.72, 0.25, 1.0),
            ToastKind::Error => Color::rgba(0.95, 0.33, 0.33, 1.0),
        }
    }

    /// Glyph in the badge.
    pub fn glyph(self) -> &'static str {
        match self {
            ToastKind::Info => "i",
            ToastKind::Success => "OK",
            ToastKind::Warning => "!",
            ToastKind::Error => "x",
        }
    }
}

/// Seconds a toast takes to slide in from the right, to fade in, and to fade
/// out at the end of its life.
pub const TOAST_SLIDE_IN_S: f32 = 0.22;
pub const TOAST_FADE_IN_S: f32 = 0.14;
pub const TOAST_FADE_OUT_S: f32 = 0.40;
/// How far right the toast starts before sliding into place.
pub const TOAST_SLIDE_PX: f32 = 48.0;

const TOAST_MARGIN: f32 = 24.0;
const TOAST_W: f32 = 380.0;
const TOAST_H: f32 = 64.0;

fn ease_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t) * (1.0 - t) * (1.0 - t)
}

fn faded(c: Color, k: f32) -> Color {
    Color::rgba(c.r, c.g, c.b, c.a * k)
}

/// Animated bottom-right toast: a dark card with a coloured accent bar, a
/// badge and one line of text. The badge is the image `icon` (an id
/// registered with [`UiFrame::upload_image`]) when present, otherwise the
/// `kind` glyph on a tinted square. It slides in from the right, holds, then
/// fades out. `age` is the seconds since it appeared and `total` its lifetime
/// in seconds; `width`/`height` are the viewport size.
pub fn bottom_right_toast(
    frame: &mut UiFrame,
    text: &str,
    kind: ToastKind,
    icon: Option<u64>,
    age: f32,
    total: f32,
) {
    let (vw, vh) = (frame.width, frame.height);
    if vw <= 0.0 || vh <= 0.0 || total <= 0.0 {
        return;
    }
    let age = age.clamp(0.0, total);
    let remaining = total - age;
    let slide = ease_out(age / TOAST_SLIDE_IN_S);
    let alpha = (age / TOAST_FADE_IN_S)
        .min(remaining / TOAST_FADE_OUT_S)
        .clamp(0.0, 1.0);
    if alpha <= 0.0 {
        return;
    }

    let x = vw - TOAST_MARGIN - TOAST_W + (1.0 - slide) * TOAST_SLIDE_PX;
    let y = vh - TOAST_MARGIN - TOAST_H;
    let accent = kind.accent();

    frame.rect(
        x,
        y,
        TOAST_W,
        TOAST_H,
        Color::rgba(0.05, 0.07, 0.10, 0.90 * alpha),
        10.0,
    );
    frame.rect(x, y, 4.0, TOAST_H, faded(accent, alpha), 2.0);

    let badge = 32.0;
    let bx = x + 16.0;
    let by = y + (TOAST_H - badge) / 2.0;
    let has_icon = icon.is_some_and(|id| frame.images.iter().any(|i| i.id == id));
    if has_icon {
        frame.image(
            icon.unwrap_or_default(),
            bx,
            by,
            badge,
            badge,
            faded(Color::rgba(1.0, 1.0, 1.0, 1.0), alpha),
        );
    } else {
        frame.rect(
            bx,
            by,
            badge,
            badge,
            Color::rgba(accent.r, accent.g, accent.b, 0.18 * alpha),
            8.0,
        );
        frame.text(
            bx + badge / 2.0,
            by + 8.0,
            kind.glyph(),
            15.0,
            faded(accent, alpha),
            ALIGN_CENTER,
            WEIGHT_BOLD,
        );
    }

    let text_x = bx + badge + 14.0;
    let max_width = x + TOAST_W - text_x - 16.0;
    frame.text_max(
        text_x,
        y + 22.0,
        text,
        18.0,
        faded(Color::rgba(1.0, 1.0, 1.0, 1.0), alpha),
        ALIGN_LEFT,
        WEIGHT_SEMIBOLD,
        max_width,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toast_frame() -> UiFrame {
        UiFrame {
            width: 1920.0,
            height: 1080.0,
            ..Default::default()
        }
    }

    #[test]
    fn toast_anchors_to_the_bottom_right_once_fully_in() {
        let mut f = toast_frame();
        bottom_right_toast(&mut f, "Init OK", ToastKind::Success, None, 1.0, 8.0);
        assert_eq!(f.cmds.len(), 5);
        match &f.cmds[0] {
            DrawCmd::Rect {
                x,
                y,
                w,
                h,
                color,
                rounding,
            } => {
                assert_eq!(*x, 1920.0 - 24.0 - 380.0);
                assert_eq!(*y, 1080.0 - 24.0 - 64.0);
                assert_eq!(*w, 380.0);
                assert_eq!(*h, 64.0);
                assert_eq!(color.a, 0.90);
                assert_eq!(*rounding, 10.0);
            }
            other => panic!("expected rect, got {other:?}"),
        }
        assert!(
            matches!(&f.cmds[3], DrawCmd::Text { text, align, .. } if text == "OK" && *align == ALIGN_CENTER)
        );
        assert!(
            matches!(&f.cmds[4], DrawCmd::Text { text, max_width, .. } if text == "Init OK" && *max_width > 0.0)
        );
    }

    #[test]
    fn toast_slides_in_and_fades_out() {
        let mut f = toast_frame();
        bottom_right_toast(&mut f, "hi", ToastKind::Info, None, 0.02, 3.0);
        let DrawCmd::Rect { x, color, .. } = &f.cmds[0] else {
            panic!("expected rect");
        };
        assert!(*x > 1920.0 - 24.0 - 380.0, "should still be sliding in");
        assert!(color.a < 0.90, "should still be fading in");

        let mut f = toast_frame();
        bottom_right_toast(&mut f, "hi", ToastKind::Info, None, 2.9, 3.0);
        let DrawCmd::Rect { x, color, .. } = &f.cmds[0] else {
            panic!("expected rect");
        };
        assert_eq!(*x, 1920.0 - 24.0 - 380.0, "slid in fully");
        assert!(color.a < 0.90 && color.a > 0.0, "fading out");

        let mut f = toast_frame();
        bottom_right_toast(&mut f, "hi", ToastKind::Info, None, 0.0, 3.0);
        assert!(f.cmds.is_empty(), "nothing at age 0");
    }

    #[test]
    fn toast_kinds_change_the_accent() {
        for (kind, rgb) in [
            (ToastKind::Info, (0.35, 0.65, 1.00)),
            (ToastKind::Success, (0.20, 0.85, 0.45)),
            (ToastKind::Warning, (1.00, 0.72, 0.25)),
            (ToastKind::Error, (0.95, 0.33, 0.33)),
        ] {
            let mut f = toast_frame();
            bottom_right_toast(&mut f, "x", kind, None, 1.0, 3.0);
            match &f.cmds[1] {
                DrawCmd::Rect { color, .. } => {
                    assert_eq!((color.r, color.g, color.b), rgb, "{kind:?}");
                }
                other => panic!("expected accent rect, got {other:?}"),
            }
        }
    }

    #[test]
    fn toast_uses_the_icon_image_when_one_is_registered() {
        let mut f = toast_frame();
        bottom_right_toast(&mut f, "hi", ToastKind::Info, Some(9), 1.0, 3.0);
        // Not uploaded: falls back to the glyph badge.
        assert!(
            matches!(&f.cmds[3], DrawCmd::Text { text, .. } if text == "i"),
            "expected glyph badge, got {:?}",
            f.cmds[3]
        );

        let mut f = toast_frame();
        f.upload_image(9, 2, 2, vec![255u8; 16]);
        bottom_right_toast(&mut f, "hi", ToastKind::Info, Some(9), 1.0, 3.0);
        // Card, accent bar, icon image, text: the glyph badge is replaced.
        assert_eq!(f.cmds.len(), 4);
        assert!(
            matches!(&f.cmds[2], DrawCmd::Image { id, .. } if *id == 9),
            "expected image, got {:?}",
            f.cmds[2]
        );
        assert!(matches!(&f.cmds[3], DrawCmd::Text { text, .. } if text == "hi"));
    }

    #[test]
    fn toast_skips_when_viewport_is_unknown() {
        let mut f = UiFrame::default();
        bottom_right_toast(&mut f, "Init OK", ToastKind::Success, None, 1.0, 8.0);
        assert!(f.cmds.is_empty());
    }

    #[test]
    fn commands_land_in_order() {
        let mut f = UiFrame::default();
        let white = Color::rgba(1.0, 1.0, 1.0, 1.0);
        f.push_clip(0.0, 0.0, 100.0, 50.0);
        f.rect_outline(1.0, 2.0, 3.0, 4.0, white, 2.0, 1.0);
        f.line(0.0, 0.0, 10.0, 10.0, white, 1.5);
        f.gradient_rect(0.0, 0.0, 10.0, 10.0, white, white, GRADIENT_VERTICAL);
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
}
