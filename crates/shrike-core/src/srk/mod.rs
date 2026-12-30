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
}

impl SrkPermission {
    pub fn name(self) -> &'static str {
        match self {
            Self::Screen => "screen",
            Self::Input => "input",
            Self::Tick => "tick",
            Self::Log => "log",
            Self::Sound => "sound",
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
                reply: Vec::new(),
            };
            module.tick(dt, &mut ctx);
        }
    }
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
