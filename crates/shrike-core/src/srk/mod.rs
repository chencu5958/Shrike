//! SRK modules: native capabilities that are not Core itself (a game engine,
//! a device, ...). Core knows nothing about what a module does.
//!
//! A module is a PE DLL in the package's `modules/<id>/` folder: Core loads
//! it itself, audits it and refuses what it does not trust. It declares the
//! permissions it needs and the JavaScript functions it exposes; Core
//! exposes those to extensions as `shrike.srk.<id>.<fn>` — that namespace
//! and nothing else — and checks every use against the declared
//! permissions. A module cannot reach Core's own state: the only things it
//! gets are the services on [`SrkContext`], each one gated by a permission.
//!
//! * [`manifest`] — the module folder's `srk.json`, the package owner's
//!   allowlist (`shrike.ini`) and the audit that ties them together.
//! * [`pe`] — the static check on the DLL itself, before Windows maps it.
//! * [`dll`] — [`DllModule`]: a loaded DLL and the instance Core talks to.
//! * [`ffi`] — the host table a DLL calls into.
//!
//! This file is the contract itself: permissions, the module trait, the
//! registry and the services Core gives a module.

pub mod dll;
pub mod ffi;
pub mod manifest;
pub mod pe;

pub use dll::DllModule;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use crate::phone::PhoneShared;
use crate::ui::{Color, SharedUi};

/// What a module may ask Core for. A module gets only the permissions it
/// declared; everything else is refused (and logged once per permission).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SrkPermission {
    /// Present frames and draw them on the phone display (as a video layer:
    /// uploaded only when the pixels changed).
    Screen,
    /// Read which keys are held down right now.
    Input,
    /// Be ticked every tick while its app's screen is the active one.
    Tick,
    /// Write lines to the log.
    Log,
    /// Take over the phone's audio: open a sound, control it, read its state.
    Sound,
    /// The game's native surface: call any native the loaded build has (the
    /// game table's `native` / `native_hash`).
    Native,
}

impl SrkPermission {
    pub fn name(self) -> &'static str {
        match self {
            Self::Screen => "screen",
            Self::Input => "input",
            Self::Tick => "tick",
            Self::Log => "log",
            Self::Sound => "sound",
            Self::Native => "native",
        }
    }

    /// The permission a manifest name (`"screen"`, ...) stands for.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "screen" => Some(Self::Screen),
            "input" => Some(Self::Input),
            "tick" => Some(Self::Tick),
            "log" => Some(Self::Log),
            "sound" => Some(Self::Sound),
            "native" => Some(Self::Native),
            _ => None,
        }
    }

    /// The `srk_abi::SRK_PERM_*` bit.
    pub fn bit(self) -> u32 {
        match self {
            Self::Screen => srk_abi::SRK_PERM_SCREEN,
            Self::Input => srk_abi::SRK_PERM_INPUT,
            Self::Tick => srk_abi::SRK_PERM_TICK,
            Self::Log => srk_abi::SRK_PERM_LOG,
            Self::Sound => srk_abi::SRK_PERM_SOUND,
            Self::Native => srk_abi::SRK_PERM_NATIVE,
        }
    }

    /// The permission for one `srk_abi::SRK_PERM_*` bit (`None` for any
    /// other bit).
    pub fn from_bit(bit: u32) -> Option<Self> {
        [
            Self::Screen,
            Self::Input,
            Self::Tick,
            Self::Log,
            Self::Sound,
            Self::Native,
        ]
        .into_iter()
        .find(|p| p.bit() == bit)
    }
}

/// What `sound_control` can do to the phone's sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SoundOp {
    Pause,
    Resume,
    Toggle,
    Stop,
    Close,
}

/// A module's frame: the pixels it presented and how far the display has
/// uploaded them.
#[derive(Default)]
pub struct SrkFrame {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
    /// Bumped whenever `pixels` changed.
    pub serial: u64,
    /// The `serial` the display's image was last uploaded from.
    pub uploaded: u64,
}

/// One registered module, its frame and the image id the frame is drawn as.
pub struct SrkEntry {
    pub module: Box<dyn SrkModule>,
    pub frame: SrkFrame,
    /// `crate::video::image_id("srk-<id>")`: never collides with a video's.
    pub image: u64,
}

