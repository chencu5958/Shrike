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
            letter_spacing: 0.0,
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
            letter_spacing: 0.0,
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
        rgba: vec![255, 255, 255, 255, 0, 0, 255, 255].into(),
        video: false,
        serial: 0,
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
fn an_outline_never_blends_the_same_pixel_twice() {
    // The top and bottom of a border are where the two bands meet: if the row
    // was painted as two ranges that overlap, the pixel in the middle was
    // blended twice and showed up as a brighter dot in the middle of the edge.
    for t in [1.0f32, 2.0, 3.0] {
        for r in [0.0f32, 6.0, 999.0] {
            let cmds = vec![DrawCmd::RectOutline {
                x: 20.0,
                y: 20.0,
                w: 120.0,
                h: 60.0,
                color: Color::rgba(1.0, 1.0, 1.0, 0.5),
                rounding: r,
                thickness: t,
            }];
            let img = render(&cmds, &[], 160, 100);
            let mut max = 0u32;
            let mut lit = 0u32;
            for y in 0..100 {
                for x in 0..160 {
                    let v = px(&img, 160, x, y)[0] as u32;
                    if v > 0 {
                        lit += 1;
                    }
                    max = max.max(v);
                }
            }
            assert!(max <= 128, "t={t} r={r}: max {max} > 128, a pixel was blended twice");
            assert!(lit > 200, "t={t} r={r}: the outline is still drawn ({lit} px)");
        }
    }
}

#[test]
fn an_outline_partial_row_covers_the_whole_edge() {
    // A shape edge that falls between two pixel centres: the row just outside
    // it is partly covered along the whole flat edge. It used to be painted
    // only at the centre columns, which showed up as a 2 px tab below the
    // bottom border of the focused button.
    for (y, h) in [(20.0f32, 60.4f32), (20.3, 60.0), (20.0, 60.5), (20.4, 59.3)] {
        let cmds = vec![DrawCmd::RectOutline {
            x: 20.0,
            y,
            w: 120.0,
            h,
            color: Color::rgba(1.0, 1.0, 1.0, 0.5),
            rounding: 16.0,
            thickness: 3.0,
        }];
        let img = render(&cmds, &[], 160, 100);
        let mut partial_rows = 0;
        for py in 0..100u32 {
            let mut n = 0u32;
            let mut max = 0u32;
            for col in 0..160u32 {
                let v = px(&img, 160, col, py)[0] as u32;
                if v > 0 {
                    n += 1;
                }
                max = max.max(v);
            }
            if max > 0 && max < 128 {
                partial_rows += 1;
                assert!(n > 60, "y={y} h={h}: partial row {py} covers only {n} px");
            }
        }
        assert!(partial_rows > 0, "y={y} h={h}: no partial row to check");
    }
}



