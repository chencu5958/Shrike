//! The Shrike plugin: builds one `Engine`, loads the package's TypeScript
//! extensions, shows the init toast, registers the overlay HUD and forwards
//! tick / events between the host and Core.
//!
//! The entry point itself (`vise_plugin_init` and [`META`]) is in
//! [`super::build`]; this module is what that entry point hands to
//! [`super::entry::init`].

use super::glass::{PhoneDebug, PhoneDisplay};
use super::hud;
use super::native::{self, NativeCall};
use super::paths;
use super::phone::PhoneTile;
use super::{
    ViseHost, VisePlugin, VISE_KEY_MOD_REPEAT, VISE_KEY_MOD_SHIFT, VISE_LOG_INFO, VISE_LOG_WARN,
    VISE_OK,
};
use shrike_core::Engine;
use shrike_core::media::logo;
use shrike_core::ui::ToastKind;
use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Instant;

/// Host events the plugin answers.
pub const EVENTS: &[&str] = &["shrike.ping"];

/// Image id of the Shrike icon shown in the toast badge.
pub const TOAST_ICON: u64 = 1;

/// The phone home tile: id, label and the picture name its icon is uploaded as.
const TILE_NAME: &str = "shrike_core";
const TILE_LABEL: &str = "Shrike Core (TS)";
const TILE_ICON: &str = "shrike_core_icon";

/// F3 shows / hides the DebugUI panel; F4 cycles its pages (Win32 VK codes).
pub const DEBUG_KEY_TOGGLE: u32 = 0x72;
pub const DEBUG_KEY_NEXT: u32 = 0x73;

/// Set by the keyboard callback (which may run on the game window thread) and
/// consumed by `tick` on the script thread.
static DEBUG_TOGGLE: AtomicBool = AtomicBool::new(false);
static DEBUG_PAGE: AtomicBool = AtomicBool::new(false);
/// Keys currently held (bit 0 = F3, bit 1 = F4), to drop auto-repeat.
static KEYS_DOWN: AtomicU32 = AtomicU32::new(0);

/// Raw key presses from the game window, one bit per Win32 VK code (0..255).
/// The plugin does not decide what the app screen takes: `tick` hands the
/// codes to Core, which maps them with the active app's key map and says
/// whether the game's own phone navigation is overridden.
static RAW_KEYS: [AtomicU32; 8] = [const { AtomicU32::new(0) }; 8];

/// Keys held down right now (Win32 VK codes, one bit per key): set on key
/// down and cleared on key up. An app's SRK module reads it through its
/// `input` permission (a game); unlike RAW_KEYS, which records presses, this
/// is the state at the moment of the tick.
static HELD_KEYS: [AtomicU32; 8] = [const { AtomicU32::new(0) }; 8];

/// Characters typed on the game window keyboard (US layout: letters, digits,
/// punctuation, space, Backspace as `\u{8}`, and a lone Shift tap as
/// [`TYPED_MODE_SWITCH`]) since the last tick: handed to Core for
/// `shrike.phone.text()`. Written on the game window thread.
static TYPED: Mutex<String> = Mutex::new(String::new());

/// A Shift key pressed and released without any other key in between goes
/// into the typed text as this control character: the app's pinyin IME uses
/// it to switch between Chinese and English input (Shift + letter still
/// types the capital letter, never a switch).
pub const TYPED_MODE_SWITCH: char = '\u{1}';

/// Left/right Shift held, and whether another key went down meanwhile.
static SHIFT_DOWN: AtomicBool = AtomicBool::new(false);
static SHIFT_USED: AtomicBool = AtomicBool::new(false);

/// VK_SHIFT, VK_LSHIFT, VK_RSHIFT.
fn is_shift(vk: u32) -> bool {
    matches!(vk, 0x10 | 0xA0 | 0xA1)
}

/// The character a key press types in a plain ASCII field (`None` for keys
/// that type nothing: arrows, Enter, F-keys...). Shift picks capitals and
/// the shifted symbol row of a US keyboard; CapsLock swaps the case of the
/// letters only (digits and symbols follow Shift alone); NumLock decides
/// whether the numpad types its digits and decimal point (`/ * - +` type
/// either way).
fn typed_char(vk: u32, modifiers: u32, caps: bool, num: bool) -> Option<char> {
    let shift = modifiers & VISE_KEY_MOD_SHIFT != 0;
    let c = match vk {
        0x08 => '\u{8}', // Backspace: the app drops its last character
        0x20 => ' ',
        0x30..=0x39 => {
            let d = (vk - 0x30) as usize;
            if shift {
                b")!@#$%^&*("[d] as char
            } else {
                (b'0' + d as u8) as char
            }
        }
        0x41..=0x5A => (if shift != caps { b'A' } else { b'a' } + (vk - 0x41) as u8) as char,
        0xBA => if shift { ':' } else { ';' },
        0xBB => if shift { '+' } else { '=' },
        0xBC => if shift { '<' } else { ',' },
        0xBD => if shift { '_' } else { '-' },
        0xBE => if shift { '>' } else { '.' },
        0xBF => if shift { '?' } else { '/' },
        0xC0 => if shift { '~' } else { '`' },
        0xDB => if shift { '{' } else { '[' },
        0xDC => if shift { '|' } else { '\\' },
        0xDD => if shift { '}' } else { ']' },
        0xDE => if shift { '"' } else { '\'' },
        0x60..=0x69 if num => (b'0' + (vk - 0x60) as u8) as char, // numpad 0-9
        0x6E if num => '.',                                        // numpad decimal
        0x6A => '*',
        0x6B => '+',
        0x6D => '-',
        0x6F => '/',
        _ => return None,
    };
    Some(c)
}

/// CapsLock toggled on. VISE's key callback carries only Shift, Ctrl and
/// Alt, so the two lock keys are read here with GetKeyState (its low bit is
/// the toggle state) on the game window thread, where VISE's hook runs and
/// the key state is current.
#[cfg(windows)]
fn caps_lock_on() -> bool {
    #[cfg(test)]
    if let Some(locks) = test_locks() {
        return locks & 1 != 0;
    }
    let vk = windows::Win32::UI::Input::KeyboardAndMouse::VK_CAPITAL.0 as i32;
    unsafe { (windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState(vk) & 1) != 0 }
}

