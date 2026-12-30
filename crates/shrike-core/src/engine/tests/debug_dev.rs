use super::*;

#[test]
fn debug_panel_toggles_and_shows_live_telemetry() {
    let mut engine = Engine::new(TestHost::new());
    set_viewport(&engine);
    engine
        .load_extension(
            "probe",
            r#"
            shrike.log("probe up");
            shrike.onTick(shrike.profile("work", function () {
              shrike.debug.metric("probe", "frames", 7, "f");
              shrike.debug.note("probe", "alive");
            }));
            "#,
        )
        .unwrap();
    engine.tick(0.1);
    assert!(!engine.debug_open());
    assert!(
        frame_texts(&engine).iter().all(|t| t != "Shrike Debug"),
        "panel must stay closed until F3"
    );

    {
        let t = engine.telemetry();
        assert_eq!(t.samples.len(), 1);
        assert_eq!(t.exts.len(), 1);
        assert_eq!(t.exts[0].name, "probe");
        assert!(t.exts[0].bytes > 0);
        assert!(t.exts[0].error.is_none());
        assert_eq!(t.listeners, 1);
        let spans: Vec<&str> = t.samples[0].spans.iter().map(|s| s.name.as_str()).collect();
        for want in ["tick", "ui", "logic", "ext.tick", "ext:probe", "work", "fold"] {
            assert!(spans.contains(&want), "missing span {want}: {spans:?}");
        }
        let ext_span = t
            .samples[0]
            .spans
            .iter()
            .find(|s| s.name == "ext:probe")
            .unwrap();
        assert_eq!(ext_span.depth, 2);
        let work = t
            .samples[0]
            .spans
            .iter()
            .find(|s| s.name == "work")
            .unwrap();
        assert_eq!(work.depth, 3);
        assert!(ext_span.dur_us >= work.dur_us);
        assert_eq!(t.metrics.len(), 1);
        assert_eq!(t.metrics[0].value, 7.0);
        assert_eq!(t.notes.len(), 1);
        assert!(t.logs.iter().any(|l| l.text == "ext: probe up"), "{:?}", t.logs);
    }

    // F3 opens on the VM page: extension list and tick listeners.
    engine.toggle_debug();
    engine.tick(0.1);
    let texts = frame_texts(&engine);
    assert!(texts.iter().any(|t| t == "Shrike Debug"), "{texts:?}");
    assert!(texts.iter().any(|t| t == "probe"), "{texts:?}");
    assert!(
        texts.iter().any(|t| t.contains("1 extension(s) · 1 tick listener(s)")),
        "{texts:?}"
    );

    // F4 cycles: Perf -> Flame -> Custom (metrics and notes from the extension).
    engine.debug_next_page();
    assert_eq!(engine.debug_page(), 1);
    engine.debug_next_page();
    assert_eq!(engine.debug_page(), 2);
    engine.debug_next_page();
    assert_eq!(engine.debug_page(), 3);
    engine.tick(0.1);
    let texts = frame_texts(&engine);
    assert!(texts.iter().any(|t| t == "frames"), "{texts:?}");
    assert!(texts.iter().any(|t| t == "7 f"), "{texts:?}");
    assert!(texts.iter().any(|t| t.contains("probe: alive")), "{texts:?}");
    assert!(
        engine
            .telemetry()
            .samples
            .back()
            .unwrap()
            .spans
            .iter()
            .any(|s| s.name == "debug"),
        "drawing the panel is itself a span"
    );

    // F4 wraps around.
    engine.debug_next_page();
    assert_eq!(engine.debug_page(), 0);

    // F3 hides it again: the next frame is clean.
    engine.toggle_debug();
    assert!(!engine.debug_open());
    engine.tick(0.1);
    assert!(frame_texts(&engine).iter().all(|t| t != "Shrike Debug"));
}

