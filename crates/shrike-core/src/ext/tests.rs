use super::*;
use super::assets::resolve_asset;

fn new_test_runtime() -> ExtRuntime {
    ExtRuntime::new(
        crate::ui::shared(),
        Arc::new(PhoneShared::new()),
        Arc::new(crate::apps::Apps::new()),
        Arc::new(crate::storage::Storage::new(
            std::env::temp_dir().join("shrike-ext-test-storage"),
        )),
        &crate::api::GameLanguage::english(),
        crate::srk::SrkRegistry::new_shared(),
    )
    .unwrap()
}

#[test]
fn js_runs_on_a_stack_other_than_the_one_the_runtime_was_created_on() {
    // QuickJS remembers the stack pointer of the thread that created the
    // runtime and refuses calls below it - 1 MiB with "Maximum call stack
    // size exceeded". VISE creates the plugin on one thread and ticks it on
    // the game's script thread (another stack): every entry into JS failed
    // that way. A 1.5 MiB frame puts this tick well below the creation stack.
    let ext = new_test_runtime();
    ext.load(
        "probe",
        "shrike.onTick(function (dt) { shrike.log('ticked ' + dt); });",
    )
    .unwrap();
    let _ = ext.take_logs();
    fn deep(ext: &ExtRuntime) -> Vec<String> {
        let pad = [0u8; 1536 * 1024];
        std::hint::black_box(&pad);
        ext.tick(0.5);
        ext.take_logs()
    }
    let logs = deep(&ext);
    assert!(
        logs.iter().any(|l| l == "ticked 0.5"),
        "the tick ran on the other stack: {logs:?}"
    );
}

#[test]
fn game_language_is_read_from_core_and_follows_a_change() {
    let ext = new_test_runtime();
    let probe = r#"shrike.log("lang " + shrike.game.language());"#;
    ext.load("l1", probe).unwrap();
    assert_eq!(ext.take_logs(), vec!["lang en".to_string()]);

    ext.set_language(&crate::api::GameLanguage {
        tag: "zh-CN".to_string(),
    });
    ext.load("l2", probe).unwrap();
    assert_eq!(ext.take_logs(), vec!["lang zh-CN".to_string()]);
}

