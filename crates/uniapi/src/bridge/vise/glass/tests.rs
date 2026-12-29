use super::*;
use super::painter::draw;
use super::tiles::tile_rect;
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
        });
    }
    let fallback = draw(&vh, &atlas(), 7, &cmds);
    assert_eq!(fallback.sprites, SPRITE_BUDGET, "the atlas path stops at the budget");
    // (The fake atlas has no digit glyphs: the 1152 tile sprites alone.)
    assert_eq!(fallback.dropped, 192 * 6 - SPRITE_BUDGET, "the atlas path drops the rest");

    CALLS.lock().unwrap_or_else(|e| e.into_inner()).clear();
    let mut d = PhoneDisplay::new().with_picture(|pixels: &[u8]| {
        assert_eq!(pixels.len(), (GLASS_W * GLASS_H * 4) as usize);
        Some(0x7777)
    });
    glass.lock().unwrap().cmds = cmds;
    for _ in 0..3 {
        assert!(d.tick(&vh, 1.0, true, &glass));
    }
    assert_eq!(d.stats, GlassStats { sprites: 1, dropped: 0 }, "all of it is one sprite");
    assert_eq!(sprites().len(), 3, "one sprite per frame");
}

#[test]
fn a_frame_over_the_raster_budget_keeps_the_previous_picture() {
    let _one_at_a_time = TESTS.lock().unwrap_or_else(|e| e.into_inner());
    let h = host();
    let vh = unsafe { ViseHost::from_raw(&h) }.unwrap();
    let uploads = std::sync::Arc::new(AtomicU32::new(0));
    let seen = uploads.clone();
    let mut d = PhoneDisplay::new()
        .with_picture(move |_: &[u8]| {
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
        .with_picture(move |_: &[u8]| {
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
        .with_picture(move |_: &[u8]| {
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
fn a_small_change_after_a_quiet_run_uploads_only_the_dirty_tiles() {
    let _one_at_a_time = TESTS.lock().unwrap_or_else(|e| e.into_inner());
    let h = host();
    let vh = unsafe { ViseHost::from_raw(&h) }.unwrap();
    let sizes = std::sync::Arc::new(std::sync::Mutex::new(Vec::<usize>::new()));
    let seen = sizes.clone();
    let mut d = PhoneDisplay::new()
        .with_picture(move |pixels: &[u8]| {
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
    // Six small frames in a row: the sixth switches from one full picture
    // to 4 x 6 tile uploads (all 24 tiles go up once).
    for i in 0..TILE_ENTER_FRAMES {
        glass.lock().unwrap().rect(
            4.0 + i as f32,
            4.0,
            10.0,
            10.0,
            Color::rgba(1.0, 0.0, 0.0, 1.0),
            0.0,
        );
        assert!(d.tick(&vh, 1.0, true, &glass));
    }
    let lens = sizes.lock().unwrap().clone();
    assert_eq!(lens[0], (GLASS_W * GLASS_H * 4) as usize, "full frame first");
    assert_eq!(lens.len(), 1 + (TILE_ENTER_FRAMES as usize - 1) + TILE_COUNT);
    let tiles = &lens[lens.len() - TILE_COUNT..];
    assert!(tiles.iter().all(|n| *n < lens[0]), "tile uploads are smaller than a full frame");
    assert_eq!(tiles.iter().sum::<usize>(), lens[0], "all 24 tiles cover the screen");
    assert_eq!(
        sprites().len(),
        1 + (TILE_ENTER_FRAMES as usize - 1) + TILE_COUNT,
        "full frames draw one sprite, the switch frame draws 24 tiles"
    );

    // Another small change: only the dirty tile goes up (one tile upload),
    // and all 24 tiles are still drawn from the same frame.
    CALLS.lock().unwrap_or_else(|e| e.into_inner()).clear();
    glass.lock().unwrap().rect(8.0, 8.0, 12.0, 12.0, Color::rgba(0.0, 1.0, 0.0, 1.0), 0.0);
    assert!(d.tick(&vh, 1.0, true, &glass));
    let after = sizes.lock().unwrap().clone();
    assert_eq!(after.len(), lens.len() + 1, "only one tile upload");
    let (_, _, w0, h0) = tile_rect(0);
    assert_eq!(after[after.len() - 1], (w0 * h0 * 4) as usize, "the dirty tile's size");
    assert_eq!(sprites().len(), 24, "all tiles drawn in the same frame");

    // A change covering the whole screen goes back to one full picture.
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
    let after_full = sizes.lock().unwrap().clone();
    assert_eq!(after_full.len(), after.len() + 1, "one full upload");
    assert_eq!(after_full[after_full.len() - 1], lens[0], "full frame size");
    assert_eq!(sprites().len(), 1, "back to one sprite");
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
        .with_picture(move |pixels: &[u8]| {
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
        assert_eq!(sprites.len(), 3, "one sprite per frame, whatever the UI has");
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

    // Closing gives the phone its old target back and frees ours.
    assert!(!d.tick(&vh, 2.0, false, &glass));
    assert!(!d.is_on_glass());
    assert_eq!(RT.load(Ordering::SeqCst), 9);
    let calls = CALLS.lock().unwrap_or_else(|e| e.into_inner());
    assert!(calls
        .iter()
        .any(|(h, a)| *h == native::DEALLOCATE_RENDER_TARGET && a == &vec![5]));
    let bind = calls
        .iter()
        .find(|(h, _)| *h == native::UPDATE_RENDER_TARGET_ON_ENTITY)
        .unwrap();
    assert_eq!(bind.1, vec![0x20, 0, 0, 5]);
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

#[test]
fn a_new_opening_uploads_its_first_frame_even_over_the_raster_budget() {
    let _one_at_a_time = TESTS.lock().unwrap_or_else(|e| e.into_inner());
    let h = host();
    let vh = unsafe { ViseHost::from_raw(&h) }.unwrap();
    let uploads = std::sync::Arc::new(AtomicU32::new(0));
    let seen = uploads.clone();
    let mut d = PhoneDisplay::new()
        .with_picture(move |_: &[u8]| {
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
