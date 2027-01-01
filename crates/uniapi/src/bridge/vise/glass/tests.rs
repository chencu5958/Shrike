use super::*;
use super::painter::draw;
use crate::bridge::vise::abi::ViseStrView;
use crate::bridge::vise::gameui::{AtlasFont, AtlasGlyph, AtlasRect};
use crate::bridge::vise::ViseNativeCtxV1;
use crate::bridge::vise::host::{VISE_OK, ViseHostApiV1};
use shrike_core::ui::{ALIGN_CENTER, Color, WEIGHT_REGULAR, shared};
use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

static CALLS: Mutex<Vec<(u64, Vec<u64>)>> = Mutex::new(Vec::new());
/// The two tests share the fakes: run them one at a time.
static TESTS: Mutex<()> = Mutex::new(());
/// The target the phone entity is on.
static RT: AtomicU32 = AtomicU32::new(9);

unsafe extern "C" fn fake_query(_c: *mut c_void, name: ViseStrView, out: *mut i32) -> i32 {
    let n = unsafe { std::slice::from_raw_parts(name.data as *const u8, name.len) };
    unsafe { *out = i32::from(n == b"natives") };
    VISE_OK
}

unsafe extern "C" fn fake_invoke(_c: *mut c_void, hash: u64, ctx: *mut ViseNativeCtxV1) -> i32 {
    let c = unsafe { &mut *ctx };
    let args = c.args[..c.arg_count as usize].to_vec();
    CALLS.lock().unwrap_or_else(|e| e.into_inner()).push((hash, args.clone()));
    match hash {
        native::PLAYER_PED_ID => c.returns[0] = 0x10,
        native::GET_MOBILE_PHONE_MODEL_FOR_PED => c.returns[0] = 0xABC,
        native::GET_ENTITY_ATTACHED_TO_PED_RIGHT_HAND => c.returns[0] = 0x20,
        native::GET_ENTITY_MODEL => c.returns[0] = 0xABC,
        native::DOES_ENTITY_EXIST => c.returns[0] = 1,
        native::ALLOCATE_RENDER_TARGET => c.returns[0] = 5,
        native::GET_ENTITY_RENDER_TARGET_ID => c.returns[0] = RT.load(Ordering::SeqCst) as u64,
        native::UPDATE_RENDER_TARGET_ON_ENTITY => {
            RT.store(args[3] as u32, Ordering::SeqCst);
            c.returns[0] = 1;
        }
        _ => {}
    }
    VISE_OK
}

fn host() -> ViseHostApiV1 {
    CALLS.lock().unwrap_or_else(|e| e.into_inner()).clear();
    RT.store(9, Ordering::SeqCst);
    ViseHostApiV1 {
        size: std::mem::size_of::<ViseHostApiV1>() as u32,
        abi_major: 1,
        abi_minor: 4,
        query_capability: Some(fake_query),
        invoke_native: Some(fake_invoke),
        ..Default::default()
    }
}

fn atlas() -> GameAtlas {
    GameAtlas {
        key: 0x1234,
        texture_hash: 0x5678,
        width: 512,
        height: 512,
        fonts: vec![AtlasFont {
            face: "plain".into(),
            size: 30,
            line: 36,
            ascent: 28,
            descent: 8,
            pad: 4,
            cap_top: 6,
            cap: 22,
            // Sorted by code, like the host's table (binary search).
            glyphs: vec![
                AtlasGlyph { code: 32, x: 0, y: 0, w: 0, h: 0, xoff: 0, advance: 6 },
                AtlasGlyph { code: 65, x: 10, y: 20, w: 12, h: 20, xoff: 1, advance: 14 },
            ],
        }],
        shapes: vec![
            ("white".into(), AtlasRect { x: 0, y: 0, w: 8, h: 8 }),
            ("circle".into(), AtlasRect { x: 100, y: 0, w: 64, h: 64 }),
        ],
        icons: Vec::new(),
    }
}

fn white() -> Color {
    Color::rgba(1.0, 0.5, 0.25, 1.0)
}

fn f(args: &[u64], i: usize) -> f32 {
    f32::from_bits(args[i] as u32)
}

fn sprites() -> Vec<Vec<u64>> {
    let calls = CALLS.lock().unwrap_or_else(|e| e.into_inner());
    calls
        .iter()
        .filter(|(h, _)| *h == native::DRAW_SCRIPT_SPRITE_WITH_UV)
        .map(|(_, a)| a.clone())
        .collect()
}

#[test]
fn a_rect_and_text_become_script_sprites_in_display_pixels() {
    let _one_at_a_time = TESTS.lock().unwrap_or_else(|e| e.into_inner());
    let h = host();
    let vh = unsafe { ViseHost::from_raw(&h) }.unwrap();
    let cmds = vec![
        DrawCmd::Rect { x: 10.0, y: 20.0, w: 100.0, h: 50.0, color: white(), rounding: 0.0 },
        DrawCmd::Text {
            x: 50.0,
            y: 100.0,
            text: "A A".into(),
            size_px: 30.0,
            color: white(),
            align: ALIGN_CENTER,
            weight: WEIGHT_REGULAR,
            max_width: 0.0,
            letter_spacing: 0.0,
        },
        DrawCmd::Rect { x: 0.0, y: 0.0, w: 100.0, h: 50.0, color: white(), rounding: 12.0 },
    ];
    let stats = draw(&vh, &atlas(), 7, &cmds);
    assert_eq!(stats, GlassStats { sprites: 9, dropped: 0 });

    {
        let calls = CALLS.lock().unwrap_or_else(|e| e.into_inner());
        assert_eq!(calls[0].0, native::SET_SCRIPT_GFX_DRAW_ORDER);
        assert_eq!(calls[0].1, vec![4]);
        assert_eq!(calls[1].0, native::SET_TEXT_RENDER_ID);
        assert_eq!(calls[1].1, vec![7]);
        assert_eq!(calls.last().unwrap().0, native::SET_TEXT_RENDER_ID);
        assert_eq!(calls.last().unwrap().1, vec![0]);
    }
    let s = sprites();
    assert_eq!(s.len(), 9);
    // The plain rectangle: centred, normalised, white shape inset one pixel.
    let r = &s[0];
    assert_eq!(r[0], 0x1234);
    assert_eq!(r[1], 0x5678);
    assert!((f(r, 2) - 60.0 / 690.0).abs() < 1e-6);
    assert!((f(r, 3) - 45.0 / 1206.0).abs() < 1e-6);
    assert!((f(r, 4) - 100.0 / 690.0).abs() < 1e-6);
    assert!((f(r, 5) - 50.0 / 1206.0).abs() < 1e-6);
    assert_eq!(r[6], 0);
    assert_eq!(&r[7..11], &[255, 128, 64, 255]);
    assert!((f(r, 11) - 1.0 / 512.0).abs() < 1e-6);
    assert!((f(r, 14) - 7.0 / 512.0).abs() < 1e-6);

    // The text: "A A" is 14 + 6 + 14 px wide, centred on x = 50.
    let g1 = &s[1];
    assert!((f(g1, 2) - 40.0 / 690.0).abs() < 1e-6, "first glyph centre");
    assert!((f(g1, 3) - 106.0 / 1206.0).abs() < 1e-6, "first glyph y (line top - pad)");
    assert!((f(g1, 4) - 12.0 / 690.0).abs() < 1e-6);
    assert!((f(g1, 5) - 20.0 / 1206.0).abs() < 1e-6);
    assert!((f(g1, 11) - 10.0 / 512.0).abs() < 1e-6);
    assert!((f(g1, 12) - 20.0 / 512.0).abs() < 1e-6);
    let g2 = &s[2];
    assert!((f(g2, 2) - 60.0 / 690.0).abs() < 1e-6, "second glyph after the space");
    // A rounded rectangle is six sprites: two crossing blocks and four discs.
    assert!((f(&s[3], 4) - 76.0 / 690.0).abs() < 1e-6, "centre block: width - 2 r");
    assert!((f(&s[3], 5) - 50.0 / 1206.0).abs() < 1e-6, "centre block: full height");
}

