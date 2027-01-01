//! SRK modules: the registration interface, the `shrike.srk.*` namespace,
//! the permission checks and the per-tick call. The modules are fakes here;
//! Core knows none of them.

use super::*;
use crate::srk::{SrkContext, SrkModule, SrkPermission};
use std::cell::RefCell;
use std::rc::Rc;

/// What the fake module recorded (shared with the test).
#[derive(Default)]
struct Rec {
    ticks: u32,
    /// Every call: (func, args JSON).
    calls: Vec<(String, String)>,
    /// The held-key list the module saw last.
    keys: Vec<u32>,
    /// Present a frame on every tick.
    present: bool,
}

/// A fake module: the functions Core can route to it, whatever permissions
/// the test gives it.
struct FakeModule {
    id: &'static str,
    app: &'static str,
    perms: Vec<SrkPermission>,
    functions: Vec<String>,
    rec: Rc<RefCell<Rec>>,
}

const FUNCTIONS: &[&str] = &["ping", "frame", "keys", "present", "log", "sound"];

fn fake(perms: Vec<SrkPermission>, rec: &Rc<RefCell<Rec>>) -> FakeModule {
    FakeModule {
        id: "fake",
        app: "fakeapp",
        perms,
        functions: FUNCTIONS.iter().map(|s| s.to_string()).collect(),
        rec: rec.clone(),
    }
}

impl SrkModule for FakeModule {
    fn id(&self) -> &str {
        self.id
    }

    fn app(&self) -> &str {
        self.app
    }

    fn permissions(&self) -> &[SrkPermission] {
        &self.perms
    }

    fn functions(&self) -> &[String] {
        &self.functions
    }

    fn call(&mut self, func: &str, args: &str, ctx: &mut SrkContext<'_>) -> String {
        self.rec
            .borrow_mut()
            .calls
            .push((func.to_string(), args.to_string()));
        match func {
            "ping" => format!("{{\"pong\":{args}}}"),
            "frame" => {
                ctx.draw(0.0, 0.0, 690.0, 431.0, 1.0);
                String::new()
            }
            "keys" => format!("{:?}", ctx.held_keys()),
            "present" => format!("{}", ctx.present(4, 2, &[0x11, 0x22, 0x33, 0xff].repeat(8))),
            "log" => {
                ctx.log("hello from module");
                String::new()
            }
            "sound" => format!("{:?}", ctx.sound_state()),
            _ => String::new(),
        }
    }

    fn tick(&mut self, _dt: f64, ctx: &mut SrkContext<'_>) {
        let frame = {
            let mut rec = self.rec.borrow_mut();
            rec.ticks += 1;
            rec.keys = ctx.held_keys();
            if rec.present {
                // A 4 x 2 frame whose first pixel is the tick count: every
                // tick is a different frame.
                let t = rec.ticks.min(255) as u8;
                Some([t, 0x80, 0xff, 0xff].repeat(8))
            } else {
                None
            }
        };
        if let Some(frame) = frame {
            ctx.present(4, 2, &frame);
        }
    }
}

/// An extension whose fake app draws a screen and draws the module's frame.
const APP_SCRIPT: &str = r#"
    shrike.phone.app("fakeapp", "Fake App", function (w, h, taps) {
      shrike.ui.rect(0, 0, w, h, 0, 0, 0, 1, 0);
      shrike.srk.fake.frame(0, 0, 690, 431);
    });
"#;

fn glass_image(engine: &Engine<TestHost>) -> Option<(u32, u32, u64, bool)> {
    let img = crate::video::image_id("srk-fake");
    let glass = engine.phone_glass();
    let g = glass.lock().unwrap();
    g.images
        .iter()
        .find(|i| i.id == img)
        .map(|i| (i.width, i.height, i.serial, i.video))
}

