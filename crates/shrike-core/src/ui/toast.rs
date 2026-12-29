//! Bottom-right toasts: severity colours, slide-in / fade-out animation and
//! the draw list [`bottom_right_toast`] appends to a frame.

use super::*;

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
}