#[test]
fn the_game_clock_reaches_the_extensions_and_stays_none_without_a_host() {
    let ext = new_test_runtime();
    // No host answer yet: clock() is null.
    ext.load("c0", r#"shrike.log("clock " + shrike.game.clock());"#)
        .unwrap();
    assert_eq!(ext.take_logs(), vec!["clock null".to_string()]);

    ext.set_game_time(Some(crate::api::GameTime {
        hour: 18,
        minute: 38,
        second: 8,
        day: 29,
        month: 12,
        year: 2026,
        weekday: 1,
    }));
    let shown = ext.eval("shrike.game.clock()");
    assert_eq!(
        shown,
        r#"{"hour":18,"minute":38,"second":8,"day":29,"month":12,"year":2026,"weekday":1}"#
    );

    // The host answers again (a second has passed): the next call sees it.
    ext.set_game_time(Some(crate::api::GameTime {
        hour: 19,
        minute: 2,
        second: 0,
        day: 29,
        month: 12,
        year: 2026,
        weekday: 1,
    }));
    let shown = ext.eval("shrike.game.clock()");
    assert_eq!(
        shown,
        r#"{"hour":19,"minute":2,"second":0,"day":29,"month":12,"year":2026,"weekday":1}"#
    );
}

#[test]
fn loads_and_logs() {
    let ext = new_test_runtime();
    ext.load("hello", r#"shrike.log("hello from QuickJS");"#).unwrap();
    assert_eq!(ext.take_logs(), vec!["hello from QuickJS".to_string()]);
}

#[test]
fn emit_serialises_payload() {
    let ext = new_test_runtime();
    ext.load("e", r#"shrike.host.emit("shrike.hello", { text: "Hello World" });"#)
        .unwrap();
    let emitted = ext.take_emitted();
    assert_eq!(emitted.len(), 1);
    assert_eq!(emitted[0].0, "shrike.hello");
    assert_eq!(emitted[0].1, r#"{"text":"Hello World"}"#);
}

#[test]
fn tick_runs_every_registered_callback() {
    let ext = new_test_runtime();
    ext.load(
        "t",
        r#"
        shrike.onTick(function (dt) {
          shrike.log("tick " + dt);
        });
        "#,
    )
    .unwrap();
    ext.tick(0.5);
    ext.tick(2.0);
    let logs = ext.take_logs();
    assert_eq!(logs, vec!["tick 0.5".to_string(), "tick 2".to_string()]);
}

#[test]
fn http_fetch_rejects_a_bad_url() {
    let ext = new_test_runtime();
    ext.load(
        "h",
        r#"
        shrike.http.fetch("ftp://example.com/x").then(
          function () { shrike.log("resolved"); },
          function (e) { shrike.log("rejected: " + e.message + " (status " + e.status + ")"); }
        );
        "#,
    )
    .unwrap();
    let mut logs = Vec::new();
    for _ in 0..400 {
        ext.tick(0.01);
        logs = ext.take_logs();
        if logs.iter().any(|l| l.starts_with("rejected:")) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    // The refused request is in the audit log, the rejection in the script.
    assert!(logs[0].starts_with("ext h http: refused:"), "{logs:?}");
    let msg = logs.iter().find(|l| l.starts_with("rejected:")).expect("a rejection");
    assert!(msg.starts_with("rejected: unsupported url"), "{logs:?}");
    assert!(msg.ends_with("(status 0)"), "{logs:?}");
}

#[test]
fn http_needs_a_host_allowlist_in_the_manifest() {
    let ext = new_test_runtime();
    ext.load(
        "h",
        r#"
        shrike.http.fetch("https://music.163.com/api/search").then(
          function () { shrike.log("resolved"); },
          function (e) { shrike.log("rejected: " + e.message); }
        );
        "#,
    )
    .unwrap();
    let mut logs = Vec::new();
    for _ in 0..100 {
        ext.tick(0.01);
        logs = ext.take_logs();
        if logs.iter().any(|l| l.starts_with("rejected:")) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert!(
        logs[0].starts_with("ext h http: refused: network access is not allowed"),
        "{logs:?}"
    );
    assert!(
        logs.iter().any(|l| l.contains("rejected: network access is not allowed")),
        "{logs:?}"
    );
    // With the host allowed the request starts (it cannot reach the internet
    // from a unit test, so it fails on the network, not on the policy).
    ext.set_net_policy("h2", vec!["*.163.com".to_string()]);
    ext.load(
        "h2",
        r#"
        shrike.http.fetch("https://music.163.com/api/search").then(
          function () { shrike.log("resolved"); },
          function (e) { shrike.log("rejected: " + e.message); }
        );
        "#,
    )
    .unwrap();
    let logs = ext.take_logs();
    assert!(logs[0].starts_with("ext h2 http: GET https://music.163.com/api/search"), "{logs:?}");
    assert!(!logs[0].contains("refused"), "{logs:?}");
}

#[test]
fn http_fetch_resolves_with_the_response_on_a_later_tick() {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        listener.set_nonblocking(true).ok();
        let start = std::time::Instant::now();
        loop {
            match listener.accept() {
                Ok((mut s, _)) => {
                    s.set_nonblocking(false).ok();
                    let mut buf = [0u8; 1024];
                    let _ = s.read(&mut buf);
                    let body = "{\"ok\":true}";
                    let head = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = s.write_all(head.as_bytes());
                    let _ = s.write_all(body.as_bytes());
                    break;
                }
                Err(_) if start.elapsed() < std::time::Duration::from_secs(5) => {
                    std::thread::sleep(std::time::Duration::from_millis(2));
                }
                Err(_) => break,
            }
        }
    });
    let ext = new_test_runtime();
    // `"net": { "allow": ["127.0.0.1"] }` in the manifest.
    ext.set_net_policy("h", vec!["127.0.0.1".to_string()]);
    ext.load(
        "h",
        &format!(
            r#"
            shrike.http.fetch("http://127.0.0.1:{port}/x").then(
              function (r) {{ shrike.log("got " + r.ok + " " + r.status + " " + r.json().ok + " " + r.type); }},
              function (e) {{ shrike.log("failed: " + e.message); }}
            );
            "#
        ),
    )
    .unwrap();
    let mut logs = Vec::new();
    for _ in 0..400 {
        ext.tick(0.01);
        logs.extend(ext.take_logs());
        if logs.iter().any(|l| l.starts_with("got ") || l.starts_with("failed")) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    server.join().unwrap();
    assert!(
        logs.iter().any(|l| l.starts_with(&format!("ext h http: GET http://127.0.0.1:{port}/x"))),
        "audit line: {logs:?}"
    );
    let got = logs.iter().find(|l| l.starts_with("got ") || l.starts_with("failed"));
    assert_eq!(got.map(String::as_str), Some("got true 200 true application/json"));
}

#[test]
fn a_fetch_continuation_is_attributed_to_the_extension_that_made_the_request() {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        listener.set_nonblocking(true).ok();
        let start = std::time::Instant::now();
        let mut served = 0;
        while served < 2 {
            match listener.accept() {
                Ok((mut s, _)) => {
                    s.set_nonblocking(false).ok();
                    let mut buf = [0u8; 1024];
                    let _ = s.read(&mut buf);
                    let body = "{}";
                    let head = format!(
                        "HTTP/1.1 200 OK
Content-Type: application/json
Content-Length: {}
Connection: close

",
                        body.len()
                    );
                    let _ = s.write_all(head.as_bytes());
                    let _ = s.write_all(body.as_bytes());
                    served += 1;
                }
                Err(_) if start.elapsed() < std::time::Duration::from_secs(5) => {
                    std::thread::sleep(std::time::Duration::from_millis(2));
                }
                Err(_) => break,
            }
        }
    });
    let ext = new_test_runtime();
    // "b" ticks first (load order) and has no allowlist; "a" made the request.
    ext.load("b", "shrike.onTick(function () {});").unwrap();
    ext.set_net_policy("a", vec!["127.0.0.1".to_string()]);
    ext.load(
        "a",
        &format!(
            r#"
            shrike.http.fetch("http://127.0.0.1:{port}/one").then(function (r) {{
              shrike.http.fetch("http://127.0.0.1:{port}/two").then(function (r2) {{ shrike.log("second " + r2.status); }});
            }});
            "#
        ),
    )
    .unwrap();
    let mut logs = Vec::new();
    for _ in 0..400 {
        ext.tick(0.01);
        logs.extend(ext.take_logs());
        if logs.iter().any(|l| l.starts_with("second ")) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let _ = server.join();
    let two = format!("ext a http: GET http://127.0.0.1:{port}/two");
    assert!(logs.iter().any(|l| l.starts_with(&two)), "{logs:?}");
    assert!(!logs.iter().any(|l| l.starts_with("ext b http: refused")), "{logs:?}");
    assert!(logs.iter().any(|l| l == "second 200"), "{logs:?}");
}

#[test]
fn load_error_is_reported_not_thrown() {
    let ext = new_test_runtime();
    let err = ext.load("bad", "this is not js !!").unwrap_err();
    assert!(matches!(err, ExtError::Load { .. }));
}

#[test]
fn runaway_tick_is_interrupted() {
    let ext = new_test_runtime();
    ext.load(
        "spin",
        r#"shrike.onTick(function () { while (true) {} });"#,
    )
    .unwrap();
    let started = Instant::now();
    ext.tick(0.1);
    assert!(started.elapsed() < Duration::from_secs(2), "tick was not interrupted");
    let logs = ext.take_logs();
    assert!(logs.iter().any(|l| l.contains("interrupted")), "logs: {logs:?}");
}

#[test]
fn tick_records_extension_spans_profiles_and_metrics() {
    let ext = new_test_runtime();
    ext.load(
        "probe.js",
        r#"
        shrike.onTick(shrike.profile("work", function (dt) {
          shrike.spanBegin("inner");
          var x = 0;
          for (var i = 0; i < 1000; i++) x += i;
          shrike.spanEnd();
          shrike.debug.metric("probe", "frames", 3, "f");
          shrike.debug.note("probe", "hello");
        }));
        "#,
    )
    .unwrap();
    assert_eq!(ext.tick_listeners(), 1);
    let outcome = ext.tick(0.1);
    assert!(!outcome.interrupted);
    let names: Vec<(String, u8)> = outcome
        .spans
        .iter()
        .map(|s| (s.name.clone(), s.depth))
        .collect();
    assert_eq!(
        names,
        vec![
            ("ext:probe.js".to_string(), 0),
            ("work".to_string(), 1),
            ("inner".to_string(), 2),
        ]
    );
    assert!(outcome.spans[0].dur_us >= outcome.spans[1].dur_us);

    let metrics = ext.take_metrics();
    assert_eq!(metrics.len(), 1);
    assert_eq!(metrics[0].section, "probe");
    assert_eq!(metrics[0].name, "frames");
    assert_eq!(metrics[0].value, 3.0);
    assert_eq!(metrics[0].unit, "f");
    assert_eq!(
        ext.take_notes(),
        vec![Note {
            section: "probe".into(),
            text: "hello".into()
        }]
    );
    assert!(ext.take_metrics().is_empty(), "taken metrics are drained");
}

#[test]
fn tick_spans_carry_the_extension_name() {
    let ext = new_test_runtime();
    ext.load("a.js", r#"shrike.onTick(function () {});"#).unwrap();
    ext.load("b.js", r#"shrike.onTick(function () {});"#).unwrap();
    assert_eq!(ext.tick_listeners(), 2);
    let spans = ext.tick(0.1).spans;
    let names: Vec<&str> = spans.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, vec!["ext:a.js", "ext:b.js"]);
}

#[test]
fn resolves_big_media_from_the_packages_textures_dir() {
    let dir = std::env::temp_dir().join(format!("shrike-ext-media-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let ext = dir.join("extensions");
    let media = dir.join("textures").join("media");
    let own = ext.join("demo").join("assets");
    std::fs::create_dir_all(media.join("clip")).unwrap();
    std::fs::create_dir_all(&own).unwrap();
    std::fs::write(media.join("clip").join("frames.bin"), b"BAF1").unwrap();
    std::fs::write(own.join("small.txt"), b"x").unwrap();
    let mut shared = Shared::default();
    shared.ext_dir = Some(ext);
    shared.cur_ext = "phone:demo".into();
    assert_eq!(
        resolve_asset(&shared, "clip/frames.bin"),
        Some(media.join("clip").join("frames.bin"))
    );
    assert_eq!(resolve_asset(&shared, "small.txt"), Some(own.join("small.txt")));
    assert_eq!(resolve_asset(&shared, "nope.bin"), None);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn animations_are_evaluated_in_core() {
    let ext = new_test_runtime();
    ext.load(
        "anim",
        r#"
        var tw = __shrike_anim_new(0, 100, 100, 0, "linear", 0, false);
        shrike.log("v1 " + __shrike_anim_tick(tw, 50));
        shrike.log("v2 " + __shrike_anim_tick(tw, 50) + " done " + __shrike_anim_done(tw));
        var e = __shrike_anim_new(0, 1, 100, 0, "outCubic", 0, false);
        shrike.log("e " + __shrike_anim_tick(e, 50));
        "#,
    )
    .unwrap();
    assert_eq!(ext.take_logs(), vec!["v1 50", "v2 100 done true", "e 0.875"]);
}

#[test]
fn a_promise_job_is_attributed_to_its_own_extension() {
    // A continuation queued by extension "a" runs while "a" is current, even
    // though "b" runs after it in the same tick: its HTTP request must be
    // logged under "a", not under whoever ran last.
    let ext = new_test_runtime();
    ext.load(
        "a",
        r#"
        shrike.onTick(function () {
          Promise.resolve().then(function () {
            __shrike_http_request("j1", '{"url":"ftp://example.com/x"}');
          });
        });
        "#,
    )
    .unwrap();
    ext.load("b", r#"shrike.onTick(function () { shrike.log("b tick"); });"#).unwrap();
    ext.tick(0.016);
    let logs = ext.take_logs();
    assert!(
        logs.iter().any(|l| l.starts_with("ext a http: refused")),
        "{logs:?}"
    );
    assert!(!logs.iter().any(|l| l.starts_with("ext b http:")), "{logs:?}");
}

#[test]
fn shrike_anim_is_the_native_animation_api() {
    let ext = new_test_runtime();
    ext.load(
        "animapi",
        r#"
        var t = shrike.anim.animate(0, 100, { duration: 100, ease: "linear" });
        shrike.log("a1 " + t.tick(50));
        shrike.log("a2 " + t.tick(50) + " done " + t.done);
        var g = shrike.anim.to("row", 1, { from: 0, duration: 100, ease: "linear" });
        g.tick(50);
        shrike.log("to " + g.value);
        var h = shrike.anim.to("row", 0, { duration: 100, ease: "linear" });
        h.tick(50);
        shrike.log("back " + h.value);
        var list = shrike.anim.stagger(0, 1, 3, { duration: 100, ease: "linear", each: 40, delay: 10 });
        for (var i = 0; i < list.length; i++) list[i].tick(50);
        shrike.log("stagger " + list[0].value + " " + list[1].value + " " + list[2].value);
        var a = shrike.anim.animate(0, 1, { duration: 100, ease: "linear" });
        var b = shrike.anim.animate(0, 1, { duration: 100, ease: "linear" });
        var seq = shrike.anim.sequence([a, b]);
        seq.tick(100);
        shrike.log("seq1 " + a.done + " " + b.value);
        seq.tick(100);
        shrike.log("seq2 " + b.done + " " + seq.done);
        shrike.log("ease " + shrike.anim.ease("outCubic", 0.5));
        shrike.anim.forget("row");
        shrike.log("forgotten " + shrike.anim.to("row", 1, { from: 0, duration: 100, ease: "linear" }).value);
        "#,
    )
    .unwrap();
    assert_eq!(
        ext.take_logs(),
        vec![
            "a1 50",
            "a2 100 done true",
            "to 0.5",
            "back 0.25",
            "stagger 0.4 0 0",
            "seq1 true 0",
            "seq2 true true",
            "ease 0.875",
            "forgotten 0",
        ]
    );
}

#[test]
fn storage_plain_is_per_extension_and_secure_needs_a_grant() {
    let ext = new_test_runtime();
    ext.load(
        "store",
        r#"
        shrike.storage.plain.set("volume", 0.5);
        shrike.storage.plain.set("last", "charts");
        shrike.log("get " + shrike.storage.plain.get("volume"));
        shrike.log("keys " + shrike.storage.plain.keys().join(","));
        shrike.log("remove " + shrike.storage.plain.remove("last"));
        shrike.log("missing " + shrike.storage.plain.get("last"));
        var err = "";
        try { shrike.storage.secure.get("token"); } catch (e) { err = e.message; }
        shrike.log("secure " + err);
        "#,
    )
    .unwrap();
    let logs = ext.take_logs();
    assert_eq!(logs[0], "get 0.5");
    assert_eq!(logs[1], "keys last,volume");
    assert_eq!(logs[2], "remove true");
    assert_eq!(logs[3], "missing null");
    assert!(logs[4].contains("secure storage is not allowed"), "{}", logs[4]);

    ext.set_storage_policy("store", true);
    ext.load(
        "store",
        r#"
        shrike.storage.secure.set("token", "abc");
        shrike.log("secure " + shrike.storage.secure.get("token"));
        "#,
    )
    .unwrap();
    assert_eq!(ext.take_logs(), vec!["secure abc"]);
}

#[test]
fn host_open_url_only_hands_http_and_https_to_the_host() {
    let ext = new_test_runtime();
    ext.load(
        "openurl",
        r#"
        shrike.log("ok " + shrike.host.openUrl("https://example.com/help"));
        shrike.log("http " + shrike.host.openUrl("http://example.com/"));
        shrike.log("bad " + shrike.host.openUrl("javascript:alert(1)"));
        shrike.log("bad2 " + shrike.host.openUrl("file:///C:/Windows/win.ini"));
        "#,
    )
    .unwrap();
    // Queued for Core's tick: the browser is never launched inside the
    // callback (the launch blocks); only http(s) URLs are handed over.
    assert_eq!(
        ext.take_open_urls(),
        vec!["https://example.com/help", "http://example.com/"]
    );
    assert!(ext.take_open_urls().is_empty(), "taken once");
    let logs = ext.take_logs();
    assert_eq!(logs[0], "ok true");
    assert_eq!(logs[1], "http true");
    assert_eq!(logs[2], "host.openUrl: only http/https URLs: javascript:alert(1)");
    assert_eq!(logs[3], "bad false");
    assert_eq!(logs[4], "host.openUrl: only http/https URLs: file:///C:/Windows/win.ini");
    assert_eq!(logs[5], "bad2 false");
}

#[test]
fn the_kestrel_ui_testkit_bundle_loads_and_draws() {
	// The in-game QuickJS shim and the extension bundle must agree: a bundle
	// touching anything the embedded shim lacks fails the phone draw from
	// t=0 — nothing renders and the log used to say only "Exception
	// generated by QuickJS". Load the testkit bundle (a test-only package in
	// crates/shrike-common/assets/testkit/kestrel-ui) into one real runtime
	// (as the game does) and draw its app screen.
	let phone = Arc::new(PhoneShared::new());
	let ext = ExtRuntime::new(
		crate::ui::shared(),
		phone.clone(),
		Arc::new(crate::apps::Apps::new()),
		Arc::new(crate::storage::Storage::new(
			std::env::temp_dir().join("shrike-ext-bundles-storage"),
		)),
		&crate::api::GameLanguage {
			tag: "zh-CN".to_string(),
		},
		crate::srk::SrkRegistry::new_shared(),
	)
	.unwrap();

	let dir = shrike_common::assets::testkit();
	ext.set_extensions_dir(&dir);
	let mut bundles = Vec::new();
	for entry in std::fs::read_dir(&dir).expect("testkit dir") {
		let entry = entry.expect("dir entry");
		let path = entry.path();
		// Layout: testkit/<id>/<id>.js (one bundle per directory).
		if !path.is_dir() {
			continue;
		}
		let name = path.file_name().unwrap().to_string_lossy().to_string();
		let bundle = path.join(format!("{name}.js"));
		if !bundle.is_file() {
			continue;
		}
		bundles.push((name, std::fs::read_to_string(&bundle).expect("bundle source")));
	}
	assert_eq!(bundles.len(), 1, "found the testkit bundle: {}", bundles.len());

	let mut app_ids = Vec::new();
	for (name, src) in &bundles {
		ext.load(name, src)
			.unwrap_or_else(|e| panic!("bundle {name} failed to load: {e}"));
		// Every app id the bundle registers: shrike.phone.app("<id>", ...
		let mut rest = src.as_str();
		while let Some(i) = rest.find(".phone.app(") {
			let after = &rest[i + ".phone.app(".len()..];
			if let (Some(q), Some(e)) = (after.find('"'), after.find('"')) {
				if e > q {
					app_ids.push(after[q + 1..e].to_string());
				}
			}
			rest = &after[1..];
		}
	}

	// The game ticks the extensions every frame BEFORE the phone draw: any
	// onTick state must not break the next draw either.
	for _ in 0..4 {
		let out = ext.tick(0.016);
		assert!(!out.interrupted, "no runaway tick");
	}

	for id in &app_ids {
		phone.set_active(id);
		assert!(
			ext.phone_tick(),
			"app {id} draws without throwing: {:?}",
			ext.take_logs()
		);
		let logs = ext.take_logs();
		assert!(logs.is_empty(), "app {id} logged draw errors: {logs:?}");
	}

	// The phone's HOME screen is Core's own app (shrike_core): opening the
	// phone draws it before any extension app is active.
	ext.take_logs(); // load-time logs are expected content, not draw errors
	phone.set_active(crate::phone::CORE_APP);
	assert!(
		ext.phone_tick(),
		"the phone home screen draws without throwing: {:?}",
		ext.take_logs()
	);
	let logs = ext.take_logs();
	assert!(
		logs.is_empty(),
		"the phone home screen logged draw errors: {logs:?}"
	);
}

#[test]
fn a_throwing_extension_is_degraded_without_stopping_the_others() {
    let ext = new_test_runtime();
    ext.load(
        "bad",
        r#"shrike.onTick(function () { throw new Error("boom"); });"#,
    )
    .unwrap();
    ext.load(
        "good",
        r#"shrike.onTick(function (dt) { shrike.log("good ticked " + dt); });"#,
    )
    .unwrap();
    let _ = ext.take_logs();
    for i in 0..3 {
        ext.tick(0.5);
        let logs = ext.take_logs();
        assert!(
            logs.iter().any(|l| l.contains("tick error: bad:") && l.contains("boom")),
            "tick {i}: {logs:?}"
        );
        assert!(
            logs.iter().any(|l| l == "good ticked 0.5"),
            "tick {i}: the other extension still runs: {logs:?}"
        );
        // The third failure in a row degrades "bad": said once in the log.
        assert_eq!(
            logs.iter()
                .any(|l| l.contains("extension bad degraded after 3 consecutive tick failures")),
            i == 2,
            "tick {i}: {logs:?}"
        );
    }
    // ... and toasted.
    assert!(
        ext.take_toasts()
            .iter()
            .any(|(text, kind)| kind == "error" && text.contains("Extension bad disabled")),
        "a degraded extension is toasted"
    );
    // From now on "bad" is not called any more; "good" still runs.
    ext.tick(0.5);
    let logs = ext.take_logs();
    assert!(!logs.iter().any(|l| l.contains("tick error")), "{logs:?}");
    assert!(logs.iter().any(|l| l == "good ticked 0.5"), "{logs:?}");
    // Loading the extension again gives it a clean slate.
    ext.load(
        "bad",
        r#"shrike.onTick(function () { shrike.log("bad fixed"); });"#,
    )
    .unwrap();
    let _ = ext.take_logs();
    ext.tick(0.5);
    let logs = ext.take_logs();
    assert!(logs.iter().any(|l| l == "bad fixed"), "{logs:?}");
}

#[test]
fn a_throwing_app_draw_keeps_the_last_good_frame_and_degrades_the_app() {
    let phone = Arc::new(PhoneShared::new());
    let ext = ExtRuntime::new(
        crate::ui::shared(),
        phone.clone(),
        Arc::new(crate::apps::Apps::new()),
        Arc::new(crate::storage::Storage::new(
            std::env::temp_dir().join("shrike-ext-failsoft-storage"),
        )),
        &crate::api::GameLanguage::english(),
        crate::srk::SrkRegistry::new_shared(),
    )
    .unwrap();
    ext.load(
        "flaky",
        r#"
        var n = 0;
        shrike.phone.app("flaky", "Flaky", function (w, h) {
          n++;
          shrike.ui.rect(0, 0, 100, 100, 1, 0, 0, 1, 0);
          if (n >= 2 && n <= 4) throw new Error("boom " + n);
          shrike.ui.rect(0, 100, 50, 50, 0, 1, 0, 1, 0);
        });
        "#,
    )
    .unwrap();
    ext.load(
        "calm",
        r#"
        shrike.phone.app("calm", "Calm", function (w, h) {
          shrike.ui.rect(0, 0, w, h, 0, 0, 1, 1, 0);
        });
        "#,
    )
    .unwrap();
    let _ = ext.take_logs();
    let glass_len = |phone: &PhoneShared| {
        phone
            .glass_frame()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .cmds
            .len()
    };
    // The engine starts the glass frame at the start of every tick and
    // publishes it afterwards.
    let tick = |ext: &ExtRuntime, phone: &PhoneShared| {
        phone
            .glass_frame()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .begin();
        let ok = ext.phone_tick();
        phone
            .glass_frame()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .commit();
        ok
    };

    phone.set_active("flaky");
    // Tick 1: a clean draw of two rects; it becomes the last good frame.
    assert!(tick(&ext, &phone));
    assert_eq!(glass_len(&phone), 2);

    // Tick 2: draws one rect, then throws. The half-drawn frame is replaced
    // by the last good one and the app screen stays open.
    assert!(!tick(&ext, &phone), "the draw failed");
    let logs = ext.take_logs();
    assert!(
        logs.iter()
            .any(|l| l.starts_with("phone app flaky error: Error: boom 2")),
        "{logs:?}"
    );
    assert_eq!(glass_len(&phone), 2, "the last good frame, not the half-drawn one");
    assert_eq!(phone.active().as_deref(), Some("flaky"), "the screen stays open");

    // Ticks 3 and 4: the third failure in a row degrades the extension.
    assert!(!tick(&ext, &phone));
    let _ = ext.take_logs();
    assert!(!tick(&ext, &phone));
    let logs = ext.take_logs();
    assert!(
        logs.iter()
            .any(|l| l.contains("extension flaky degraded after 3 consecutive draw failures")),
        "{logs:?}"
    );
    assert!(
        ext.take_toasts()
            .iter()
            .any(|(text, kind)| kind == "error" && text.contains("Extension flaky disabled")),
        "the degraded extension is toasted"
    );

    // The next tick does not call the degraded app any more: its screen stays
    // up with an empty frame (Core draws the failure card there), and the
    // other app still draws.
    assert!(tick(&ext, &phone));
    let logs = ext.take_logs();
    assert!(!logs.iter().any(|l| l.contains("flaky")), "{logs:?}");
    assert_eq!(phone.active().as_deref(), Some("flaky"), "the degraded app's screen stays up");
    assert_eq!(glass_len(&phone), 0, "and draws nothing itself");
    phone.set_active("calm");
    assert!(tick(&ext, &phone));
    assert_eq!(glass_len(&phone), 1, "the other app still draws");
    assert!(ext.take_logs().is_empty());
}

fn app_frame(source: &str) -> Vec<crate::ui::DrawCmd> {
    let phone = Arc::new(PhoneShared::new());
    let ext = ExtRuntime::new(
        crate::ui::shared(),
        phone.clone(),
        Arc::new(crate::apps::Apps::new()),
        Arc::new(crate::storage::Storage::new(
            std::env::temp_dir().join("shrike-ext-batch-storage"),
        )),
        &crate::api::GameLanguage::english(),
        crate::srk::SrkRegistry::new_shared(),
    )
    .unwrap();
    ext.load("b", source).unwrap();
    let _ = ext.take_logs();
    phone.set_active("b");
    assert!(ext.phone_tick(), "{:?}", ext.take_logs());
    phone
        .glass_frame()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .cmds
        .clone()
}

#[test]
fn a_batched_frame_is_the_same_draw_list_as_the_individual_calls() {
    let one = app_frame(
        r#"
        shrike.phone.app("b", "B", function (w, h) {
          shrike.ui.rect(10, 20, 30, 40, 0.1, 0.2, 0.3, 0.4, 6);
          shrike.ui.rectOutline(1, 2, 3, 4, 0.5, 0.6, 0.7, 0.8, 5, 2);
          shrike.ui.line(1, 1, 9, 9, 1, 0, 0, 1, 3);
          shrike.ui.gradient(0, 0, 100, 50, 0.1, 0.2, 0.3, 1, 0.4, 0.5, 0.6, 0.5, 1, 8);
          shrike.ui.clip(0, 0, 50, 50);
          shrike.ui.text(5, 6, "hello", 12, 1, 1, 1, 1, 1, 2);
          shrike.ui.textMax(5, 6, "long text", 12, 1, 1, 1, 1, 0, 1, 40);
          shrike.ui.unclip();
        });
        "#,
    );
    let batched = app_frame(
        r#"
        shrike.phone.app("b", "B", function (w, h) {
          shrike.ui.batch(
            [0, 10, 20, 30, 40, 0.1, 0.2, 0.3, 0.4, 6,
             1, 1, 2, 3, 4, 0.5, 0.6, 0.7, 0.8, 5, 2,
             2, 1, 1, 9, 9, 1, 0, 0, 1, 3,
             3, 0, 0, 100, 50, 0.1, 0.2, 0.3, 1, 0.4, 0.5, 0.6, 0.5, 1, 8,
             4, 0, 0, 50, 50,
             6, 5, 6, 12, 1, 1, 1, 1, 1, 2,
             7, 5, 6, 12, 1, 1, 1, 1, 0, 1, 40,
             5],
            ["hello", "long text"]);
        });
        "#,
    );
    assert_eq!(one.len(), 8, "{one:?}");
    assert_eq!(one, batched);
    // A truncated op stops the batch: nothing after it is drawn.
    let cut = app_frame(
        r#"
        shrike.phone.app("b", "B", function (w, h) {
          shrike.ui.batch([0, 0, 0, 10, 10, 1, 0, 0, 1, 0, 6, 1, 1], []);
        });
        "#,
    );
    assert_eq!(cut.len(), 1, "the complete rect, then stop: {cut:?}");
}

#[test]
fn a_failing_draw_of_another_app_goes_home_instead_of_keeping_the_previous_frame() {
    let phone = Arc::new(PhoneShared::new());
    let ext = ExtRuntime::new(
        crate::ui::shared(),
        phone.clone(),
        Arc::new(crate::apps::Apps::new()),
        Arc::new(crate::storage::Storage::new(
            std::env::temp_dir().join("shrike-ext-fail-switch-storage"),
        )),
        &crate::api::GameLanguage::english(),
        crate::srk::SrkRegistry::new_shared(),
    )
    .unwrap();
    ext.load(
        "good",
        r#"shrike.phone.app("good", "Good", function () { shrike.ui.rect(0, 0, 10, 10, 0, 1, 0, 1, 0); });"#,
    )
    .unwrap();
    ext.load(
        "bad",
        r#"shrike.phone.app("bad", "Bad", function () { throw new Error("nope"); });"#,
    )
    .unwrap();
    let _ = ext.take_logs();
    let tick = |ext: &ExtRuntime, phone: &PhoneShared| {
        phone
            .glass_frame()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .begin();
        let ok = ext.phone_tick();
        phone
            .glass_frame()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .commit();
        ok
    };
    let len = |phone: &PhoneShared| {
        phone
            .glass_frame()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .cmds
            .len()
    };
    phone.set_active("good");
    assert!(tick(&ext, &phone));
    assert_eq!(len(&phone), 1);
    // Switching to an app whose first draw throws: the previous app's frame
    // must not stay on the glass.
    phone.set_active("bad");
    assert!(!tick(&ext, &phone));
    assert_eq!(len(&phone), 0, "another app's frame is not the failed app's last good frame");
    assert_eq!(phone.active().as_deref(), Some("bad"), "the screen stays open for the retry");
}
