use super::*;
use crate::ui::{GRADIENT_HORIZONTAL, GRADIENT_VERTICAL};

fn px(img: &[u8], w: u32, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * w + x) * 4) as usize;
    [img[i], img[i + 1], img[i + 2], img[i + 3]]
}

#[test]
fn fills_rectangles_rounding_and_gradients() {
    let cmds = vec![
        DrawCmd::Rect {
            x: 2.0,
            y: 2.0,
            w: 10.0,
            h: 10.0,
            color: Color::rgba(1.0, 0.0, 0.0, 1.0),
            rounding: 0.0,
        },
        DrawCmd::Rect {
            x: 20.0,
            y: 0.0,
            w: 20.0,
            h: 20.0,
            color: Color::rgba(0.0, 1.0, 0.0, 1.0),
            rounding: 10.0,
        },
        DrawCmd::GradientRect {
            x: 0.0,
            y: 30.0,
            w: 20.0,
            h: 10.0,
            from: Color::rgba(0.0, 0.0, 0.0, 1.0),
            to: Color::rgba(1.0, 1.0, 1.0, 1.0),
            direction: GRADIENT_HORIZONTAL,
            rounding: 0.0,
        },
        DrawCmd::GradientRect {
            x: 30.0,
            y: 30.0,
            w: 10.0,
            h: 20.0,
            from: Color::rgba(0.0, 0.0, 1.0, 1.0),
            to: Color::rgba(1.0, 1.0, 0.0, 1.0),
            direction: GRADIENT_VERTICAL,
            rounding: 0.0,
        },
    ];
    let img = render(&cmds, &[], 64, 64);
    // Opaque black before the first command.
    assert_eq!(px(&img, 64, 60, 60), [0, 0, 0, 255]);
    // Plain rectangle, interior and outside.
    assert_eq!(px(&img, 64, 6, 6), [255, 0, 0, 255]);
    assert_eq!(px(&img, 64, 1, 6), [0, 0, 0, 255]);
    // The rounded square: centre filled, corner empty, edge anti-aliased.
    assert_eq!(px(&img, 64, 30, 10), [0, 255, 0, 255]);
    assert_eq!(px(&img, 64, 20, 0), [0, 0, 0, 255]);
    // Horizontal gradient: black at the left, white at the right.
    assert!(px(&img, 64, 0, 35)[0] <= 8);
    assert!(px(&img, 64, 10, 35)[0] > 110 && px(&img, 64, 10, 35)[0] < 145);
    assert!(px(&img, 64, 19, 35)[0] >= 247);
    // Vertical gradient: blue at the top, yellow at the bottom.
    let top = px(&img, 64, 35, 30);
    assert!(top[2] >= 247 && top[0] <= 8 && top[1] <= 8, "{top:?}");
    let bottom = px(&img, 64, 35, 49);
    assert!(bottom[0] >= 247 && bottom[1] >= 247 && bottom[2] <= 8, "{bottom:?}");
}

#[test]
fn a_rounded_gradient_has_empty_corners_and_follows_the_gradient() {
    let cmds = vec![DrawCmd::GradientRect {
        x: 10.0,
        y: 10.0,
        w: 40.0,
        h: 40.0,
        from: Color::rgba(0.0, 0.0, 1.0, 1.0),
        to: Color::rgba(1.0, 1.0, 0.0, 1.0),
        direction: GRADIENT_VERTICAL,
        rounding: 12.0,
    }];
    let img = render(&cmds, &[], 64, 64);
    // The four corner pixels are outside the arc: the background stays.
    for (x, y) in [(10, 10), (49, 10), (10, 49), (49, 49)] {
        assert_eq!(px(&img, 64, x, y), [0, 0, 0, 255], "corner ({x}, {y})");
    }
    // The centre carries the gradient colour at that height.
    let mid = px(&img, 64, 30, 30);
    assert!(mid[2] > 80 && mid[2] < 175 && mid[0] > 80 && mid[0] < 175, "{mid:?}");
    // Inside the arc the top is the top colour, the bottom the bottom one.
    let top = px(&img, 64, 30, 12);
    assert!(top[2] > 220 && top[0] < 40, "{top:?}");
    let bottom = px(&img, 64, 30, 47);
    assert!(bottom[0] > 220 && bottom[2] < 40, "{bottom:?}");
}

