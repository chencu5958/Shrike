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
    assert!(
        tick_until_reload(&mut engine, std::time::Duration::from_secs(3)),
        "the watcher thread never reported the change"
    );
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
        .load_extension("plain", r#"shrike.log("plain " + shrike.game.language());"#)
        .unwrap();
    engine.tick(0.1);
    assert!(engine
        .events()
        .iter()
        .any(|e| e.contains("ext: plain en")));

    // A host that reports Chinese: the next tick learns it (and logs it),
    // and an extension loaded afterwards sees it at load time.
    engine.host_mut().set_language("zh-CN");
    engine.tick(0.1);
    engine
        .load_extension(
            "lang",
            r#"
            shrike.log("at load " + shrike.game.language());
            shrike.onTick(function () {
              var l = shrike.game.language();
              if (l !== globalThis.__lastLang) {
                globalThis.__lastLang = l;
                shrike.log("now " + l);
              }
            });
            "#,
        )
        .unwrap();
    engine.tick(0.1);
    let events = engine.events().join("\n");
    assert!(events.contains("game language: zh-CN"), "{events}");
    assert!(events.contains("ext: at load zh-CN"), "{events}");
    assert!(events.contains("ext: now zh-CN"), "{events}");
    let topic = engine
        .apps()
        .get_external("shrike.language")
        .expect("shrike.language topic");
    assert!(topic.contains("\"value\":{\"tag\":\"zh-CN\"}"), "{topic}");

    // A language switch the host reports for the settle time reaches the
    // loaded extension; a one-off answer does not.
    engine.host_mut().set_language("en");
    engine.tick(0.1);
    assert!(
        !engine.events().join("\n").contains("ext: now en"),
        "a one-off answer is not taken"
    );
    engine.tick(LANGUAGE_SETTLE_S);
    let events = engine.events().join("\n");
    assert!(events.contains("ext: now en"), "{events}");
    let topic = engine.apps().get_external("shrike.language").unwrap();
    assert!(topic.contains("\"value\":{\"tag\":\"en\"}"), "{topic}");
}

