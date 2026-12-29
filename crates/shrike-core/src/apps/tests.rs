use super::*;

fn caps(publish: &[&str], subscribe: &[&str]) -> ExtCaps {
    ExtCaps {
        publish: publish.iter().map(|s| s.to_string()).collect(),
        subscribe: subscribe.iter().map(|s| s.to_string()).collect(),
        ..ExtCaps::default()
    }
}

#[test]
fn only_declared_keys_can_be_published_or_read() {
    let apps = Apps::new();
    apps.set_caps("phone-music", caps(&["music.nowPlaying"], &[]));
    apps.set_caps("phone-911", caps(&[], &["music.*"]));

    assert!(apps.publish("phone-music", "music.nowPlaying", "{\"title\":\"x\"}").is_ok());
    assert!(apps.publish("phone-music", "system.evil", "1").is_err(), "not declared");
    assert!(apps.publish("phone-911", "music.nowPlaying", "1").is_err(), "never declared");
    assert!(apps.get("phone-music", "music.nowPlaying").is_some(), "its own key");
    assert!(apps.get("phone-911", "music.nowPlaying").is_some(), "wildcard subscribe");
    assert!(apps.get("phone-911", "musicx.nowPlaying").is_none());
    let g = apps.get("phone-911", "music.nowPlaying").unwrap();
    assert!(g.contains("\"from\":\"phone-music\"") && g.contains("\"value\":{\"title\":\"x\"}"), "{g}");
    // Nobody else may read it.
    apps.set_caps("probe", ExtCaps::default());
    assert!(apps.get("probe", "music.nowPlaying").is_none());
}

#[test]
fn values_are_size_limited_and_the_bus_starts_empty() {
    let apps = Apps::new();
    apps.set_caps("a", caps(&["a.big"], &[]));
    assert!(apps.get("a", "a.big").is_none(), "nothing published, nothing there");
    let big = "\"".to_string() + &"x".repeat(BUS_VALUE_MAX) + "\"";
    let err = apps.publish("a", "a.big", &big).unwrap_err();
    assert!(err.contains("limit"), "{err}");
    assert!(apps.publish("a", "a.big", "\"ok\"").is_ok());
}

#[test]
fn events_go_to_subscribers_only_once_and_only_to_others() {
    let apps = Apps::new();
    apps.set_caps("phone-music", caps(&["music.play"], &["music.play"]));
    apps.set_caps("phone-911", caps(&[], &["music.*"]));
    assert!(apps.subscribe("phone-911", "music.*").is_ok());
    assert!(apps.subscribe("phone-911", "other.*").is_err(), "not declared");
    assert!(apps.emit("phone-music", "music.play", "{\"q\":\"x\"}").is_ok());
    let got = apps.take("phone-911");
    assert!(got.contains("\"key\":\"music.play\"") && got.contains("\"from\":\"phone-music\""), "{got}");
    assert_eq!(apps.take("phone-911"), "[]", "drained");
    assert_eq!(apps.take("phone-music"), "[]", "the emitter does not get its own event");

    apps.unsubscribe("phone-911", "music.*");
    assert!(apps.emit("phone-music", "music.play", "1").is_ok());
    assert_eq!(apps.take("phone-911"), "[]", "unsubscribed");
}

#[test]
fn background_capabilities_decide_who_runs_while_paused() {
    let apps = Apps::new();
    let mut music = ExtCaps::default();
    music.bg_audio = true;
    apps.set_caps("phone-music", music);
    let mut test = ExtCaps::default();
    test.bg_tick = true;
    apps.set_caps("phone-test", test);
    assert!(!apps.runs_while_paused("phone-music"), "audio only: its JS stays paused");
    assert!(apps.runs_while_paused("phone-test"));
    assert!(!apps.runs_while_paused("unknown"));
    assert!(!apps.paused());
    apps.set_paused(true);
    assert!(apps.paused());
}