#[test]
fn a_screen_worth_more_than_the_sprite_budget_is_still_one_sprite() {
    let _one_at_a_time = TESTS.lock().unwrap_or_else(|e| e.into_inner());
    let h = host();
    let vh = unsafe { ViseHost::from_raw(&h) }.unwrap();
    // 12 x 16 rounded tiles with a three-digit number each: 192 x (6 + 3)
    // = 1728 sprites in the atlas path with a font, 4.8 x the budget.
    let glass = shared();
    let mut cmds = Vec::new();
    for i in 0..192 {
        let (x, y) = ((i % 12) as f32 * 53.0 + 24.0, (i / 12) as f32 * 61.0 + 196.0);
        cmds.push(DrawCmd::Rect { x, y, w: 44.0, h: 52.0, color: white(), rounding: 10.0 });
        cmds.push(DrawCmd::Text {
            x: x + 22.0,
            y: y + 12.0,
            text: format!("{:03}", i + 1),
            size_px: 22.0,
            color: white(),
            align: ALIGN_CENTER,
            weight: WEIGHT_BOLD,
            max_width: 0.0,
            letter_spacing: 0.0,
        });
    }
    let fallback = draw(&vh, &atlas(), 7, &cmds);
    assert_eq!(fallback.sprites, SPRITE_BUDGET, "the atlas path stops at the budget");
    // (The fake atlas has no digit glyphs: the 1152 tile sprites alone.)
    assert_eq!(fallback.dropped, 192 * 6 - SPRITE_BUDGET, "the atlas path drops the rest");

    CALLS.lock().unwrap_or_else(|e| e.into_inner()).clear();
    let mut d = PhoneDisplay::new().with_upload_interval(Duration::ZERO).with_picture(|_name: &str, _w: u32, _h: u32, pixels: &[u8]| {
        assert_eq!(pixels.len(), (GLASS_W * GLASS_H * 4) as usize);
        Some(0x7777)
    });
    glass.lock().unwrap().cmds = cmds;
    for _ in 0..3 {
        assert!(d.tick(&vh, 1.0, true, &glass));
    }
    assert_eq!(d.stats, GlassStats { sprites: 1, dropped: 0 }, "all of it is one sprite");
    // 3 per-tick sprite draws plus the one-off cover of the native target
    // at the bind.
    assert_eq!(sprites().len(), 4, "one sprite per frame + the bind cover");
}

#[test]
fn a_frame_over_the_raster_budget_keeps_the_previous_picture() {
    let _one_at_a_time = TESTS.lock().unwrap_or_else(|e| e.into_inner());
    let h = host();
    let vh = unsafe { ViseHost::from_raw(&h) }.unwrap();
    let uploads = std::sync::Arc::new(AtomicU32::new(0));
    let seen = uploads.clone();
    let mut d = PhoneDisplay::new()
        .with_upload_interval(Duration::ZERO)
        .with_picture(move |_name: &str, _w: u32, _h: u32, _: &[u8]| {
            seen.fetch_add(1, Ordering::SeqCst);
            Some(0x7777)
        })
        .with_raster_budget(Duration::ZERO);
    let glass = shared();
    glass
        .lock()
        .unwrap()
        .rect(0.0, 0.0, GLASS_W as f32, GLASS_H as f32, Color::rgba(0.1, 0.2, 0.3, 1.0), 0.0);
    assert!(d.tick(&vh, 1.0, true, &glass));
    assert_eq!(uploads.load(Ordering::SeqCst), 1, "the first frame goes up");
    assert_eq!(d.budget_skips, 0);
    assert!(d.is_on_glass(), "bound on the first frame");
    assert!(d.tick(&vh, 1.0, true, &glass));

    // A new frame whose raster takes longer than the (zero) budget keeps
    // the previous picture and is tried again next tick.
    glass
        .lock()
        .unwrap()
        .rect(10.0, 10.0, 20.0, 20.0, Color::rgba(1.0, 0.0, 0.0, 1.0), 4.0);
    assert!(d.tick(&vh, 1.0, true, &glass));
    assert_eq!(uploads.load(Ordering::SeqCst), 1, "nothing uploaded over budget");
    assert_eq!(d.budget_skips, 1);
    assert!(d.is_on_glass(), "the previous picture stays on the glass");
    assert!(d.tick(&vh, 1.0, true, &glass));
    assert_eq!(d.budget_skips, 2, "the skipped frame is retried");

    // With room in the budget the frame goes up.
    d.set_raster_budget(Duration::from_secs(60));
    assert!(d.tick(&vh, 1.0, true, &glass));
    assert_eq!(uploads.load(Ordering::SeqCst), 2);
    assert_eq!(d.budget_skips, 2, "no more skips");
}

