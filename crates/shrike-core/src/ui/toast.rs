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
use shrike_layout::font;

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
/// Width of the toast card in overlay pixels, and the height of its shortest
/// form (one line of text).
pub const TOAST_W: f32 = 380.0;
pub const TOAST_H: f32 = 64.0;
/// Message size and line box of a toast, in overlay pixels.
pub const TOAST_TEXT_SIZE: f32 = 18.0;
pub const TOAST_LINE_H: f32 = 24.0;
/// Space above the first line and below the last (one line: 64 px card).
const TOAST_PAD_Y: f32 = 20.0;
/// Left edge of the message (accent bar, badge, gap) and its right margin.
const TOAST_TEXT_LEFT: f32 = 62.0;
const TOAST_TEXT_RIGHT: f32 = 16.0;
/// Most lines a card shows; a longer message is cut with an ellipsis.
pub const TOAST_MAX_LINES: usize = 4;
/// Image id the rasterized card is uploaded under (see [`toast_image`]).
pub const TOAST_IMAGE_ID: u64 = u64::MAX - 1;

fn ease_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t) * (1.0 - t) * (1.0 - t)
}

fn faded(c: Color, k: f32) -> Color {
    Color::rgba(c.r, c.g, c.b, c.a * k)
}

/// True for characters that may start a new line anywhere (CJK ideographs,
/// kana, hangul, fullwidth punctuation).
fn breaks_anywhere(ch: char) -> bool {
    matches!(
        ch as u32,
        0x1100..=0x115F
            | 0x2E80..=0xA4CF
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE30..=0xFE4F
            | 0xFF00..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x20000..=0x3FFFD
    )
}

