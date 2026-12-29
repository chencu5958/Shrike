//! Per-extension state that lives outside the QuickJS runtime: capability
//! grants (`shrike.ext.json` "background" / "bus"), the pause flag (the
//! game's pause menu is open) and the app data bus (`shrike.bus.*`).
//!
//! Nothing here is reachable from JavaScript without passing the permission
//! checks: an extension may only publish the bus keys its manifest lists and
//! only read keys it subscribes to (exact key or `prefix.*`). A value that is
//! never published simply does not exist on the bus.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// Largest JSON value a bus key accepts.
pub const BUS_VALUE_MAX: usize = 16 * 1024;
/// Undelivered bus events kept before the oldest are dropped.
pub const BUS_EVENTS_MAX: usize = 256;
/// Event log kept for the external bridge (`shrike_bus_poll`).
pub const BUS_LOG_MAX: usize = 256;
/// Topics the outside world (the host side) may write: its own prefix.
/// The `shrike_bus_*` bridge (the VISE adapter) uses `vise.`.
pub const EXTERNAL_WRITE_PREFIX: &str = "vise.";
/// Topics the outside world may read without any manifest declaring them:
/// Core's own state (`shrike.*`), the apps' published state (`music.*`) and
/// its own prefix (`vise.*`). Extensions can expose more with
/// `"bus": {"expose": [...]}` in their manifest.
pub const EXTERNAL_READ: &[&str] = &["shrike.*", "music.*", "vise.*"];

/// What an extension declared in its `shrike.ext.json`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExtCaps {
    /// `"background": ["audio"]`: its music keeps playing while the game's
    /// pause menu is open. The other background flags mean the same for
    /// video frames, its own ticks (and phone draw), and HTTP polling.
    pub bg_audio: bool,
    pub bg_video: bool,
    pub bg_tick: bool,
    pub bg_net: bool,
    /// `bus.publish`: the bus keys (exact) it may write and emit.
    pub publish: Vec<String>,
    /// `bus.subscribe`: patterns (exact key or `prefix.*`) it may read.
    pub subscribe: Vec<String>,
    /// `bus.expose`: patterns the outside world (the host side) may read as well.
    pub expose: Vec<String>,
}

impl ExtCaps {
    /// True when the extension's tick callbacks (and phone draw) keep running
    /// while the game's pause menu is open.
    pub fn runs_while_paused(&self) -> bool {
        self.bg_tick || self.bg_net
    }

    pub fn may_publish(&self, key: &str) -> bool {
        self.publish.iter().any(|k| k == key)
    }

    pub fn may_read(&self, key: &str) -> bool {
        self.publish.iter().any(|k| k == key)
            || self.subscribe.iter().any(|p| pattern_matches(p, key))
    }
}

/// `pattern` is a key or `prefix.*` (which matches `prefix.<anything>`).
pub fn pattern_matches(pattern: &str, key: &str) -> bool {
    if pattern == key {
        return true;
    }
    match pattern.strip_suffix(".*") {
        Some(prefix) => {
            key.len() > prefix.len()
                && key.starts_with(prefix)
                && key.as_bytes()[prefix.len()] == b'.'
        }
        None => false,
    }
}

#[derive(Clone)]
struct Slot {
    from: String,
    json: String,
    at: u64,
}

#[derive(Clone)]
struct Event {
    key: String,
    from: String,
    json: String,
    to: Vec<String>,
}

/// One line of the event log (every `emit`, for external pollers).
#[derive(Clone)]
struct Logged {
    seq: u64,
    key: String,
    from: String,
    json: String,
}

#[derive(Default)]
struct Bus {
    slots: HashMap<String, Slot>,
    events: Vec<Event>,
    /// subscribed pattern -> extension ids that subscribed through it.
    subs: HashMap<String, Vec<String>>,
    /// Every event ever emitted, the last [`BUS_LOG_MAX`], for `poll_external`.
    log: Vec<Logged>,
    seq: u64,
}

pub struct Apps {
    paused: AtomicBool,
    caps: Mutex<HashMap<String, ExtCaps>>,
    bus: Mutex<Bus>,
    /// (audio id, extension) of the file the phone audio player opened.
    audio_owner: Mutex<Option<(String, String)>>,
    /// video id -> extension that opened it.
    video_owner: Mutex<HashMap<String, String>>,
}

impl Default for Apps {
    fn default() -> Self {
        Self::new()
    }
}

impl Apps {
    pub fn new() -> Self {
        Self {
            paused: AtomicBool::new(false),
            caps: Mutex::new(HashMap::new()),
            bus: Mutex::new(Bus::default()),
            audio_owner: Mutex::new(None),
            video_owner: Mutex::new(HashMap::new()),
        }
    }

    // -- pause ------------------------------------------------------------

    pub fn paused(&self) -> bool {
        self.paused.load(Ordering::SeqCst)
    }

    pub fn set_paused(&self, on: bool) {
        self.paused.store(on, Ordering::SeqCst);
    }

    // -- capabilities -----------------------------------------------------

    pub fn set_caps(&self, ext: &str, caps: ExtCaps) {
        self.caps
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(ext.to_string(), caps);
    }

    pub fn clear_caps(&self) {
        self.caps.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    /// The caps `ext` was granted (none for an unknown extension).
    pub fn caps(&self, ext: &str) -> ExtCaps {
        self.caps
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(ext)
            .cloned()
            .unwrap_or_default()
    }

    /// True when `ext` may run its callbacks / draw while the menu is open.
    pub fn runs_while_paused(&self, ext: &str) -> bool {
        self.caps(ext).runs_while_paused()
    }

    // -- owners (who opened the audio / a video) ---------------------------

    pub fn audio_opened(&self, ext: &str, id: &str) {
        *self.audio_owner.lock().unwrap_or_else(|e| e.into_inner()) =
            Some((id.to_string(), ext.to_string()));
    }

    /// (audio id, extension) of the current player, if any.
    pub fn audio_owner(&self) -> Option<(String, String)> {
        self.audio_owner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn video_opened(&self, ext: &str, id: &str) {
        self.video_owner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(id.to_string(), ext.to_string());
    }

    /// The extension that opened video `id` (None: not opened by an ext).
    pub fn video_owner(&self, id: &str) -> Option<String> {
        self.video_owner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(id)
            .cloned()
    }
}

mod bus;
#[cfg(test)]
mod tests;

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// A JSON string literal for `s`.
pub fn json_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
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