#[test]
fn a_run_of_over_budget_frames_ends_with_an_upload() {
    let _one_at_a_time = TESTS.lock().unwrap_or_else(|e| e.into_inner());
    let h = host();
    let vh = unsafe { ViseHost::from_raw(&h) }.unwrap();
    let uploads = std::sync::Arc::new(AtomicU32::new(0));
    let seen = uploads.clone();
    let mut d = PhoneDisplay::new()
        .with_upload_interval(Duration::ZERO)
        .with_picture(move |_name: &str, _w: u32, _h: u32, _: &[u8]| {
            seen.fetch_add(1, Ordering::SeqCst);
            Some(0x7777)
        })
        .with_raster_budget(Duration::ZERO);
    let glass = shared();
    glass.lock().unwrap().rect(
        0.0,
        0.0,
        GLASS_W as f32,
        GLASS_H as f32,
        Color::rgba(0.1, 0.2, 0.3, 1.0),
        0.0,
    );
    assert!(d.tick(&vh, 1.0, true, &glass));
    assert_eq!(uploads.load(Ordering::SeqCst), 1);
    // A changing frame: the first MAX_BUDGET_SKIPS over-budget ticks keep
    // the old picture, the next one goes up anyway (a frozen screen is
    // worse than one slow frame).
    for i in 0..MAX_BUDGET_SKIPS {
        glass.lock().unwrap().rect(
            10.0 + i as f32 * 5.0,
            10.0,
            20.0,
            20.0,
            Color::rgba(1.0, 0.0, 0.0, 1.0),
            4.0,
        );
        assert!(d.tick(&vh, 1.0, true, &glass));
    }
    assert_eq!(uploads.load(Ordering::SeqCst), 1, "kept back while the run is short");
    glass.lock().unwrap().rect(60.0, 10.0, 20.0, 20.0, Color::rgba(1.0, 0.0, 0.0, 1.0), 4.0);
    assert!(d.tick(&vh, 1.0, true, &glass));
    assert_eq!(uploads.load(Ordering::SeqCst), 2, "uploaded after the run");
    assert_eq!(d.over_budget_run, 0, "the run starts over");
}

#[test]
fn a_changed_draw_list_that_rasterizes_the_same_pixels_is_not_uploaded_again() {
    let _one_at_a_time = TESTS.lock().unwrap_or_else(|e| e.into_inner());
    let h = host();
    let vh = unsafe { ViseHost::from_raw(&h) }.unwrap();
    let uploads = std::sync::Arc::new(AtomicU32::new(0));
    let seen = uploads.clone();
    let mut d = PhoneDisplay::new()
        .with_upload_interval(Duration::ZERO)
        .with_picture(move |_name: &str, _w: u32, _h: u32, _: &[u8]| {
            seen.fetch_add(1, Ordering::SeqCst);
            Some(0x7777)
        })
        .with_raster_budget(Duration::from_secs(60));
    let glass = shared();
    glass.lock().unwrap().cmds = vec![DrawCmd::Rect {
        x: 0.0,
        y: 0.0,
        w: GLASS_W as f32,
        h: GLASS_H as f32,
        color: Color::rgba(0.1, 0.2, 0.3, 1.0),
        rounding: 0.0,
    }];
    assert!(d.tick(&vh, 1.0, true, &glass));
    assert_eq!(uploads.load(Ordering::SeqCst), 1, "the first frame goes up");
    // Another op that is off the glass: the draw list changes, the pixels
    // do not.
    glass.lock().unwrap().cmds.push(DrawCmd::Rect {
        x: -200.0,
        y: -200.0,
        w: 50.0,
        h: 50.0,
        color: Color::rgba(1.0, 0.0, 0.0, 1.0),
        rounding: 0.0,
    });
    assert!(d.tick(&vh, 1.0, true, &glass));
    assert_eq!(uploads.load(Ordering::SeqCst), 1, "same pixels: not uploaded again");
    // A visible change goes up.
    glass.lock().unwrap().cmds.push(DrawCmd::Rect {
        x: 10.0,
        y: 10.0,
        w: 20.0,
        h: 20.0,
        color: Color::rgba(1.0, 0.0, 0.0, 1.0),
        rounding: 0.0,
    });
    assert!(d.tick(&vh, 1.0, true, &glass));
    assert_eq!(uploads.load(Ordering::SeqCst), 2);
}

#[test]
fn every_changed_frame_goes_up_as_one_full_picture() {
    let _one_at_a_time = TESTS.lock().unwrap_or_else(|e| e.into_inner());
    let h = host();
    let vh = unsafe { ViseHost::from_raw(&h) }.unwrap();
    let sizes = std::sync::Arc::new(std::sync::Mutex::new(Vec::<usize>::new()));
    let seen = sizes.clone();
    let mut d = PhoneDisplay::new()
        .with_upload_interval(Duration::ZERO)
        .with_picture(move |_name: &str, _w: u32, _h: u32, pixels: &[u8]| {
            seen.lock().unwrap().push(pixels.len());
            Some(0x7777)
        })
        .with_raster_budget(Duration::from_secs(60));
    let glass = shared();
    glass.lock().unwrap().rect(
        0.0,
        0.0,
        GLASS_W as f32,
        GLASS_H as f32,
        Color::rgba(0.1, 0.2, 0.3, 1.0),
        0.0,
    );
    assert!(d.tick(&vh, 1.0, true, &glass));
    assert_eq!(sizes.lock().unwrap().len(), 1, "the first frame is one full picture");
    // A run of small changes: every one of them is one full picture and one
    // sprite (never a grid of separate pictures, which frame generation
    // showed as tiles from different frames).
    for i in 0..8 {
        glass.lock().unwrap().rect(
            4.0 + i as f32,
            4.0,
            10.0,
            10.0,
            Color::rgba(1.0, 0.0, 0.0, 1.0),
            0.0,
        );
        CALLS.lock().unwrap_or_else(|e| e.into_inner()).clear();
        assert!(d.tick(&vh, 1.0, true, &glass));
        assert_eq!(sprites().len(), 1, "one sprite per frame");
    }
    let lens = sizes.lock().unwrap().clone();
    assert_eq!(lens.len(), 9);
    assert!(
        lens.iter().all(|n| *n == (GLASS_W * GLASS_H * 4) as usize),
        "every upload is the whole screen"
    );
    // A change covering the whole screen: the same.
    CALLS.lock().unwrap_or_else(|e| e.into_inner()).clear();
    glass.lock().unwrap().rect(
        0.0,
        0.0,
        GLASS_W as f32,
        GLASS_H as f32,
        Color::rgba(0.3, 0.1, 0.1, 1.0),
        0.0,
    );
    assert!(d.tick(&vh, 1.0, true, &glass));
    assert_eq!(sizes.lock().unwrap().len(), 10);
    assert_eq!(sprites().len(), 1);
}