#[test]
fn srk_module_is_exposed_only_under_shrike_srk_with_its_own_functions() {
    let mut engine = Engine::new(TestHost::new());
    let rec = Rc::new(RefCell::new(Rec::default()));
    assert!(engine.register_srk_module(Box::new(fake(
        vec![SrkPermission::Log],
        &rec
    ))));
    assert!(
        !engine.register_srk_module(Box::new(fake(vec![], &rec))),
        "a second module with the same id is refused"
    );
    engine
        .load_extension(
            "srk-test",
            r#"
            var mods = Object.keys(shrike.srk);
            shrike.log("mods: " + mods.join(","));
            shrike.log("ping: " + JSON.stringify(shrike.srk.fake.ping(1, 2)));
            shrike.log("other: " + (typeof shrike.srk.fake.nope) + " " + (typeof shrike.srk.other));
            shrike.log("srk has only modules: " + (typeof shrike.srk.log));
            "#,
        )
        .unwrap();
    engine.tick(0.1);
    let events = engine.take_events().join("\n");
    assert!(events.contains("mods: fake"), "{events}");
    assert!(events.contains("ping: {\"pong\":[1,2]}"), "{events}");
    assert!(events.contains("other: undefined undefined"), "{events}");
    assert!(events.contains("srk has only modules: undefined"), "{events}");
    // The call went to the module with the JSON argument array.
    assert_eq!(rec.borrow().calls, vec![("ping".to_string(), "[1,2]".to_string())]);
}

#[test]
fn srk_module_gets_only_the_permissions_it_declared() {
    let mut engine = Engine::new(TestHost::new());
    let rec = Rc::new(RefCell::new(Rec { present: true, ..Default::default() }));
    // Declares nothing: no Screen, no Input, no Log, no Tick.
    engine.register_srk_module(Box::new(fake(vec![], &rec)));
    engine
        .load_extension(
            "srk-test",
            r#"
            shrike.phone.app("fakeapp", "Fake App", function (w, h, taps) {
              shrike.ui.rect(0, 0, w, h, 0, 0, 0, 1, 0);
              shrike.srk.fake.frame(0, 0, 690, 431);
            });
            shrike.log("present: " + shrike.srk.fake.present());
            shrike.log("keys: " + JSON.stringify(shrike.srk.fake.keys()));
            shrike.srk.fake.log();
            "#,
        )
        .unwrap();
    engine.tick(0.1);
    engine.host_mut().tap_tile("shrike_fakeapp");
    engine.tick(0.1);
    engine.tick(0.1);
    let events = engine.take_events().join("\n");
    assert!(
        events.contains("srk: module fake: screen permission refused"),
        "the frame was refused: {events}"
    );
    assert!(
        events.contains("srk: module fake: input permission refused"),
        "the held keys were refused: {events}"
    );
    assert!(
        events.contains("srk: module fake: log permission refused"),
        "the log line was refused: {events}"
    );
    assert!(
        events.contains("present: false"),
        "present() reports the refusal: {events}"
    );
    assert!(
        events.contains("keys: []"),
        "no keys are handed to a module without `input`: {events}"
    );
    assert!(
        glass_image(&engine).is_none(),
        "nothing was uploaded to the display"
    );
    assert_eq!(rec.borrow().ticks, 0, "a module without `tick` is not ticked");
}

#[test]
fn srk_module_ticks_only_while_its_app_screen_is_up() {
    let mut engine = Engine::new(TestHost::new());
    let rec = Rc::new(RefCell::new(Rec::default()));
    engine.register_srk_module(Box::new(fake(vec![SrkPermission::Tick], &rec)));
    engine.load_extension("srk-test", APP_SCRIPT).unwrap();
    engine
        .host_mut()
        .set_phone(true, [0.775, 0.445, 0.175, 0.485]);

    // No app screen: no ticks.
    engine.tick(0.1);
    engine.tick(0.1);
    assert_eq!(rec.borrow().ticks, 0);

    // Its screen is up: ticked once per tick.
    engine.host_mut().tap_tile("shrike_fakeapp");
    engine.tick(0.1);
    engine.tick(0.1);
    engine.tick(0.1);
    assert_eq!(rec.borrow().ticks, 3);

    // The game's pause menu is open: no ticks.
    engine.set_paused(true);
    engine.tick(0.1);
    assert_eq!(rec.borrow().ticks, 3, "paused with the game's menu");
    engine.set_paused(false);
    engine.tick(0.1);
    assert_eq!(rec.borrow().ticks, 4);

    // Back to the phone home: no ticks.
    engine.phone_close_app();
    engine.tick(0.1);
    engine.tick(0.1);
    assert_eq!(rec.borrow().ticks, 4, "off screen: no ticks");
}