#[test]
fn telemetry_lists_failed_extensions_and_counts_reloads() {
    let dir = std::env::temp_dir().join("shrike_debug_ext_state_test");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    write_package(&dir, "ok", r#"shrike.onTick(function () {});"#);
    let bad_bundle = write_package(&dir, "bad", "this is not javascript {{{");

    let mut engine = Engine::new(TestHost::new());
    set_viewport(&engine);
    assert_eq!(engine.load_extensions_dir(&dir), 1);
    {
        let t = engine.telemetry();
        let bad = t.exts.iter().find(|e| e.name == "bad").unwrap();
        assert!(bad.error.as_deref().unwrap_or("").contains("failed to load"), "{:?}", bad.error);
        let ok = t.exts.iter().find(|e| e.name == "ok").unwrap();
        assert!(ok.error.is_none());
    }
    engine.tick(0.5);
    assert_eq!(engine.telemetry().reloads, 0);

    std::thread::sleep(std::time::Duration::from_millis(30));
    std::fs::write(&bad_bundle, r#"shrike.onTick(function () {});"#).unwrap();
    assert!(
        tick_until_reload(&mut engine, std::time::Duration::from_secs(3)),
        "the watcher thread never reported the change"
    );
    let t = engine.telemetry();
    assert_eq!(t.reloads, 1);
    assert_eq!(t.exts.len(), 2);
    assert!(t.exts.iter().all(|e| e.error.is_none()), "{:?}", t.exts);
    assert_eq!(t.listeners, 2);
    assert!(
        t.logs.iter().any(|l| l.level == debug::LogLevel::Error && l.text.contains("failed")),
        "{:?}",
        t.logs
    );
    let _ = std::fs::remove_dir_all(&dir);
}


#[test]
fn loose_files_are_ignored_and_bad_manifests_count_as_failures() {
    let dir = std::env::temp_dir().join("shrike_ext_layout_test");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("loose.js"), r#"shrike.log("loose");"#).unwrap();
    std::fs::write(dir.join("loose.ts"), "export {};").unwrap();
    std::fs::create_dir_all(dir.join("no-manifest")).unwrap();
    write_package(&dir, "good", r#"shrike.onTick(function () {});"#);
    let wrong = dir.join("wrong");
    std::fs::create_dir_all(&wrong).unwrap();
    std::fs::write(
        wrong.join("shrike.ext.json"),
        r#"{"schema":"shrike.ext.v2","id":"wrong","version":"0.1.0","entry":"wrong.js"}"#,
    )
    .unwrap();
    let mismatch = dir.join("mismatch");
    std::fs::create_dir_all(&mismatch).unwrap();
    std::fs::write(
        mismatch.join("shrike.ext.json"),
        r#"{"schema":"shrike.ext.v1","id":"other","version":"0.1.0","entry":"other.js"}"#,
    )
    .unwrap();

    let mut engine = Engine::new(TestHost::new());
    set_viewport(&engine);
    assert_eq!(engine.load_extensions_dir(&dir), 1);
    assert_eq!(engine.ext_failures(), 2);
    let events = engine.events().join("\n");
    assert!(events.contains("extension wrong: unsupported schema"), "{events}");
    assert!(
        events.contains(
            "extension mismatch: id \"other\" must match the folder name \"mismatch\""
        ),
        "{events}"
    );
    assert!(events.contains("2 loose file(s)"), "{events}");
    assert!(events.contains("no-manifest/ skipped"), "{events}");
    assert!(events.contains("extension good v0.1.0 loaded"), "{events}");
    assert!(!events.contains("ext: loose"), "a loose bundle must not run: {events}");

    let t = engine.telemetry();
    assert_eq!(t.exts.len(), 3);
    let wrong = t.exts.iter().find(|e| e.name == "wrong").unwrap();
    assert!(
        wrong.error.as_deref().unwrap_or("").contains("unsupported schema"),
        "{:?}",
        wrong.error
    );
    let _ = std::fs::remove_dir_all(&dir);
}

fn http_request(port: u16, request: &str) -> String {
    use std::io::{Read, Write};
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(std::time::Duration::from_secs(2)))
        .unwrap();
    stream.write_all(request.as_bytes()).unwrap();
    let mut out = String::new();
    let _ = stream.read_to_string(&mut out);
    out
}

#[test]
fn dev_server_serves_extensions_and_evaluates_code() {
    let dir = std::env::temp_dir().join("shrike_dev_server_test");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    write_package(
        &dir,
        "ok",
        r#"
        shrike.onTick(function () {});
        shrike.phone.app("okapp", "Ok App", function (w, h) {
          shrike.ui.rect(0, 0, 10, 10, 1, 0, 0, 1, 0);
        });
        "#,
    );

    let mut engine = Engine::new(TestHost::new());
    set_viewport(&engine);
    assert_eq!(engine.load_extensions_dir(&dir), 1);
    let port = engine.start_dev(0).unwrap();
    assert_eq!(
        engine.dev_url().as_deref(),
        Some(format!("http://127.0.0.1:{port}/").as_str())
    );
    engine.tick(0.1);

    let state = http_request(port, "GET /api/state HTTP/1.1\r\nHost: x\r\n\r\n");
    assert!(
        state.contains(r#""id":"ok","version":"0.1.0","error":null"#),
        "{state}"
    );
    assert!(state.contains(r#""viewport":[1920,1080]"#), "{state}");

    // The browser runs nothing itself any more: it shows the frames the game
    // sends. The bundle endpoint is gone, the page has the two switches.
    let page = http_request(port, "GET / HTTP/1.1\r\nHost: x\r\n\r\n");
    assert!(page.contains("Shrike Dev"), "{page}");
    assert!(page.contains("id=\"mirror\""), "{page}");
    assert!(page.contains("id=\"takeover\""), "{page}");
    assert!(http_request(port, "GET /ext/ok HTTP/1.1\r\nHost: x\r\n\r\n").contains("404"));

    // The switches: the in-game phone mirror and the browser audio takeover.
    assert!(engine.dev_mirror(), "mirrored by default");
    assert!(!engine.dev_audio_takeover());
    let _ = http_request(port, "POST /api/mirror HTTP/1.1\r\nHost: x\r\nContent-Length: 3\r\n\r\noff");
    let _ = http_request(port, "POST /api/audio HTTP/1.1\r\nHost: x\r\nContent-Length: 2\r\n\r\non");
    assert!(!engine.dev_mirror());
    assert!(engine.dev_audio_takeover());
    let _ = http_request(port, "POST /api/audio HTTP/1.1\r\nHost: x\r\nContent-Length: 3\r\n\r\noff");

    // A tap from the page launches the app in the game (the phone is open).
    engine.host_mut().set_phone(true, [0.775, 0.445, 0.175, 0.485]);
    engine.tick(0.1);
    assert!(engine.phone_active().is_none());
    let _ = http_request(port, "POST /api/tap HTTP/1.1\r\nHost: x\r\nContent-Length: 5\r\n\r\nokapp");
    engine.tick(0.1);
    assert_eq!(engine.phone_active().as_deref(), Some("okapp"));
    engine.tick(0.1);
    assert!(
        !engine.phone_glass().lock().unwrap().cmds.is_empty(),
        "the launched app drew its screen"
    );
    let _ = http_request(port, "POST /api/mirror HTTP/1.1\r\nHost: x\r\nContent-Length: 2\r\n\r\non");

    // /eval runs in the QuickJS runtime; the tick thread answers it.
    let handle = std::thread::spawn(move || {
        http_request(
            port,
            "POST /eval HTTP/1.1\r\nHost: x\r\nContent-Length: 9\r\n\r\n1 + 1 + 2",
        )
    });
    let mut answer = None;
    for _ in 0..200 {
        engine.tick(0.05);
        if handle.is_finished() {
            answer = Some(handle.join().unwrap());
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let answer = answer.expect("eval answer");
    assert!(answer.ends_with("4"), "{answer}");

    // eval can reach shrike: a toast shows up in the next frame.
    let out = engine.eval("shrike.toast('from dev', 'warning'); 42");
    assert!(out.contains("42"), "{out}");
    // The toast is folded in by the next tick and drawn on the one after.
    engine.tick(0.1);
    engine.tick(0.1);
    assert_eq!(frame_toast(&engine).as_deref(), Some("from dev"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn extensions_see_the_host_phone_state_and_rect() {
    let mut host = TestHost::new();
    host.set_phone(true, [0.5, 0.25, 0.2, 0.5]);
    let mut engine = Engine::new(host);
    set_viewport(&engine);
    engine
        .load_extension(
            "pt",
            r#"
            shrike.onTick(function () {
              if (!shrike.phone.isOpen()) return;
              var r = shrike.phone.screenPixels();
              var n = shrike.phone.screenRect();
              shrike.log("open " + n.join(",") + " px " + r.join(","));
              shrike.ui.rect(r[0], r[1], r[2], r[3], 1, 0, 0, 1, 0);
            });
            "#,
        )
        .unwrap();
    engine.tick(0.1);
    // 1920 x 1080 * [0.5, 0.25, 0.2, 0.5] = [960, 270, 384, 540]
    assert!(
        engine
            .events()
            .iter()
            .any(|e| e.contains("ext: open 0.5,0.25,0.2") && e.contains("px 960,270,384,540")),
        "{:?}",
        engine.events()
    );
    {
        let frame = engine.ui_frame();
        let f = frame.lock().unwrap();
        assert!(
            f.cmds.iter().any(|c| matches!(c, ui::DrawCmd::Rect { x, y, w, h, .. }
                if *x == 960.0 && *y == 270.0 && *w == 384.0 && *h == 540.0)),
            "{:?}",
            f.cmds
        );
    }
    assert_eq!(engine.phone_state(), PhoneState { open: true, rect: [0.5, 0.25, 0.2, 0.5] });

    // Phone closed: the extension draws nothing and the state says so.
    engine.host_mut().set_phone(false, [0.5, 0.25, 0.2, 0.5]);
    engine.tick(0.1);
    let frame = engine.ui_frame();
    let f = frame.lock().unwrap();
    assert!(f.cmds.is_empty(), "closed phone draws nothing: {:?}", f.cmds);
    assert!(!engine.phone_state().open);
    assert_eq!(engine.phone_state().rect, [0.5, 0.25, 0.2, 0.5]);
}

#[test]
fn a_degraded_extension_is_marked_in_telemetry_and_the_vm_page() {
    let mut engine = Engine::new(TestHost::new());
    set_viewport(&engine);
    engine
        .load_extension("flaky", r#"shrike.onTick(function () { throw new Error("boom"); });"#)
        .unwrap();
    for _ in 0..3 {
        engine.tick(0.1);
    }
    let t = engine.telemetry();
    let flaky = t.exts.iter().find(|e| e.name == "flaky").unwrap();
    assert!(flaky.degraded, "degraded after 3 failures: {flaky:?}");
    assert!(flaky.error.is_none(), "it loaded, it just fails: {flaky:?}");

    engine.toggle_debug();
    engine.tick(0.1);
    let texts = frame_texts(&engine);
    assert!(texts.iter().any(|t| t == "degraded"), "{texts:?}");
    assert!(texts.iter().any(|t| t == "flaky"), "{texts:?}");
}

#[test]
fn the_dev_page_drives_the_debug_panel() {
    let mut engine = Engine::new(TestHost::new());
    set_viewport(&engine);
    let port = engine.start_dev(0).unwrap();
    engine.tick(0.1);
    assert!(!engine.debug_open(), "closed until asked");

    let _ = http_request(port, "POST /api/debug HTTP/1.1\r\nHost: x\r\nContent-Length: 6\r\n\r\ntoggle");
    engine.tick(0.1);
    assert!(engine.debug_open());
    assert!(frame_texts(&engine).iter().any(|t| t == "Shrike Debug"), "the panel is drawn");

    let _ = http_request(port, "POST /api/debug HTTP/1.1\r\nHost: x\r\nContent-Length: 4\r\n\r\nnext");
    engine.tick(0.1);
    assert_eq!(engine.debug_page(), 1, "F4 equivalent");
    let _ = http_request(port, "POST /api/debug HTTP/1.1\r\nHost: x\r\nContent-Length: 6\r\n\r\npage:3");
    engine.tick(0.1);
    assert_eq!(engine.debug_page(), 3);
    let state = http_request(port, "GET /api/state HTTP/1.1\r\nHost: x\r\n\r\n");
    assert!(state.contains(r#""debug":{"open":true,"page":3}"#), "{state}");

    let _ = http_request(port, "POST /api/debug HTTP/1.1\r\nHost: x\r\nContent-Length: 5\r\n\r\nclose");
    engine.tick(0.1);
    assert!(!engine.debug_open());
    assert!(frame_texts(&engine).iter().all(|t| t != "Shrike Debug"));
}

#[test]
fn the_dev_preview_and_page_input_drive_an_app_with_the_phone_closed() {
    let dir = std::env::temp_dir().join("shrike_dev_preview_test");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    write_package(
        &dir,
        "pad",
        r#"
        shrike.phone.app("pad", "Pad", function (w, h, taps) {
          var keys = shrike.phone.keys();
          var text = shrike.phone.text();
          if (taps > 0 || keys.length > 0 || text) {
            shrike.log("pad tap=" + taps + " keys=" + keys.join(",") + " text=" + text);
          }
          shrike.ui.rect(0, 0, 10, 10, 0, 1, 0, 1, 0);
        });
        "#,
    );
    let mut engine = Engine::new(TestHost::new());
    set_viewport(&engine);
    assert_eq!(engine.load_extensions_dir(&dir), 1);
    let port = engine.start_dev(0).unwrap();

    // The game phone is closed; the page turns the preview on and launches the
    // app: the screen stays up and keeps drawing for the page.
    let _ = http_request(port, "POST /api/preview HTTP/1.1\r\nHost: x\r\nContent-Length: 2\r\n\r\non");
    let _ = http_request(port, "POST /api/tap HTTP/1.1\r\nHost: x\r\nContent-Length: 3\r\n\r\npad");
    engine.tick(0.1);
    assert!(!engine.phone_state().open);
    assert!(engine.phone_preview());
    assert_eq!(engine.phone_active().as_deref(), Some("pad"), "the preview keeps the screen up");
    engine.tick(0.1);
    assert!(
        !engine.phone_glass().lock().unwrap().cmds.is_empty(),
        "the app drew with the game phone closed"
    );

    // Input from the page: a tap, a navigation key, typed text.
    let _ = http_request(port, "POST /api/phone/tap HTTP/1.1\r\nHost: x\r\nContent-Length: 1\r\n\r\n1");
    let _ = http_request(port, "POST /api/phone/key HTTP/1.1\r\nHost: x\r\nContent-Length: 4\r\n\r\ndown");
    let _ = http_request(port, "POST /api/phone/text HTTP/1.1\r\nHost: x\r\nContent-Length: 2\r\n\r\nhi");
    engine.tick(0.1);
    let events = engine.events().join("\n");
    assert!(events.contains("pad tap=1 keys=down text=hi"), "{events}");
    // The game's own phone controls stay live: the app does not take the host
    // keyboard while the page drives it.
    assert!(!engine.phone_nav_override());

    // Turning the preview off puts the screen away (the phone is still closed).
    let _ = http_request(port, "POST /api/preview HTTP/1.1\r\nHost: x\r\nContent-Length: 3\r\n\r\noff");
    engine.tick(0.1);
    assert!(!engine.phone_preview());
    assert_eq!(engine.phone_active(), None);
    let _ = std::fs::remove_dir_all(&dir);
}

// The tick's telemetry covers the whole tick: every phase is a span, the
// phases add up to the total, and a slow call into the game shows up as
// `host` (and in `logic`, where it was made) instead of vanishing into a gap.
#[test]
fn tick_telemetry_has_every_phase_and_times_the_host_calls() {
    let mut engine = Engine::new(TestHost::new());
    set_viewport(&engine);
    engine.host_mut().slow_us = 3_000;
    engine.tick(0.1);
    let t = engine.telemetry();
    let s = t.samples.back().unwrap();
    let names: Vec<&str> = s.spans.iter().map(|x| x.name.as_str()).collect();
    for want in ["tick", "ui", "logic", "apps", "srk", "ext.tick", "phone", "open", "fold", "sync", "host"] {
        assert!(names.contains(&want), "missing span {want}: {names:?}");
    }
    // (the Instant reads between the phases cost a few microseconds)
    let phases =
        s.ui_us + s.logic_us + s.apps_us + s.srk_us + s.ext_us + s.open_us + s.fold_us + s.sync_us;
    assert!(
        phases <= s.total_us && s.total_us - phases <= 20,
        "the phases cover the tick: {phases} of {}",
        s.total_us
    );
    assert!(s.host_us >= 3_000, "the slow host call is timed: {}", s.host_us);
    assert!(s.logic_us >= 3_000, "it was made in logic: {}", s.logic_us);
    let host = s.spans.iter().find(|x| x.name == "host").unwrap();
    assert_eq!(host.depth, 1);
    assert!(host.dur_us >= 3_000 && host.dur_us <= s.total_us);
    let logic = s.spans.iter().find(|x| x.name == "logic").unwrap();
    assert!(logic.dur_us >= 3_000);
    // A host adapter phase after the tick lands on the same sample.
    engine.report_frame_span("display", 0, 1_500, 1);
    let s = engine.telemetry().samples.back().unwrap();
    assert_eq!(s.frame_us, 1_500);
    let frame = s.spans.iter().find(|x| x.name == "frame.display").unwrap();
    assert_eq!(frame.start_us, s.total_us);
}