#[test]
fn joaat_matches_the_game_texture_hash() {
    assert_eq!(joaat("weapon_pistol"), 0x1B06_D571);
    assert_eq!(joaat("WEAPON_PISTOL"), 0x1B06_D571);
    assert_eq!(joaat("adder"), 0xB779_A091);
}

#[test]
fn the_screen_goes_up_as_one_picture_and_one_sprite_per_frame() {
    let _one_at_a_time = TESTS.lock().unwrap_or_else(|e| e.into_inner());
    let h = host();
    let vh = unsafe { ViseHost::from_raw(&h) }.unwrap();
    let uploads = std::sync::Arc::new(AtomicU32::new(0));
    let seen = uploads.clone();
    let mut d = PhoneDisplay::new()
        .with_upload_interval(Duration::ZERO)
        .with_picture(move |_name: &str, _w: u32, _h: u32, pixels: &[u8]| {
            assert_eq!(pixels.len(), (GLASS_W * GLASS_H * 4) as usize);
            assert_eq!(pixels[3], 255, "opaque");
            seen.fetch_add(1, Ordering::SeqCst);
            Some(0x7777)
        })
        // Unbudgeted: a debug build's rasterizer is slower than the 8 ms limit.
        .with_raster_budget(Duration::from_secs(60));
    let glass = shared();
    glass
        .lock()
        .unwrap()
        .rect(0.0, 0.0, GLASS_W as f32, GLASS_H as f32, Color::rgba(0.1, 0.2, 0.3, 1.0), 0.0);
    // The frame is rasterized and uploaded once, then every frame draws the
    // same picture: one sprite each.
    for _ in 0..3 {
        assert!(d.tick(&vh, 1.0, true, &glass));
    }
    assert!(d.is_on_glass());
    assert_eq!(uploads.load(Ordering::SeqCst), 1, "an unchanged frame is not uploaded again");
    {
        let calls = CALLS.lock().unwrap_or_else(|e| e.into_inner());
        let sprites: Vec<_> = calls
            .iter()
            .filter(|(h, _)| *h == native::DRAW_SCRIPT_SPRITE_WITH_UV)
            .collect();
        assert_eq!(
            sprites.len(),
            4,
            "one sprite per frame, whatever the UI has (+ the bind cover)"
        );
        assert_eq!(sprites[0].1[0], 0x7777, "the picture key");
        assert_eq!(sprites[0].1[1], joaat(GLASS_PICTURE) as i32 as u64);
        assert_eq!(f(&sprites[0].1, 2), 0.5);
        assert_eq!(f(&sprites[0].1, 4), 1.0);
        assert_eq!(&sprites[0].1[11..15], &[0u64, 0, 1.0f32.to_bits() as u64, 1.0f32.to_bits() as u64]);
    }
    // A new frame is uploaded again.
    glass
        .lock()
        .unwrap()
        .rect(10.0, 10.0, 20.0, 20.0, Color::rgba(1.0, 0.0, 0.0, 1.0), 4.0);
    assert!(d.tick(&vh, 1.0, true, &glass));
    assert_eq!(uploads.load(Ordering::SeqCst), 2);
}

#[test]
fn the_phone_target_is_bound_on_the_first_frame_and_restored_on_close() {
    let _one_at_a_time = TESTS.lock().unwrap_or_else(|e| e.into_inner());
    let h = host();
    let vh = unsafe { ViseHost::from_raw(&h) }.unwrap();
    let mut d = PhoneDisplay::new().with_atlas(atlas());
    let glass = shared();
    glass
        .lock()
        .unwrap()
        .rect(0.0, 0.0, GLASS_W as f32, GLASS_H as f32, Color::rgba(0.0, 0.0, 0.0, 1.0), 0.0);
    // The first frame draws the screen into our target and binds it in the
    // same tick: the game's own screen is not shown again.
    assert!(d.tick(&vh, 1.0, true, &glass));
    assert!(d.is_on_glass());
    assert_eq!(RT.load(Ordering::SeqCst), 5, "our target is bound to the phone");

    // Closing gives the phone its old target back. Our target stays
    // allocated: one target lives for the session instead of an
    // allocate/free churn on every app switch.
    assert!(!d.tick(&vh, 2.0, false, &glass));
    assert!(!d.is_on_glass());
    assert_eq!(RT.load(Ordering::SeqCst), 9);
    let calls = CALLS.lock().unwrap_or_else(|e| e.into_inner());
    assert!(
        !calls.iter().any(|(h, _)| *h == native::DEALLOCATE_RENDER_TARGET),
        "the target is not freed on close"
    );
    let bind = calls
        .iter()
        .find(|(h, _)| *h == native::UPDATE_RENDER_TARGET_ON_ENTITY)
        .unwrap();
    assert_eq!(bind.1, vec![0x20, 0, 0, 5]);
    drop(calls);
    // The next opening reuses the same target: no second ALLOCATE.
    CALLS.lock().unwrap_or_else(|e| e.into_inner()).clear();
    assert!(d.tick(&vh, 2.1, true, &glass));
    assert!(d.is_on_glass());
    assert!(
        !CALLS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .any(|(h, _)| *h == native::ALLOCATE_RENDER_TARGET),
        "the kept target is reused"
    );
}

