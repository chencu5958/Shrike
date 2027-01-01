//! Interpolation between two frames (`lerp_cmds`).
//!
//! The glass ticks with the game's script thread (15-35 Hz). The render
//! worker draws in between: it keeps the last two command lists and, at each
//! render step, blends them with `alpha` = how far the wall clock is between
//! the two ticks. The result is only ever used for drawing, never fed back:
//! the next tick still comes from the app's own state.
//!
//! Two lists only blend when they have the same shape (same commands in the
//! same order with the same image ids and text alignment): a page change, a
//! sheet opening or a list whose row count changed is not something to
//! interpolate, the newer list is shown as it is. A text whose string differs
//! (a frame counter, a clock) does not stop the blend: the newer string is
//! drawn at the interpolated position.

use crate::ui::{Color, DrawCmd};

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn mix_color(a: Color, b: Color, t: f32) -> Color {
    Color::rgba(
        mix(a.r, b.r, t),
        mix(a.g, b.g, t),
        mix(a.b, b.b, t),
        mix(a.a, b.a, t),
    )
}

/// `Some(blended)` when `a` and `b` have the same shape, `None` otherwise
/// (the caller shows `b`). `t` is clamped to 0..1.
pub fn lerp_cmds(a: &[DrawCmd], b: &[DrawCmd], t: f32) -> Option<Vec<DrawCmd>> {
    if a.len() != b.len() {
        return None;
    }
    let t = t.clamp(0.0, 1.0);
    let mut out = Vec::with_capacity(b.len());
    for (pa, pb) in a.iter().zip(b.iter()) {
        out.push(match (pa, pb) {
            (
                DrawCmd::Rect { x: ax, y: ay, w: aw, h: ah, color: ac, rounding: ar },
                DrawCmd::Rect { x: bx, y: by, w: bw, h: bh, color: bc, rounding: br },
            ) => DrawCmd::Rect {
                x: mix(*ax, *bx, t),
                y: mix(*ay, *by, t),
                w: mix(*aw, *bw, t),
                h: mix(*ah, *bh, t),
                color: mix_color(*ac, *bc, t),
                rounding: mix(*ar, *br, t),
            },
            (
                DrawCmd::RectOutline { x: ax, y: ay, w: aw, h: ah, color: ac, rounding: ar, thickness: at },
                DrawCmd::RectOutline { x: bx, y: by, w: bw, h: bh, color: bc, rounding: br, thickness: bt },
            ) => DrawCmd::RectOutline {
                x: mix(*ax, *bx, t),
                y: mix(*ay, *by, t),
                w: mix(*aw, *bw, t),
                h: mix(*ah, *bh, t),
                color: mix_color(*ac, *bc, t),
                rounding: mix(*ar, *br, t),
                thickness: mix(*at, *bt, t),
            },
            (
                DrawCmd::Line { x1: ax1, y1: ay1, x2: ax2, y2: ay2, color: ac, thickness: at },
                DrawCmd::Line { x1: bx1, y1: by1, x2: bx2, y2: by2, color: bc, thickness: bt },
            ) => DrawCmd::Line {
                x1: mix(*ax1, *bx1, t),
                y1: mix(*ay1, *by1, t),
                x2: mix(*ax2, *bx2, t),
                y2: mix(*ay2, *by2, t),
                color: mix_color(*ac, *bc, t),
                thickness: mix(*at, *bt, t),
            },
            (
                DrawCmd::GradientRect {
                    x: ax, y: ay, w: aw, h: ah, from: af, to: at2, direction: ad, rounding: ar,
                },
                DrawCmd::GradientRect {
                    x: bx, y: by, w: bw, h: bh, from: bf, to: bt2, direction: _bd, rounding: br,
                },
            ) => DrawCmd::GradientRect {
                x: mix(*ax, *bx, t),
                y: mix(*ay, *by, t),
                w: mix(*aw, *bw, t),
                h: mix(*ah, *bh, t),
                from: mix_color(*af, *bf, t),
                to: mix_color(*at2, *bt2, t),
                direction: *ad,
                rounding: mix(*ar, *br, t),
            },
            (
                DrawCmd::Text {
                    x: ax, y: ay, text: _at, size_px: as_, color: ac, align: aa, weight: aw2,
                    max_width: am, letter_spacing: al,
                },
                DrawCmd::Text {
                    x: bx, y: by, text: bt, size_px: bs, color: bc, align: ba, weight: bw2,
                    max_width: bm, letter_spacing: bl,
                },
            ) => {
                // A different string cannot be blended (a frame counter, a
                // clock): the newer string is shown as it is, at the
                // interpolated position. Only a different alignment or weight
                // means a different element.
                if aa != ba || aw2 != bw2 {
                    return None;
                }
                DrawCmd::Text {
                    x: mix(*ax, *bx, t),
                    y: mix(*ay, *by, t),
                    text: bt.clone(),
                    size_px: mix(*as_, *bs, t),
                    color: mix_color(*ac, *bc, t),
                    align: *ba,
                    weight: *bw2,
                    max_width: mix(*am, *bm, t),
                    letter_spacing: mix(*al, *bl, t),
                }
            }
            (
                DrawCmd::PushClip { x: ax, y: ay, w: aw, h: ah },
                DrawCmd::PushClip { x: bx, y: by, w: bw, h: bh },
            ) => DrawCmd::PushClip {
                x: mix(*ax, *bx, t),
                y: mix(*ay, *by, t),
                w: mix(*aw, *bw, t),
                h: mix(*ah, *bh, t),
            },
            (DrawCmd::PopClip, DrawCmd::PopClip) => DrawCmd::PopClip,
            (
                DrawCmd::Image { id: ai, x: ax, y: ay, w: aw, h: ah, color: ac },
                DrawCmd::Image { id: bi, x: bx, y: by, w: bw, h: bh, color: bc },
            ) => {
                if ai != bi {
                    return None;
                }
                DrawCmd::Image {
                    id: *bi,
                    x: mix(*ax, *bx, t),
                    y: mix(*ay, *by, t),
                    w: mix(*aw, *bw, t),
                    h: mix(*ah, *bh, t),
                    color: mix_color(*ac, *bc, t),
                }
            }
            _ => return None,
        });
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(y: f32, a: f32) -> Vec<DrawCmd> {
        vec![
            DrawCmd::Rect {
                x: 0.0,
                y: 0.0,
                w: 690.0,
                h: 1206.0,
                color: Color::rgba(0.0, 0.0, 0.0, a),
                rounding: 0.0,
            },
            DrawCmd::Text {
                x: 40.0,
                y,
                text: "About Shrike".into(),
                size_px: 32.0,
                color: Color::rgba(1.0, 1.0, 1.0, a),
                align: 0,
                weight: 700,
                max_width: 0.0,
                letter_spacing: 0.0,
            },
        ]
    }

    #[test]
    fn the_same_shape_blends_position_and_alpha() {
        let a = card(900.0, 0.0);
        let b = card(650.0, 1.0);
        let mid = lerp_cmds(&a, &b, 0.5).expect("same shape");
        match (&mid[1], &mid[0]) {
            (DrawCmd::Text { y, color, .. }, DrawCmd::Rect { color: dim, .. }) => {
                assert_eq!(*y, 775.0);
                assert_eq!(color.a, 0.5);
                assert_eq!(dim.a, 0.5);
            }
            _ => panic!("shape changed"),
        }
        assert_eq!(lerp_cmds(&a, &b, 0.0).unwrap(), a);
        assert_eq!(lerp_cmds(&a, &b, 1.0).unwrap(), b);
    }

    #[test]
    fn a_different_shape_is_not_blended() {
        let a = card(900.0, 0.0);
        let mut b = card(650.0, 1.0);
        b.push(DrawCmd::PopClip);
        assert!(lerp_cmds(&a, &b, 0.5).is_none(), "row count changed");
        let mut c = card(650.0, 1.0);
        if let DrawCmd::Text { text, .. } = &mut c[1] {
            *text = "Something else".into();
        }
        let mixed = lerp_cmds(&a, &c, 0.5).expect("a new string still blends the rest");
        match &mixed[1] {
            DrawCmd::Text { text, y, .. } => {
                assert_eq!(text, "Something else");
                assert_eq!(*y, 775.0);
            }
            _ => panic!("shape changed"),
        }
        let mut d = card(650.0, 1.0);
        d.remove(0);
        assert!(lerp_cmds(&a, &d, 0.5).is_none(), "op kinds changed");
    }
}
