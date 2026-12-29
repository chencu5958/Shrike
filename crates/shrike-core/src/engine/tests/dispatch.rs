use super::*;

#[test]
fn call_police_dispatches_and_arrives() {
    let host = TestHost::new();
    let mut engine = Engine::new(host);
    engine.call_police();
    assert_eq!(engine.host().spawn_count(), 1);

    for _ in 0..20 {
        engine.host_mut().advance(0.5);
        engine.tick(0.5);
    }

    let incident = &engine.incidents()[0];
    assert_eq!(incident.on_scene_units(), 1);
    assert!(engine.events().iter().any(|e| e.contains("on scene")));
}

#[test]
fn wanted_without_911_auto_dispatches_and_escalates() {
    let mut host = TestHost::new();
    host.force_wanted(4);
    let mut engine = Engine::new(host);
    engine.tick(0.5);

    assert_eq!(engine.host().spawn_count(), 1);
    assert!(engine
        .events()
        .iter()
        .any(|e| e.contains("wanted without a 911 call")));

    for _ in 0..40 {
        engine.host_mut().advance(0.5);
        engine.tick(0.5);
    }

    assert!(engine.host().spawn_count() >= 3);
    assert!(engine
        .host()
        .unit_roles()
        .contains(&PoliceRole::Noose));
}

#[test]
fn breaking_contact_clears_wanted_and_withdraws_units() {
    let mut host = TestHost::new();
    host.force_wanted(3);
    let mut engine = Engine::new(host);
    engine.call_police();
    for _ in 0..30 {
        engine.host_mut().advance(0.5);
        engine.tick(0.5);
    }
    assert!(engine.host().live_unit_count() > 0);

    engine.host_mut().move_player(Vec3::new(500.0, 0.0, 0.0));
    engine.host_mut().set_los(false);
    for _ in 0..41 {
        engine.host_mut().advance(0.5);
        engine.tick(0.5);
    }

    assert_eq!(engine.host().player().wanted_level, 0);
    assert_eq!(engine.host().live_unit_count(), 0);
    assert!(engine
        .events()
        .iter()
        .any(|e| e.contains("the suspect got away")));
}