/// A native capability registered with Core. Everything a module can do goes
/// through the [`SrkContext`] Core hands it; the functions here are the only
/// things extensions can call.
pub trait SrkModule {
    /// The id: the JS namespace is `shrike.srk.<id>`, the image id and the
    /// log prefix follow it. Must be stable and unique.
    fn id(&self) -> &str;

    /// The phone app id (`shrike.phone.app(<app>, ...)`) whose screen owns
    /// this module: Core ticks it only while that screen is the active one.
    fn app(&self) -> &str;

    /// What the module may use. Core refuses everything else.
    fn permissions(&self) -> &[SrkPermission];

    /// The JavaScript functions the module exposes under `shrike.srk.<id>`.
    fn functions(&self) -> &[String];

    /// One JavaScript call. `args` is the JSON array the shim passed (the
    /// module parses it); the return value is a JSON value, or "" for none.
    fn call(&mut self, func: &str, args: &str, ctx: &mut SrkContext<'_>) -> String;

    /// Per-tick, only while [`Self::app`]'s screen is the active one and the
    /// game's pause menu is closed (needs [`SrkPermission::Tick`]).
    fn tick(&mut self, _dt: f64, _ctx: &mut SrkContext<'_>) {}

    /// The SHA-256 of the DLL this module was loaded from (`None` for a
    /// module that is not a DLL).
    fn sha256(&self) -> Option<&str> {
        None
    }
}

/// The registered modules, shared between the tick side (`Engine`) and the
/// JS bindings (`__shrike_srk_*`).
pub type SrkShared = Arc<Mutex<SrkRegistry>>;

/// Every module registered with Core, in registration order.
#[derive(Default)]
pub struct SrkRegistry {
    entries: Vec<SrkEntry>,
}

impl SrkRegistry {
    pub fn new_shared() -> SrkShared {
        Arc::new(Mutex::new(Self::default()))
    }

    /// Add a module. False (and nothing added) when its id is empty or
    /// already taken.
    pub fn register(&mut self, module: Box<dyn SrkModule>) -> bool {
        let id = module.id();
        if id.is_empty() || self.entries.iter().any(|e| e.module.id() == id) {
            return false;
        }
        let image = crate::video::image_id(&format!("srk-{id}"));
        self.entries.push(SrkEntry {
            module,
            frame: SrkFrame::default(),
            image,
        });
        true
    }

    pub fn ids(&self) -> Vec<String> {
        self.entries.iter().map(|e| e.module.id().to_string()).collect()
    }

    /// The SHA-256 of the loaded module `id`, when it was loaded from a DLL.
    pub fn loaded_sha(&self, id: &str) -> Option<String> {
        self.entries
            .iter()
            .find(|e| e.module.id() == id)
            .and_then(|e| e.module.sha256())
            .map(str::to_string)
    }

    /// True when the module whose app screen is `app` may read held keys
    /// (`input` permission): its app takes every keyboard key.
    pub fn app_reads_input(&self, app: &str) -> bool {
        self.entries.iter().any(|e| {
            e.module.app() == app && e.module.permissions().contains(&SrkPermission::Input)
        })
    }

    /// The JSON the shim builds `shrike.srk` from: every module id and the
    /// functions it exposes.
    pub fn manifest_json(&self) -> String {
        let mut out = String::from("[");
        for (i, e) in self.entries.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str("{\"id\":");
            out.push_str(&json_string(e.module.id()));
            out.push_str(",\"functions\":[");
            for (j, f) in e.module.functions().iter().enumerate() {
                if j > 0 {
                    out.push(',');
                }
                out.push_str(&json_string(f));
            }
            out.push_str("]}");
        }
        out.push(']');
        out
    }

    /// Call one of module `id`'s functions. Refused (and logged) when the
    /// module does not exist or does not expose `func`.
    pub fn call(
        &mut self,
        id: &str,
        func: &str,
        args: &str,
        phone: &Arc<PhoneShared>,
        ui: &SharedUi,
        assets: Option<(PathBuf, String)>,
        now: f64,
        paused: bool,
        game: Option<&mut dyn crate::api::GameOps>,
        logs: &mut Vec<String>,
    ) -> String {
        let Some(entry) = self.entries.iter_mut().find(|e| e.module.id() == id) else {
            return String::new();
        };
        if !entry.module.functions().iter().any(|f| f == func) {
            logs.push(format!(
                "module {id}: `{func}` is not one of its functions ({:?})",
                entry.module.functions()
            ));
            return String::new();
        }
        let perms = entry.module.permissions().to_vec();
        let id = entry.module.id().to_string();
        let SrkEntry {
            module, frame, ..
        } = entry;
        let mut ctx = SrkContext {
            phone,
            ui,
            frame,
            id: &id,
            allowed: &perms,
            logs,
            refused: Vec::new(),
            assets,
            now,
            paused,
            game: game_ptr(game),
            reply: Vec::new(),
        };
        module.call(func, args, &mut ctx)
    }

    /// Tick every module whose app screen is the active one. Returns the log
    /// lines the modules wrote.
    pub fn tick(
        &mut self,
        dt: f64,
        active_app: Option<&str>,
        paused: bool,
        phone: &Arc<PhoneShared>,
        ui: &SharedUi,
        now: f64,
        mut game: Option<&mut dyn crate::api::GameOps>,
        logs: &mut Vec<String>,
    ) {
        for entry in self.entries.iter_mut() {
            let perms = entry.module.permissions().to_vec();
            if !perms.contains(&SrkPermission::Tick) || paused {
                continue;
            }
            if active_app != Some(entry.module.app()) {
                continue;
            }
            let id = entry.module.id().to_string();
            let SrkEntry { module, frame, .. } = entry;
            // Reborrow the game reference for this module's context.
            let game = match game.as_mut() {
                Some(g) => Some(&mut **g),
                None => None,
            };
            let mut ctx = SrkContext {
                phone,
                ui,
                frame,
                id: &id,
                allowed: &perms,
                logs,
                refused: Vec::new(),
                assets: None,
                now,
                paused,
                game: game_ptr(game),
                reply: Vec::new(),
            };
            module.tick(dt, &mut ctx);
        }
    }
}

/// The game operations as a raw pointer for the context: only dereferenced
/// while the call that set it runs (the borrow outlives the context).
fn game_ptr<'a, 'b>(
    game: Option<&'a mut (dyn crate::api::GameOps + 'b)>,
) -> Option<*mut (dyn crate::api::GameOps + 'static)> {
    // SAFETY: the lifetimes are erased only; the pointer is used within the
    // call that holds the original `&mut`.
    game.map(|g| unsafe {
        std::mem::transmute::<
            &'a mut (dyn crate::api::GameOps + 'b),
            *mut (dyn crate::api::GameOps + 'static),
        >(g)
    })
}