#[test]
fn a_one_off_language_answer_is_ignored_and_the_pause_menu_holds_it() {
    let mut engine = Engine::new(TestHost::new());
    set_viewport(&engine);
    engine.host_mut().set_language("zh-CN");
    engine.tick(0.1);
    assert_eq!(engine.language().tag, "zh-CN", "the first answer is taken at once");

    // One tick of "en" (the game answers that on some transitions): ignored.
    engine.host_mut().set_language("en");
    engine.tick(0.1);
    assert_eq!(engine.language().tag, "zh-CN");
    engine.host_mut().set_language("zh-CN");
    engine.tick(0.1);
    assert_eq!(engine.language().tag, "zh-CN");

    // While the pause menu is open the language stays as it was.
    engine.set_paused(true);
    engine.host_mut().set_language("en");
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
fn loads_the_kestrel_ui_testkit_from_disk() {
    let mut engine = Engine::new(TestHost::new());
    let count = engine.load_extensions_dir(&super::testkit_dir());
    assert_eq!(count, 1, "expected the kestrel-ui testkit package");
    engine.tick(0.5);
    assert!(engine
        .events()
        .iter()
        .any(|line| line.contains("extension kestrel-ui v0.1.0 loaded")));
    let t = engine.telemetry();
    let names: Vec<&str> = t.exts.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, vec!["kestrel-ui"]);
    assert!(t.exts.iter().all(|e| e.error.is_none() && e.version == "0.1.0"));
    assert_eq!(t.listeners, 1, "the testkit has one tick listener");
    let ticks = t
        .metrics
        .iter()
        .find(|m| m.section == "kestrel-ui" && m.name == "ticks")
        .expect("the testkit publishes its tick count");
    assert_eq!(ticks.value, 1.0, "one tick has run");
    assert!(t
        .samples
        .iter()
        .any(|s| s.spans.iter().any(|sp| sp.name == "kestrel-ui.tick" && sp.depth == 3)));
    // The testkit publishes its tick on the bus; its manifest exposes the
    // topic, so the outside world may read it.
    let tick = engine
        .apps()
        .get_external("kestrel-ui.tick")
        .expect("kestrel-ui.tick topic");
    assert!(tick.contains("\"from\":\"kestrel-ui\""), "{tick}");
    assert!(tick.contains("\"ticks\":1"), "{tick}");

    // The testkit puts one tile on the home grid; tapping it opens the app on
    // the phone display, which draws its first page (KESTREL UI).
    engine.tick(0.1);
    assert_eq!(engine.host().tile_labels(), vec!["Kestrel UI"]);
    // The tile carries the app's own icon: assets/dot.png (4 x 4, white top
    // row, red below) decoded from the testkit's assets folder.
    let icons = engine.host().tile_icons();
    assert_eq!(icons.len(), 1, "the testkit asked for an icon: {icons:?}");
    let (name, w, h, rgba) = &icons[0];
    assert_eq!(name, "shrike_kestrel_ui");
    assert_eq!((*w, *h), (4, 4));
    assert_eq!(rgba.len(), 4 * 4 * 4);
    assert_eq!(&rgba[0..4], &[255, 255, 255, 255], "top row white");
    assert_eq!(&rgba[16..20], &[255, 64, 32, 255], "second row red");
    engine
        .host_mut()
        .set_phone(true, [0.775, 0.445, 0.175, 0.485]);
    engine.host_mut().tap_tile("shrike_kestrel_ui");
    engine.tick(0.1);
    assert_eq!(engine.phone_active().as_deref(), Some("kestrel-ui"));
    assert!(engine.phone_glass_live());
    let glass = engine.phone_glass();
    let g = glass.lock().unwrap();
    let texts: Vec<&str> = g
        .cmds
        .iter()
        .filter_map(|c| match c {
            ui::DrawCmd::Text { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert!(texts.contains(&"KESTREL UI"), "page 0 is drawn: {texts:?}");
    assert!(texts.contains(&"page 1/5"), "page 0 is drawn: {texts:?}");
    assert!(texts.contains(&"viewport 690x1206"), "{texts:?}");
    assert!(
        texts.iter().any(|t| t.starts_with("layout ") && !t.ends_with("-1")),
        "the layout engine ran: {texts:?}"
    );
    assert!(
        g.cmds.iter().any(|c| matches!(c, ui::DrawCmd::Rect { rounding, .. } if *rounding == 24.0)),
        "the rounded rect is on the display"
    );
    assert!(
        g.cmds.iter().any(|c| matches!(c, ui::DrawCmd::RectOutline { thickness, .. } if *thickness == 3.0)),
        "the outline is on the display"
    );
    assert!(
        g.cmds.iter().any(|c| matches!(c, ui::DrawCmd::Line { .. })),
        "the line is on the display"
    );
    assert!(
        g.cmds.iter().any(|c| matches!(c, ui::DrawCmd::GradientRect { direction, rounding, .. } if *direction == 0 && *rounding == 12.0)),
        "the left to right gradient is on the display"
    );
    assert!(
        g.cmds.iter().any(|c| matches!(c, ui::DrawCmd::GradientRect { direction, .. } if *direction == 1)),
        "the top to bottom gradient is on the display"
    );
    assert!(
        g.cmds.iter().any(|c| matches!(c, ui::DrawCmd::Text { text, max_width, .. } if text.starts_with("text that is cut") && *max_width == 240.0)),
        "the textMax carries its max width"
    );
    // Release the display before the next tick: the tick locks it again.
    drop(g);
    // Opening the app raised a toast; it stays up for its own time.
    engine.tick(0.1);
    assert_eq!(engine.toast.as_ref().map(|t| t.text.as_str()), Some("Kestrel UI: opened"));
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

    assert!(
        tick_until_reload(&mut engine, std::time::Duration::from_secs(3)),
        "the watcher thread never reported the change"
    );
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