#[test]
fn clips_to_the_clip_rectangle() {
    let cmds = vec![
        DrawCmd::PushClip { x: 4.0, y: 4.0, w: 8.0, h: 8.0 },
        DrawCmd::Rect {
            x: 0.0,
            y: 0.0,
            w: 20.0,
            h: 20.0,
            color: Color::rgba(1.0, 1.0, 1.0, 1.0),
            rounding: 0.0,
        },
        DrawCmd::PopClip,
        DrawCmd::Rect {
            x: 30.0,
            y: 0.0,
            w: 5.0,
            h: 5.0,
            color: Color::rgba(1.0, 1.0, 1.0, 1.0),
            rounding: 0.0,
        },
    ];
    let img = render(&cmds, &[], 40, 20);
    assert_eq!(px(&img, 40, 6, 6), [255, 255, 255, 255]);
    assert_eq!(px(&img, 40, 2, 6), [0, 0, 0, 255]);
    assert_eq!(px(&img, 40, 15, 6), [0, 0, 0, 255]);
    assert_eq!(px(&img, 40, 32, 2), [255, 255, 255, 255]);
}

#[test]
fn text_is_drawn_with_the_baked_font_at_the_pen_position() {
    let cmds = vec![
        DrawCmd::Text {
            x: 2.0,
            y: 2.0,
            text: "II".into(),
            size_px: 30.0,
            color: Color::rgba(1.0, 1.0, 1.0, 1.0),
            align: 0,
            weight: 0,
            max_width: 0.0,
        },
        DrawCmd::Text {
            x: 60.0,
            y: 2.0,
            text: "II".into(),
            size_px: 30.0,
            color: Color::rgba(1.0, 0.0, 0.0, 1.0),
            align: ALIGN_CENTER,
            weight: 0,
            max_width: 0.0,
        },
    ];
    let img = render(&cmds, &[], 120, 48);
    // Ink somewhere in the left text, none to its left or right of the
    // centred copy's centre.
    let lit = |x0: u32, x1: u32| (x0..x1).any(|x| (0..40).any(|y| px(&img, 120, x, y)[0] > 0));
    assert!(lit(0, 40), "the left text drew something");
    assert!(lit(40, 80), "the centred text drew something");
    assert!(!lit(80, 120), "nothing past the centred text");
    // The second copy is red: only red channel lit there.
    let red = (40..80).any(|x| (0..40).any(|y| {
        let p = px(&img, 120, x, y);
        p[0] > 0 && p[1] == 0 && p[2] == 0
    }));
    assert!(red);
}

#[test]
fn images_are_tinted_and_clipped() {
    let images = vec![ImageUpload {
        id: 7,
        width: 2,
        height: 1,
        rgba: vec![255, 255, 255, 255, 0, 0, 255, 255],
        video: false,
    }];
    let cmds = vec![
        DrawCmd::Image {
            id: 7,
            x: 0.0,
            y: 0.0,
            w: 20.0,
            h: 10.0,
            color: Color::rgba(1.0, 0.5, 0.0, 1.0),
        },
        DrawCmd::Image {
            id: 7,
            x: 30.0,
            y: 0.0,
            w: 10.0,
            h: 10.0,
            color: Color::rgba(1.0, 1.0, 1.0, 1.0),
        },
        DrawCmd::Image {
            id: 99,
            x: 42.0,
            y: 0.0,
            w: 8.0,
            h: 10.0,
            color: Color::rgba(1.0, 1.0, 1.0, 1.0),
        },
    ];
    let img = render(&cmds, &images, 50, 12);
    assert_eq!(px(&img, 50, 3, 5), [255, 128, 0, 255], "white texel, orange tint");
    assert_eq!(px(&img, 50, 15, 5), [0, 0, 0, 255], "blue texel times a zero blue tint");
    assert_eq!(px(&img, 50, 33, 5), [255, 255, 255, 255]);
    assert_eq!(px(&img, 50, 38, 5), [0, 0, 255, 255]);
    assert_eq!(px(&img, 50, 46, 5), [0, 0, 0, 255], "unknown image id draws nothing");
}