/// The services Core gives a module, each gated by a permission. A module
/// holds no reference to Core's state: this is all it sees.
pub struct SrkContext<'a> {
    pub(crate) phone: &'a Arc<PhoneShared>,
    pub(crate) ui: &'a SharedUi,
    pub(crate) frame: &'a mut SrkFrame,
    pub(crate) id: &'a str,
    pub(crate) allowed: &'a [SrkPermission],
    pub(crate) logs: &'a mut Vec<String>,
    /// Permissions already refused in this context (logged once each).
    refused: Vec<SrkPermission>,
    /// `(extensions folder, running extension)`: where `resolve_asset` looks
    /// for a file. `None` on the tick side (only calls have a caller).
    pub(crate) assets: Option<(PathBuf, String)>,
    pub(crate) now: f64,
    pub(crate) paused: bool,
    /// The game's native surface of the call in progress (`None` when the
    /// host has none); every use is gated by [`SrkPermission::Native`]. A
    /// raw pointer because it is only dereferenced while the call that set
    /// it runs.
    pub(crate) game: Option<*mut (dyn crate::api::GameOps + 'static)>,
    /// The last string handed to a module (NUL-terminated): `resolve_asset`'s
    /// path or `active_app`'s id. Valid until the next one.
    reply: Vec<u8>,
}

impl<'a> SrkContext<'a> {
    /// A context outside the engine, for a module's own tests: the same
    /// services against a fresh phone display and overlay frame.
    pub fn for_test(
        phone: &'a Arc<PhoneShared>,
        ui: &'a SharedUi,
        frame: &'a mut SrkFrame,
        id: &'a str,
        allowed: &'a [SrkPermission],
        logs: &'a mut Vec<String>,
    ) -> Self {
        Self {
            phone,
            ui,
            frame,
            id,
            allowed,
            logs,
            refused: Vec::new(),
            assets: None,
            now: 0.0,
            paused: false,
            game: None,
            reply: Vec::new(),
        }
    }

