use super::*;

/// Minimal host stub for the tests: the phone state and the game's language /
/// clock; everything else is the trait's default.
struct TestHost {
    phone: PhoneState,
    /// Phone tiles the host accepted: name, label.
    tiles: Vec<(String, String)>,
    /// Icons the tiles carried: name, width, height, RGBA8.
    icons: Vec<(String, u32, u32, Vec<u8>)>,
    /// Launches waiting to be polled, by tile name.
    taps: Vec<(String, u32)>,
    /// The game's language the host reports (`None`: it cannot tell).
    language: Option<GameLanguage>,
    /// The game's world clock the host reports (`None`: it cannot tell).
    game_time: Option<GameTime>,
    /// Artificial delay of `Host::game_time`, in microseconds (a host call
    /// that is slow, e.g. because the game is busy): the tick's `host_us`
    /// must contain it.
    slow_us: u64,
}

impl TestHost {
    fn new() -> Self {
        Self {
            phone: PhoneState::default(),
            tiles: Vec::new(),
            icons: Vec::new(),
            taps: Vec::new(),
            language: None,
            game_time: None,
            slow_us: 0,
        }
    }

    /// The phone home opened the tile `name` once.
    fn tap_tile(&mut self, name: &str) {
        match self.taps.iter_mut().find(|(n, _)| n == name) {
            Some((_, n)) => *n += 1,
            None => self.taps.push((name.to_string(), 1)),
        }
    }

    fn tile_labels(&self) -> Vec<String> {
        self.tiles.iter().map(|(_, l)| l.clone()).collect()
    }

    /// The icons the host accepted: name, width, height, RGBA8.
    fn tile_icons(&self) -> Vec<(String, u32, u32, Vec<u8>)> {
        self.icons.clone()
    }

    fn set_phone(&mut self, open: bool, rect: [f32; 4]) {
        self.phone = PhoneState { open, rect };
    }

    fn set_language(&mut self, tag: &str) {
        self.language = Some(GameLanguage {
            tag: tag.to_string(),
        });
    }

    fn set_game_time(&mut self, time: Option<GameTime>) {
        self.game_time = time;
    }
}

impl Host for TestHost {
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            native_invoke: true,
            storage: true,
            ..Default::default()
        }
    }

    fn phone_state(&self) -> PhoneState {
        self.phone
    }

    fn phone_tile_add(
        &mut self,
        name: &str,
        label: &str,
        icon: Option<&crate::phone::TileIcon>,
    ) -> bool {
        if !self.tiles.iter().any(|(n, _)| n == name) {
            self.tiles.push((name.to_string(), label.to_string()));
        }
        if let Some(icon) = icon {
            if !self.icons.iter().any(|(n, ..)| n == name) {
                self.icons.push((
                    name.to_string(),
                    icon.width,
                    icon.height,
                    icon.rgba.clone(),
                ));
            }
        }
        true
    }

    fn phone_tile_poll(&mut self, name: &str) -> u32 {
        match self.taps.iter_mut().find(|(n, _)| n == name) {
            Some((_, n)) => std::mem::take(n),
            None => 0,
        }
    }

    fn language(&self) -> Option<GameLanguage> {
        self.language.clone()
    }

    fn game_time(&self) -> Option<GameTime> {
        if self.slow_us > 0 {
            std::thread::sleep(std::time::Duration::from_micros(self.slow_us));
        }
        self.game_time
    }
}

/// The game world clock follows the host's answer, and the last answer
/// sticks when the host stops reporting one.
#[test]
fn the_game_clock_sticks_to_the_last_answer_the_host_gave() {
    let mut engine = Engine::new(TestHost::new());
    engine.tick(0.1);
    assert!(engine.game_time().is_none(), "no host answer yet");

    engine.host_mut().set_game_time(Some(GameTime {
        hour: 18,
        minute: 38,
        second: 8,
        day: 29,
        month: 12,
        year: 2026,
        weekday: 1,
    }));
    engine.tick(0.1);
    let t = engine.game_time().expect("the host answered");
    assert_eq!((t.hour, t.minute, t.month, t.weekday), (18, 38, 12, 1));

    engine.host_mut().set_game_time(None);
    engine.tick(0.1);
    assert!(
        engine.game_time().is_some(),
        "the last answer the host gave stays"
    );
}

/// The extensions folder is scanned by a background thread every 0.5 s (not
/// on the tick thread any more): tick in real time until Core has reloaded
/// (or `wait` has passed). Returns whether a reload happened.
fn tick_until_reload(engine: &mut Engine<TestHost>, wait: std::time::Duration) -> bool {
    let before = engine.telemetry().reloads;
    let deadline = std::time::Instant::now() + wait;
    loop {
        engine.tick(0.5);
        if engine.telemetry().reloads > before {
            // One more tick: the toast and the reloaded bundle's load logs
            // are folded in on the tick after the reload.
            engine.tick(0.1);
            return true;
        }
        if std::time::Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// Give the draw frame a viewport so the toast has somewhere to anchor.
fn set_viewport(engine: &Engine<TestHost>) {
    let frame = engine.ui_frame();
    let mut f = frame.lock().unwrap();
    f.width = 1920.0;
    f.height = 1080.0;
}

/// Text strings in the current draw frame.
fn frame_texts(engine: &Engine<TestHost>) -> Vec<String> {
    let frame = engine.ui_frame();
    let f = frame.lock().unwrap();
    f.cmds
        .iter()
        .filter_map(|c| match c {
            ui::DrawCmd::Text { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

/// The toast the draw frame shows, if any. Core rasterizes the card with its
/// own font stack into one image (`TOAST_IMAGE_ID`), so the text is read from
/// the engine and the frame only has to carry that image.
fn frame_toast(engine: &Engine<TestHost>) -> Option<String> {
    let frame = engine.ui_frame();
    let f = frame.lock().unwrap();
    let shown = f
        .cmds
        .iter()
        .any(|c| matches!(c, ui::DrawCmd::Image { id, .. } if *id == ui::TOAST_IMAGE_ID));
    if !shown {
        return None;
    }
    engine.toast.as_ref().map(|t| t.text.clone())
}

/// Write an extension package `dir/<id>/` (manifest + bundle).
fn write_package(dir: &std::path::Path, id: &str, source: &str) -> std::path::PathBuf {
    let folder = dir.join(id);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join("shrike.ext.json"),
        format!(
            r#"{{"schema":"shrike.ext.v1","id":"{id}","name":"{id}","version":"0.1.0","entry":"{id}.js","api":1}}"#
        ),
    )
    .unwrap();
    let bundle = folder.join(format!("{id}.js"));
    std::fs::write(&bundle, source).unwrap();
    bundle
}

/// The testkit the extension tests load: a test-only package written in
/// plain JS in `crates/shrike-common/assets/testkit/kestrel-ui`, so Core's
/// tests do not depend on any shipped extension.
fn testkit_dir() -> std::path::PathBuf {
    shrike_common::assets::testkit()
}

mod debug_dev;
mod srk;
mod extensions;
mod pause_bus;
mod phone;
