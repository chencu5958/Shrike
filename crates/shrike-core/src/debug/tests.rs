use super::*;
use super::panel::{H, W, X, Y};

fn frame() -> UiFrame {
    UiFrame {
        width: 1920.0,
        height: 1080.0,
        ..Default::default()
    }
}

fn texts(f: &UiFrame) -> Vec<String> {
    f.cmds
        .iter()
        .filter_map(|c| match c {
            crate::ui::DrawCmd::Text { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

fn sample(seq: u64, total_us: u32, spans: Vec<Span>) -> TickSample {
    TickSample {
        seq,
        dt: 0.083,
        total_us,
        ui_us: total_us / 4,
        logic_us: total_us / 4,
        apps_us: 0,
        srk_us: 0,
        ext_us: total_us / 4,
        open_us: 0,
        fold_us: total_us / 4,
        sync_us: 0,
        host_us: 0,
        frame_us: 0,
        interrupted: false,
        spans,
    }
}

fn telemetry() -> Telemetry {
    let mut t = Telemetry::default();
    t.set_extension("phone.js", "0.1.0", 1048, None);
    t.set_extension("bad.js", "", 120, Some("SyntaxError: unexpected token".to_string()));
    t.listeners = 2;
    t.log(1.5, LogLevel::Info, "extension phone.js loaded");
    t.log(2.0, LogLevel::Error, "ext: tick error: boom");
    t
}

#[test]
fn panel_draws_header_and_tabs_on_every_page() {
    let t = telemetry();
    for page in 0..PAGES.len() {
        let mut f = frame();
        draw(&mut f, &t, &DebugView { open: true, page });
        let ts = texts(&f);
        assert!(ts.iter().any(|s| s == "Shrike Debug"), "page {page}: {ts:?}");
        for name in PAGES {
            assert!(ts.iter().any(|s| s == name), "tab {name} missing on page {page}");
        }
    }
}

#[test]
fn panel_shrinks_to_fit_a_small_viewport() {
    let mut f = UiFrame {
        width: 400.0,
        height: 300.0,
        ..Default::default()
    };
    draw(&mut f, &telemetry(), &DebugView { open: true, page: 0 });
    let DrawCmd::Rect { x, y, w, h, .. } = &f.cmds[0] else {
        panic!("expected the card rect first");
    };
    assert!(*x >= X && *y >= Y);
    assert!(*x + *w <= 400.0 - X + 0.01, "card {x} + {w} overflows the viewport");
    assert!(*y + *h <= 300.0 - Y + 0.01, "card {y} + {h} overflows the viewport");
    assert!(*w < W && *h < H);
    // Text is scaled with the box.
    assert!(
        texts(&f)
            .iter()
            .any(|s| s == "Shrike Debug"),
        "panel content must still be drawn"
    );
    for cmd in &f.cmds {
        if let DrawCmd::Text { size_px, .. } = cmd {
            assert!(*size_px <= 17.0);
        }
    }

    // A viewport that fits shows the panel at its natural size.
    let mut big = frame();
    draw(&mut big, &telemetry(), &DebugView { open: true, page: 0 });
    let DrawCmd::Rect { w, .. } = &big.cmds[0] else {
        panic!("expected the card rect first");
    };
    assert_eq!(*w, W);
}

#[test]
fn panel_skips_when_viewport_is_unknown() {
    let mut f = UiFrame::default();
    draw(&mut f, &telemetry(), &DebugView { open: true, page: 0 });
    assert!(f.cmds.is_empty());
}

#[test]
fn vm_page_lists_extensions_state_and_log_tail() {
    let mut f = frame();
    draw(&mut f, &telemetry(), &DebugView { open: true, page: 0 });
    let ts = texts(&f);
    assert!(ts.iter().any(|s| s == "phone.js 0.1.0"), "{ts:?}");
    assert!(ts.iter().any(|s| s == "loaded"), "{ts:?}");
    assert!(ts.iter().any(|s| s == "failed"), "{ts:?}");
    assert!(
        ts.iter().any(|s| s.contains("2 extension(s) · 2 tick listener(s) · 50 ms budget")),
        "{ts:?}"
    );
    assert!(
        ts.iter().any(|s| s.contains("SyntaxError")),
        "error message should be shown: {ts:?}"
    );
    assert!(ts.iter().any(|s| s.contains("tick error: boom")), "{ts:?}");
}

#[test]
fn perf_page_draws_one_bar_per_sample_and_reports_worst() {
    let mut t = telemetry();
    t.record(sample(0, 400, Vec::new()));
    t.record(sample(0, 9_000, Vec::new()));
    t.record(sample(0, 600, Vec::new()));
    let mut f = frame();
    draw(&mut f, &t, &DebugView { open: true, page: 1 });
    let ts = texts(&f);
    assert!(
        ts.iter().any(|s| s.contains("last 0.60 ms · avg 3.33 ms · max 9.00 ms · 3 sample(s)")),
        "{ts:?}"
    );
    assert!(
        ts.iter().any(|s| s.contains("hitches ≥4 ms: 1")),
        "{ts:?}"
    );
    assert!(ts.iter().any(|s| s.contains("worst #2  9.00 ms")), "{ts:?}");
    assert!(
        ts.iter().any(|s| s.contains("ui 2.25 · logic 2.25 · apps 0.00 · srk 0.00 · ext 2.25 · open 0.00 · fold 2.25 · sync 0.00 · host 0.00")),
        "the worst sample's phases: {ts:?}"
    );
    assert!(ts.iter().any(|s| s == "after tick 0.00 ms"), "{ts:?}");
    // 3 bars after the chart background rect.
    let bars = f
        .cmds
        .iter()
        .filter(|c| matches!(c, crate::ui::DrawCmd::Rect { rounding, .. } if *rounding == 0.0))
        .count();
    assert_eq!(bars, 3, "expected one bar per recorded tick");
}

#[test]
fn flame_page_draws_rows_by_depth() {
    let mut t = telemetry();
    t.record(sample(
        0,
        1_000,
        vec![
            Span { name: "tick".into(), start_us: 0, dur_us: 1_000, depth: 0 },
            Span { name: "ext.tick".into(), start_us: 500, dur_us: 400, depth: 1 },
            Span { name: "ext:phone.js".into(), start_us: 500, dur_us: 300, depth: 2 },
            Span { name: "render".into(), start_us: 520, dur_us: 120, depth: 3 },
        ],
    ));
    let mut f = frame();
    draw(&mut f, &t, &DebugView { open: true, page: 2 });
    let ts = texts(&f);
    assert!(ts.iter().any(|s| s.contains("tick #1")), "{ts:?}");
    assert!(ts.iter().any(|s| s.contains("ext:phone.js")), "{ts:?}");
    assert!(ts.iter().any(|s| s.contains("render")), "{ts:?}");
    // The flame bars: rects inside the chart, one per span.
    let bars = f
        .cmds
        .iter()
        .filter(|c| matches!(c, crate::ui::DrawCmd::Rect { rounding, h, .. } if *rounding == 2.0 && *h == 16.0))
        .count();
    assert_eq!(bars, 4);
}

#[test]
fn custom_page_lists_metrics_grouped_by_section_and_notes() {
    let mut t = telemetry();
    t.upsert_metric(Metric {
        section: "probe".into(),
        name: "frames".into(),
        value: 12.0,
        unit: "".into(),
    });
    t.upsert_metric(Metric {
        section: "probe".into(),
        name: "work".into(),
        value: 1.5,
        unit: "ms".into(),
    });
    t.push_note(Note {
        section: "probe".into(),
        text: "tick ok".into(),
    });
    let mut f = frame();
    draw(&mut f, &t, &DebugView { open: true, page: 3 });
    let ts = texts(&f);
    assert!(ts.iter().any(|s| s == "PROBE"), "{ts:?}");
    assert!(ts.iter().any(|s| s == "frames"), "{ts:?}");
    assert!(ts.iter().any(|s| s == "12"), "{ts:?}");
    assert!(ts.iter().any(|s| s == "1.50 ms"), "{ts:?}");
    assert!(ts.iter().any(|s| s.contains("probe: tick ok")), "{ts:?}");

    let mut empty = frame();
    draw(&mut empty, &telemetry(), &DebugView { open: true, page: 3 });
    assert!(texts(&empty).iter().any(|s| s.contains("no custom metrics")));
}

#[test]
fn upsert_replaces_and_notes_are_capped_per_section() {
    let mut t = Telemetry::default();
    t.upsert_metric(Metric { section: "a".into(), name: "x".into(), value: 1.0, unit: "".into() });
    t.upsert_metric(Metric { section: "a".into(), name: "x".into(), value: 2.0, unit: "".into() });
    assert_eq!(t.metrics.len(), 1);
    assert_eq!(t.metrics[0].value, 2.0);
    for i in 0..NOTES_PER_SECTION + 3 {
        t.push_note(Note { section: "a".into(), text: format!("n{i}") });
    }
    assert_eq!(t.notes.len(), NOTES_PER_SECTION);
    assert_eq!(t.notes[0].text, "n3");
}

#[test]
fn record_keeps_a_bounded_history_and_attributes_ext_spans() {
    let mut t = telemetry();
    for i in 0..HISTORY + 10 {
        t.record(sample(
            i as u64,
            500,
            vec![
                Span { name: "ext:phone.js".into(), start_us: 100, dur_us: 70, depth: 2 },
                Span { name: "ext:phone.js".into(), start_us: 200, dur_us: 30, depth: 2 },
            ],
        ));
    }
    assert_eq!(t.samples.len(), HISTORY);
    assert_eq!(t.samples.front().unwrap().seq, 11);
    assert_eq!(t.samples.back().unwrap().seq, HISTORY as u64 + 10);
    let phone = t.exts.iter().find(|e| e.name == "phone.js").unwrap();
    assert_eq!(phone.last_us, 100);
}

#[test]
fn degraded_extensions_are_marked_in_the_telemetry_and_the_vm_page() {
    let mut t = telemetry();
    t.set_degraded(&["phone.js".to_string()]);
    assert!(t.exts.iter().find(|e| e.name == "phone.js").unwrap().degraded);
    assert!(!t.exts.iter().find(|e| e.name == "bad.js").unwrap().degraded);
    let mut f = frame();
    draw(&mut f, &t, &DebugView { open: true, page: 0 });
    let ts = texts(&f);
    assert!(ts.iter().any(|s| s == "degraded"), "{ts:?}");
    assert!(ts.iter().any(|s| s == "failed"), "{ts:?}");
    // Clearing the list puts the state back.
    t.set_degraded(&[]);
    assert!(t.exts.iter().all(|e| !e.degraded));
}

#[test]
fn snapshot_json_carries_everything_the_panel_shows() {
    let mut t = telemetry();
    t.set_degraded(&["phone.js".to_string()]);
    t.upsert_metric(Metric {
        section: "probe".into(),
        name: "frames".into(),
        value: 7.0,
        unit: "f".into(),
    });
    t.push_note(Note {
        section: "probe".into(),
        text: "alive \"quoted\"".into(),
    });
    t.record(sample(
        0,
        900,
        vec![
            Span { name: "tick".into(), start_us: 0, dur_us: 900, depth: 0 },
            Span { name: "ext:phone.js".into(), start_us: 300, dur_us: 120, depth: 2 },
        ],
    ));
    let json = snapshot_json(&t, &DebugView { open: true, page: 2 });
    for want in [
        r#""open":true,"page":2,"pages":["VM","Perf","Flame","Custom"]"#,
        r#""budget_ms":50,"history":120,"hitch_us":4000"#,
        r#""listeners":2"#,
        r#""seq":1"#,
        r#""samples":[{"seq":1,"dt":0.0830,"total":900,"ui":225,"logic":225,"apps":0,"srk":0,"ext":225,"open":0,"fold":225,"sync":0,"host":0,"frame":0,"interrupted":false,"spans":[{"name":"tick","start":0,"dur":900,"depth":0},{"name":"ext:phone.js","start":300,"dur":120,"depth":2}]}]"#,
        r#"{"name":"phone.js","version":"0.1.0","bytes":1048,"error":null,"degraded":true,"last_us":120}"#,
        r#"{"name":"bad.js","version":"","bytes":120,"error":"SyntaxError: unexpected token","degraded":false,"last_us":0}"#,
        r#"{"section":"probe","name":"frames","value":7,"unit":"f"}"#,
        r#"{"section":"probe","text":"alive \"quoted\""}"#,
        r#"{"t":1.50,"level":"info","text":"extension phone.js loaded"}"#,
        r#"{"t":2.00,"level":"error","text":"ext: tick error: boom"}"#,
    ] {
        assert!(json.contains(want), "missing {want} in {json}");
    }
    // The snapshot is a valid JSON object: braces and brackets balance and
    // every string is closed (the panel's own reader relies on it).
    assert!(json.starts_with('{') && json.ends_with('}'));
    assert_eq!(json.matches('{').count(), json.matches('}').count(), "{json}");
    assert_eq!(json.matches('[').count(), json.matches(']').count(), "{json}");
}

#[test]
fn frame_spans_are_placed_after_the_tick_on_the_same_clock() {
    let mut t = telemetry();
    t.record(sample(0, 1_000, Vec::new()));
    t.push_frame_span("frame.display", 0, 400, 1);
    t.push_frame_span("frame.display.upload", 100, 250, 2);
    t.push_frame_span("frame.debug", 500, 300, 1);
    let s = t.samples.back().unwrap();
    assert_eq!(s.frame_us, 800, "the furthest end, not the sum");
    let span = |name: &str| s.spans.iter().find(|x| x.name == name).unwrap();
    assert_eq!((span("frame.display").start_us, span("frame.display").depth), (1_000, 1));
    assert_eq!((span("frame.display.upload").start_us, span("frame.display.upload").depth), (1_100, 2));
    assert_eq!((span("frame.debug").start_us, span("frame.debug").dur_us), (1_500, 300));
    // The Perf page names them; the Flame page's scale includes them.
    let mut f = frame();
    draw(&mut f, &t, &DebugView { open: true, page: 1 });
    let ts = texts(&f);
    assert!(
        ts.iter().any(|x| x == "after tick 0.80 ms · display 0.40 · display.upload 0.25 · debug 0.30"),
        "{ts:?}"
    );
    let mut f = frame();
    draw(&mut f, &t, &DebugView { open: true, page: 2 });
    assert!(
        texts(&f).iter().any(|x| x.contains("(+0.80 after)")),
        "{:?}",
        texts(&f)
    );
    // No tick yet: nothing to attach to.
    let mut empty = Telemetry::default();
    empty.push_frame_span("frame.display", 0, 10, 1);
    assert!(empty.samples.is_empty());
}