/// NumLock toggled on (see [`caps_lock_on`]).
#[cfg(windows)]
fn num_lock_on() -> bool {
    #[cfg(test)]
    if let Some(locks) = test_locks() {
        return locks & 2 != 0;
    }
    let vk = windows::Win32::UI::Input::KeyboardAndMouse::VK_NUMLOCK.0 as i32;
    unsafe { (windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState(vk) & 1) != 0 }
}

#[cfg(not(windows))]
fn caps_lock_on() -> bool {
    false
}

#[cfg(not(windows))]
fn num_lock_on() -> bool {
    false
}

// CapsLock / NumLock pinned by a test (`u32::MAX`: read the real state),
// per test thread so parallel tests do not see each other's locks.
#[cfg(all(test, windows))]
thread_local! {
    static TEST_LOCK_STATE: std::cell::Cell<u32> = const { std::cell::Cell::new(u32::MAX) };
}

#[cfg(all(test, windows))]
fn test_locks() -> Option<u32> {
    let locks = TEST_LOCK_STATE.with(|locks| locks.get());
    (locks != u32::MAX).then_some(locks)
}

/// The game's phone navigation actions (up, down, left, right, accept in the
/// game-menu, script-pad and frontend families: `ui_kit_game.luau`). Switched
/// off every tick while an app screen is on the glass, as the 2.x phone UI
/// did, so the phone home under the screen does not move with the arrow keys.
pub const PHONE_NAV_BLOCK: [u32; 15] = [
    0x911CB09E, 0x0DC15ADD, 0x6319DB71, // up
    0x4403F97F, 0xB1DA5574, 0x05CA7C52, // down
    0xAD7FCC5B, 0x1AF81D9E, 0xA65EBAB4, // left
    0x65F9EC5B, 0x82A9B758, 0xDEB34313, // right
    0x43DBF61F, 0x37933367, 0xC7B5340A, // accept
];

/// The keys of a full-size keyboard (Win32 VK codes, 108 of them): Esc,
/// F1-F12, the typing block, the navigation cluster with the arrows, the
/// numpad and the five extra keys 108-key boards carry. Every keyboard key
/// the game binds a control to is in this table; the key block is computed
/// from the keys an app took and the controls they trigger
/// ([`blocked_controls`]).
pub const KEYBOARD_KEYS: [u32; 108] = [
    // Esc, F1-F12
    0x1B, 0x70, 0x71, 0x72, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7A, 0x7B,
    // ` 1-0 - = Backspace
    0xC0, 0x31, 0x32, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x30, 0xBD, 0xBB, 0x08,
    // Tab Q-P [ ] \
    0x09, 0x51, 0x57, 0x45, 0x52, 0x54, 0x59, 0x55, 0x49, 0x4F, 0x50, 0xDB, 0xDD, 0xDC,
    // Caps A-L ; ' Enter
    0x14, 0x41, 0x53, 0x44, 0x46, 0x47, 0x48, 0x4A, 0x4B, 0x4C, 0xBA, 0xDE, 0x0D,
    // LShift Z-M , . / RShift
    0xA0, 0x5A, 0x58, 0x43, 0x56, 0x42, 0x4E, 0x4D, 0xBC, 0xBE, 0xBF, 0xA1,
    // LCtrl LWin LAlt Space RAlt RWin Menu RCtrl
    0xA2, 0x5B, 0xA4, 0x20, 0xA5, 0x5C, 0x5D, 0xA3,
    // PrintScreen ScrollLock Pause | Insert Home PgUp | Delete End PgDn | arrows
    0x2C, 0x91, 0x13, 0x2D, 0x24, 0x21, 0x2E, 0x23, 0x22, 0x25, 0x26, 0x27, 0x28,
    // NumLock / * - + | 0-9 | . (numpad Enter is the main Enter key)
    0x90, 0x6F, 0x6A, 0x6D, 0x6B, 0x60, 0x61, 0x62, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69, 0x6E,
    // the extra keys of 108-key boards (mail, media, app1, app2, sleep)
    0xB4, 0xB5, 0xB6, 0xB7, 0x5F,
];

