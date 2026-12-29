use super::*;

#[test]
fn pause_menu_stops_extensions_and_keeps_the_last_glass_frame() {
    use crate::apps::ExtCaps;
    let mut engine = Engine::new(TestHost::new());
    engine
        .load_extension(
            "ticker",
            r#"
            var frames = 0;
            shrike.onTick(function () { shrike.log("tick " + (++frames)); });
            shrike.phone.app("paint", "Paint (TS)", function (w, h) {
              frames++;
              shrike.ui.text(10, 20, "frame " + frames, 20, 1, 1, 1, 1, 0, 0);
            });
            "#,
        )
        .unwrap();
    engine.tick(0.1);
    engine.host_mut().set_phone(true, [0.775, 0.445, 0.175, 0.485]);
    engine.host_mut().tap_tile("shrike_paint");
    let count = |engine: &Engine<TestHost>| -> usize {
        engine
            .events()
            .iter()
            .filter(|l| l.contains("ext: tick "))
            .count()
    };
    let glass_texts = |engine: &Engine<TestHost>| -> String {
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
    };
    engine.tick(0.1);
    engine.tick(0.1);
    let before_ticks = count(&engine);
    let before_frame = glass_texts(&engine);
    assert!(before_ticks >= 2, "the tick callback runs while not paused");
    assert!(before_frame.starts_with("frame "), "{before_frame}");

    // Pause menu open: no tick, no draw, the last frame stays on the glass.
    engine.set_paused(true);
    assert!(engine.paused());
    engine.tick(0.1);
    engine.tick(0.1);
    assert_eq!(count(&engine), before_ticks, "no tick callbacks while paused");
    assert!(engine.phone_glass_live(), "the glass keeps a live frame");
    assert_eq!(glass_texts(&engine), before_frame, "the last frame is frozen");

    // Paused: keys and typed text aimed at the app are dropped.
    engine.phone_raw_keys(&[0x27]);
    engine.phone_typed("abc");
    engine.set_paused(false);
    assert!(!engine.paused());
    engine.tick(0.1);
    assert!(count(&engine) > before_ticks, "ticks run again after the menu closes");
    let after_frame = glass_texts(&engine);
    assert_ne!(after_frame, before_frame, "the app draws again");

    // An extension that declared background "tick" keeps running while
    // paused and sees shrike.paused().
    engine
        .load_extension(
            "runner",
            r#"
            shrike.onTick(function () { shrike.log("runner paused=" + shrike.paused()); });
            "#,
        )
        .unwrap();
    engine.apps.set_caps(
        "runner",
        ExtCaps {
            bg_tick: true,
            ..ExtCaps::default()
        },
    );
    engine.tick(0.1);
    engine.set_paused(true);
    engine.tick(0.1);
    assert!(
        engine
            .events()
            .iter()
            .rev()
            .take(8)
            .any(|l| l.contains("runner paused=true")),
        "background tick keeps running: {:?}",
        &engine.events()[engine.events().len().saturating_sub(6)..]
    );
    engine.set_paused(false);
    engine.tick(0.1);
    assert!(engine
        .events()
        .iter()
        .rev()
        .take(8)
        .any(|l| l.contains("runner paused=false")));
}

#[test]
fn on_resume_runs_when_the_pause_menu_closes() {
    let mut engine = Engine::new(TestHost::new());
    engine
        .load_extension(
            "resumable",
            r#"
            shrike.onResume(function () { shrike.log("resumed!"); });
            "#,
        )
        .unwrap();
    engine.tick(0.1);
    engine.set_paused(true);
    engine.tick(0.1);
    engine.set_paused(false);
    engine.tick(0.1);
    assert!(engine.events().iter().any(|l| l.contains("resumed!")));
}

#[test]
fn apps_share_data_over_the_bus_when_their_manifests_declare_the_keys() {
    use crate::apps::ExtCaps;
    let mut engine = Engine::new(TestHost::new());
    engine
        .load_extension(
            "music",
            r#"
            var sent = 0;
            shrike.onTick(function () {
              if (sent === 0) {
                sent = 1;
                shrike.log("pub " + shrike.bus.publish("music.nowPlaying", { title: "Sunny" }));
                shrike.bus.publish("system.evil", 1);
              } else if (sent === 1) {
                sent = 2;
                shrike.bus.emit("music.play", { q: "jay" });
              }
            });
            "#,
        )
        .unwrap();
    engine.apps.set_caps(
        "music",
        ExtCaps {
            publish: vec!["music.nowPlaying".into(), "music.play".into()],
            ..ExtCaps::default()
        },
    );
    engine
        .load_extension(
            "radio",
            r#"
            var on = false;
            shrike.onTick(function () {
              if (!on) {
                on = true;
                shrike.bus.on("music.*", function (key, value, from) {
                  shrike.log("event " + key + " " + value.q + " from " + from);
                });
              }
              var now = shrike.bus.get("music.nowPlaying");
              if (now && !shrike.bus.get("seen")) shrike.log("got " + now.value.title + " from " + now.from);
            });
            "#,
        )
        .unwrap();
    engine.apps.set_caps(
        "radio",
        ExtCaps {
            subscribe: vec!["music.*".into()],
            ..ExtCaps::default()
        },
    );
    for _ in 0..3 {
        engine.tick(0.1);
    }
    let events = engine.events().join("\n");
    assert!(events.contains("pub true"), "{events}");
    assert!(events.contains("bus: \"system.evil\" is not in this extension's bus.publish"), "{events}");
    assert!(events.contains("got Sunny from music"), "{events}");
    assert!(events.contains("event music.play jay from music"), "{events}");
}

#[test]
fn core_publishes_its_menu_and_phone_state_on_the_bus() {
    let mut engine = Engine::new(TestHost::new());
    engine.tick(0.1);
    let focus = engine.apps().get_external("shrike.phone.focus").expect("focus topic");
    assert!(focus.contains("\"from\":\"shrike-core\""), "{focus}");
    assert!(focus.contains("\"open\":false") && focus.contains("\"app\":null"), "{focus}");
    assert!(focus.contains("\"textFocus\":false") && focus.contains("\"menu\":false"), "{focus}");
    let menu = engine.apps().get_external("shrike.menu").expect("menu topic");
    assert!(menu.contains("\"open\":false"), "{menu}");

    // Opening the pause menu updates shrike.menu at once and the phone
    // focus topic on the next tick.
    engine.set_paused(true);
    let menu = engine.apps().get_external("shrike.menu").unwrap();
    assert!(menu.contains("\"open\":true"), "{menu}");
    engine.tick(0.1);
    let focus = engine.apps().get_external("shrike.phone.focus").unwrap();
    assert!(focus.contains("\"menu\":true"), "{focus}");
    engine.set_paused(false);
    engine.tick(0.1);
    assert!(engine
        .apps()
        .get_external("shrike.menu")
        .unwrap()
        .contains("\"open\":false"));
    // The outside world cannot write Core's topics, and an extension
    // without the subscribe declaration cannot read them.
    assert!(engine.apps().publish_external("shrike.menu", "{\"open\":false}").is_err());
    assert!(engine.apps().get("probe", "shrike.menu").is_none());
    assert!(engine.apps().get_external("phone-music.nowPlaying").is_none());
}