/// The upload interval is a knob, off by default (`MIN_UPLOAD_INTERVAL` is
/// zero, the glass uploads every changed frame); when it is set, changed
/// frames inside the interval are held back until the next slot.
#[test]
fn animated_frames_upload_at_most_once_per_interval() {
    let _one_at_a_time = TESTS.lock().unwrap_or_else(|e| e.into_inner());
    let h = host();
    let vh = unsafe { ViseHost::from_raw(&h) }.unwrap();
    let uploads = std::sync::Arc::new(AtomicU32::new(0));
    let seen = uploads.clone();
    let mut d = PhoneDisplay::new()
        .with_upload_interval(Duration::from_millis(24))
        .with_picture(move |_name: &str, _w: u32, _h: u32, _: &[u8]| {
            seen.fetch_add(1, Ordering::SeqCst);
            Some(0x7777)
        })
        // Unbudgeted: a debug build's rasterizer is slower than the 8 ms limit.
        .with_raster_budget(Duration::from_secs(60));
    let glass = shared();
    glass
        .lock()
        .unwrap()
        .rect(0.0, 0.0, GLASS_W as f32, GLASS_H as f32, Color::rgba(0.1, 0.2, 0.3, 1.0), 0.0);
    assert!(d.tick(&vh, 1.0, true, &glass));
    assert_eq!(uploads.load(Ordering::SeqCst), 1);
    for i in 0..3 {
        glass.lock().unwrap().rect(
            10.0 + i as f32 * 5.0,
            10.0,
            20.0,
            20.0,
            Color::rgba(1.0, 0.0, 0.0, 1.0),
            4.0,
        );
        assert!(d.tick(&vh, 1.0, true, &glass));
    }
    assert_eq!(
        uploads.load(Ordering::SeqCst),
        1,
        "changed frames inside the interval are held back"
    );
    std::thread::sleep(Duration::from_millis(40));
    glass.lock().unwrap().rect(
        40.0,
        10.0,
        20.0,
        20.0,
        Color::rgba(1.0, 0.0, 0.0, 1.0),
        4.0,
    );
    assert!(d.tick(&vh, 1.0, true, &glass));
    assert_eq!(uploads.load(Ordering::SeqCst), 2, "the next slot uploads");
}

/// The default is no interval: a screen that changes every tick is uploaded
/// on every tick (60 fps when the game ticks 60 times a second).
#[test]
fn changed_frames_upload_every_tick_by_default() {
    let _one_at_a_time = TESTS.lock().unwrap_or_else(|e| e.into_inner());
    assert_eq!(MIN_UPLOAD_INTERVAL, Duration::ZERO);
    let h = host();
    let vh = unsafe { ViseHost::from_raw(&h) }.unwrap();
    let uploads = std::sync::Arc::new(AtomicU32::new(0));
    let seen = uploads.clone();
    let mut d = PhoneDisplay::new()
        .with_picture(move |_name: &str, _w: u32, _h: u32, _: &[u8]| {
            seen.fetch_add(1, Ordering::SeqCst);
            Some(0x7777)
        })
        .with_raster_budget(Duration::from_secs(60));
    let glass = shared();
    glass
        .lock()
        .unwrap()
        .rect(0.0, 0.0, GLASS_W as f32, GLASS_H as f32, Color::rgba(0.1, 0.2, 0.3, 1.0), 0.0);
    assert!(d.tick(&vh, 1.0, true, &glass));
    assert_eq!(uploads.load(Ordering::SeqCst), 1);
    for i in 0..3 {
        glass.lock().unwrap().rect(
            10.0 + i as f32 * 5.0,
            10.0,
            20.0,
            20.0,
            Color::rgba(1.0, 0.0, 0.0, 1.0),
            4.0,
        );
        assert!(d.tick(&vh, 1.0, true, &glass));
    }
    assert_eq!(
        uploads.load(Ordering::SeqCst),
        4,
        "every changed frame goes up, no interval"
    );
}

#[test]
fn the_game_taking_the_phone_target_back_is_undone_on_the_next_tick() {
    let _one_at_a_time = TESTS.lock().unwrap_or_else(|e| e.into_inner());
    let h = host();
    let vh = unsafe { ViseHost::from_raw(&h) }.unwrap();
    let mut d = PhoneDisplay::new().with_atlas(atlas());
    let glass = shared();
    glass
        .lock()
        .unwrap()
        .rect(0.0, 0.0, GLASS_W as f32, GLASS_H as f32, Color::rgba(0.0, 0.0, 0.0, 1.0), 0.0);
    assert!(d.tick(&vh, 1.0, true, &glass));
    assert!(d.is_on_glass());
    // The game re-binds its own phone screen target (35) to the phone: the
    // very next tick (no one-second wait) puts ours back.
    RT.store(35, Ordering::SeqCst);
    CALLS.lock().unwrap_or_else(|e| e.into_inner()).clear();
    assert!(d.tick(&vh, 1.01, true, &glass));
    assert_eq!(RT.load(Ordering::SeqCst), 5, "ours is bound again");
    let calls = CALLS.lock().unwrap_or_else(|e| e.into_inner());
    assert!(calls.iter().any(|(h, a)| *h == native::UPDATE_RENDER_TARGET_ON_ENTITY
        && a == &vec![0x20, 0, 0, 5]));
    // The game's target is remembered as the one to hand back on close.
    assert_eq!(d.was, 35);
}

/// The native 3D frame (the lock screen) is covered with our 2D picture at
/// every handover: before the bind, when the game takes the target back, and
/// when the screen closes and the phone's own target is restored.
#[test]
fn the_native_frame_is_covered_with_our_picture_at_the_handovers() {
    let _one_at_a_time = TESTS.lock().unwrap_or_else(|e| e.into_inner());
    let h = host();
    let vh = unsafe { ViseHost::from_raw(&h) }.unwrap();
    let mut d = PhoneDisplay::new()
        .with_upload_interval(Duration::ZERO)
        .with_picture(move |_name: &str, _w: u32, _h: u32, _: &[u8]| Some(0x7777))
        .with_raster_budget(Duration::from_secs(60));
    let glass = shared();
    glass
        .lock()
        .unwrap()
        .rect(0.0, 0.0, GLASS_W as f32, GLASS_H as f32, Color::rgba(0.1, 0.2, 0.3, 1.0), 0.0);
    let set_text =
        |calls: &[(u64, Vec<u64>)], target: u64| -> Vec<usize> {
            calls
                .iter()
                .enumerate()
                .filter(|(_, (h, a))| *h == native::SET_TEXT_RENDER_ID && a.first() == Some(&target))
                .map(|(i, _)| i)
                .collect()
        };
    let sprite_of = |calls: &[(u64, Vec<u64>)], target: u64| -> bool {
        set_text(calls, target).iter().any(|&i| {
            calls.get(i + 1).is_some_and(|(h, a)| {
                *h == native::DRAW_SCRIPT_SPRITE_WITH_UV
                    && a[0] == 0x7777
                    && a[1] == joaat(GLASS_PICTURE) as i32 as u64
            })
        })
    };
    assert!(d.tick(&vh, 1.0, true, &glass));
    {
        let calls = CALLS.lock().unwrap_or_else(|e| e.into_inner());
        // Bind: our picture went into the native target (9) before the
        // entity was switched to ours (5).
        let bind = calls
            .iter()
            .position(|(h, a)| *h == native::UPDATE_RENDER_TARGET_ON_ENTITY && a[3] == 5)
            .expect("bound");
        assert!(
            set_text(&calls, 9).iter().any(|&i| i < bind) && sprite_of(&calls, 9),
            "the native frame is covered before the bind"
        );
    }
    // The game takes its target back (35): it is covered, then ours (5)
    // goes back on.
    RT.store(35, Ordering::SeqCst);
    CALLS.lock().unwrap_or_else(|e| e.into_inner()).clear();
    assert!(d.tick(&vh, 1.01, true, &glass));
    {
        let calls = CALLS.lock().unwrap_or_else(|e| e.into_inner());
        let reassert = calls
            .iter()
            .position(|(h, a)| *h == native::UPDATE_RENDER_TARGET_ON_ENTITY && a[3] == 5)
            .expect("reasserted");
        assert!(
            set_text(&calls, 35).iter().any(|&i| i < reassert) && sprite_of(&calls, 35),
            "the taken-back target is covered before ours returns"
        );
    }
    assert_eq!(d.was, 35);
    // Closing: the target handed back (35) is covered with our frame, then
    // the entity is switched to it.
    CALLS.lock().unwrap_or_else(|e| e.into_inner()).clear();
    assert!(!d.tick(&vh, 2.0, false, &glass));
    {
        let calls = CALLS.lock().unwrap_or_else(|e| e.into_inner());
        let restore = calls
            .iter()
            .position(|(h, a)| *h == native::UPDATE_RENDER_TARGET_ON_ENTITY && a[3] == 35)
            .expect("restored");
        assert!(
            set_text(&calls, 35).iter().any(|&i| i < restore) && sprite_of(&calls, 35),
            "the restored target is covered before the switch"
        );
    }
}