#[test]
fn an_outline_paints_all_four_sides() {
    // A rounded card outline (the focused card's border in the phone UI):
    // the ring must cover the left and right sides as well as top and bottom.
    for t in [1.0f32, 2.0, 4.0] {
        let cmds = vec![DrawCmd::RectOutline {
            x: 20.0,
            y: 20.0,
            w: 200.0,
            h: 120.0,
            color: Color::rgba(1.0, 1.0, 1.0, 1.0),
            rounding: 16.0,
            thickness: t,
        }];
        let img = render(&cmds, &[], 240, 160);
        let lit = |x: u32, y: u32| px(&img, 240, x, y)[0] > 120;
        assert!(lit(20, 80) && lit(219, 80), "t={t}: left/right sides");
        assert!(lit(120, 20) && lit(120, 139), "t={t}: top/bottom sides");
        assert_eq!(px(&img, 240, 120, 80)[0], 0, "t={t}: inside stays empty");
    }
}

#[test]
fn a_circle_outline_is_round_on_every_side() {
    // The dial button's ring: a circle outline must light its top and bottom
    // arcs exactly like the left and right sides (no flat cut at the poles).
    for t in [1.0f32, 2.0, 4.0] {
        let cmds = vec![DrawCmd::RectOutline {
            x: 20.0,
            y: 20.0,
            w: 160.0,
            h: 160.0,
            color: Color::rgba(1.0, 1.0, 1.0, 1.0),
            rounding: 999.0,
            thickness: t,
        }];
        let img = render(&cmds, &[], 200, 200);
        let a = |x: u32, y: u32| px(&img, 200, x, y)[0] as u32;
        let top = a(100, 20) + a(100, 21);
        let bottom = a(100, 179) + a(100, 178);
        let left = a(20, 100) + a(21, 100);
        let right = a(179, 100) + a(178, 100);
        assert!(
            top > 120 && bottom > 120 && left > 120 && right > 120,
            "t={t}: top={top} bottom={bottom} left={left} right={right}"
        );
        assert_eq!(top, left, "t={t}: the top pole is as solid as the left one");
        assert_eq!(bottom, right, "t={t}: the bottom pole is as solid as the right one");
        assert_eq!(a(100, 100), 0, "t={t}: the hole stays empty");
        assert!(a(156, 156) > 120, "t={t}: the diagonal of the ring is drawn");
    }
}


#[test]
fn split_video_peels_video_images_out_of_the_screen_commands() {
    let images = vec![
        ImageUpload {
            id: 7,
            width: 2,
            height: 1,
            rgba: vec![255, 255, 255, 255, 0, 0, 255, 255],
            video: false,
        },
        ImageUpload {
            id: 9,
            width: 4,
            height: 4,
            rgba: vec![1u8; 64],
            video: true,
        },
    ];
    let cmds = vec![
        DrawCmd::Rect { x: 0.0, y: 0.0, w: 10.0, h: 10.0, color: Color::rgba(1.0, 1.0, 1.0, 1.0), rounding: 0.0 },
        DrawCmd::Image { id: 9, x: 40.0, y: 300.0, w: 610.0, h: 456.0, color: Color::rgba(1.0, 1.0, 1.0, 1.0) },
        DrawCmd::Image { id: 7, x: 0.0, y: 0.0, w: 20.0, h: 10.0, color: Color::rgba(1.0, 1.0, 1.0, 1.0) },
    ];
    let (base, layers) = split_video(&cmds, &images);
    assert_eq!(base.len(), 2, "the video image op leaves the screen picture");
    assert!(matches!(base[1], DrawCmd::Image { id: 7, .. }));
    assert_eq!(layers.len(), 1);
    assert_eq!(layers[0].image_id, 9);
    assert_eq!(layers[0].width, 4);
    assert_eq!(layers[0].height, 4);
    assert_eq!(layers[0].rgba.len(), 64);
    assert_eq!((layers[0].x, layers[0].y), (40.0, 300.0));
    assert_eq!((layers[0].w, layers[0].h), (610.0, 456.0));
    assert_eq!(layers[0].alpha, 1.0);
    // A frame with no video images splits into itself.
    let no_video = vec![cmds[0].clone(), cmds[2].clone()];
    let (base2, layers2) = split_video(&no_video, &images);
    assert_eq!(base2.len(), 2);
    assert!(layers2.is_empty());
    // A video image op without its image in the list stays where it was.
    let orphan = vec![DrawCmd::Image { id: 99, x: 0.0, y: 0.0, w: 5.0, h: 5.0, color: Color::rgba(1.0, 1.0, 1.0, 1.0) }];
    let (base3, layers3) = split_video(&orphan, &images);
    assert_eq!(base3.len(), 1);
    assert!(layers3.is_empty());
}
