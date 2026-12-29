use super::*;

#[test]
fn broken_extension_sets_ext_failures_and_tick_errors_toast() {
    let dir = std::env::temp_dir().join("shrike_ext_broken_test");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    write_package(&dir, "good", r#"shrike.log("ok");"#);
    write_package(
        &dir,
        "bad",
        r#"shrike.onTick(function () { throw new Error("boom"); });"#,
    );

    let mut engine = Engine::new(TestHost::new());
    set_viewport(&engine);
    assert_eq!(engine.load_extensions_dir(&dir), 2);
    assert_eq!(engine.ext_failures(), 0);

    engine.tick(0.1);
    engine.tick(0.1);
    assert_eq!(
        frame_toast(&engine).as_deref(),
        Some("Extension tick error (see log)"),
        "the toast is on screen"
    );
    assert!(
        engine
            .events()
            .iter()
            .any(|e| e.contains("ext: tick error") && e.contains("boom")),
        "{:?}",
        engine.events()
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn broken_bundle_counts_as_a_failure_and_reload_toasts() {
    let dir = std::env::temp_dir().join("shrike_ext_reload_toast_test");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    write_package(&dir, "ok", r#"shrike.log("ok");"#);
    let bundle = write_package(&dir, "bad", "this is not javascript {{{");

    let mut engine = Engine::new(TestHost::new());
    set_viewport(&engine);
    assert_eq!(engine.load_extensions_dir(&dir), 1);
    assert_eq!(engine.ext_failures(), 1);

    // Fix the bundle; the mtime poll reloads everything and toasts the result.
    std::thread::sleep(std::time::Duration::from_millis(30));
    std::fs::write(&bundle, r#"shrike.log("fixed");"#).unwrap();
    for _ in 0..4 {
        engine.tick(0.5);
    }
    assert_eq!(engine.ext_failures(), 0);
    let toast = frame_toast(&engine).expect("the reload toast is on screen");
    assert!(toast.contains("Extensions reloaded (2)"), "{toast}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn extension_can_raise_a_toast() {
    let mut engine = Engine::new(TestHost::new());
    set_viewport(&engine);
    engine
        .load_extension("t", r#"shrike.toast("saved", "warning");"#)
        .unwrap();
    engine.tick(0.1);
    engine.tick(0.1);
    assert_eq!(frame_toast(&engine).as_deref(), Some("saved"));
}

#[test]
fn extensions_see_the_game_language_and_the_bus_topic_carries_it() {
    let mut engine = Engine::new(TestHost::new());
    set_viewport(&engine);
    // A host that cannot tell: Core falls back to English.
    engine
        .load_extension("plain", r#"shrike.log("plain " + shrike.game.language() + " " + shrike.game.languageId());"#)
        .unwrap();
    engine.tick(0.1);
    assert!(engine
        .events()
        .iter()
        .any(|e| e.contains("ext: plain en -1")));

    // A host that reports Chinese: the next tick learns it (and logs it),
    // and an extension loaded afterwards sees it at load time.
    engine.host_mut().set_language("zh-CN", 12);
    engine.tick(0.1);
    engine
        .load_extension(
            "lang",
            r#"
            shrike.log("at load " + shrike.game.language() + " " + shrike.game.languageId());
            shrike.onTick(function () {
              var l = shrike.game.language();
              if (l !== globalThis.__lastLang) {
                globalThis.__lastLang = l;
                shrike.log("now " + l + " " + shrike.game.languageId());
              }
            });
            "#,
        )
        .unwrap();
    engine.tick(0.1);
    let events = engine.events().join("\n");
    assert!(events.contains("game language: zh-CN (12)"), "{events}");
    assert!(events.contains("ext: at load zh-CN 12"), "{events}");
    assert!(events.contains("ext: now zh-CN 12"), "{events}");
    let topic = engine
        .apps()
        .get_external("shrike.language")
        .expect("shrike.language topic");
    assert!(topic.contains("\"tag\":\"zh-CN\"") && topic.contains("\"id\":12"), "{topic}");

    // A language switch the host reports for the settle time reaches the
    // loaded extension; a one-off answer does not.
    engine.host_mut().set_language("en", 0);
    engine.tick(0.1);
    assert!(
        !engine.events().join("\n").contains("ext: now en 0"),
        "a one-off answer is not taken"
    );
    engine.tick(LANGUAGE_SETTLE_S);
    let events = engine.events().join("\n");
    assert!(events.contains("ext: now en 0"), "{events}");
    let topic = engine.apps().get_external("shrike.language").unwrap();
    assert!(topic.contains("\"tag\":\"en\"") && topic.contains("\"id\":0"), "{topic}");
}

#[test]
fn a_one_off_language_answer_is_ignored_and_the_pause_menu_holds_it() {
    let mut engine = Engine::new(TestHost::new());
    set_viewport(&engine);
    engine.host_mut().set_language("zh-CN", 12);
    engine.tick(0.1);
    assert_eq!(engine.language().tag, "zh-CN", "the first answer is taken at once");

    // One tick of "en" (the game answers that on some transitions): ignored.
    engine.host_mut().set_language("en", 0);
    engine.tick(0.1);
    assert_eq!(engine.language().tag, "zh-CN");
    engine.host_mut().set_language("zh-CN", 12);
    engine.tick(0.1);
    assert_eq!(engine.language().tag, "zh-CN");

    // While the pause menu is open the language stays as it was.
    engine.set_paused(true);
    engine.host_mut().set_language("en", 0);
    engine.tick(0.1);
    engine.tick(LANGUAGE_SETTLE_S * 2.0);
    assert_eq!(engine.language().tag, "zh-CN", "no change while the pause menu is open");
    engine.set_paused(false);
    engine.tick(0.1);
    assert_eq!(engine.language().tag, "zh-CN", "the pending change starts over");
    engine.tick(LANGUAGE_SETTLE_S);
    assert_eq!(engine.language().tag, "en", "taken once reported for the settle time");
}

#[test]
fn loads_the_shipped_ts_extension_from_disk() {
    let mut engine = Engine::new(TestHost::new());
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../packages/shrike/extensions");
    let count = engine.load_extensions_dir(&dir);
    assert_eq!(
        count, 6,
        "expected the hello, phone, phone-music, phone-test, probe and shrike-911 packages"
    );
    engine.tick(0.5);
    let events = engine.ext_events().to_vec();
    assert!(
        events
            .iter()
            .any(|(name, payload)| name == "shrike.hello" && payload.contains("Hello World")),
        "events: {events:?}"
    );
    assert!(engine
        .events()
        .iter()
        .any(|line| line.contains("hello extension loaded (TypeScript)")));
    let t = engine.telemetry();
    let names: Vec<&str> = t.exts.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(
        names,
        vec!["hello", "phone", "phone-music", "phone-test", "probe", "shrike-911"]
    );
    assert!(t.exts.iter().all(|e| e.error.is_none() && e.version == "0.1.0"));
    assert!(engine
        .events()
        .iter()
        .any(|line| line.contains("extension phone v0.1.0 loaded")));
    // shrike-911 publishes its (mock) call state on the bus; `shrike.*` is on
    // the whitelist the outside world may read.
    let call = engine
        .apps()
        .get_external("shrike.911.call")
        .expect("shrike.911.call topic");
    assert!(call.contains("\"from\":\"shrike-911\""), "{call}");
    assert!(call.contains("\"state\":\"idle\""), "{call}");
    assert_eq!(
        t.listeners, 5,
        "hello and probe tick; phone-test ticks to stop its video audio when the phone is put away; phone-music polls its requests; shrike-911 runs its mock ETA clock"
    );
    let frames = t
        .metrics
        .iter()
        .find(|m| m.section == "probe" && m.name == "frames")
        .expect("probe publishes frames");
    assert_eq!(frames.value, 1.0);
    assert!(t.samples[0]
        .spans
        .iter()
        .any(|s| s.name == "probe.work" && s.depth == 3));

    // The shipped phone apps: phone-test put its tile on the home grid,
    // and Core's own tile opens the phone app's screen on the display.
    engine.tick(0.1);
    assert_eq!(
        engine.host().tile_labels(),
        vec!["网易云音乐", "Phone Test (TS)", "Shrike 911"]
    );
    engine
        .host_mut()
        .set_phone(true, [0.775, 0.445, 0.175, 0.485]);
    engine.phone_tapped();
    engine.tick(0.1);
    assert!(engine.phone_glass_live());
    let glass = engine.phone_glass();
    let g = glass.lock().unwrap();
    assert!(
        g.cmds
            .iter()
            .any(|c| matches!(c, ui::DrawCmd::Text { text, .. } if text == "Shrike Core (TS)")),
        "the phone app draws its screen on the phone display"
    );
}

#[test]
fn extension_folder_hot_reloads_on_change() {
    let dir = std::env::temp_dir().join("shrike_ext_hot_reload_test");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let bundle = write_package(&dir, "probe", r#"shrike.log("probe v1");"#);

    let mut engine = Engine::new(TestHost::new());
    assert_eq!(engine.load_extensions_dir(&dir), 1);
    engine.tick(0.1);
    assert!(engine.events().iter().any(|e| e.contains("probe v1")));

    // Rewrite the bundle; the mtime must move even on a coarse clock.
    std::thread::sleep(std::time::Duration::from_millis(30));
    std::fs::write(&bundle, r#"shrike.log("probe v2");"#).unwrap();

    for _ in 0..8 {
        engine.tick(0.5);
    }
    let events = engine.events().join("
");
    assert!(events.contains("extensions changed on disk"), "events:
{events}");
    assert!(events.contains("probe v2"), "events:
{events}");
    assert!(events.contains("extension probe v0.1.0 loaded"), "events:
{events}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn init_toast_is_drawn_bottom_right_and_expires() {
    let mut engine = Engine::new(TestHost::new());
    {
        let frame = engine.ui_frame();
        let mut f = frame.lock().unwrap();
        f.width = 1920.0;
        f.height = 1080.0;
    }
    engine.toast("Shrike Core: Init OK", 5.0);
    engine.tick(0.5);
    {
        let frame = engine.ui_frame();
        let f = frame.lock().unwrap();
        // The card is one rasterized image at the bottom right (Core's font,
        // CJK fallback included), not the host's text commands.
        let image = f.cmds.iter().find_map(|c| match c {
            ui::DrawCmd::Image { id, x, y, w, h, .. } if *id == ui::TOAST_IMAGE_ID => {
                Some((*x, *y, *w, *h))
            }
            _ => None,
        });
        let (x, y, w, h) = image.expect("the toast image");
        assert!(x > 1500.0 && y > 980.0, "bottom right: {x}, {y}");
        assert_eq!((w, h), (ui::TOAST_W, ui::TOAST_H));
        let uploaded = f
            .images
            .iter()
            .find(|i| i.id == ui::TOAST_IMAGE_ID)
            .expect("the card image is uploaded");
        assert_eq!(
            (uploaded.width, uploaded.height),
            (ui::TOAST_W as u32, ui::TOAST_H as u32)
        );
    }
    assert_eq!(
        frame_toast(&engine).as_deref(),
        Some("Shrike Core: Init OK")
    );
    for _ in 0..12 {
        engine.tick(0.5);
    }
    let frame = engine.ui_frame();
    let f = frame.lock().unwrap();
    assert!(f.cmds.is_empty(), "toast should have expired");
}

#[test]
fn extension_can_draw_through_shrike_ui() {
    let mut engine = Engine::new(TestHost::new());
    {
        let frame = engine.ui_frame();
        let mut f = frame.lock().unwrap();
        f.width = 1920.0;
        f.height = 1080.0;
    }
    engine
        .load_extension(
            "draw",
            r#"shrike.onTick(function () { shrike.ui.rect(10, 20, 30, 40, 1, 0, 0, 1, 4); shrike.ui.text(5, 6, "hi", 18, 1, 1, 1, 1, 0, 1); });"#,
        )
        .unwrap();
    engine.tick(0.5);
    let frame = engine.ui_frame();
    let f = frame.lock().unwrap();
    assert!(f.cmds.iter().any(|c| matches!(c, ui::DrawCmd::Rect { x, y, w, h, rounding, .. }
        if *x == 10.0 && *y == 20.0 && *w == 30.0 && *h == 40.0 && *rounding == 4.0)));
    assert!(f.cmds.iter().any(|c| matches!(c, ui::DrawCmd::Text { text, .. } if text == "hi")));
}