#[test]
fn a_new_opening_uploads_its_first_frame_even_over_the_raster_budget() {
    let _one_at_a_time = TESTS.lock().unwrap_or_else(|e| e.into_inner());
    let h = host();
    let vh = unsafe { ViseHost::from_raw(&h) }.unwrap();
    let uploads = std::sync::Arc::new(AtomicU32::new(0));
    let seen = uploads.clone();
    let mut d = PhoneDisplay::new()
        .with_upload_interval(Duration::ZERO)
        .with_picture(move |_name: &str, _w: u32, _h: u32, _: &[u8]| {
            seen.fetch_add(1, Ordering::SeqCst);
            Some(0x7777)
        })
        .with_raster_budget(Duration::ZERO);
    let glass = shared();
    glass
        .lock()
        .unwrap()
        .rect(0.0, 0.0, GLASS_W as f32, GLASS_H as f32, Color::rgba(0.1, 0.2, 0.3, 1.0), 0.0);
    assert!(d.tick(&vh, 1.0, true, &glass));
    assert_eq!(uploads.load(Ordering::SeqCst), 1);
    // The screen closes and the same screen opens again: the picture of the
    // previous opening is stale, so the first frame goes up even though the
    // raster is over the (zero) budget.
    assert!(!d.tick(&vh, 2.0, false, &glass));
    assert!(d.tick(&vh, 2.01, true, &glass));
    assert_eq!(uploads.load(Ordering::SeqCst), 2, "the new opening uploads its own picture");
    assert_eq!(d.budget_skips, 0);
    assert!(d.is_on_glass(), "bound again on the first frame");
}

/// A video frame uploads as its own small picture and draws over the screen
/// picture; the screen picture does not go up again while only the video
/// advances (the point of the video layer split).
#[test]
fn a_video_frame_uploads_as_its_own_picture_over_the_screen() {
    let _one_at_a_time = TESTS.lock().unwrap_or_else(|e| e.into_inner());
    let h = host();
    let vh = unsafe { ViseHost::from_raw(&h) }.unwrap();
    let uploads = std::sync::Arc::new(std::sync::Mutex::new(Vec::<(String, u32, u32, usize)>::new()));
    let seen = uploads.clone();
    let mut d = PhoneDisplay::new()
        .with_upload_interval(Duration::ZERO)
        .with_picture(move |name: &str, w: u32, hh: u32, pixels: &[u8]| {
            seen.lock().unwrap_or_else(|e| e.into_inner()).push((
                name.to_string(),
                w,
                hh,
                pixels.len(),
            ));
            Some(joaat(name) as u64)
        })
        .with_raster_budget(Duration::from_secs(60));
    let glass = shared();
    let vid = shrike_core::media::video::image_id("badapple");
    {
        let mut f = glass.lock().unwrap_or_else(|e| e.into_inner());
        f.rect(0.0, 0.0, GLASS_W as f32, GLASS_H as f32, Color::rgba(0.05, 0.05, 0.1, 1.0), 0.0);
        f.upload_video_image(vid, 480, 360, vec![1u8; 480 * 360 * 4]);
        f.image(vid, 40.0, 300.0, 610.0, 456.0, Color::rgba(1.0, 1.0, 1.0, 1.0));
    }
    assert!(d.tick(&vh, 1.0, true, &glass));
    let ups = uploads.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let base = ups.iter().filter(|(_, w, hh, _)| *w == GLASS_W && *hh == GLASS_H).count();
    let video = ups.iter().filter(|(_, w, hh, _)| *w == 480 && *hh == 360).count();
    assert_eq!(base, 1, "the screen picture goes up once");
    assert_eq!(video, 1, "the video picture goes up once");
    let vname = format!("shrike-video-{vid:016x}");
    assert!(
        ups.iter().any(|(n, w, hh, len)| n == &vname && *w == 480 && *hh == 360 && *len == 480 * 360 * 4),
        "the video picture carries the frame at its own size under its own name"
    );
    // The video sprite draws over the screen sprite at the op's rect.
    let vhash = joaat(&vname) as u64;
    let calls_sprites = sprites();
    let video_sprites: Vec<&Vec<u64>> =
        calls_sprites.iter().filter(|a| a[0] == vhash).collect();
    assert!(!video_sprites.is_empty(), "the video picture draws as a sprite");
    let a = video_sprites.last().unwrap();
    let cx = f32::from_bits(a[2] as u32);
    let cy = f32::from_bits(a[3] as u32);
    let sw = f32::from_bits(a[4] as u32);
    let sh = f32::from_bits(a[5] as u32);
    assert!((cx - 345.0 / 690.0).abs() < 1e-5, "the video sprite centers on the rect");
    assert!((cy - 528.0 / 1206.0).abs() < 1e-5, "the video sprite centers on the rect");
    assert!((sw - 610.0 / 690.0).abs() < 1e-5);
    assert!((sh - 456.0 / 1206.0).abs() < 1e-5);

    // The video advances, the chrome does not: only the video picture goes up.
    {
        let mut f = glass.lock().unwrap_or_else(|e| e.into_inner());
        f.upload_video_image(vid, 480, 360, vec![2u8; 480 * 360 * 4]);
    }
    uploads.lock().unwrap_or_else(|e| e.into_inner()).clear();
    assert!(d.tick(&vh, 2.0, true, &glass));
    let ups = uploads.lock().unwrap_or_else(|e| e.into_inner()).clone();
    assert_eq!(
        ups.iter().filter(|(_, w, hh, _)| *w == GLASS_W && *hh == GLASS_H).count(),
        0,
        "the screen picture does not go up again while only the video changes"
    );
    assert_eq!(
        ups.iter().filter(|(_, w, hh, _)| *w == 480 && *hh == 360).count(),
        1,
        "the video picture goes up"
    );

    // Nothing changes: nothing uploads.
    uploads.lock().unwrap_or_else(|e| e.into_inner()).clear();
    assert!(d.tick(&vh, 3.0, true, &glass));
    assert!(
        uploads.lock().unwrap_or_else(|e| e.into_inner()).is_empty(),
        "an unchanged frame uploads nothing"
    );
}