    /// Give a test context an asset scope (`resolve_asset` looks in `root`,
    /// the package's `extensions/` folder, for `cur_ext`'s files).
    pub fn set_assets(&mut self, root: PathBuf, cur_ext: &str) {
        self.assets = Some((root, cur_ext.to_string()));
    }

    /// True when the module declared `p`.
    pub fn allowed(&self, p: SrkPermission) -> bool {
        self.allowed.contains(&p)
    }

    fn refuse(&mut self, p: SrkPermission) {
        if !self.refused.contains(&p) {
            self.refused.push(p);
            self.logs.push(format!(
                "module {}: {} permission refused ({})",
                self.id,
                p.name(),
                self.permissions_text()
            ));
        }
    }

    fn permissions_text(&self) -> String {
        let names: Vec<&str> = self.allowed.iter().map(|p| p.name()).collect();
        format!("declared: [{}]", names.join(", "))
    }

    /// Write a line to the log (needs [`SrkPermission::Log`]).
    pub fn log(&mut self, msg: &str) {
        if !self.allowed(SrkPermission::Log) {
            self.refuse(SrkPermission::Log);
            return;
        }
        self.logs.push(format!("{}: {msg}", self.id));
    }

    /// Resolve `file` like every other asset-taking API: the caller's
    /// `assets/` folder, the extensions folder, the package's `assets/`, then
    /// `textures/media/`. An absolute path is taken as it is.
    pub fn resolve_asset(&self, file: &str) -> Option<PathBuf> {
        // An absolute path to an existing file needs no asset scope.
        let path = std::path::Path::new(file);
        if path.is_absolute() && path.is_file() {
            return Some(path.to_path_buf());
        }
        let (root, cur_ext) = self.assets.as_ref()?;
        crate::ext::resolve_asset_in(root, cur_ext, file)
    }

    /// A NUL-terminated copy of `text` for a host function to hand back to
    /// the module; valid until the next call.
    pub(crate) fn reply_ptr(&mut self, text: &str) -> *const u8 {
        self.reply.clear();
        self.reply.extend_from_slice(text.as_bytes());
        self.reply.push(0);
        self.reply.as_ptr()
    }

    /// Open the audio file `file` (resolved like any other asset) under `id`
    /// and start playing it: its length in seconds (needs
    /// [`SrkPermission::Sound`]). `None` when refused, not found, not
    /// decodable or there is no output device. The module has its own track
    /// (mixed with the extensions' audio): opening another sound replaces the
    /// one this module played, not anyone else's.
    pub fn sound_open(&mut self, id: &str, file: &str) -> Option<f64> {
        if !self.allowed(SrkPermission::Sound) {
            self.refuse(SrkPermission::Sound);
            return None;
        }
        let path = self.resolve_asset(file)?;
        self.phone.audio_for(&self.sound_owner()).open(id, &path)
    }

    /// The module's own audio track key (`srk:<module id>`).
    fn sound_owner(&self) -> String {
        format!("srk:{}", self.id)
    }

    /// Pause / resume / toggle / stop / close the phone's sound (needs
    /// [`SrkPermission::Sound`]). False when refused.
    pub fn sound_control(&mut self, op: SoundOp) -> bool {
        if !self.allowed(SrkPermission::Sound) {
            self.refuse(SrkPermission::Sound);
            return false;
        }
        let audio = self.phone.audio_for(&self.sound_owner());
        match op {
            SoundOp::Pause => audio.pause(),
            SoundOp::Resume => audio.resume(),
            SoundOp::Toggle => audio.toggle(),
            SoundOp::Stop => audio.stop(),
            SoundOp::Close => audio.close(),
        }
        true
    }

    /// `(playing, position seconds, duration seconds)` of the phone's sound
    /// (needs [`SrkPermission::Sound`]); `None` when refused.
    pub fn sound_state(&mut self) -> Option<(bool, f64, f64)> {
        if !self.allowed(SrkPermission::Sound) {
            self.refuse(SrkPermission::Sound);
            return None;
        }
        Some(self.phone.audio_for(&self.sound_owner()).state())
    }