#[test]
fn srk_frame_is_uploaded_only_when_it_changed() {
    let mut engine = Engine::new(TestHost::new());
    let rec = Rc::new(RefCell::new(Rec { present: true, ..Default::default() }));
    engine.register_srk_module(Box::new(fake(
        vec![SrkPermission::Screen, SrkPermission::Tick],
        &rec,
    )));
    engine.load_extension("srk-test", APP_SCRIPT).unwrap();
    engine
        .host_mut()
        .set_phone(true, [0.775, 0.445, 0.175, 0.485]);
    engine.tick(0.1);
    engine.host_mut().tap_tile("shrike_fakeapp");

    // The first tick presents a frame; the app draws it as a video layer of
    // its own (not part of the screen picture).
    engine.tick(0.1);
    let img = crate::video::image_id("srk-fake");
    let (w, h, serial, video) = glass_image(&engine).expect("frame uploaded");
    assert_eq!((w, h), (4, 2));
    assert!(video, "its own picture, like a video layer");
    {
        let glass = engine.phone_glass();
        let g = glass.lock().unwrap();
        assert!(g.cmds.iter().any(|c| matches!(c, ui::DrawCmd::Image { id, x, y, w, h, .. }
            if *id == img && *x == 0.0 && *y == 0.0 && *w == 690.0 && *h == 431.0)));
        let image = g.images.iter().find(|i| i.id == img).unwrap();
        assert_eq!(image.rgba[0], 1, "the tick's frame");
        assert_eq!(image.rgba[1..4], [0x80, 0xff, 0xff]);
    }

    // The next tick presents different pixels: uploaded again.
    engine.tick(0.1);
    let (_, _, serial2, _) = glass_image(&engine).unwrap();
    assert!(serial2 > serial, "a changed frame is uploaded again");

    // A tick that presented the same pixels would not bump it: the frame is
    // compared byte for byte, and a tick without a tick of the module
    // presents nothing.
    engine.phone_close_app();
    engine.tick(0.1);
    let (_, _, serial3, _) = glass_image(&engine).unwrap();
    assert_eq!(serial3, serial2, "nothing presented, nothing uploaded");
}

#[test]
fn srk_module_reads_held_keys_through_its_input_permission() {
    let mut engine = Engine::new(TestHost::new());
    let rec = Rc::new(RefCell::new(Rec::default()));
    engine.register_srk_module(Box::new(fake(
        vec![SrkPermission::Tick, SrkPermission::Input],
        &rec,
    )));
    engine.load_extension("srk-test", APP_SCRIPT).unwrap();
    engine
        .host_mut()
        .set_phone(true, [0.775, 0.445, 0.175, 0.485]);
    engine.tick(0.1);
    engine.host_mut().tap_tile("shrike_fakeapp");
    engine.tick(0.1);
    assert_eq!(rec.borrow().keys, Vec::<u32>::new());

    // Keys held down: the module sees them on its next tick.
    engine.phone_raw_keys(&[0x26]);
    engine.phone_held_keys(&[0x26, 0x57]);
    engine.tick(0.1);
    assert_eq!(rec.borrow().keys, vec![0x26, 0x57]);

    // Off the screen: Core holds no keys for anyone.
    engine.phone_close_app();
    engine.phone_held_keys(&[0x26]);
    assert!(engine.phone.held_keys().is_empty());
}

