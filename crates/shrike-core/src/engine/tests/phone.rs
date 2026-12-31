use super::*;

#[test]
fn phone_app_draws_its_screen_on_the_phone_display() {
    let mut engine = Engine::new(TestHost::new());
    engine
        .host_mut()
        .set_phone(true, [0.775, 0.445, 0.175, 0.485]);
    engine
        .load_extension(
            "phone-test",
            r#"
            var open = false;
            shrike.phone.app("test", "Test App (TS)", function (w, height, taps) {
              if (taps > 0) open = !open;
              if (!open) return;
              shrike.ui.rect(0, 0, w, height, 0.1, 0.2, 0.3, 1, 12);
              shrike.ui.text(10, 20, "on the glass " + taps, 20, 1, 1, 1, 1, 0, 0);
            });
            "#,
        )
        .unwrap();

    // First tick: the tile is registered on the phone home grid; no screen.
    engine.tick(0.1);
    assert_eq!(engine.host().tile_labels(), vec!["Test App (TS)"]);
    assert!(!engine.phone_glass_live());

    // Tap the tile: the app draws its screen on the phone display.
    engine.host_mut().tap_tile("shrike_test");
    engine.tick(0.1);
    assert!(engine.phone_glass_live());
    {
        let glass = engine.phone_glass();
        let g = glass.lock().unwrap();
        assert!(g.cmds.iter().any(|c| matches!(c, ui::DrawCmd::Rect { x, y, w, h, rounding, .. }
            if *x == 0.0 && *y == 0.0 && *w == 690.0 && *h == 1206.0 && *rounding == 12.0)));
        assert!(g
            .cmds
            .iter()
            .any(|c| matches!(c, ui::DrawCmd::Text { text, .. } if text == "on the glass 1")));
    }
    // None of the screen goes to the overlay frame.
    {
        let frame = engine.ui_frame();
        let f = frame.lock().unwrap();
        assert!(!f.cmds.iter().any(|c| matches!(c, ui::DrawCmd::Rect { w, .. } if *w == 690.0)));
        assert!(!f
            .cmds
            .iter()
            .any(|c| matches!(c, ui::DrawCmd::Text { text, .. } if text.starts_with("on the glass"))));
    }
    // Next tick without a tap: the screen stays.
    engine.tick(0.1);
    assert!(engine.phone_glass_live());

    // Tap again: the app closes its screen.
    engine.host_mut().tap_tile("shrike_test");
    engine.tick(0.1);
    assert!(!engine.phone_glass_live());

    // Core's own tile ("shrike_core") feeds its app through phone_tapped().
    engine
        .load_extension(
            "core-app",
            r#"shrike.phone.app("shrike_core", "Shrike Core (TS)", function (w, height, taps) {
              if (taps > 0) shrike.ui.text(1, 2, "core tile", 12, 1, 1, 1, 1, 0, 0);
            });"#,
        )
        .unwrap();
    engine.phone_tapped();
    engine.tick(0.1);
    let glass = engine.phone_glass();
    let g = glass.lock().unwrap();
    assert!(g
        .cmds
        .iter()
        .any(|c| matches!(c, ui::DrawCmd::Text { text, .. } if text == "core tile")));
}

#[test]
fn a_degraded_phone_app_shows_the_failure_card_on_every_tick() {
    let mut engine = Engine::new(TestHost::new());
    engine
        .host_mut()
        .set_phone(true, [0.775, 0.445, 0.175, 0.485]);
    engine
        .load_extension(
            "bad-app",
            r#"
            shrike.phone.app("bad_app", "Bad App (TS)", function (w, height) {
              shrike.ui.rect(0, 0, w, height, 0.1, 0.2, 0.3, 1, 0);
              throw new Error("boom");
            });
            "#,
        )
        .unwrap();
    engine.tick(0.1);
    engine.host_mut().tap_tile("shrike_bad_app");
    // Three failing draws in a row: the extension is degraded, the screen
    // stays up and Core draws the failure card in its place.
    for _ in 0..3 {
        engine.tick(0.1);
    }
    let glass = engine.phone_glass();
    for tick in 0..8 {
        engine.tick(0.1);
        let g = glass.lock().unwrap();
        let card = g.cmds.iter().any(|c| {
            matches!(c, ui::DrawCmd::Rect { x, y, w, h, rounding, .. }
                if *x == 0.0 && *y == 0.0 && *w == 690.0 && *h == 1206.0 && *rounding == 0.0)
        });
        let title = g.cmds.iter().any(|c| {
            matches!(c, ui::DrawCmd::Text { text, .. }
                if text == "扩展出错了" || text == "Extension error")
        });
        assert!(card && title, "tick {tick}: no failure card on the glass: {:?}", g.cmds);
    }
    assert!(engine.phone_glass_live(), "the card keeps the screen live");
}