    /// The game's native surface of this call (needs [`SrkPermission::Native`]):
    /// the game handle, or the `srk_abi::SRK_NATIVE_*` code to hand back.
    fn native_game(&mut self) -> Result<&mut dyn crate::api::GameOps, i32> {
        if !self.allowed(SrkPermission::Native) {
            self.refuse(SrkPermission::Native);
            return Err(srk_abi::SRK_NATIVE_REFUSED);
        }
        match self.game {
            Some(p) => Ok(unsafe { &mut *p }),
            None => Err(srk_abi::SRK_NATIVE_UNAVAILABLE),
        }
    }

    /// Call a game native by hash (needs [`SrkPermission::Native`]): `args`
    /// are the 64-bit argument slots (the game's script stack cells),
    /// `returns` receives the return slots. Returns a `srk_abi::SRK_NATIVE_*`
    /// code.
    pub fn game_native(&mut self, hash: u64, args: &[u64], returns: &mut [u64]) -> i32 {
        let game = match self.native_game() {
            Ok(game) => game,
            Err(code) => return code,
        };
        if hash == 0 || args.len() > srk_abi::SRK_NATIVE_MAX_ARGS as usize {
            return srk_abi::SRK_NATIVE_INVALID;
        }
        game.native(hash, args, returns)
    }

    /// The hash of the game native called `name` in the loaded build's native
    /// map (needs [`SrkPermission::Native`]).
    pub fn game_native_hash(&mut self, name: &str) -> Option<u64> {
        self.native_game().ok()?.native_hash(name)
    }

    /// The module's id.
    pub fn id(&self) -> &str {
        self.id
    }

    /// The game clock (`Engine::now`), seconds.
    pub fn now(&self) -> f64 {
        self.now
    }

    /// True while the game's pause menu is open.
    pub fn paused(&self) -> bool {
        self.paused
    }

    /// The app whose screen is up (`None`: the phone home).
    pub fn active_app(&self) -> Option<String> {
        self.phone.active()
    }

    /// The keys held down right now (Win32 VK codes), ascending (needs
    /// [`SrkPermission::Input`]).
    pub fn held_keys(&mut self) -> Vec<u32> {
        if !self.allowed(SrkPermission::Input) {
            self.refuse(SrkPermission::Input);
            return Vec::new();
        }
        self.phone.held_keys()
    }

    /// Present the latest frame (RGBA, `w * h * 4`, straight alpha) to the
    /// display. Nothing is uploaded here: [`Self::draw`] does that, and only
    /// when the pixels changed (needs [`SrkPermission::Screen`]).
    pub fn present(&mut self, w: u32, h: u32, rgba: &[u8]) -> bool {
        if !self.allowed(SrkPermission::Screen) {
            self.refuse(SrkPermission::Screen);
            return false;
        }
        if w == 0 || h == 0 || rgba.len() != (w as usize) * (h as usize) * 4 {
            return false;
        }
        if self.frame.width == w && self.frame.height == h && self.frame.pixels == rgba {
            return true;
        }
        self.frame.width = w;
        self.frame.height = h;
        self.frame.pixels.clear();
        self.frame.pixels.extend_from_slice(rgba);
        self.frame.serial = self.frame.serial.wrapping_add(1);
        true
    }

    /// Draw the presented frame at `(x, y, w, h)` like a video frame: as a
    /// video layer of its own, uploaded only when the pixels changed (needs
    /// [`SrkPermission::Screen`]). Does nothing before the first present.
    pub fn draw(&mut self, x: f32, y: f32, w: f32, h: f32, alpha: f32) -> bool {
        if !self.allowed(SrkPermission::Screen) {
            self.refuse(SrkPermission::Screen);
            return false;
        }
        if self.frame.pixels.is_empty() {
            return false;
        }
        let target = if self.phone.is_drawing() {
            self.phone.glass_frame()
        } else {
            self.ui.clone()
        };
        let image = crate::video::image_id(&format!("srk-{}", self.id));
        if self.frame.serial != self.frame.uploaded {
            {
                let mut f = target.lock().unwrap_or_else(|e| e.into_inner());
                f.upload_video_image(
                    image,
                    self.frame.width,
                    self.frame.height,
                    self.frame.pixels.clone(),
                );
            }
            self.frame.uploaded = self.frame.serial;
        }
        let mut f = target.lock().unwrap_or_else(|e| e.into_inner());
        f.image(image, x, y, w, h, Color::rgba(alpha, alpha, alpha, alpha));
        true
    }