/// The game controls switched off on pad 0 this tick for the keys the app
/// screen took: the phone's navigation families plus every control whose
/// default keyboard key is one of `taken` ([`controls::CONTROL_KEYS`]). `all`
/// (the app's SRK module may read held keys) takes the whole
/// [`KEYBOARD_KEYS`] table and so blocks every keyboard-bound control.
/// Nothing else is blocked: the rest of the game's controls stay live while
/// the app screen is up.
pub fn blocked_controls(all: bool, taken: &[u32]) -> Vec<u32> {
    let mut out: Vec<u32> = PHONE_NAV_BLOCK.to_vec();
    for (hash, keys) in super::controls::CONTROL_KEYS {
        let hit = keys.iter().any(|vk| {
            if all {
                KEYBOARD_KEYS.contains(vk)
            } else {
                taken.contains(vk)
            }
        });
        if hit {
            out.push(*hash);
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// Record one key transition from the game window thread. Auto-repeat events
/// are ignored, so holding F3 does not flicker the panel.
pub fn key_event(vk: u32, down: bool, modifiers: u32) {
    // Which keys are down right now, modifiers included (Doom's run key is
    // Shift). Auto-repeat events do not matter: the bit is already set.
    if vk < 256 {
        let bit = 1u32 << (vk % 32);
        let word = &HELD_KEYS[(vk / 32) as usize];
        if down {
            word.fetch_or(bit, Ordering::SeqCst);
        } else {
            word.fetch_and(!bit, Ordering::SeqCst);
        }
    }
    if is_shift(vk) {
        if down && modifiers & VISE_KEY_MOD_REPEAT == 0 {
            SHIFT_DOWN.store(true, Ordering::SeqCst);
            SHIFT_USED.store(false, Ordering::SeqCst);
        } else if !down && SHIFT_DOWN.swap(false, Ordering::SeqCst) {
            // Released: a tap (nothing else went down meanwhile) switches
            // the input mode; Shift used with another key was just a modifier.
            if !SHIFT_USED.swap(false, Ordering::SeqCst) {
                TYPED.lock().unwrap_or_else(|e| e.into_inner()).push(TYPED_MODE_SWITCH);
            }
        }
        return;
    }
    // Every press goes to Core as a raw VK code: one press, no auto-repeat.
    if down && modifiers & VISE_KEY_MOD_REPEAT == 0 && vk < 256 {
        if SHIFT_DOWN.load(Ordering::SeqCst) {
            SHIFT_USED.store(true, Ordering::SeqCst);
        }
        RAW_KEYS[(vk / 32) as usize].fetch_or(1 << (vk % 32), Ordering::SeqCst);
        if let Some(ch) = typed_char(vk, modifiers, caps_lock_on(), num_lock_on()) {
            TYPED.lock().unwrap_or_else(|e| e.into_inner()).push(ch);
        }
    }
    let bit = match vk {
        DEBUG_KEY_TOGGLE => 1u32,
        DEBUG_KEY_NEXT => 2u32,
        _ => return,
    };
    if down {
        let old = KEYS_DOWN.fetch_or(bit, Ordering::SeqCst);
        if old & bit != 0 || modifiers & VISE_KEY_MOD_REPEAT != 0 {
            return;
        }
        if bit == 1 {
            DEBUG_TOGGLE.store(true, Ordering::SeqCst);
        } else {
            DEBUG_PAGE.store(true, Ordering::SeqCst);
        }
    } else {
        KEYS_DOWN.fetch_and(!bit, Ordering::SeqCst);
    }
}

unsafe extern "C" fn on_key(_user: *mut c_void, vk: u32, down: i32, modifiers: u32) {
    key_event(vk, down != 0, modifiers);
}

/// The typed characters since the last call, cleared.
fn take_typed() -> String {
    std::mem::take(&mut *TYPED.lock().unwrap_or_else(|e| e.into_inner()))
}

/// The raw key presses since the last call, cleared.
fn take_raw_keys() -> Vec<u32> {
    let mut out = Vec::new();
    for (i, word) in RAW_KEYS.iter().enumerate() {
        let mut bits = word.swap(0, Ordering::SeqCst);
        while bits != 0 {
            out.push(i as u32 * 32 + bits.trailing_zeros());
            bits &= bits - 1;
        }
    }
    out
}

/// The keys held down right now (Win32 VK codes), ascending. A snapshot, not
/// cleared: it is a level.
fn held_keys() -> Vec<u32> {
    let mut out = Vec::new();
    for (i, word) in HELD_KEYS.iter().enumerate() {
        let mut bits = word.load(Ordering::SeqCst);
        while bits != 0 {
            out.push(i as u32 * 32 + bits.trailing_zeros());
            bits &= bits - 1;
        }
    }
    out
}

pub struct ShrikePlugin {
    engine: Engine<ViseHost>,
    phone: PhoneTile,
    /// The app screens drawn on the phone display (the phone in the hand).
    display: PhoneDisplay,
    /// Logs the phone home's focus state when it changes (diagnostics).
    debug: PhoneDebug,
    /// True while the phone's Back (exit) is taken from the game: an app
    /// screen is up and Back closes it instead of putting the phone away.
    exit_watch: bool,
    /// The tile id the phone home's overlay is claimed under (0: none).
    overlay_token: u32,
    /// Logged once when the phone shell's APIs are missing or refused.
    shell_told: bool,
    /// True while an app screen has the phone's navigation keys (the game's
    /// own phone controls are off).
    nav_blocked: bool,
    /// The game controls switched off last tick (see [`blocked_controls`]):
    /// a control that leaves this set is released.
    blocked_controls: Vec<u32>,
}

// VISE serialises tick / event / init calls (all on the script tick thread),
// so the engine and its QuickJS runtime are only ever touched from one thread;
// the raw host pointer inside `ViseHost` is valid for the life of the module.
unsafe impl Send for ShrikePlugin {}

impl VisePlugin for ShrikePlugin {
    fn tick(&mut self, dt: f64, host: &ViseHost) {
        if DEBUG_TOGGLE.swap(false, Ordering::SeqCst) {
            self.engine.toggle_debug();
            host.log(
                VISE_LOG_INFO,
                if self.engine.debug_open() {
                    "debug ui: on (F3 hide, F4 page)"
                } else {
                    "debug ui: off"
                },
            );
        }
        if DEBUG_PAGE.swap(false, Ordering::SeqCst) {
            self.engine.debug_next_page();
        }
        // The game's pause menu (ESC): Shrike pauses with it. Everything stops
        // except what an extension declared under "background" in its
        // manifest (audio / video / tick / net) and the last frame on the
        // phone glass; closing the menu resumes what this paused.
        let menu_open = host.menu_open().unwrap_or(false);
        if menu_open != self.engine.paused() {
            self.engine.set_paused(menu_open);
            host.log(
                VISE_LOG_INFO,
                if menu_open {
                    "pause menu open: paused (only background capabilities keep running)"
                } else {
                    "pause menu closed: resumed"
                },
            );
        }
        // The app screen owns the phone's navigation while it is on the glass
        // and the app's key mode takes it (`shrike.phone.app` options.keys):
        // Core maps the raw keys with that app's key map and says whether the
        // game's own phone controls are overridden. While they are, they are
        // switched off every tick so the home grid under the screen stays
        // still.
        let on_glass = self.display.is_on_glass();
        let preview = self.engine.phone_preview();
        let paused = self.engine.paused();
        let vks = take_raw_keys();
        let typed = take_typed();
        let held = held_keys();
        if !paused {
            if on_glass {
                self.engine.phone_raw_keys(&vks);
                self.engine.phone_held_keys(&held);
                self.engine.phone_typed(&typed);
            } else if preview {
                // The dev page previews the phone with the game phone closed
                // (or not mirrored): the page drives the app. The game's own
                // phone controls stay live and the host keyboard is not
                // routed to the app.
                self.engine.phone_preview_keys_off();
                self.engine.phone_held_keys(&[]);
            } else {
                self.engine.phone_raw_keys(&[]);
                self.engine.phone_held_keys(&[]);
                self.engine.phone_typed("");
            }
        }
        let override_nav = self.engine.phone_nav_override();
        // While the menu is open its own keys belong to the game: do not
        // switch the phone's navigation controls off then.
        // Only the game controls the keys the app took would trigger are
        // switched off (the module that reads held keys takes every keyboard
        // key); the rest of the controls stay live. The disable is per frame:
        // a control that leaves the set is simply not called again, which
        // releases it.
        let (all_keys, taken) = self.engine.phone_keys_taken();
        let blocked = if override_nav && !paused {
            blocked_controls(all_keys, &taken)
        } else {
            Vec::new()
        };
        for hash in &blocked {
            let _ = native::call(
                host,
                native::DISABLE_CONTROL_ACTION,
                NativeCall::new().i32(0).i32(*hash as i32).bool(false),
            );
        }
        if blocked != self.blocked_controls {
            let released = self
                .blocked_controls
                .iter()
                .filter(|hash| !blocked.contains(hash))
                .count();
            self.blocked_controls = blocked.clone();
            if !blocked.is_empty() || released > 0 {
                host.log(
                    VISE_LOG_INFO,
                    &format!(
                        "phone display: key block: {} game control(s) off for {} key(s) the app took{}; {} released",
                        blocked.len(),
                        taken.len(),
                        if all_keys { " (the module reads held keys)" } else { "" },
                        released
                    ),
                );
            }
        }
        if override_nav != self.nav_blocked {
            self.nav_blocked = override_nav;
            host.log(
                VISE_LOG_INFO,
                if override_nav {
                    "phone display: the app owns the phone's navigation keys (phone home controls off)"
                } else {
                    "phone display: the phone's navigation keys are the phone home's again"
                },
            );
        }
        self.engine.tick(dt);
        // Keep the custom radio stations' sound ids fresh for the radio
        // injection hook (the game assigns one the first time one plays).
        shrike_core::media::radio_inject::refresh_stations();

        // Host adapter work after the tick, timed and reported to Core's
        // telemetry (`frame.<phase>` spans on the tick's clock, see
        // `Engine::report_frame_span`) so the Perf / Flame pages show where a
        // frame went: the phone tile poll, the phone display (raster +
        // upload into the game), the phone shell, the focus log, events.
        let micros = |t: Instant| t.elapsed().as_micros().min(u32::MAX as u128) as u32;
        let mut frame_at = 0u32;

        // A tap on the phone tile opens the app screen and asks Core for the
        // hello payload.
        let phase = Instant::now();
        let taps = self.phone.poll(dt, host);
        if taps > 0 {
            self.engine.phone_tapped();
            host.emit(
                "shrike.hello",
                r#"{"text":"Hello World","from":"shrike-core"}"#,
            );
        }
        let took = micros(phase);
        self.engine.report_frame_span("poll", frame_at, took, 1);
        frame_at += took;

        // Phone display: when an app drew a screen this tick, draw the same
        // list on the phone's own render target (1:1 with the glass). The dev
        // page can take the screen over: then the in-game phone is left alone.
        let phase = Instant::now();
        let mirror = self.engine.dev_mirror();
        if mirror != self.display.mirror() {
            self.display.set_mirror(mirror);
            host.log(
                VISE_LOG_INFO,
                if mirror {
                    "phone display: mirroring the app screen in game again (dev page)"
                } else {
                    "phone display: the dev page shows the app screen; the in-game phone is left alone"
                },
            );
        }
        let glass = self.engine.phone_glass();
        let live = self.engine.phone_glass_live();
        let now = self.engine.now();
        // Dev preview with the game phone closed: the screen belongs to the
        // page; the in-game phone stays untouched (no uploads for a phone
        // nobody has open).
        let show = mirror && (self.engine.phone_state().open || !self.engine.phone_preview());
        self.display.tick(host, now, live && show, &glass);
        let took = micros(phase);
        self.engine.report_frame_span("display", frame_at, took, 1);
        let d = self.display.timing;
        if d.raster_us > 0 {
            self.engine
                .report_frame_span("display.raster", frame_at + d.raster_at_us.min(took), d.raster_us, 2);
        }
        if d.upload_us > 0 {
            self.engine
                .report_frame_span("display.upload", frame_at + d.upload_at_us.min(took), d.upload_us, 2);
        }
        frame_at += took;

        let phase = Instant::now();
        self.phone_shell(host);
        let took = micros(phase);
        self.engine.report_frame_span("shell", frame_at, took, 1);
        frame_at += took;

        let phase = Instant::now();
        self.debug.tick(host, now);
        let took = micros(phase);
        self.engine.report_frame_span("focuslog", frame_at, took, 1);
        frame_at += took;

        let phase = Instant::now();
        let events = self.engine.take_events();
        let ext_events = self.engine.take_ext_events();
        for line in events {
            host.log(VISE_LOG_INFO, &line);
        }
        for (name, payload) in ext_events {
            let status = host.emit(&name, &payload);
            if status != VISE_OK {
                host.log(VISE_LOG_INFO, &format!("emit {name} failed: {status}"));
            }
        }
        self.engine.report_frame_span("events", frame_at, micros(phase), 1);

        // A hitch is written down: the host's perf watch names the plugin
        // ("perf hitch: severe … top uniapi …"); this line says which phase
        // it was, so vise.log alone is enough to tell a slow draw, the
        // rasterizer, the upload or a slow call into the game apart.
        if let Some(s) = self.engine.telemetry().samples.back() {
            let total = s.total_us.saturating_add(s.frame_us);
            if total >= shrike_core::debug::HITCH_US {
                let ms = |us: u32| us as f32 / 1000.0;
                let after: Vec<String> = s
                    .spans
                    .iter()
                    .filter(|sp| sp.name.starts_with("frame."))
                    .map(|sp| {
                        format!(
                            "{} {:.1}",
                            sp.name.trim_start_matches("frame."),
                            ms(sp.dur_us)
                        )
                    })
                    .collect();
                host.log(
                    if total >= 8_000 { VISE_LOG_WARN } else { VISE_LOG_INFO },
                    &format!(
                        "shrike hitch: {:.1} ms = tick {:.1} (ui {:.1} · logic {:.1} · apps {:.1} · srk {:.1} · ext {:.1} · open {:.1} · fold {:.1} · sync {:.1} · host {:.1}) + after {:.1} ({}){}",
                        ms(total),
                        ms(s.total_us),
                        ms(s.ui_us),
                        ms(s.logic_us),
                        ms(s.apps_us),
                        ms(s.srk_us),
                        ms(s.ext_us),
                        ms(s.open_us),
                        ms(s.fold_us),
                        ms(s.sync_us),
                        ms(s.host_us),
                        ms(s.frame_us),
                        after.join(" · "),
                        {
                            // The slowest leaf spans inside the tick: skip the
                            // parent phases (tick / ext.tick / phone /
                            // ext:phone:<id>) that only wrap their children,
                            // so what a slow ext is made of shows up.
                            let leaf = |sp: &shrike_core::debug::Span| -> bool {
                                let end = sp.start_us.saturating_add(sp.dur_us);
                                let mut kids: u32 = 0;
                                for c in s.spans.iter().filter(|c| {
                                    c.depth == sp.depth + 1
                                        && c.start_us >= sp.start_us
                                        && c.start_us.saturating_add(c.dur_us) <= end
                                }) {
                                    kids = kids.saturating_add(c.dur_us);
                                }
                                // A pure wrapper (tick / ext.tick / phone /
                                // ext:phone:<id>) is all children; a span that
                                // keeps most of its time itself (911.page)
                                // stays in the list.
                                kids.saturating_mul(10) < sp.dur_us.saturating_mul(7)
                            };
                            let mut slow: Vec<(u32, String)> = s
                                .spans
                                .iter()
                                .filter(|sp| {
                                    !sp.name.starts_with("frame.")
                                        && sp.dur_us >= 300
                                        && leaf(sp)
                                })
                                .map(|sp| (sp.dur_us, sp.name.to_string()))
                                .collect();
                            slow.sort_by(|a, b| b.0.cmp(&a.0));
                            let list: Vec<String> = slow
                                .iter()
                                .take(6)
                                .map(|(us, n)| format!("{n} {:.1}", ms(*us)))
                                .collect();
                            if list.is_empty() {
                                String::new()
                            } else {
                                format!(" | slow: {}", list.join(" · "))
                            }
                        }
                    ),
                );
            }
        }
    }

    fn event(&mut self, name: &str, _payload_json: &str, host: &ViseHost) {
        if name == "shrike.ping" {
            // The phone app pings Core over the event bus; Core answers with
            // the hello payload and opens the app screen (TS extension draws it).
            host.emit(
                "shrike.hello",
                r#"{"text":"Hello World","from":"shrike-core"}"#,
            );
            self.engine.phone_tapped();
        }
    }
}

/// Audio loudness settings from `shrike.ini`:
/// `audio.target_lufs` (default -14), `audio.gain_db` (default 0),
/// `audio.normalize = off` to play at unity gain.
fn audio_loudness_from_ini(path: &std::path::Path) -> shrike_core::audio::LoudnessConfig {
    let mut cfg = shrike_core::audio::LoudnessConfig::default();
    let Ok(text) = std::fs::read_to_string(path) else {
        return cfg;
    };
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else { continue };
        let key = key.trim();
        let value = value.split('#').next().unwrap_or("").trim();
        match key {
            "audio.target_lufs" => {
                if let Ok(v) = value.parse::<f64>() {
                    cfg.target_lufs = v.clamp(-30.0, -6.0);
                }
            }
            "audio.gain_db" => {
                if let Ok(v) = value.parse::<f64>() {
                    cfg.gain_db = v.clamp(-12.0, 12.0);
                }
            }
            "audio.normalize" => {
                cfg.enabled = !matches!(value.to_ascii_lowercase().as_str(), "off" | "false" | "0" | "no");
            }
            _ => {}
        }
    }
    cfg
}

/// The CJK fallback font shipped in the package asset tier
/// (`textures/media/fonts/`). Prefers the canonical `HarmonyOS_Sans_SC.ttf`;
/// otherwise takes the first `.ttf`/`.otf` by name, so a renamed subset
/// (for example `HarmonyOS_Sans_SC_sub.ttf`) still loads.
fn cjk_font_in(dir: &std::path::Path) -> Option<PathBuf> {
    let canonical = dir.join("HarmonyOS_Sans_SC.ttf");
    if canonical.is_file() {
        return Some(canonical);
    }
    let rd = std::fs::read_dir(dir).ok()?;
    let mut names: Vec<PathBuf> = rd
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.is_file()
                && p.extension()
                    .and_then(|e| e.to_str())
                    .map(|e| matches!(e.to_ascii_lowercase().as_str(), "ttf" | "otf"))
                    .unwrap_or(false)
        })
        .collect();
    names.sort();
    names.into_iter().next()
}