/// The video pictures are not held back by the screen picture's rate limit:
/// while the base picture waits for its next upload slot, every changed
/// video frame still goes up (what makes a 60 fps video possible), and the
/// video uploads do not push the screen picture's slot back.
#[test]
fn video_frames_go_up_every_tick_while_the_screen_picture_is_rate_limited() {
    let _one_at_a_time = TESTS.lock().unwrap_or_else(|e| e.into_inner());
    let h = host();
    let vh = unsafe { ViseHost::from_raw(&h) }.unwrap();
    let uploads = std::sync::Arc::new(std::sync::Mutex::new(Vec::<(String, u32, u32)>::new()));
    let seen = uploads.clone();
    let mut d = PhoneDisplay::new()
        .with_upload_interval(Duration::from_millis(40))
        .with_picture(move |name: &str, w: u32, hh: u32, _: &[u8]| {
            seen.lock().unwrap_or_else(|e| e.into_inner()).push((
                name.to_string(),
                w,
                hh,
            ));
            Some(joaat(name) as u64)
        })
        .with_raster_budget(Duration::from_secs(60));
    let glass = shared();
    let vid = shrike_core::media::video::image_id("badapple");
    {
        let mut f = glass.lock().unwrap_or_else(|e| e.into_inner());
        f.rect(0.0, 0.0, GLASS_W as f32, GLASS_H as f32, Color::rgba(0.05, 0.05, 0.1, 1.0), 0.0);
        f.upload_video_image(vid, 480, 360, vec![1u8; 480 * 360 * 4]);
        f.image(vid, 40.0, 300.0, 610.0, 456.0, Color::rgba(1.0, 1.0, 1.0, 1.0));
    }
    // Tick 1: fresh — the screen picture and the video both go up.
    assert!(d.tick(&vh, 0.0, true, &glass));
    let count = |ups: &[(String, u32, u32)], w: u32, hh: u32| -> usize {
        ups.iter().filter(|(_, sw, sh)| *sw == w && *sh == hh).count()
    };
    let ups = uploads.lock().unwrap_or_else(|e| e.into_inner()).clone();
    assert_eq!(count(&ups, GLASS_W, GLASS_H), 1, "fresh: the screen picture goes up");
    assert_eq!(count(&ups, 480, 360), 1, "fresh: the video picture goes up");

    // Ticks 2..4 inside the screen picture's rate window: the video advances
    // every tick, the screen picture stays put, and the video uploads do not
    // extend the screen picture's wait.
    for t in 1..4u32 {
        {
            let mut f = glass.lock().unwrap_or_else(|e| e.into_inner());
            f.upload_video_image(vid, 480, 360, vec![t as u8 + 1; 480 * 360 * 4]);
        }
        uploads.lock().unwrap_or_else(|e| e.into_inner()).clear();
        assert!(d.tick(&vh, f64::from(t) * 0.1, true, &glass));
        let ups = uploads.lock().unwrap_or_else(|e| e.into_inner()).clone();
        assert_eq!(
            count(&ups, 480, 360),
            1,
            "tick {t}: the changed video frame goes up inside the rate window"
        );
        assert_eq!(
            count(&ups, GLASS_W, GLASS_H),
            0,
            "tick {t}: the screen picture is still rate limited"
        );
    }

    // Past the rate window (real time: the throttle clock is Instant::now) a
    // chrome change goes up; the unchanged video does not.
    std::thread::sleep(Duration::from_millis(45));
    {
        let mut f = glass.lock().unwrap_or_else(|e| e.into_inner());
        f.rect(0.0, 0.0, 40.0, 40.0, Color::rgba(0.9, 0.1, 0.1, 1.0), 0.0);
    }
    uploads.lock().unwrap_or_else(|e| e.into_inner()).clear();
    assert!(d.tick(&vh, 0.6, true, &glass));
    let ups = uploads.lock().unwrap_or_else(|e| e.into_inner()).clone();
    assert_eq!(count(&ups, GLASS_W, GLASS_H), 1, "the screen picture resumes after the window");
    assert_eq!(count(&ups, 480, 360), 0, "the video frame did not change");

    // A static video uploads nothing.
    uploads.lock().unwrap_or_else(|e| e.into_inner()).clear();
    assert!(d.tick(&vh, 1.0, true, &glass));
    assert!(uploads.lock().unwrap_or_else(|e| e.into_inner()).is_empty());
}