#[test]
fn a_launch_switches_the_phone_screen_and_closing_the_phone_returns_to_the_home() {
    let mut engine = Engine::new(TestHost::new());
    engine
        .host_mut()
        .set_phone(true, [0.775, 0.445, 0.175, 0.485]);
    engine
        .load_extension(
            "apps",
            r#"
            shrike.phone.app("one", "One (TS)", function (w, height, taps, opened) {
              if (opened) shrike.ui.text(1, 2, "one opened", 12, 1, 1, 1, 1, 0, 0);
              shrike.ui.text(1, 30, "one taps " + taps, 12, 1, 1, 1, 1, 0, 0);
            });
            shrike.phone.app("two", "Two (TS)", function (w, height, taps, opened) {
              if (opened) shrike.ui.text(1, 2, "two opened", 12, 1, 1, 1, 1, 0, 0);
              shrike.ui.text(1, 30, "two taps " + taps, 12, 1, 1, 1, 1, 0, 0);
            });
            shrike.phone.app("closer", "Closer (TS)", function (w, height, taps, opened) {
              if (!opened && taps > 0) { shrike.phone.close(); return; }
              shrike.ui.text(1, 2, "closer screen", 12, 1, 1, 1, 1, 0, 0);
            });
            "#,
        )
        .unwrap();
    engine.tick(0.1);
    assert!(!engine.phone_glass_live(), "no screen before a launch");

    fn texts<H: crate::api::Host>(engine: &Engine<H>) -> Vec<String> {
        let glass = engine.phone_glass();
        let g = glass.lock().unwrap();
        g.cmds
            .iter()
            .filter_map(|c| match c {
                ui::DrawCmd::Text { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    // Tap One: only One draws, and it is told this is a fresh opening.
    engine.host_mut().tap_tile("shrike_one");
    engine.tick(0.1);
    let t = texts(&engine);
    assert!(t.iter().any(|s| s == "one opened"), "{t:?}");
    assert!(!t.iter().any(|s| s.starts_with("two")), "{t:?}");
    assert_eq!(engine.phone_active().as_deref(), Some("one"));

    // Next tick: not opened again, no taps.
    engine.tick(0.1);
    let t = texts(&engine);
    assert!(t.iter().any(|s| s == "one taps 0"), "{t:?}");
    assert!(!t.iter().any(|s| s == "one opened"));

    // Tap One again: the tap reaches the app.
    engine.host_mut().tap_tile("shrike_one");
    engine.tick(0.1);
    assert!(texts(&engine).iter().any(|s| s == "one taps 1"));

    // Launch Two: the screen switches, One is not drawn any more.
    engine.host_mut().tap_tile("shrike_two");
    engine.tick(0.1);
    let t = texts(&engine);
    assert!(t.iter().any(|s| s == "two opened"), "{t:?}");
    assert!(!t.iter().any(|s| s.starts_with("one")), "{t:?}");
    assert_eq!(engine.phone_active().as_deref(), Some("two"));

    // Closing the phone drops the screen; reopening shows the home grid.
    engine
        .host_mut()
        .set_phone(false, [0.775, 0.445, 0.175, 0.485]);
    engine.tick(0.1);
    assert!(!engine.phone_glass_live());
    assert_eq!(engine.phone_active(), None);
    engine
        .host_mut()
        .set_phone(true, [0.775, 0.445, 0.175, 0.485]);
    engine.tick(0.1);
    assert!(!engine.phone_glass_live(), "the home shows, not the old app");

    // An app that closes itself returns to the home grid.
    engine.host_mut().tap_tile("shrike_closer");
    engine.tick(0.1);
    assert!(texts(&engine).iter().any(|s| s == "closer screen"));
    engine.host_mut().tap_tile("shrike_closer");
    engine.tick(0.1);
    assert!(!engine.phone_glass_live());
    assert_eq!(engine.phone_active(), None);
}

#[test]
fn phone_keys_follow_the_active_apps_key_mode() {
    let mut engine = Engine::new(TestHost::new());
    engine
        .host_mut()
        .set_phone(true, [0.775, 0.445, 0.175, 0.485]);
    engine
        .load_extension(
            "apps",
            r#"
            function keys(w, height) {
              shrike.ui.text(1, 2, "keys:" + shrike.phone.keys().join(","), 12, 1, 1, 1, 1, 0, 0);
            }
            shrike.phone.app("plain", "Plain (TS)", keys);
            shrike.phone.app("pad", "Pad (TS)", keys, { keys: { up: "w", down: "s", left: "a", right: "d" } });
            shrike.phone.app("passive", "Passive (TS)", keys, { keys: "game" });
            "#,
        )
        .unwrap();
    engine.tick(0.1);

    fn glass_text<H: crate::api::Host>(engine: &Engine<H>) -> String {
        let glass = engine.phone_glass();
        let g = glass.lock().unwrap();
        g.cmds
            .iter()
            .filter_map(|c| match c {
                ui::DrawCmd::Text { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("|")
    }

    // No app screen: the phone's own navigation keeps the keys.
    engine.phone_raw_keys(&[0x26]);
    assert!(!engine.phone_nav_override());

    // The default app takes arrows + Enter and switches the phone's own
    // navigation off; a key outside its map does nothing.
    engine.host_mut().tap_tile("shrike_plain");
    engine.tick(0.1);
    assert_eq!(engine.phone_active().as_deref(), Some("plain"));
    engine.phone_raw_keys(&[0x27, 0x0D, 0x57]);
    assert!(engine.phone_nav_override());
    engine.tick(0.1);
    assert_eq!(glass_text(&engine), "keys:right,accept");

    // A custom map (WASD) takes W/S/A/D; the old arrows are dead.
    engine.host_mut().tap_tile("shrike_pad");
    engine.tick(0.1);
    assert_eq!(engine.phone_active().as_deref(), Some("pad"));
    engine.phone_raw_keys(&[0x57, 0x27]);
    assert!(engine.phone_nav_override());
    engine.tick(0.1);
    assert_eq!(glass_text(&engine), "keys:up");

    // keys: "game" leaves the phone's own navigation alone and the app
    // gets nothing, even for a key its default map would take.
    engine.host_mut().tap_tile("shrike_passive");
    engine.tick(0.1);
    assert_eq!(engine.phone_active().as_deref(), Some("passive"));
    engine.phone_raw_keys(&[0x26, 0x0D]);
    assert!(!engine.phone_nav_override());
    engine.tick(0.1);
    assert_eq!(glass_text(&engine), "keys:");
}

#[test]
fn phone_text_focus_is_claimed_by_the_app_and_cleared_when_it_leaves() {
    let mut engine = Engine::new(TestHost::new());
    engine
        .load_extension(
            "fields",
            r#"
            shrike.phone.app("field", "Field (TS)", function (w, h) {
              shrike.phone.textFocus(true);
              shrike.ui.text(1, 2, "x", 12, 1, 1, 1, 1, 0, 0);
            });
            shrike.phone.app("plain", "Plain (TS)", function (w, h) {
              shrike.ui.text(1, 2, "p", 12, 1, 1, 1, 1, 0, 0);
            });
            "#,
        )
        .unwrap();
    engine.tick(0.1);
    engine.host_mut().set_phone(true, [0.775, 0.445, 0.175, 0.485]);
    assert!(!engine.phone_text_focused(), "no app screen: nothing focused");

    engine.host_mut().tap_tile("shrike_field");
    engine.tick(0.1);
    assert_eq!(engine.phone_active().as_deref(), Some("field"));
    assert!(engine.phone_text_focused(), "the app draw claimed the text field");

    // Switching to an app that does not claim it clears the flag.
    engine.host_mut().tap_tile("shrike_plain");
    engine.tick(0.1);
    assert_eq!(engine.phone_active().as_deref(), Some("plain"));
    assert!(!engine.phone_text_focused());

    // Closing the screen clears it as well.
    engine.host_mut().tap_tile("shrike_field");
    engine.tick(0.1);
    assert!(engine.phone_text_focused());
    engine.phone_close_app();
    assert!(!engine.phone_text_focused());
}

#[test]
fn a_phone_app_takes_typed_text_on_its_text_page_and_accept_searches_it() {
    let mut engine = Engine::new(TestHost::new());
    assert_eq!(
        engine.load_extensions_dir(&super::testkit_dir()),
        1,
        "the kestrel-ui testkit"
    );
    engine.tick(0.5);
    engine.host_mut().set_phone(true, [0.775, 0.445, 0.175, 0.485]);
    engine.host_mut().tap_tile("shrike_kestrel_ui");
    engine.tick(0.1);
    assert_eq!(engine.phone_active().as_deref(), Some("kestrel-ui"));
    assert!(!engine.phone_text_focused(), "page 0 has no text field");
    let texts = |engine: &Engine<TestHost>| -> Vec<String> {
        let glass = engine.phone_glass();
        let g = glass.lock().unwrap();
        g.cmds
            .iter()
            .filter_map(|c| match c {
                ui::DrawCmd::Text { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    };
    let shown = texts(&engine);
    assert!(shown.iter().any(|t| t == "KESTREL UI"), "{shown:?}");

    // right: the clip page, then the video page (the app opened clip.bin when
    // it was launched; the frame is drawn with videoFrame)
    engine.phone_raw_keys(&[0x27]);
    engine.tick(0.1);
    let shown = texts(&engine);
    assert!(shown.iter().any(|t| t == "CLIP"), "{shown:?}");
    {
        let glass = engine.phone_glass();
        let g = glass.lock().unwrap();
        let clip = g
            .cmds
            .iter()
            .position(|c| matches!(c, ui::DrawCmd::PushClip { .. }))
            .expect("clip / unclip around the rect and the text");
        assert!(g.cmds[clip + 1..]
            .iter()
            .any(|c| matches!(c, ui::DrawCmd::PopClip)));
        assert!(
            g.cmds
                .iter()
                .any(|c| matches!(c, ui::DrawCmd::Image { id, .. } if *id == crate::video::image_id("dot"))),
            "the picture dot.png was decoded and uploaded"
        );
    }

    engine.phone_raw_keys(&[0x27]);
    engine.tick(0.1);
    let shown = texts(&engine);
    assert!(shown.iter().any(|t| t == "VIDEO"), "{shown:?}");
    assert!(
        shown.iter().any(|t| t.starts_with("frame ") && t.ends_with("/2 PLAYING")),
        "the video handle reports its state: {shown:?}"
    );
    {
        let glass = engine.phone_glass();
        let g = glass.lock().unwrap();
        assert!(
            g.cmds
                .iter()
                .any(|c| matches!(c, ui::DrawCmd::Image { id, .. } if *id == crate::video::image_id("clip"))),
            "the video frame is drawn on the display"
        );
    }

    // right: the TEXT page, a text field
    engine.phone_raw_keys(&[0x27]);
    engine.tick(0.1);
    assert!(engine.phone_text_focused(), "the text page claims the keyboard");
    let shown = texts(&engine);
    assert!(shown.iter().any(|t| t == "TEXT"), "{shown:?}");
    assert!(shown.iter().any(|t| t == "type here"), "an empty field shows its placeholder: {shown:?}");
    // A Backspace in the field edits text; the host keeps it off the Back event.
    // A lone Shift (U+0001) is not text and is dropped.
    let bs = char::from(8u8).to_string();
    engine.phone_typed(&(bs + "kestrel" + &char::from(1u8).to_string()));
    engine.tick(0.1);
    let shown = texts(&engine);
    assert!(shown.iter().any(|t| t == "kestrel"), "the field shows what was typed: {shown:?}");
    assert!(
        !engine.events().iter().any(|l| l.contains("phone screen: draw")),
        "the draw callback stayed inside the tick budget: {:?}",
        &engine.events()[engine.events().len().saturating_sub(6)..]
    );

    // accept searches the text in the field
    engine.phone_raw_keys(&[0x0D]);
    engine.tick(0.1);
    let shown = texts(&engine);
    assert!(
        shown.iter().any(|t| t.contains("search \u{b7} kestrel")),
        "the search went out with the typed word: {shown:?}"
    );

    // right: the LIVE page; it moves every tick
    engine.phone_raw_keys(&[0x27]);
    engine.tick(0.1);
    let a = texts(&engine);
    assert!(a.iter().any(|t| t == "LIVE"), "{a:?}");
    engine.tick(0.1);
    let b = texts(&engine);
    assert_ne!(a, b, "the live page animates: {a:?} / {b:?}");
    assert!(!engine.phone_text_focused(), "the live page does not claim the keyboard");
}

#[test]
fn the_keys_an_app_screen_took_are_reported_to_the_host() {
    let mut engine = Engine::new(TestHost::new());
    assert_eq!(
        engine.phone_keys_taken(),
        (false, Vec::new()),
        "no app screen: the host takes no key"
    );
    assert_eq!(engine.load_extensions_dir(&super::testkit_dir()), 1);
    engine.tick(0.5);
    engine.host_mut().set_phone(true, [0.775, 0.445, 0.175, 0.485]);
    engine.host_mut().tap_tile("shrike_kestrel_ui");
    engine.tick(0.1);
    // The testkit's default map: the arrows and Enter.
    assert_eq!(
        engine.phone_keys_taken(),
        (false, vec![0x0D, 0x25, 0x26, 0x27, 0x28]),
        "the app's navigation keys"
    );
    // Right, right, right: the TEXT page takes the typing keys as well.
    for _ in 0..3 {
        engine.phone_raw_keys(&[0x27]);
        engine.tick(0.1);
    }
    assert!(engine.phone_text_focused());
    let (all, keys) = engine.phone_keys_taken();
    assert!(!all, "no module reads held keys");
    for vk in crate::phone::TYPED_KEYS {
        assert!(keys.contains(&vk), "{vk:#x} is a typing key");
    }
    assert!(keys.contains(&0x27), "the navigation keys are still the app's");
}

#[test]
fn a_phone_app_draws_a_video_frame_on_the_display() {
    let dir = std::env::temp_dir().join(format!("shrike-video-{}", std::process::id()));
    let assets = dir.join("phone-test").join("assets");
    std::fs::create_dir_all(&assets).unwrap();
    // 8 x 2 dots, two all-lit frames at 10 fps.
    let f: &[u8] = &[2, 0xFF];
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"BAF1");
    for v in [8u32, 2, 2, 10] {
        bytes.extend_from_slice(&v.to_le_bytes());
    }
    for o in [0u32, f.len() as u32, 2 * f.len() as u32] {
        bytes.extend_from_slice(&o.to_le_bytes());
    }
    bytes.extend_from_slice(f);
    bytes.extend_from_slice(f);
    std::fs::write(assets.join("clip.bin"), &bytes).unwrap();

    let mut engine = Engine::new(TestHost::new());
    engine
        .host_mut()
        .set_phone(true, [0.775, 0.445, 0.175, 0.485]);
    engine
        .load_extension(
            "phone-test",
            r#"
            shrike.phone.app("phone-test", "Phone Test (TS)", function (w, height, taps, opened) {
              if (opened) globalThis.clip = shrike.phone.video("clip", "clip.bin");
              if (globalThis.clip && globalThis.clip.state()) shrike.ui.videoFrame("clip", 0, 0, 8, 2);
            });
            "#,
        )
        .unwrap();
    engine.set_extensions_dir(&dir);
    engine.tick(0.1);
    engine.host_mut().tap_tile("shrike_phone_test");
    engine.tick(0.1);

    let glass = engine.phone_glass();
    let g = glass.lock().unwrap();
    let id = crate::video::image_id("clip");
    assert!(
        g.cmds
            .iter()
            .any(|c| matches!(c, ui::DrawCmd::Image { id: i, .. } if *i == id)),
        "the video frame is drawn: {:?}",
        g.cmds
    );
    let img = g
        .images
        .iter()
        .find(|i| i.id == id)
        .expect("the frame was uploaded");
    assert_eq!((img.width, img.height), (8, 2));
    assert_eq!(&img.rgba[0..4], &[255, 255, 255, 255]);
    drop(g);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn leaving_the_app_screen_stops_media_without_background() {
    // The product guarantee: media plays outside its own app screen only
    // when the manifest declares `background`. An app that forgets to stop
    // its own MP3 cannot keep playing after Back to the home grid.
    use crate::apps::ExtCaps;
    let mut engine = Engine::new(TestHost::new());
    engine
        .load_extension(
            "media",
            r#"
            shrike.phone.app("media", "Media", function (w, h) {
              shrike.ui.text(10, 20, "media", 20, 1, 1, 1, 1, 0, 0);
            });
            "#,
        )
        .unwrap();

    // A tiny BAF1 video owned by the extension, playing on its screen.
    let mut baf = Vec::new();
    baf.extend_from_slice(b"BAF1");
    baf.extend_from_slice(&4u32.to_le_bytes()); // width
    baf.extend_from_slice(&4u32.to_le_bytes()); // height
    baf.extend_from_slice(&1u32.to_le_bytes()); // frames
    baf.extend_from_slice(&30u32.to_le_bytes()); // fps
    baf.extend_from_slice(&0u32.to_le_bytes()); // offset of frame 0
    baf.extend_from_slice(&2u32.to_le_bytes()); // end of frame 0
    baf.extend_from_slice(&[0xFF, 0xFF]); // RLE data
    let video = crate::video::Video::open("v1", &baf).expect("baf1 parses");
    assert!(video.is_playing(), "playback starts immediately");
    engine.apps.video_opened("media", "v1");

    engine.tick(0.1);
    engine
        .host_mut()
        .set_phone(true, [0.775, 0.445, 0.175, 0.485]);
    engine.host_mut().tap_tile("shrike_media");
    engine.tick(0.1);
    assert_eq!(engine.phone_active().as_deref(), Some("media"));
    // The app opens its media while its screen is up (the real sequence —
    // its draw callback starts the video page).
    engine
        .phone
        .videos
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert("v1".to_string(), video);
    assert!(
        engine
            .phone
            .videos
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get("v1")
            .unwrap()
            .is_playing(),
        "the video plays while its screen is up"
    );

    // Back to the home grid: no background grant, the video pauses.
    engine.phone_close_app();
    engine.tick(0.1);
    assert!(
        !engine
            .phone
            .videos
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get("v1")
            .unwrap()
            .is_playing(),
        "the video stops when the screen leaves"
    );

    // A manifest with background video keeps playing across the same exit.
    engine.apps.set_caps(
        "media",
        ExtCaps {
            bg_video: true,
            ..ExtCaps::default()
        },
    );
    engine
        .phone
        .videos
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_mut("v1")
        .unwrap()
        .set_playing(true);
    engine.phone_close_app();
    engine.tick(0.1);
    assert!(
        engine
            .phone
            .videos
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get("v1")
            .unwrap()
            .is_playing(),
        "background video keeps playing after the screen leaves"
    );
}

// The apps' draw callbacks are part of the tick's telemetry: `phone` >
// `ext:phone:<id>` (opened by the shim around each draw) > whatever spans the
// app (or the UI kit) opens inside it, with offsets on the tick's clock.
#[test]
fn phone_draw_spans_are_reported_under_the_phone_span() {
    let mut engine = Engine::new(TestHost::new());
    engine
        .host_mut()
        .set_phone(true, [0.775, 0.445, 0.175, 0.485]);
    engine
        .load_extension(
            "spans",
            r#"
            shrike.phone.app("spans", "Spans", function (w, height, taps) {
              shrike.spanBegin("draw.phase");
              shrike.ui.rect(0, 0, w, height, 0.1, 0.2, 0.3, 1, 12);
              shrike.spanEnd();
            });
            "#,
        )
        .unwrap();
    engine.tick(0.1);
    engine.host_mut().tap_tile("shrike_spans");
    engine.tick(0.1);
    assert!(engine.phone_glass_live());

    let t = engine.telemetry();
    let sample = t.samples.back().unwrap();
    let names: Vec<&str> = sample.spans.iter().map(|s| s.name.as_str()).collect();
    let span = |name: &str| {
        sample
            .spans
            .iter()
            .find(|s| s.name == name)
            .unwrap_or_else(|| panic!("missing span {name}: {names:?}"))
    };
    let phone = span("phone");
    let ext = span("ext:phone:spans");
    let phase = span("draw.phase");
    assert_eq!((phone.depth, ext.depth, phase.depth), (1, 2, 3));
    let inside = |child: &debug::Span, parent: &debug::Span| {
        child.start_us >= parent.start_us
            && child.start_us + child.dur_us <= parent.start_us + parent.dur_us
    };
    assert!(inside(ext, phone), "{ext:?} not inside {phone:?}");
    assert!(inside(phase, ext), "{phase:?} not inside {ext:?}");
    // The span is cleared: the next tick's draw does not report the old one twice.
    engine.tick(0.1);
    let t = engine.telemetry();
    let sample = t.samples.back().unwrap();
    assert_eq!(
        sample.spans.iter().filter(|s| s.name == "ext:phone:spans").count(),
        1
    );
}

// `shrike.host.openUrl` never launches the browser inside the callback: the
// launch blocks (seen in game: "phone screen: draw interrupted after 50 ms"
// right when the showcase opened github.com). The URL is queued and opened
// after the tick's callbacks have returned.
#[test]
fn host_open_url_is_opened_after_the_callbacks_returned() {
    let mut engine = Engine::new(TestHost::new());
    engine
        .host_mut()
        .set_phone(true, [0.775, 0.445, 0.175, 0.485]);
    let opened: std::sync::Arc<std::sync::Mutex<Vec<String>>> = Default::default();
    let seen = opened.clone();
    engine.set_open_url(move |url: &str| {
        seen.lock().unwrap().push(url.to_string());
        true
    });
    engine
        .load_extension(
            "links",
            r#"
            var done = false;
            shrike.phone.app("links", "Links", function (w, height) {
              shrike.ui.rect(0, 0, w, height, 0.1, 0.2, 0.3, 1, 12);
              if (done) return;
              done = true;
              shrike.log("open " + shrike.host.openUrl("https://example.com/"));
              shrike.log("still drawing");
            });
            "#,
        )
        .unwrap();
    engine.tick(0.1);
    engine.host_mut().tap_tile("shrike_links");
    engine.tick(0.1);
    assert!(
        engine.phone_glass_live(),
        "the draw that asked for the browser finished"
    );
    assert_eq!(*opened.lock().unwrap(), vec!["https://example.com/"]);
    let events = engine.events().join("\n");
    assert!(events.contains("ext: still drawing"), "{events}");
    assert!(
        events.contains("host.openUrl: https://example.com/ (opened)"),
        "{events}"
    );
    // Not twice: the queue is drained.
    engine.tick(0.1);
    assert_eq!(opened.lock().unwrap().len(), 1);
    // A host without an opener says so.
    let mut bare = Engine::new(TestHost::new());
    bare.host_mut().set_phone(true, [0.775, 0.445, 0.175, 0.485]);
    bare.load_extension(
        "links",
        r#"shrike.phone.app("links", "Links", function () { shrike.host.openUrl("https://example.com/x"); });"#,
    )
    .unwrap();
    bare.tick(0.1);
    bare.host_mut().tap_tile("shrike_links");
    bare.tick(0.1);
    let events = bare.events().join("\n");
    assert!(
        events.contains("host.openUrl: https://example.com/x (failed)"),
        "{events}"
    );
}
