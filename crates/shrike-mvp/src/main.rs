//! Minimal MVP run: drives Shrike Core against the deterministic mock host and prints the flow.

use shrike_core::{Engine, ABI_VERSION};
use uniapi::mock::MockHost;
use uniapi::{Host, Vec3};

const DT: f64 = 0.5;

fn step(engine: &mut Engine<MockHost>, seconds: f64) {
    let steps = (seconds / DT).ceil() as usize;
    for _ in 0..steps {
        engine.host_mut().advance(DT as f32);
        engine.tick(DT);
    }
}

fn main() {
    println!("Shrike Core MVP (ABI v{ABI_VERSION})");

    let mut host = MockHost::new();
    host.force_wanted(4);
    let mut engine = Engine::new(host);

    // Wanted stars with no 911 call: Core takes over and escalates.
    step(&mut engine, 12.0);

    // Player breaks contact: leave the cordon and stay out of sight.
    engine.host_mut().move_player(Vec3::new(500.0, 0.0, 0.0));
    engine.host_mut().set_los(false);
    step(&mut engine, 21.0);

    for event in engine.events() {
        println!("{event}");
    }

    println!(
        "result: wanted={} live_units={} spawns={} despawns={}",
        engine.host().player().wanted_level,
        engine.host().live_unit_count(),
        engine.host().spawn_count(),
        engine.host().despawn_count(),
    );

    assert_eq!(engine.host().player().wanted_level, 0);
    assert_eq!(engine.host().live_unit_count(), 0);
}