/// A localized chrome change goes through the partial repaint path, and the
/// uploaded screen picture still equals a full repaint of the new frame
/// (the upload is the whole picture: one atomic swap, no tile tearing).
#[test]
fn a_localized_change_uploads_the_same_picture_a_full_repaint_would() {
    let _one_at_a_time = TESTS.lock().unwrap_or_else(|e| e.into_inner());
    let h = host();
    let vh = unsafe { ViseHost::from_raw(&h) }.unwrap();
    let uploads = std::sync::Arc::new(std::sync::Mutex::new(Vec::<Vec<u8>>::new()));
    let seen = uploads.clone();
    let mut d = PhoneDisplay::new()
        .with_upload_interval(Duration::ZERO)
        .with_picture(move |_name: &str, _w: u32, _h: u32, pixels: &[u8]| {
            seen.lock().unwrap_or_else(|e| e.into_inner()).push(pixels.to_vec());
            Some(0x7777)
        })
        .with_raster_budget(Duration::from_secs(60));
    let glass = shared();
    // Frame 1: chrome plus a marker rect on the left.
    {
        let mut f = glass.lock().unwrap_or_else(|e| e.into_inner());
        f.clear();
        f.rect(0.0, 0.0, GLASS_W as f32, GLASS_H as f32, Color::rgba(0.05, 0.05, 0.1, 1.0), 0.0);
        f.rect(40.0, 40.0, 120.0, 120.0, Color::rgba(0.9, 0.2, 0.2, 1.0), 8.0);
    }
    assert!(d.tick(&vh, 1.0, true, &glass));
    // Frame 2: the same tree, the marker rect moved to the right. (The
    // engine clears the glass frame every tick: the command count stays the
    // same, so this is exactly the partial-repaint path — a regression here
    // once shipped old-frame ghosts over the whole glass.)
    {
        let mut f = glass.lock().unwrap_or_else(|e| e.into_inner());
        f.clear();
        f.rect(0.0, 0.0, GLASS_W as f32, GLASS_H as f32, Color::rgba(0.05, 0.05, 0.1, 1.0), 0.0);
        f.rect(400.0, 400.0, 120.0, 120.0, Color::rgba(0.9, 0.2, 0.2, 1.0), 8.0);
    }
    assert!(d.tick(&vh, 2.0, true, &glass));
    let ups = uploads.lock().unwrap_or_else(|e| e.into_inner()).clone();
    assert_eq!(ups.len(), 2, "both changed frames upload");
    // The partial repaint's upload equals a full repaint of frame 2.
    let mut cmds = Vec::new();
    cmds.push(shrike_core::ui::DrawCmd::Rect {
        x: 0.0, y: 0.0, w: GLASS_W as f32, h: GLASS_H as f32,
        color: Color::rgba(0.05, 0.05, 0.1, 1.0), rounding: 0.0,
    });
    cmds.push(shrike_core::ui::DrawCmd::Rect {
        x: 400.0, y: 400.0, w: 120.0, h: 120.0,
        color: Color::rgba(0.9, 0.2, 0.2, 1.0), rounding: 8.0,
    });
    let full = shrike_core::raster::render(&cmds, &[], GLASS_W, GLASS_H);
    assert_eq!(ups[1], full, "the partial repaint's upload equals a full repaint");
    // Frame 3: the marker moves again to yet another region — a second
    // partial repaint in a row must not leak the first frame's content
    // outside its own box (the double-buffer swap regression).
    {
        let mut f = glass.lock().unwrap_or_else(|e| e.into_inner());
        f.clear();
        f.rect(0.0, 0.0, GLASS_W as f32, GLASS_H as f32, Color::rgba(0.05, 0.05, 0.1, 1.0), 0.0);
        f.rect(200.0, 800.0, 120.0, 120.0, Color::rgba(0.2, 0.9, 0.2, 1.0), 8.0);
    }
    assert!(d.tick(&vh, 2.5, true, &glass));
    let ups = uploads.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let mut cmds3 = Vec::new();
    cmds3.push(shrike_core::ui::DrawCmd::Rect {
        x: 0.0, y: 0.0, w: GLASS_W as f32, h: GLASS_H as f32,
        color: Color::rgba(0.05, 0.05, 0.1, 1.0), rounding: 0.0,
    });
    cmds3.push(shrike_core::ui::DrawCmd::Rect {
        x: 200.0, y: 800.0, w: 120.0, h: 120.0,
        color: Color::rgba(0.2, 0.9, 0.2, 1.0), rounding: 8.0,
    });
    let full3 = shrike_core::raster::render(&cmds3, &[], GLASS_W, GLASS_H);
    assert_eq!(ups[2], full3, "the second partial repaint equals its own full repaint");

    // Frame 4: nothing changes — nothing uploads.
    assert!(d.tick(&vh, 3.0, true, &glass));
    assert_eq!(uploads.lock().unwrap_or_else(|e| e.into_inner()).len(), 3);
}

#[test]
fn the_dev_page_can_take_the_screen_over_from_the_in_game_phone() {
    let _one_at_a_time = TESTS.lock().unwrap_or_else(|e| e.into_inner());
    let h = host();
    let vh = unsafe { ViseHost::from_raw(&h) }.unwrap();
    let uploads = std::sync::Arc::new(AtomicU32::new(0));
    let seen = uploads.clone();
    let mut d = PhoneDisplay::new()
        .with_upload_interval(Duration::ZERO)
        .with_picture(move |_name: &str, _w: u32, _h: u32, _: &[u8]| {
            seen.fetch_add(1, Ordering::SeqCst);
            Some(0x7777)
        });
    let glass = shared();
    glass
        .lock()
        .unwrap()
        .rect(0.0, 0.0, GLASS_W as f32, GLASS_H as f32, Color::rgba(0.1, 0.2, 0.3, 1.0), 0.0);
    assert!(d.tick(&vh, 1.0, true, &glass));
    assert!(d.is_on_glass());
    let uploaded = uploads.load(Ordering::SeqCst);
    assert_eq!(uploaded, 1);

    // The dev page shows the screen itself: the in-game phone is left alone
    // (its own target back, nothing uploaded or drawn).
    d.set_mirror(false);
    assert!(!d.tick(&vh, 1.1, true, &glass));
    assert!(!d.is_on_glass(), "the phone's own target is back");
    assert_eq!(uploads.load(Ordering::SeqCst), uploaded, "no upload while not mirroring");
    glass
        .lock()
        .unwrap()
        .rect(5.0, 5.0, 30.0, 30.0, Color::rgba(1.0, 0.0, 0.0, 1.0), 4.0);
    assert!(!d.tick(&vh, 1.2, true, &glass));
    assert_eq!(uploads.load(Ordering::SeqCst), uploaded, "still nothing");

    // Mirroring again: the screen comes back with one fresh full upload.
    d.set_mirror(true);
    assert!(d.tick(&vh, 1.3, true, &glass));
    assert!(d.is_on_glass());
    assert_eq!(uploads.load(Ordering::SeqCst), uploaded + 1, "one fresh upload on return");
}
