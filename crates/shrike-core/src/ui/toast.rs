//! Bottom-right toasts: severity colours, slide-in / fade-out animation and
//! the card Core draws for them.
//!
//! The overlay host draws text with its own font, which has no CJK glyphs (the
//! game's UI atlas is ASCII): so Core rasterizes the whole card with its own
//! font stack ([`crate::raster`], embedded face + CJK fallback) into one
//! transparent RGBA8 image ([`toast_image`]) and the frame carries that image
//! (`DrawCmd::Image`), tinted by the fade alpha. [`toast_card`] is the same
//! card as vector commands (tests, and any host that can draw Core's text).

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
/// Size of the toast card in overlay pixels.
pub const TOAST_W: f32 = 380.0;
pub const TOAST_H: f32 = 64.0;
/// Image id the rasterized card is uploaded under (see [`toast_image`]).
pub const TOAST_IMAGE_ID: u64 = u64::MAX - 1;

fn ease_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t) * (1.0 - t) * (1.0 - t)
}

fn faded(c: Color, k: f32) -> Color {
    Color::rgba(c.r, c.g, c.b, c.a * k)
}

/// Where the toast card sits and how opaque it is `age` seconds into a
/// `total`-second life: `(x, y, alpha)` in overlay pixels, or `None` while it
/// is fully faded out. `width` / `height` are the viewport size.
pub fn toast_pose(vw: f32, vh: f32, age: f32, total: f32) -> Option<(f32, f32, f32)> {
    if vw <= 0.0 || vh <= 0.0 || total <= 0.0 {
        return None;
    }
    let age = age.clamp(0.0, total);
    let remaining = total - age;
    let slide = ease_out(age / TOAST_SLIDE_IN_S);
    let alpha = (age / TOAST_FADE_IN_S)
        .min(remaining / TOAST_FADE_OUT_S)
        .clamp(0.0, 1.0);
    if alpha <= 0.0 {
        return None;
    }
    let x = vw - TOAST_MARGIN - TOAST_W + (1.0 - slide) * TOAST_SLIDE_PX;
    let y = vh - TOAST_MARGIN - TOAST_H;
    Some((x, y, alpha))
}