#[test]
fn srk_log_lines_are_prefixed_with_the_module_id() {
    let mut engine = Engine::new(TestHost::new());
    let rec = Rc::new(RefCell::new(Rec::default()));
    engine.register_srk_module(Box::new(fake(vec![SrkPermission::Log], &rec)));
    engine
        .load_extension("srk-test", r#"shrike.srk.fake.log();"#)
        .unwrap();
    engine.tick(0.1);
    let events = engine.take_events().join("\n");
    assert!(events.contains("srk: fake: hello from module"), "{events}");
}

#[test]
fn srk_sound_permission_is_refused_unless_declared_and_otherwise_reaches_the_phone_audio() {
    let mut engine = Engine::new(TestHost::new());
    let rec = Rc::new(RefCell::new(Rec::default()));
    engine.register_srk_module(Box::new(fake(vec![SrkPermission::Log], &rec)));
    engine
        .load_extension("srk-test", r#"shrike.log("sound: " + JSON.stringify(shrike.srk.fake.sound()));"#)
        .unwrap();
    engine.tick(0.1);
    let events = engine.take_events().join("\n");
    assert!(events.contains("srk: module fake: sound permission refused"), "{events}");
    assert!(events.contains("sound: \"None\""), "nothing of the audio is handed over: {events}");

    let mut engine = Engine::new(TestHost::new());
    engine.register_srk_module(Box::new(fake(vec![SrkPermission::Sound], &rec)));
    engine
        .load_extension("srk-test", r#"shrike.log("sound: " + JSON.stringify(shrike.srk.fake.sound()));"#)
        .unwrap();
    engine.tick(0.1);
    let events = engine.take_events().join("\n");
    assert!(
        events.contains("sound: \"Some((false, 0.0, 0.0))\""),
        "with `sound` the module reads the phone's audio: {events}"
    );
}

#[test]
fn srk_refusal_raises_a_toast_that_stays_at_least_ten_seconds() {
    let mut engine = Engine::new(TestHost::new());
    set_viewport(&engine);
    // A modules folder with one module whose manifest is broken.
    let dir = std::env::temp_dir().join(format!("shrike-srk-modules-{}", std::process::id()));
    let bad = dir.join("evil");
    std::fs::create_dir_all(&bad).unwrap();
    std::fs::write(bad.join("srk.json"), "{ not a manifest").unwrap();
    assert_eq!(engine.load_srk_modules(&dir), 0);
    let events = engine.take_events().join("\n");
    assert!(
        events.contains("srk: module evil refused: srk.json is not valid JSON"),
        "{events}"
    );

    // The toast is up, and it stays up for at least ten seconds.
    engine.tick(0.1);
    let toast = frame_toast(&engine).expect("refusal toast on screen");
    assert!(toast.starts_with("SRK refused: evil"), "{toast}");
    let t = engine.toast.as_ref().unwrap();
    assert!(t.until - t.start >= 10.0, "lasts {} s", t.until - t.start);
    for _ in 0..98 {
        engine.tick(0.1);
    }
    assert!(frame_toast(&engine).is_some(), "still on screen after 9.9 s");
    engine.tick(0.2);
    assert!(frame_toast(&engine).is_none(), "gone after 10 s");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The shipped DOOM module: audited, loaded from the package's `modules/`
/// folder and driven through the C ABI, with the real Freedoom WAD.
#[test]
fn the_shipped_doom_module_is_audited_loaded_from_modules_and_runs() {
    use crate::srk::json_string;
    use crate::srk::manifest;

    let pkg = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packages/shrike");
    let folder = pkg.join("modules/doom");
    if !folder.join("srk.json").is_file() {
        eprintln!(
            "skipped: {} is not packed (node modules/doom/pack.mjs)",
            folder.display()
        );
        return;
    }
    let wad = pkg.join("textures/media/doom/freedoom1.wad");
    if !wad.is_file() {
        eprintln!("skipped: {} is missing", wad.display());
        return;
    }

    // The owner pins the module in shrike.ini: here, the manifest's own hash.
    let text = std::fs::read_to_string(folder.join("srk.json")).unwrap();
    let m = manifest::parse_manifest(&text, "doom").unwrap();
    let allowed = vec![(
        m.id.clone(),
        m.sha256.clone().expect("the packed manifest pins the DLL's hash"),
    )];
    // The packed manifest carries its metadata too.
    assert_eq!(m.version.as_deref(), Some("0.1.0"));
    assert_eq!(m.author.as_deref(), Some("chencu5958"));
    assert_eq!(m.repo.as_deref(), Some("https://github.com/chencu5958/Shrike"));
    assert!(m.description.is_some());
    assert_eq!(m.byline(), ", v0.1.0, by chencu5958");

    // No pin: refused before anything is loaded.
    let err = manifest::audit(&folder, &[]).err().expect("unpinned is refused");
    assert!(err.contains("not allowed by shrike.ini"), "{err}");
    // A tampered DLL: refused on its hash.
    let wrong = vec![(m.id.clone(), "0000000000000000".to_string())];
    assert!(manifest::audit(&folder, &wrong).is_err());

    // The audit passes and the DLL loads; it declares what the manifest says.
    let audit = manifest::audit(&folder, &allowed).expect("the shipped DLL passes the audit");
    let module = crate::srk::DllModule::load(&audit).expect("the DLL loads");
    assert_eq!(module.id(), "doom");
    assert_eq!(module.functions(), ["start", "frame", "state"]);

    // Drive it the way Core does: an app screen that draws the module's
    // frame, the registry ticking the module while that screen is up.
    let mut engine = Engine::new(TestHost::new());
    assert!(engine.srk.with(|reg| reg.register(Box::new(module))).unwrap());
    let script = format!(
        r#"
        shrike.phone.app("doom", "DOOM", function (w, h, taps) {{
          shrike.ui.rect(0, 0, w, h, 0, 0, 0, 1, 0);
          shrike.srk.doom.frame(0, 0, 690, 431);
        }});
        shrike.log("start: " + JSON.stringify(shrike.srk.doom.start({})));
        "#,
        json_string(&wad.to_string_lossy())
    );
    engine.load_extension("doom-test", &script).unwrap();
    engine
        .host_mut()
        .set_phone(true, [0.775, 0.445, 0.175, 0.485]);
    engine.tick(0.1);
    engine.host_mut().tap_tile("shrike_doom");
    // One second at 60 fps: about 35 engine ticks, each presenting a frame.
    for _ in 0..60 {
        engine.tick(1.0 / 60.0);
    }
    let events = engine.take_events().join("\n");
    assert!(events.contains("start: \"\""), "the WAD loaded: {events}");

    let img = crate::video::image_id("srk-doom");
    let glass = engine.phone_glass();
    let g = glass.lock().unwrap();
    let image = g
        .images
        .iter()
        .find(|i| i.id == img)
        .expect("the module's frame was uploaded to the display");
    assert_eq!((image.width, image.height), (320, 200));
    assert!(image.video, "its own picture, like a video layer");
    assert!(
        g.cmds.iter().any(|c| matches!(c, ui::DrawCmd::Image { id, .. } if *id == img)),
        "the app drew it"
    );
}

#[test]
fn a_module_that_reads_held_keys_makes_its_app_take_every_keyboard_key() {
    let mut engine = Engine::new(TestHost::new());
    let rec = Rc::new(RefCell::new(Rec::default()));
    engine.register_srk_module(Box::new(fake(
        vec![SrkPermission::Input, SrkPermission::Screen],
        &rec,
    )));
    engine.load_extension("srk-test", APP_SCRIPT).unwrap();
    engine.tick(0.1);
    engine.host_mut().tap_tile("shrike_fakeapp");
    engine.tick(0.1);
    assert_eq!(engine.phone_active().as_deref(), Some("fakeapp"));
    let (all, _) = engine.phone_keys_taken();
    assert!(all, "the module declared input: every keyboard key is the app's");
    // Without `input` only the app's own navigation keys are taken.
    let mut engine = Engine::new(TestHost::new());
    let rec = Rc::new(RefCell::new(Rec::default()));
    engine.register_srk_module(Box::new(fake(vec![SrkPermission::Screen], &rec)));
    engine.load_extension("srk-test", APP_SCRIPT).unwrap();
    engine.tick(0.1);
    engine.host_mut().tap_tile("shrike_fakeapp");
    engine.tick(0.1);
    let (all, keys) = engine.phone_keys_taken();
    assert!(!all);
    assert_eq!(keys, vec![0x0D, 0x25, 0x26, 0x27, 0x28]);
}

#[test]
fn a_module_folder_change_is_reloaded_in_place_while_the_game_runs() {
    let root = std::env::temp_dir().join(format!("shrike-srk-hot-reload-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let ext = root.join("extensions");
    let modules = root.join("modules");
    std::fs::create_dir_all(&ext).unwrap();
    std::fs::create_dir_all(&modules).unwrap();
    write_package(&ext, "probe", r#"shrike.log("probe");"#);
    let mut engine = Engine::new(TestHost::new());
    assert_eq!(engine.load_extensions_dir(&ext), 1);
    engine.tick(0.1);
    let start = engine.take_events().join("\n");
    assert!(!start.contains("modules changed on disk"), "{start}");

    // A module folder appears while the game runs: the watcher (its own
    // thread) sees it and the tick reloads the modules — the folder is
    // refused (no manifest), the reload itself ran and the extensions were
    // not reloaded with it.
    std::thread::sleep(std::time::Duration::from_millis(30));
    let late = modules.join("late");
    std::fs::create_dir_all(&late).unwrap();
    std::fs::write(late.join("srk.json"), "{}").unwrap();
    let mut all = String::new();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while std::time::Instant::now() < deadline && !all.contains("srk: modules changed on disk - reloading") {
        engine.tick(0.5);
        all.push_str(&engine.take_events().join("\n"));
        all.push('\n');
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(all.contains("srk: modules changed on disk - reloading"), "{all}");
    assert!(all.contains("srk: module late refused"), "{all}");
    assert!(!all.contains("extensions changed on disk"), "{all}");
    let _ = std::fs::remove_dir_all(&root);
}
