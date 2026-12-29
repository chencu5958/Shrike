use super::*;
use super::assets::resolve_asset;

fn new_test_runtime() -> ExtRuntime {
    ExtRuntime::new(
        crate::ui::shared(),
        Arc::new(PhoneShared::new()),
        Arc::new(crate::apps::Apps::new()),
        &crate::api::GameLanguage::english(),
    )
    .unwrap()
}

#[test]
fn game_language_is_read_from_core_and_follows_a_change() {
    let ext = new_test_runtime();
    let probe = r#"shrike.log(shrike.game.language() + " " + shrike.game.languageId());"#;
    ext.load("l1", probe).unwrap();
    assert_eq!(ext.take_logs(), vec!["en -1".to_string()]);

    ext.set_language(&crate::api::GameLanguage {
        tag: "zh-CN".to_string(),
        id: 12,
    });
    ext.load("l2", probe).unwrap();
    assert_eq!(ext.take_logs(), vec!["zh-CN 12".to_string()]);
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
    ext.load("e", r#"shrike.emit("shrike.hello", { text: "Hello World" });"#)
        .unwrap();
    let emitted = ext.take_emitted();
    assert_eq!(emitted.len(), 1);
    assert_eq!(emitted[0].0, "shrike.hello");
    assert_eq!(emitted[0].1, r#"{"text":"Hello World"}"#);
}

#[test]
fn tick_runs_and_collects_commands() {
    let ext = new_test_runtime();
    ext.load(
        "t",
        r#"
        shrike.onTick(function (dt) {
          shrike.log("tick " + dt);
          if (dt > 1.0) shrike.command({ kind: "stand_down" });
        });
        "#,
    )
    .unwrap();
    ext.tick(0.5);
    ext.tick(2.0);
    let logs = ext.take_logs();
    assert_eq!(logs, vec!["tick 0.5".to_string(), "tick 2".to_string()]);
    let cmds = ext.take_commands();
    assert_eq!(cmds.len(), 1);
    assert!(cmds[0].contains("stand_down"));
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