/// The toast card as vector commands at `(x, y)`: a dark rounded card with a
/// coloured accent bar, the badge (the image `icon` when `has_icon`, otherwise
/// the `kind` glyph on a tinted square) and one line of text. `alpha` (0..1)
/// fades the whole card.
#[allow(clippy::too_many_arguments)]
pub fn toast_card(
    frame: &mut UiFrame,
    x: f32,
    y: f32,
    text: &str,
    kind: ToastKind,
    icon: Option<u64>,
    has_icon: bool,
    alpha: f32,
) {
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
    if let (true, Some(id)) = (has_icon, icon) {
        frame.image(
            id,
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

/// The toast card as one `TOAST_W` x `TOAST_H` RGBA8 image on a transparent
/// background (straight alpha), rasterized with Core's font stack: the
/// embedded face plus the CJK fallback when it is loaded. `images` are the
/// frame's uploaded images, for a badge icon.
pub fn toast_image(
    text: &str,
    kind: ToastKind,
    icon: Option<u64>,
    images: &[ImageUpload],
) -> Vec<u8> {
    let has_icon = icon.is_some_and(|id| images.iter().any(|i| i.id == id));
    let mut card = UiFrame {
        width: TOAST_W,
        height: TOAST_H,
        ..Default::default()
    };
    toast_card(&mut card, 0.0, 0.0, text, kind, icon, has_icon, 1.0);
    crate::raster::render_transparent(&card.cmds, images, TOAST_W as u32, TOAST_H as u32)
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
        let (x, y, alpha) = toast_pose(1920.0, 1080.0, 1.0, 8.0).expect("on screen");
        assert_eq!(x, 1920.0 - 24.0 - 380.0);
        assert_eq!(y, 1080.0 - 24.0 - 64.0);
        assert_eq!(alpha, 1.0);
        let mut f = toast_frame();
        toast_card(&mut f, x, y, "Init OK", ToastKind::Success, None, false, alpha);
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
        let (x, _, alpha) = toast_pose(1920.0, 1080.0, 0.02, 3.0).expect("sliding in");
        assert!(x > 1920.0 - 24.0 - 380.0, "should still be sliding in");
        assert!(alpha < 1.0, "should still be fading in");
        let (x, _, alpha) = toast_pose(1920.0, 1080.0, 2.9, 3.0).expect("fading out");
        assert_eq!(x, 1920.0 - 24.0 - 380.0, "slid in fully");
        assert!(alpha < 1.0 && alpha > 0.0, "fading out");
        assert!(toast_pose(1920.0, 1080.0, 0.0, 3.0).is_none(), "nothing at age 0");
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
            toast_card(&mut f, 0.0, 0.0, "x", kind, None, false, 1.0);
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
        toast_card(&mut f, 0.0, 0.0, "hi", ToastKind::Info, Some(9), false, 1.0);
        assert!(
            matches!(&f.cmds[3], DrawCmd::Text { text, .. } if text == "i"),
            "expected glyph badge, got {:?}",
            f.cmds[3]
        );

        // Card, accent bar, icon image, text: the glyph badge is replaced.
        let mut f = toast_frame();
        toast_card(&mut f, 0.0, 0.0, "hi", ToastKind::Info, Some(9), true, 1.0);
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
        assert!(toast_pose(0.0, 0.0, 1.0, 8.0).is_none());
    }

    /// The card Core puts on the overlay: transparent outside the rounded
    /// corners, opaque inside, and the text drawn with Core's font (the CJK
    /// fallback included) instead of the host's ASCII-only overlay font.
    #[test]
    fn toast_image_is_transparent_and_draws_chinese() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../crates/shrike-common/assets/fonts/HarmonyOS_Sans_SC.ttf");
        if path.is_file() {
            crate::load_cjk_font(&path);
        }
        let img = toast_image("已派出 Patrol 13", ToastKind::Success, None, &[]);
        assert_eq!(
            img.len(),
            (TOAST_W as usize) * (TOAST_H as usize) * 4,
            "one RGBA8 card"
        );
        let px = |x: u32, y: u32| -> [u8; 4] {
            let i = ((y * TOAST_W as u32 + x) * 4) as usize;
            [img[i], img[i + 1], img[i + 2], img[i + 3]]
        };
        assert_eq!(px(379, 0)[3], 0, "the corner is outside the rounded card");
        assert_eq!(px(379, 63)[3], 0, "the opposite corner too");
        assert!(px(0, 0)[3] < 200, "the accent bar's rounded end: {:?}", px(0, 0));
        let card = px(300, 32);
        assert!(card[3] > 200, "the card body is nearly opaque: {card:?}");
        assert!(card[0] < 40 && card[2] < 60, "dark card: {card:?}");

        // Text pixels: bright, nearly opaque, in the text row only.
        let bright = |x: u32, y: u32| {
            let p = px(x, y);
            p[3] > 200 && p[0] > 200 && p[1] > 200 && p[2] > 200
        };
        let in_row = (0..TOAST_H as u32)
            .flat_map(|y| (100..TOAST_W as u32).map(move |x| (x, y)))
            .filter(|&(x, y)| bright(x, y))
            .count();
        assert!(in_row > 40, "text pixels in the row: {in_row}");
        // The text starts at x = 16 + 32 + 14 = 62: the three Chinese glyphs
        // (18 px each) fill 62..116, the Latin part follows after the space.
        if shrike_layout::font::has_fallback() {
            let cjk = (62..118u32)
                .flat_map(|x| (16..48u32).map(move |y| (x, y)))
                .filter(|&(x, y)| bright(x, y))
                .count();
            assert!(cjk > 40, "CJK glyph pixels: {cjk}");
        }
    }
}