/// The message of a toast card broken into lines that fit between the card's
/// badge and right edge: words stay whole when they can, CJK characters may
/// break anywhere, `\n` starts a new line, and at most [`TOAST_MAX_LINES`]
/// lines are kept (the last one cut with `…`).
pub fn toast_lines(text: &str) -> Vec<String> {
    let style = font::Style::from_weight(WEIGHT_SEMIBOLD);
    let size = TOAST_TEXT_SIZE;
    let max = TOAST_W - TOAST_TEXT_LEFT - TOAST_TEXT_RIGHT;
    let mut lines: Vec<String> = Vec::new();
    for paragraph in text.split('\n') {
        // Break units: a word (run of non-space, non-CJK characters), a
        // single CJK character, or a space.
        let mut units: Vec<(String, f32, bool)> = Vec::new();
        let mut word = String::new();
        let mut word_w = 0.0f32;
        for ch in paragraph.chars() {
            let w = font::advance(style, ch as u32, size);
            if ch == ' ' || ch == '\t' {
                if !word.is_empty() {
                    units.push((std::mem::take(&mut word), word_w, false));
                    word_w = 0.0;
                }
                units.push((" ".to_string(), w, true));
            } else if breaks_anywhere(ch) {
                if !word.is_empty() {
                    units.push((std::mem::take(&mut word), word_w, false));
                    word_w = 0.0;
                }
                units.push((ch.to_string(), w, false));
            } else {
                word.push(ch);
                word_w += w;
            }
        }
        if !word.is_empty() {
            units.push((word, word_w, false));
        }
        let mut line = String::new();
        let mut line_w = 0.0f32;
        for (unit, w, space) in units {
            if space {
                if !line.is_empty() {
                    line.push(' ');
                    line_w += w;
                }
                continue;
            }
            if !line.is_empty() && line_w + w > max {
                lines.push(line.trim_end().to_string());
                line.clear();
                line_w = 0.0;
            }
            if line.is_empty() && w > max {
                // One unit wider than the line: break it by characters.
                for ch in unit.chars() {
                    let cw = font::advance(style, ch as u32, size);
                    if !line.is_empty() && line_w + cw > max {
                        lines.push(std::mem::take(&mut line));
                        line_w = 0.0;
                    }
                    line.push(ch);
                    line_w += cw;
                }
            } else {
                line.push_str(&unit);
                line_w += w;
            }
        }
        if !line.is_empty() || lines.is_empty() {
            lines.push(line.trim_end().to_string());
        }
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    if lines.len() > TOAST_MAX_LINES {
        lines.truncate(TOAST_MAX_LINES);
        let last = &lines[TOAST_MAX_LINES - 1];
        let ell = font::advance(style, '…' as u32, size);
        let mut cut = String::new();
        let mut w = 0.0f32;
        for ch in last.chars() {
            let cw = font::advance(style, ch as u32, size);
            if w + cw + ell > max {
                break;
            }
            cut.push(ch);
            w += cw;
        }
        cut.push('…');
        lines[TOAST_MAX_LINES - 1] = cut;
    }
    lines
}

/// Height of a toast card showing `lines` lines of text: 64 px for one line,
/// 24 px more for every further line (80, 104, 128).
pub fn toast_height(lines: usize) -> f32 {
    let n = lines.max(1) as f32;
    (n * TOAST_LINE_H + 2.0 * TOAST_PAD_Y).max(TOAST_H)
}

/// Width and height of the card for `text`.
pub fn toast_card_size(text: &str) -> (f32, f32) {
    (TOAST_W, toast_height(toast_lines(text).len()))
}

/// Where the toast card sits and how opaque it is `age` seconds into a
/// `total`-second life: `(x, y, alpha)` in overlay pixels, or `None` while it
/// is fully faded out. `width` / `height` are the viewport size and `card_h`
/// the card's height ([`toast_height`]).
pub fn toast_pose(vw: f32, vh: f32, age: f32, total: f32, card_h: f32) -> Option<(f32, f32, f32)> {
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
    let y = vh - TOAST_MARGIN - card_h;
    Some((x, y, alpha))
}

/// The toast card as vector commands at `(x, y)`: a dark rounded card with a
/// coloured accent bar, the badge (the image `icon` when `has_icon`, otherwise
/// the `kind` glyph on a tinted square) and the message wrapped to the card
/// width (see [`toast_lines`]). The card grows with the message; the badge
/// stays centred. `alpha` (0..1) fades the whole card.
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
    let lines = toast_lines(text);
    let card_h = toast_height(lines.len());
    frame.rect(
        x,
        y,
        TOAST_W,
        card_h,
        Color::rgba(0.05, 0.07, 0.10, 0.90 * alpha),
        10.0,
    );
    frame.rect(x, y, 4.0, card_h, faded(accent, alpha), 2.0);

    let badge = 32.0;
    let bx = x + 16.0;
    let by = y + (card_h - badge) / 2.0;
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
            font::line_text_top(by, 15.0, badge),
            kind.glyph(),
            15.0,
            faded(accent, alpha),
            ALIGN_CENTER,
            WEIGHT_BOLD,
        );
    }

    let text_x = x + TOAST_TEXT_LEFT;
    let max_width = TOAST_W - TOAST_TEXT_LEFT - TOAST_TEXT_RIGHT;
    let color = faded(Color::rgba(1.0, 1.0, 1.0, 1.0), alpha);
    for (i, line) in lines.iter().enumerate() {
        let top = y + TOAST_PAD_Y + i as f32 * TOAST_LINE_H;
        frame.text_max(
            text_x,
            font::line_text_top(top, TOAST_TEXT_SIZE, TOAST_LINE_H),
            line,
            TOAST_TEXT_SIZE,
            color,
            ALIGN_LEFT,
            WEIGHT_SEMIBOLD,
            max_width,
        );
    }
}