#[test]
fn audio_loudness_settings_come_from_the_ini() {
    let dir = std::env::temp_dir().join(format!("shrike-audio-ini-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("shrike.ini");
    std::fs::write(
        &path,
        "# comment\naudio.target_lufs = -14.5 # game radio\naudio.gain_db = -2\nsrk = tuner:abc\n",
    )
    .unwrap();
    let cfg = audio_loudness_from_ini(&path);
    assert_eq!(cfg.target_lufs, -14.5);
    assert_eq!(cfg.gain_db, -2.0);
    assert!(cfg.enabled);
    std::fs::write(&path, "audio.normalize = off\n").unwrap();
    let cfg = audio_loudness_from_ini(&path);
    assert!(!cfg.enabled);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_cjk_font_is_found_under_its_canonical_or_any_shipped_name() {
    let dir = std::env::temp_dir().join(format!("shrike-cjk-font-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    assert_eq!(cjk_font_in(&dir), None, "empty folder: nothing to load");
    std::fs::write(dir.join("README.md"), "x").unwrap();
    assert_eq!(cjk_font_in(&dir), None, "other files are ignored");
    std::fs::write(dir.join("HarmonyOS_Sans_SC_sub.ttf"), "b").unwrap();
    assert_eq!(cjk_font_in(&dir), Some(dir.join("HarmonyOS_Sans_SC_sub.ttf")));
    std::fs::write(dir.join("HarmonyOS_Sans_SC.ttf"), "a").unwrap();
    assert_eq!(
        cjk_font_in(&dir),
        Some(dir.join("HarmonyOS_Sans_SC.ttf")),
        "the canonical name wins when both are present"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Build the plugin: one `Engine`, the extensions, the init toast and the HUD.
pub fn create(host: ViseHost) -> ShrikePlugin {
    let mut engine = Engine::new(host);
    // `shrike.host.openUrl`: the default browser (ShellExecuteW).
    engine.set_open_url(super::host::open_url);
    // `shrike.storage`: the player's data folder (outside the package, so
    // package updates and the 32 MiB payload limit never touch it).
    if let Some(dir) = shrike_core::api::Host::data_dir(engine.host()) {
        engine
            .host()
            .log(VISE_LOG_INFO, &format!("data dir: {}", dir.display()));
        engine.set_data_dir(&dir);
    }

    // Package layout: <pkg>/plugins/<asi> -> <pkg>/extensions/*.js.
    // Flat layout: <plugins>/<asi> -> <plugins>/extensions/*.js.
    // A `root =` line in the package's shrike.ini keeps that ini in the
    // package while the extensions, modules and media live in another folder.
    if let Some(layout) = paths::layout() {
        engine.set_ini_path(&layout.ini);
        let loudness = audio_loudness_from_ini(&layout.ini);
        engine.set_audio_loudness(loudness);
        engine.host().log(
            VISE_LOG_INFO,
            &format!(
                "audio loudness: target {} LUFS, gain {:+} dB, normalize {}",
                loudness.target_lufs,
                loudness.gain_db,
                if loudness.enabled { "on" } else { "off" }
            ),
        );
    }
    if let Some(dir) = paths::extensions_dir() {
        // The embedded face carries ASCII only; the CJK glyphs come from a
        // subset the package ships in its asset tier (textures/media/fonts),
        // which VISE does not count against the 32 MiB core payload. Loaded
        // before the extensions so the first measure already has it.
        if let Some(pkg) = dir.parent() {
            let fonts = pkg.join("textures").join("media").join("fonts");
            match cjk_font_in(&fonts) {
                Some(font) if shrike_core::load_cjk_font(&font) => {
                    engine.host().log(
                        VISE_LOG_INFO,
                        &format!(
                            "cjk font: {} ({} KB)",
                            font.display(),
                            std::fs::metadata(&font).map(|m| m.len() / 1024).unwrap_or(0)
                        ),
                    );
                }
                Some(font) => engine.host().log(
                    VISE_LOG_WARN,
                    &format!("cjk font: {} could not be parsed — Chinese text will be blank", font.display()),
                ),
                None => engine.host().log(
                    VISE_LOG_WARN,
                    &format!("cjk font: no .ttf/.otf in {} — Chinese text will be blank", fonts.display()),
                ),
            }
        }
        let count = engine.load_extensions_dir(&dir);
        engine.host().log(
            VISE_LOG_INFO,
            &format!("loaded {count} extension(s) from {}", dir.display()),
        );
    } else {
        engine
            .host()
            .log(VISE_LOG_INFO, "module path unavailable: no extensions loaded");
    }

    // The toast badge shows Shrike's own icon (the logo, 64x64).
    engine.upload_image(TOAST_ICON, logo::ICON_SIZE, logo::ICON_SIZE, logo::logo_rgba());
    let failed = engine.ext_failures();
    if failed > 0 {
        engine.toast_kind_icon(
            ToastKind::Warning,
            &format!("Shrike Core: Init OK - {failed} extension(s) failed to load"),
            8.0,
            Some(TOAST_ICON),
        );
    } else {
        engine.toast_kind_icon(ToastKind::Success, "Shrike Core: Init OK", 8.0, Some(TOAST_ICON));
    }
    let hud = hud::register(engine.host(), engine.ui_frame());
    if hud != VISE_OK {
        engine.host().log(
            VISE_LOG_INFO,
            &format!("register_hud failed: {hud} (Core UI drawing is off)"),
        );
    }
    let key = engine.host().register_key(on_key, std::ptr::null_mut());
    if key != VISE_OK {
        engine.host().log(
            VISE_LOG_INFO,
            &format!("register_key failed: {key} (F3 DebugUI off)"),
        );
    }

    // Local dev server: browser preview of the extensions, live mirror of the
    // game frame, /eval console. Off when SHRIKE_DEV_PORT=0.
    let port = shrike_core::dev::port_from_env();
    if port != 0 {
        // The default port may still be in TIME_WAIT after a game restart, so
        // walk forward a few ports; an explicit SHRIKE_DEV_PORT is taken as is.
        let explicit = std::env::var(shrike_core::dev::PORT_ENV).is_ok();
        let attempts = if explicit { 1 } else { 10 };
        let mut started = Err(String::new());
        for offset in 0..attempts {
            match engine.start_dev(port.saturating_add(offset)) {
                Ok(bound) => {
                    started = Ok(bound);
                    break;
                }
                Err(err) => started = Err(err),
            }
        }
        match started {
            Ok(bound) => engine.host().log(
                VISE_LOG_INFO,
                &format!("dev server: http://127.0.0.1:{bound}/ (SHRIKE_DEV_PORT=0 disables)"),
            ),
            Err(err) => engine
                .host()
                .log(VISE_LOG_INFO, &format!("dev server not started: {err}")),
        }
    }

    // The external bridge surface (`shrike_bus_*` exports) now points at this
    // plugin's bus, with a fresh generation: cursors handed out before a
    // reload go stale, and unloading the plugin takes the bridge offline.
    super::bus_abi::install(engine.apps());
    // The glass worker publishes the frames it pushes to the game here; the
    // dev page streams them (`/phone.frames`).
    let live_frames = engine.phone_shared().live_frames.clone();
    ShrikePlugin {
        engine,
        phone: PhoneTile::new(TILE_NAME, TILE_LABEL, TILE_ICON),
        display: PhoneDisplay::new()
            .with_live_frames(live_frames)
            .with_async_raster(true),
        debug: PhoneDebug::default(),
        exit_watch: false,
        overlay_token: 0,
        shell_told: false,
        nav_blocked: false,
        blocked_controls: Vec::new(),
    }
}

impl Drop for ShrikePlugin {
    fn drop(&mut self) {
        super::bus_abi::uninstall(&self.engine.apps());
    }
}

/// The phone's Back (exit) event: its parameter on the phone channel is the
/// TEMP_EXIT_SCREEN hash (VISE's `phone_event_exit`).
const PHONE_BACK_HASH: u32 = 0xDE4D_21CB;

/// The host token of the tile `name`: Core's own tile is registered by this
/// plugin's [`PhoneTile`] (so its id is not in the extensions' tile list).
fn tile_token(name: &str, core: Option<u32>, tiles: &[(String, u32)]) -> Option<u32> {
    if name == shrike_core::phone::CORE_APP {
        return core;
    }
    tiles.iter().find(|(n, _)| n == name).map(|(_, id)| *id)
}

impl ShrikePlugin {
    /// The phone shell around our app screens: while one is up, claim overlay
    /// ownership of the phone home (the home under our picture stops reacting)
    /// and take the phone's Back, so it closes the app screen and returns to
    /// the home grid instead of putting the phone away. Releasing the overlay
    /// when the app closes hands the home grid back, the phone still open.
    fn phone_shell(&mut self, host: &ViseHost) {
        let Some(ui) = super::host::gameui() else {
            return;
        };
        let active = self.engine.phone_active();
        // Only an app that takes the phone's navigation keys gets the shell:
        // the overlay claim and the Back watch belong to the override. An app
        // on the phone's own navigation (`keys: "game"`) leaves the home grid
        // and its Back alone.
        let tile = if self.engine.phone_nav_override() {
            let tiles = super::host::tile_ids();
            active.as_deref().and_then(|id| {
                let (name, label) = self.engine.phone_tile(id)?;
                let token = tile_token(&name, self.phone.tile_id(), &tiles)?;
                Some((token, label))
            })
        } else {
            None
        };
        match tile {
            Some((token, label)) => {
                let claim = ui.phone_overlay_set(token, true, &label);
                if claim != Some(VISE_OK) && !self.shell_told {
                    self.shell_told = true;
                    host.log(
                        VISE_LOG_INFO,
                        &format!("phone display: overlay claim refused (status {claim:?})"),
                    );
                }
                if !self.exit_watch {
                    let watch = ui.phone_select_watch(PHONE_BACK_HASH, true);
                    if watch == Some(VISE_OK) {
                        self.exit_watch = true;
                    } else if !self.shell_told {
                        self.shell_told = true;
                        host.log(
                            VISE_LOG_INFO,
                            &format!("phone display: back watch unavailable (status {watch:?})"),
                        );
                    }
                }
                if self.exit_watch
                    && ui.phone_select_poll(PHONE_BACK_HASH).unwrap_or(0) > 0
                {
                    // A focused text field keeps Backspace for itself
                    // (`shrike.phone.textFocus`): the key deletes a character
                    // instead of leaving the app.
                    if !self.engine.phone_text_focused() && !self.engine.paused() {
                        self.engine.phone_close_app();
                        host.log(
                            VISE_LOG_INFO,
                            "phone display: back closes the app screen (home grid next)",
                        );
                    }
                }
                self.overlay_token = token;
            }
            None => {
                if self.exit_watch {
                    ui.phone_select_watch(PHONE_BACK_HASH, false);
                    self.exit_watch = false;
                }
                if self.overlay_token != 0 {
                    ui.phone_overlay_set(self.overlay_token, false, "");
                    self.overlay_token = 0;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f3_toggles_once_per_press_and_f4_requests_the_next_page() {
        KEYS_DOWN.store(0, Ordering::SeqCst);
        DEBUG_TOGGLE.store(false, Ordering::SeqCst);
        DEBUG_PAGE.store(false, Ordering::SeqCst);

        key_event(DEBUG_KEY_TOGGLE, true, 0);
        assert!(DEBUG_TOGGLE.swap(false, Ordering::SeqCst));
        // Held down: the repeat flag and the down bit both keep it quiet.
        key_event(DEBUG_KEY_TOGGLE, true, VISE_KEY_MOD_REPEAT);
        key_event(DEBUG_KEY_TOGGLE, true, 0);
        assert!(!DEBUG_TOGGLE.swap(false, Ordering::SeqCst));
        key_event(DEBUG_KEY_TOGGLE, false, 0);
        key_event(DEBUG_KEY_TOGGLE, true, 0);
        assert!(DEBUG_TOGGLE.swap(false, Ordering::SeqCst));

        // Unrelated keys do nothing.
        key_event(0x41, true, 0);
        assert!(!DEBUG_TOGGLE.load(Ordering::SeqCst));
        assert!(!DEBUG_PAGE.load(Ordering::SeqCst));

        key_event(DEBUG_KEY_NEXT, true, 0);
        assert!(DEBUG_PAGE.swap(false, Ordering::SeqCst));
        assert!(!DEBUG_TOGGLE.load(Ordering::SeqCst));
        key_event(DEBUG_KEY_NEXT, false, 0);
        key_event(DEBUG_KEY_NEXT, true, 0);
        assert!(DEBUG_PAGE.swap(false, Ordering::SeqCst));
    }

    #[test]
    fn every_press_reaches_core_as_a_raw_key_once_per_press() {
        for word in RAW_KEYS.iter() {
            word.store(0, Ordering::SeqCst);
        }
        key_event(0x57, true, 0); // W
        key_event(0x57, true, VISE_KEY_MOD_REPEAT); // held down: no auto-repeat
        key_event(0x57, false, 0); // release: nothing queued
        key_event(0x1B, true, 0); // Esc
        key_event(0x41, true, 0); // A
        key_event(0x100, true, 0); // not a VK code: ignored
        let raw = take_raw_keys();
        assert!(raw.contains(&0x57), "{raw:?}");
        assert!(raw.contains(&0x1B), "{raw:?}");
        assert!(raw.contains(&0x41), "{raw:?}");
        assert!(!raw.contains(&0x100), "{raw:?}");
        assert_eq!(
            raw.iter().filter(|vk| **vk == 0x57).count(),
            1,
            "one press, one code: {raw:?}"
        );
        assert!(take_raw_keys().is_empty(), "taken once: {raw:?}");
    }

    #[test]
    fn typed_text_goes_to_core_and_never_includes_navigation_keys() {
        force_locks(false, false);
        let _ = take_typed();
        let _ = take_raw_keys();
        key_event(0x48, true, 0); // h
        key_event(0x49, true, VISE_KEY_MOD_SHIFT); // I
        key_event(0x20, true, 0); // space
        key_event(0x08, true, 0); // Backspace -> \u{8}
        key_event(0x26, true, 0); // up arrow: not text (phone navigation)
        key_event(0x0D, true, 0); // Enter: not text (the accept key)
        key_event(0x31, true, VISE_KEY_MOD_SHIFT); // '!'
        key_event(0x48, true, VISE_KEY_MOD_REPEAT); // held: no auto-repeat
        let typed = take_typed();
        assert_eq!(typed, "hI \u{8}!");
        assert!(take_typed().is_empty(), "taken once");

        // A lone Shift tap (pressed and released, nothing else in between)
        // is the input-mode switch...
        key_event(0xA0, true, VISE_KEY_MOD_SHIFT);
        key_event(0xA0, false, 0);
        assert_eq!(take_typed(), "\u{1}", "a Shift tap switches the input mode");
        // ...repeat of the held Shift is not a new press...
        key_event(0xA1, true, VISE_KEY_MOD_SHIFT);
        key_event(0xA1, true, VISE_KEY_MOD_SHIFT | VISE_KEY_MOD_REPEAT);
        key_event(0xA1, false, 0);
        assert_eq!(take_typed(), "\u{1}");
        // ...and Shift used with another key only types the capital letter.
        key_event(0xA0, true, VISE_KEY_MOD_SHIFT);
        key_event(0x49, true, VISE_KEY_MOD_SHIFT);
        key_event(0x49, false, VISE_KEY_MOD_SHIFT);
        key_event(0xA0, false, 0);
        assert_eq!(take_typed(), "I", "Shift + I is a capital, not a switch");
        let _ = take_raw_keys();
    }

    #[cfg(windows)]
    fn force_locks(caps: bool, num: bool) {
        super::TEST_LOCK_STATE.with(|locks| locks.set(caps as u32 | ((num as u32) << 1)));
    }

    #[test]
    #[cfg(windows)]
    fn caps_lock_swaps_letter_case_and_num_lock_opens_the_numpad() {
        // CapsLock on: letters come out upper-case, symbols still follow Shift.
        force_locks(true, false);
        let _ = take_typed();
        key_event(0x48, true, 0); // h -> H
        key_event(0x48, false, 0);
        key_event(0x31, true, 0); // 1 stays 1 (CapsLock does not shift symbols)
        key_event(0x31, false, 0);
        key_event(0x31, true, VISE_KEY_MOD_SHIFT); // Shift + 1 -> !
        key_event(0x31, false, VISE_KEY_MOD_SHIFT);
        assert_eq!(take_typed(), "H1!");
        // CapsLock + Shift: letters come out lower-case.
        let _ = take_typed();
        key_event(0x49, true, VISE_KEY_MOD_SHIFT); // Shift + i -> i
        key_event(0x49, false, VISE_KEY_MOD_SHIFT);
        assert_eq!(take_typed(), "i");
        // NumLock off: the numpad types nothing; `/ * - +` still type.
        let _ = take_typed();
        key_event(0x60, true, 0); // numpad 0
        key_event(0x6E, true, 0); // numpad .
        key_event(0x6B, true, 0); // numpad +
        assert_eq!(take_typed(), "+");
        // NumLock on: numpad digits and decimal point type.
        force_locks(false, true);
        let _ = take_typed();
        key_event(0x65, true, 0); // numpad 5
        key_event(0x6E, true, 0); // numpad .
        key_event(0x61, true, 0); // numpad 1
        key_event(0x6A, true, 0); // numpad *
        assert_eq!(take_typed(), "5.1*");
        // Letters follow Shift alone when CapsLock is off.
        let _ = take_typed();
        key_event(0x48, true, 0); // h
        key_event(0x48, true, VISE_KEY_MOD_SHIFT); // Shift + h -> H
        assert_eq!(take_typed(), "hH");
        force_locks(false, false);
        let _ = take_raw_keys();
    }

    #[test]
    fn the_core_tile_token_comes_from_the_plugins_own_tile() {
        let tiles = vec![("shrike_phone_test".to_string(), 7u32)];
        // Core's own tile is registered by PhoneTile, not by the extensions'
        // tile list (that list has only shrike_phone_test).
        assert_eq!(tile_token("shrike_core", Some(5), &tiles), Some(5));
        assert_eq!(tile_token("shrike_core", None, &tiles), None);
        // An extension's app comes from the tile list.
        assert_eq!(tile_token("shrike_phone_test", Some(5), &tiles), Some(7));
        // An app whose tile is neither has no token.
        assert_eq!(tile_token("shrike_other", Some(5), &tiles), None);
    }

    #[test]
    fn the_keyboard_table_covers_the_108_keys_of_a_full_keyboard() {
        let mut keys = KEYBOARD_KEYS.to_vec();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), 108, "108 distinct keys");
        for vk in [0x1B, 0x41, 0x30, 0x26, 0x28, 0x25, 0x27, 0x20, 0x0D, 0x09, 0x08, 0x60, 0x69, 0x6B] {
            assert!(keys.contains(&vk), "{vk:#x} expected on the keyboard");
        }
        // Every key the game binds a control to is on the keyboard, so a
        // module that reads held keys blocks every keyboard-bound control.
        for (hash, bound) in crate::bridge::vise::controls::CONTROL_KEYS {
            for vk in *bound {
                assert!(
                    keys.contains(vk),
                    "control {hash:#x} is bound to {vk:#x}, which is not on the 108-key keyboard"
                );
            }
        }
    }

    #[test]
    fn only_the_controls_the_taken_keys_trigger_are_blocked() {
        // An app that took only the arrows and Enter: the phone navigation
        // families are off, movement (W A S D), jump (Space) and interact (E)
        // stay live.
        let nav = blocked_controls(false, &[0x26, 0x28, 0x25, 0x27, 0x0D]);
        assert!(nav.contains(&0x911CB09E), "the phone navigation family is always off");
        assert!(!nav.contains(&0x4D8FB4C1) && !nav.contains(&0xFDA83190), "move stays live");
        assert!(!nav.contains(&0xD9D0E1C0), "jump (Space) stays live");
        assert!(!nav.contains(&0xB73BCA77), "interact (E) stays live");
        // A text field took the typing keys: what W A S D and Space trigger
        // is switched off, what they do not trigger stays live.
        let typed = blocked_controls(false, &[0x57, 0x41, 0x53, 0x44, 0x20, 0x45]);
        assert!(typed.contains(&0x4D8FB4C1) && typed.contains(&0xFDA83190), "move off");
        assert!(typed.contains(&0xD9D0E1C0), "jump off");
        assert!(typed.contains(&0xB73BCA77), "interact off");
        assert!(!typed.contains(&0xE30CD707), "reload (R) was not taken");
        // A module that reads held keys takes every keyboard key: every
        // keyboard-bound control is off.
        let all = blocked_controls(true, &[]);
        assert!(all.len() > 150, "every keyboard-bound control: {}", all.len());
        for hash in [0x4D8FB4C1, 0xFDA83190, 0xD9D0E1C0, 0x8FFC75D6, 0xCEFD9220, 0xE30CD707] {
            assert!(all.contains(&hash), "{hash:#x} expected off");
        }
        // Nothing is ever listed twice.
        let mut sorted = all.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted, all);
    }
}