    /// The presented frame's size (`(0, 0)` before the first present).
    pub fn frame_size(&self) -> (u32, u32) {
        (self.frame.width, self.frame.height)
    }

    /// The presented frame's pixels (RGBA, `w * h * 4`).
    pub fn frame_pixels(&self) -> &[u8] {
        &self.frame.pixels
    }

    /// The frame counter (`present` bumps it when the pixels changed).
    pub fn frame_gen(&self) -> u64 {
        self.frame.serial
    }

    /// The frame counter the display's image was last uploaded from.
    pub fn frame_uploaded(&self) -> u64 {
        self.frame.uploaded
    }
}

/// A JSON string literal.
pub fn json_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::GameOps;
    use std::ffi::c_void;

    /// A game that answers native calls: the sum of the arguments + 1 in the
    /// first return slot and `0xBEEF` in the second; `0xDEAD` is unknown.
    #[derive(Default)]
    struct FakeGame {
        calls: Vec<(u64, Vec<u64>)>,
        names: Vec<String>,
    }

    impl GameOps for FakeGame {
        fn native(&mut self, hash: u64, args: &[u64], returns: &mut [u64]) -> i32 {
            self.calls.push((hash, args.to_vec()));
            if hash == 0xDEAD {
                return srk_abi::SRK_NATIVE_NOT_FOUND;
            }
            returns[0] = args.iter().sum::<u64>() + 1;
            returns[1] = 0xBEEF;
            srk_abi::SRK_NATIVE_OK
        }
        fn native_hash(&mut self, name: &str) -> Option<u64> {
            self.names.push(name.to_string());
            (name == "PLAYER::GET_PLAYER_PED").then_some(0x2DFE_46C8_D8A0_DAA1)
        }
    }

    fn context<'a>(
        phone: &'a Arc<PhoneShared>,
        ui: &'a SharedUi,
        frame: &'a mut SrkFrame,
        allowed: &'a [SrkPermission],
        logs: &'a mut Vec<String>,
        game: Option<&'a mut FakeGame>,
    ) -> SrkContext<'a> {
        let mut ctx = SrkContext::for_test(phone, ui, frame, "m", allowed, logs);
        ctx.game = game_ptr(game.map(|g| g as &mut dyn GameOps));
        ctx
    }

    #[test]
    fn a_native_call_reaches_the_game_and_comes_back_with_the_slots() {
        let phone = Arc::new(PhoneShared::new());
        let ui = crate::ui::shared();
        let mut frame = SrkFrame::default();
        let mut logs = Vec::new();
        let mut game = FakeGame::default();
        let allowed = [SrkPermission::Native];
        let mut ctx = context(&phone, &ui, &mut frame, &allowed, &mut logs, Some(&mut game));
        let mut returns = [9u64; 4];
        assert_eq!(
            ctx.game_native(0x1234, &[1, 2, 3], &mut returns),
            srk_abi::SRK_NATIVE_OK
        );
        assert_eq!(returns, [7, 0xBEEF, 9, 9]);
        assert_eq!(
            ctx.game_native_hash("PLAYER::GET_PLAYER_PED"),
            Some(0x2DFE_46C8_D8A0_DAA1)
        );
        assert_eq!(ctx.game_native_hash("NOPE::NOPE"), None);
        drop(ctx);
        assert_eq!(game.calls, vec![(0x1234, vec![1, 2, 3])]);
        assert_eq!(game.names, ["PLAYER::GET_PLAYER_PED", "NOPE::NOPE"]);
        assert!(logs.is_empty(), "{logs:?}");
    }

    #[test]
    fn a_native_call_without_the_permission_is_refused_once_and_never_reaches_the_game() {
        let phone = Arc::new(PhoneShared::new());
        let ui = crate::ui::shared();
        let mut frame = SrkFrame::default();
        let mut logs = Vec::new();
        let mut game = FakeGame::default();
        // Any other permission leaves the native surface closed.
        let allowed = [SrkPermission::Log];
        let mut ctx = context(&phone, &ui, &mut frame, &allowed, &mut logs, Some(&mut game));
        let mut returns = [0u64; 4];
        assert_eq!(
            ctx.game_native(0x1234, &[], &mut returns),
            srk_abi::SRK_NATIVE_REFUSED
        );
        assert_eq!(ctx.game_native_hash("PLAYER::GET_PLAYER_PED"), None);
        assert_eq!(
            ctx.game_native(0x1234, &[], &mut returns),
            srk_abi::SRK_NATIVE_REFUSED
        );
        drop(ctx);
        assert!(game.calls.is_empty() && game.names.is_empty());
        assert_eq!(logs.len(), 1, "{logs:?}");
        assert!(logs[0].contains("native permission refused"), "{logs:?}");
    }

    #[test]
    fn a_native_call_without_a_game_is_unavailable_and_a_zero_hash_is_invalid() {
        let phone = Arc::new(PhoneShared::new());
        let ui = crate::ui::shared();
        let mut frame = SrkFrame::default();
        let mut logs = Vec::new();
        let allowed = [SrkPermission::Native];
        let mut returns = [0u64; 4];
        {
            let mut ctx = context(&phone, &ui, &mut frame, &allowed, &mut logs, None);
            assert_eq!(
                ctx.game_native(0x1234, &[], &mut returns),
                srk_abi::SRK_NATIVE_UNAVAILABLE
            );
            assert_eq!(ctx.game_native_hash("PLAYER::GET_PLAYER_PED"), None);
        }
        let mut game = FakeGame::default();
        let mut ctx = context(&phone, &ui, &mut frame, &allowed, &mut logs, Some(&mut game));
        assert_eq!(
            ctx.game_native(0, &[], &mut returns),
            srk_abi::SRK_NATIVE_INVALID
        );
        let too_many = [0u64; srk_abi::SRK_NATIVE_MAX_ARGS as usize + 1];
        assert_eq!(
            ctx.game_native(0x1234, &too_many, &mut returns),
            srk_abi::SRK_NATIVE_INVALID
        );
        drop(ctx);
        assert!(game.calls.is_empty());
    }

    #[test]
    fn the_game_table_hands_native_calls_through_the_call_context() {
        let phone = Arc::new(PhoneShared::new());
        let ui = crate::ui::shared();
        let mut frame = SrkFrame::default();
        let mut logs = Vec::new();
        let mut game = FakeGame::default();
        let allowed = [SrkPermission::Native];
        let mut ctx = context(&phone, &ui, &mut frame, &allowed, &mut logs, Some(&mut game));
        let state = ffi::HostState::new();
        state.set(&mut ctx);
        let api = ffi::game_api(&state);
        let native = api.native.unwrap();
        let native_hash = api.native_hash.unwrap();
        let host = &state as *const ffi::HostState as *mut c_void;

        let name = "PLAYER::GET_PLAYER_PED";
        assert_eq!(
            native_hash(host, name.as_ptr(), name.len()),
            0x2DFE_46C8_D8A0_DAA1
        );
        let args = [5u64, 6];
        let mut returns = [9u64; 4];
        assert_eq!(
            native(host, 0x1234, args.as_ptr(), 2, returns.as_mut_ptr()),
            srk_abi::SRK_NATIVE_OK
        );
        assert_eq!(returns, [12, 0xBEEF, 0, 0]);
        // A null returns buffer is fine; the call still happens.
        assert_eq!(
            native(host, 0x1234, args.as_ptr(), 2, std::ptr::null_mut()),
            srk_abi::SRK_NATIVE_OK
        );
        // The game's own answer comes back and the slots are zeroed.
        assert_eq!(
            native(host, 0xDEAD, args.as_ptr(), 2, returns.as_mut_ptr()),
            srk_abi::SRK_NATIVE_NOT_FOUND
        );
        assert_eq!(returns, [0, 0, 0, 0]);
        // Bad arguments never reach the game.
        assert_eq!(
            native(host, 0x1234, std::ptr::null(), 1, returns.as_mut_ptr()),
            srk_abi::SRK_NATIVE_INVALID
        );
        assert_eq!(
            native(host, 0x1234, args.as_ptr(), 33, returns.as_mut_ptr()),
            srk_abi::SRK_NATIVE_INVALID
        );
        state.clear();
        drop(ctx);

        // No call in progress: unavailable, not a crash.
        assert_eq!(
            native(host, 0x1234, args.as_ptr(), 2, returns.as_mut_ptr()),
            srk_abi::SRK_NATIVE_UNAVAILABLE
        );
        assert_eq!(native_hash(host, name.as_ptr(), name.len()), 0);
        assert_eq!(native_hash(host, std::ptr::null(), 5), 0);
    }
}