#[test]
fn split_video_peels_video_images_out_of_the_screen_commands() {
    let images = vec![
        ImageUpload {
            id: 7,
            width: 2,
            height: 1,
            rgba: vec![255, 255, 255, 255, 0, 0, 255, 255].into(),
            video: false,
            serial: 0,
        },
        ImageUpload {
            id: 9,
            width: 4,
            height: 4,
            rgba: vec![1u8; 64].into(),
            video: true,
            serial: 0,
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

#[test]
fn dirty_box_and_partial_render_match_a_full_repaint() {
    let dark = Color::rgba(0.05, 0.05, 0.1, 1.0);
    let red = Color::rgba(0.9, 0.2, 0.2, 1.0);
    let a = vec![
        DrawCmd::Rect { x: 0.0, y: 0.0, w: 690.0, h: 1206.0, color: dark, rounding: 0.0 },
        // Fractional geometry: real pages lay out at fractional pixels, and
        // a fractional dirty box once left a cleared-but-unpainted edge
        // column/row (accumulating black stripes) - keep this honest.
        DrawCmd::Rect { x: 20.5, y: 20.25, w: 100.75, h: 100.5, color: red, rounding: 8.0 },
    ];
    let b = vec![
        DrawCmd::Rect { x: 0.0, y: 0.0, w: 690.0, h: 1206.0, color: dark, rounding: 0.0 },
        DrawCmd::Rect { x: 400.25, y: 400.5, w: 100.5, h: 100.75, color: red, rounding: 8.0 },
    ];
    let box_ = dirty_box(&b, &a, &[], &[], 690, 1206).expect("a moved rect yields a dirty box");
    assert!(box_.x0 <= 20.5 && box_.y0 <= 20.25, "the box covers the old position");
    assert!(box_.x1 >= 500.75 && box_.y1 >= 501.25, "the box covers the new position");

    // A partial repaint over the previous frame equals a full repaint of the
    // new commands, byte for byte.
    let mut pixels = render(&a, &[], 690, 1206);
    render_into_partial(&b, &[], 690, 1206, box_, &mut pixels);
    let full = render(&b, &[], 690, 1206);
    assert_eq!(pixels, full, "partial repaint == full repaint");
}

#[test]
fn a_partial_repaint_without_a_previous_frame_repaints_whole() {
    let dark = Color::rgba(0.05, 0.05, 0.1, 1.0);
    let red = Color::rgba(1.0, 0.0, 0.0, 1.0);
    let a = vec![
        DrawCmd::Rect { x: 0.0, y: 0.0, w: 40.0, h: 40.0, color: dark, rounding: 0.0 },
        DrawCmd::Rect { x: 10.0, y: 10.0, w: 8.0, h: 8.0, color: dark, rounding: 0.0 },
    ];
    let mut b = a.clone();
    if let DrawCmd::Rect { color, .. } = &mut b[1] {
        *color = red;
    }
    let box_ = dirty_box(&b, &a, &[], &[], 40, 40).expect("a changed pixel yields a box");
    // The buffer holds no previous frame (empty, like the raster worker's
    // after it uploaded a frame itself): the result must be the whole frame,
    // not uninitialised memory outside the box.
    let mut pixels: Vec<u8> = Vec::new();
    render_into_partial(&b, &[], 40, 40, box_, &mut pixels);
    assert_eq!(pixels, render(&b, &[], 40, 40));
}

#[test]
fn a_different_command_count_repaints_whole() {
    let dark = Color::rgba(0.05, 0.05, 0.1, 1.0);
    let a = vec![DrawCmd::Rect { x: 0.0, y: 0.0, w: 100.0, h: 100.0, color: dark, rounding: 0.0 }];
    let b = vec![
        DrawCmd::Rect { x: 0.0, y: 0.0, w: 100.0, h: 100.0, color: dark, rounding: 0.0 },
        DrawCmd::Rect { x: 10.0, y: 10.0, w: 20.0, h: 20.0, color: dark, rounding: 0.0 },
    ];
    assert!(dirty_box(&b, &a, &[], &[], 690, 1206).is_none(), "a structural change repaints whole");
}

#[test]
fn an_unchanged_command_list_has_no_dirty_region() {
    let dark = Color::rgba(0.05, 0.05, 0.1, 1.0);
    let a = vec![DrawCmd::Rect { x: 0.0, y: 0.0, w: 100.0, h: 100.0, color: dark, rounding: 0.0 }];
    assert!(dirty_box(&a, &a, &[], &[], 690, 1206).is_none());
}


#[test]
fn an_image_whose_pixels_changed_joins_the_dirty_box() {
    // Same commands, but the image under the op re-uploaded its pixels
    // (serial advanced): the op's region must repaint.
    let dark = Color::rgba(0.05, 0.05, 0.1, 1.0);
    let cmds = vec![
        DrawCmd::Rect { x: 0.0, y: 0.0, w: 690.0, h: 1206.0, color: dark, rounding: 0.0 },
        DrawCmd::Image { id: 9, x: 300.0, y: 200.0, w: 120.0, h: 90.0, color: Color::rgba(1.0, 1.0, 1.0, 1.0) },
    ];
    let old_images = vec![ImageUpload {
        id: 9,
        width: 4,
        height: 4,
        rgba: vec![1u8; 64].into(),
        video: false,
        serial: 1,
    }];
    let new_images = vec![ImageUpload {
        id: 9,
        width: 4,
        height: 4,
        rgba: vec![2u8; 64].into(),
        video: false,
        serial: 2,
    }];
    let box_ = dirty_box(&cmds, &cmds, &new_images, &old_images, 690, 1206)
        .expect("an advanced image serial repaints its ops");
    assert!(box_.x0 <= 300.0 && box_.x1 >= 420.0, "the box covers the image op");
    // A same-serial pair stays clean.
    assert!(dirty_box(&cmds, &cmds, &new_images, &new_images, 690, 1206).is_none());
}

#[test]
fn an_aligned_text_change_repaints_its_full_old_and_new_bounds() {
    // Centered and right-aligned text paints LEFT of its x: a dirty box that
    // assumes the pen starts at x leaves the old glyphs behind as ghosts
    // (this shipped: right-aligned frame counters kept their old digits).
    let dark = Color::rgba(0.05, 0.05, 0.1, 1.0);
    let warm = Color::rgba(0.95, 0.85, 0.5, 1.0);
    for align in [crate::ui::ALIGN_CENTER, crate::ui::ALIGN_RIGHT, 0] {
        let mk = |frame: u32| {
            vec![
                DrawCmd::Rect { x: 0.0, y: 0.0, w: 690.0, h: 1206.0, color: dark, rounding: 0.0 },
                DrawCmd::Text {
                    x: 600.5,
                    y: 100.5,
                    text: format!("Frame {frame}"),
                    size_px: 40.0,
                    color: warm,
                    align,
                    weight: 400,
                    max_width: 0.0,
                    letter_spacing: 0.0,
                },
            ]
        };
        let a = mk(288);
        let b = mk(289);
        let box_ = dirty_box(&b, &a, &[], &[], 690, 1206).expect("a changed text yields a box");
        let mut pixels = render(&a, &[], 690, 1206);
        render_into_partial(&b, &[], 690, 1206, box_, &mut pixels);
        let full = render(&b, &[], 690, 1206);
        if pixels != full {
            let (w, h) = (690usize, 1206usize);
            let (mut mx0, mut my0, mut mx1, mut my1) = (w, h, 0usize, 0usize);
            for (i, (p, f)) in pixels.iter().zip(full.iter()).enumerate() {
                if p != f {
                    let px = i / 4;
                    let (x, yy) = (px % w, px / w);
                    mx0 = mx0.min(x); my0 = my0.min(yy);
                    mx1 = mx1.max(x); my1 = my1.max(yy);
                }
            }
            panic!(
                "align {}: mismatch region x {}..{} y {}..{} (box x {:.1}..{:.1} y {:.1}..{:.1})",
                align, mx0, mx1, my0, my1, box_.x0, box_.x1, box_.y0, box_.y1
            );
        }
    }
}

#[test]
fn a_pill_matches_its_signed_distance_coverage_on_every_row() {
    // A pill (r = h / 2) has no straight rows: the top and bottom rows of the
    // middle span used to be filled without any vertical coverage, which left
    // a notch at the top and bottom edge of the track. Compare the whole
    // image with the per-pixel signed distance reference.
    let sdf = |px: f32, py: f32, x: f32, y: f32, w: f32, h: f32, r: f32| -> f32 {
        let cx = x + w * 0.5;
        let cy = y + h * 0.5;
        let qx = (px - cx).abs() - (w * 0.5 - r);
        let qy = (py - cy).abs() - (h * 0.5 - r);
        let (ox, oy) = (qx.max(0.0), qy.max(0.0));
        (ox * ox + oy * oy).sqrt() + qx.max(qy).min(0.0) - r
    };
    let cases = [
        (6.0f32, 6.0f32, 78.0f32, 46.0f32, 999.0f32),
        (6.3, 6.7, 78.4, 46.2, 999.0),
        (4.0, 4.0, 40.0, 46.0, 20.0),
        (3.5, 5.5, 38.0, 38.0, 999.0),
        (10.0, 10.0, 120.0, 30.0, 12.0),
    ];
    let (iw, ih) = (140u32, 70u32);
    for (x, y, w, h, rounding) in cases {
        let color = Color::rgba(0.2, 0.45, 1.0, 1.0);
        let cmds = vec![DrawCmd::Rect { x, y, w, h, color, rounding }];
        let img = render(&cmds, &[], iw, ih);
        let r = rounding.min(w * 0.5).min(h * 0.5);
        let mut bad = Vec::new();
        for py in 0..ih {
            for pxi in 0..iw {
                let cx = pxi as f32 + 0.5;
                let pyf = py as f32 + 0.5;
                let cov = (0.5 - sdf(cx, pyf, x, y, w, h, r)).clamp(0.0, 1.0);
                // Blended over the opaque black background: red = 0.2 * cov.
                let want = (cov * 0.2 * 255.0).round() as i32;
                let got = px(&img, iw, pxi, py)[0] as i32;
                if (want - got).abs() > 1 {
                    bad.push((pxi, py, want, got));
                }
            }
        }
        assert!(
            bad.is_empty(),
            "rect ({x}, {y}, {w}, {h}, r {r}): {} pixels differ from the signed distance, first {:?}",
            bad.len(),
            &bad[..bad.len().min(8)]
        );
    }
}