/// A rasterized toast card: `width` x `height` straight-alpha RGBA8 pixels.
pub struct ToastImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// The toast card as one `TOAST_W` x [`toast_height`] RGBA8 image on a
/// transparent background (straight alpha), rasterized with Core's font
/// stack: the embedded face plus the CJK fallback when it is loaded. `images`
/// are the frame's uploaded images, for a badge icon.
pub fn toast_image(
    text: &str,
    kind: ToastKind,
    icon: Option<u64>,
    images: &[ImageUpload],
) -> ToastImage {
    let has_icon = icon.is_some_and(|id| images.iter().any(|i| i.id == id));
    let (width, height) = toast_card_size(text);
    let mut card = UiFrame {
        width,
        height,
        ..Default::default()
    };
    toast_card(&mut card, 0.0, 0.0, text, kind, icon, has_icon, 1.0);
    let rgba = crate::raster::render_transparent(&card.cmds, images, width as u32, height as u32);
    ToastImage {
        width: width as u32,
        height: height as u32,
        rgba,
    }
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
        let (x, y, alpha) = toast_pose(1920.0, 1080.0, 1.0, 8.0, TOAST_H).expect("on screen");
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
        let (x, _, alpha) = toast_pose(1920.0, 1080.0, 0.02, 3.0, TOAST_H).expect("sliding in");
        assert!(x > 1920.0 - 24.0 - 380.0, "should still be sliding in");
        assert!(alpha < 1.0, "should still be fading in");
        let (x, _, alpha) = toast_pose(1920.0, 1080.0, 2.9, 3.0, TOAST_H).expect("fading out");
        assert_eq!(x, 1920.0 - 24.0 - 380.0, "slid in fully");
        assert!(alpha < 1.0 && alpha > 0.0, "fading out");
        assert!(toast_pose(1920.0, 1080.0, 0.0, 3.0, TOAST_H).is_none(), "nothing at age 0");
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
        assert!(toast_pose(0.0, 0.0, 1.0, 8.0, TOAST_H).is_none());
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
        assert_eq!((img.width, img.height), (TOAST_W as u32, TOAST_H as u32));
        assert_eq!(
            img.rgba.len(),
            (TOAST_W as usize) * (TOAST_H as usize) * 4,
            "one RGBA8 card"
        );
        let px = |x: u32, y: u32| -> [u8; 4] {
            let i = ((y * TOAST_W as u32 + x) * 4) as usize;
            [img.rgba[i], img.rgba[i + 1], img.rgba[i + 2], img.rgba[i + 3]]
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
    /// A message longer than the card is wide wraps to several lines (words
    /// whole, CJK anywhere) and the card grows with it.
    #[test]
    fn a_long_message_wraps_and_the_card_grows() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../crates/shrike-common/assets/fonts/HarmonyOS_Sans_SC.ttf");
        if path.is_file() {
            crate::load_cjk_font(&path);
        }
        let one = toast_lines("Init OK");
        assert_eq!(one, vec!["Init OK".to_string()]);
        assert_eq!(toast_height(one.len()), TOAST_H);

        let long = "The phone display was re-bound by the game after the pause menu closed";
        let lines = toast_lines(long);
        assert!(lines.len() >= 2, "wraps: {lines:?}");
        let style = font::Style::from_weight(WEIGHT_SEMIBOLD);
        let max = TOAST_W - TOAST_TEXT_LEFT - TOAST_TEXT_RIGHT;
        for line in &lines {
            let w = font::measure(style, line, TOAST_TEXT_SIZE);
            assert!(w <= max + 0.5, "line fits ({w} px): {line:?}");
        }
        assert_eq!(lines.join(" "), long, "no word is lost or split");
        assert_eq!(
            toast_height(lines.len()),
            TOAST_H + TOAST_LINE_H * (lines.len() - 1) as f32
        );

        if shrike_layout::font::has_fallback() {
            let zh = toast_lines("已派出巡逻单位前往目标地点并正在等待现场处置完成后再返回");
            assert!(zh.len() >= 2, "CJK breaks between characters: {zh:?}");
            assert_eq!(zh.concat(), "已派出巡逻单位前往目标地点并正在等待现场处置完成后再返回");
        }

        let many = toast_lines(&"word ".repeat(120));
        assert_eq!(many.len(), TOAST_MAX_LINES);
        assert!(many[TOAST_MAX_LINES - 1].ends_with('…'), "{many:?}");
    }
}
