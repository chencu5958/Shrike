//! The SRK module Core sees (`shrike.srk["shrike-911"]`): the dispatch core
//! behind eight functions.
//!
//! - `state()` — the whole state as JSON `{ clock, call, scenes, settings }`.
//! - `dial()` — start a 911 call (idle -> menu).
//! - `choose(service)` — route the call to `police`, `fire` or `ems` and send
//!   its unit (menu -> sent).
//! - `hangup()` — end the call (any state -> idle).
//! - `dispatch(target)` — send a patrol unit to `self` or `wp`.
//! - `set(key, on)` — set one of the switches.
//! - `reset()` — put every switch back to its default.
//! - `advance(seconds)` — let time pass (ETAs, fleeing suspects).
//! - `report(kind, target)` — an incident on `self` or `wp`: `shots`,
//!   `fire`, `injury`, `bystander`, `assault`, `crash`, `water`, `blocked`,
//!   `cleared`; the settings decide what the core sends.
//!
//! Every mutating function answers with the state after the change, so the
//! app can render the reply directly; `state()` is the same without a change.
//!
//! The core has no clock: the app calls `advance` from its own tick, which
//! keeps running while its screen is not up (Core only ticks a module while
//! its app screen is the active one, and a response does not stop because
//! the phone was put away).

use srk_abi::*;

use crate::core::{Dispatch, Incident};
use crate::link::Bridge;
use shrike_common::json::{self, Json};

/// The id: the JS namespace is `shrike.srk["shrike-911"]`.
pub const ID: &str = "shrike-911";
/// The phone app whose screen owns the module (`shrike.phone.app("shrike-911", ..)`).
pub const APP: &str = "shrike-911";
/// The functions exposed under `shrike.srk["shrike-911"]`.
pub const FUNCTIONS: [&str; 9] = [
    "state", "dial", "choose", "hangup", "dispatch", "set", "reset", "advance", "report",
];
/// The permissions the module declares (`srk_abi::SRK_PERM_*`); `srk.json`
/// must say the same or Core refuses to load it. The core writes log lines
/// and, when the host has a native bridge, drives the game itself through
/// the game's natives (`native`); the app draws the screen and drives the
/// clock.
pub const PERMISSIONS: u32 = SRK_PERM_LOG | SRK_PERM_NATIVE;

/// The 911 dispatch module.
pub struct DispatchModule {
    /// Core's services (the host table); every call is gated by Core.
    host: SrkHostApiV1,
    core: Dispatch,
    /// The last reply handed to Core: NUL-terminated, valid until the next call.
    reply: Vec<u8>,
}

/// A call's arguments: Core passes a JSON array (`["police"]`, `["k9", false]`).
/// Anything that is not an array reads as no arguments.
fn parse_array(args: &str) -> Vec<Json> {
    match json::parse(args) {
        Ok(Json::Array(items)) => items,
        _ => Vec::new(),
    }
}

impl DispatchModule {
    /// `game` is the host's game table (`srk_game_api_v1`), or null when
    /// there is none: the core then runs as a pure model (ETA timers).
    pub fn new(host: SrkHostApiV1, game: *const SrkGameApiV1) -> Self {
        let mut core = Dispatch::new();
        if let Some(bridge) = Bridge::new(game, &host) {
            core.set_host(Some(Box::new(bridge)));
        }
        Self {
            host,
            core,
            reply: Vec::new(),
        }
    }

    pub fn core(&self) -> &Dispatch {
        &self.core
    }

    fn log(&self, msg: &str) {
        if let Some(log) = self.host.log {
            log(self.host.ctx, msg.as_ptr(), msg.len());
        }
    }

    /// One JavaScript call. The reply stays valid until the next call.
    pub fn call(&mut self, func: &str, args: &str) -> *const u8 {
        let out = self.dispatch(func, args);
        self.reply.clear();
        self.reply.extend_from_slice(out.as_bytes());
        self.reply.push(0);
        self.reply.as_ptr()
    }

    fn state(&self) -> String {
        json::stringify(&self.core.to_json())
    }

    fn dispatch(&mut self, func: &str, args: &str) -> String {
        let args = parse_array(args);
        let text = |i: usize| args.get(i).and_then(Json::as_str).unwrap_or("").to_string();
        match func {
            "state" => {}
            "dial" => {
                if self.core.dial() {
                    self.log("dial 911");
                }
            }
            "choose" => {
                let service = text(0);
                if self.core.choose(&service) {
                    let unit = self.core.call().unit.map(|id| format!("u{id}")).unwrap_or_default();
                    self.log(&format!("call sent to {service} ({unit})"));
                }
            }
            "hangup" => {
                if self.core.hangup() {
                    self.log("call ended");
                }
            }
            "dispatch" => {
                let target = text(0);
                if let Some(name) = self.core.dispatch(&target) {
                    self.log(&format!("dispatch {name} -> {target}"));
                }
            }
            "set" => {
                let key = text(0);
                let Some(on) = args.get(1).and_then(|v| match v {
                    Json::Bool(on) => Some(*on),
                    _ => None,
                }) else {
                    return self.state();
                };
                if self.core.set(&key, on) {
                    self.log(&format!("setting {key} = {on}"));
                }
            }
            "reset" => {
                if self.core.reset() {
                    self.log("settings reset to defaults");
                }
            }
            "advance" => {
                let dt = args.first().and_then(Json::as_f64).unwrap_or(0.0);
                self.core.advance(dt);
            }
            "report" => {
                let target = text(1);
                if let Some(kind) = Incident::parse(&text(0)) {
                    if self.core.report(kind, &target) {
                        self.log(&format!("report {} -> {}", text(0), target));
                    }
                }
            }
            _ => return String::new(),
        }
        self.state()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A host table with no services (every slot null): the core needs none.
    fn module() -> DispatchModule {
        let mut host: SrkHostApiV1 = unsafe { std::mem::zeroed() };
        host.size = std::mem::size_of::<SrkHostApiV1>() as u32;
        host.abi_major = SRK_ABI_MAJOR;
        host.abi_minor = SRK_ABI_MINOR;
        DispatchModule::new(host, std::ptr::null())
    }

    fn reply(m: &mut DispatchModule, func: &str, args: &str) -> String {
        let ptr = m.call(func, args);
        assert!(!ptr.is_null());
        unsafe { std::ffi::CStr::from_ptr(ptr as *const std::ffi::c_char) }
            .to_string_lossy()
            .into_owned()
    }

    fn field<'a>(v: &'a Json, path: &[&str]) -> Option<&'a Json> {
        path.iter().try_fold(v, |acc, key| acc.get(key))
    }

    #[test]
    fn the_functions_are_the_declared_ones() {
        // The manifest lists the same names in the same order.
        let manifest = include_str!("../srk.json");
        for f in FUNCTIONS {
            assert!(manifest.contains(&format!("\"{f}\"")), "srk.json misses {f}");
        }
        assert!(manifest.contains(&format!("\"dll\": \"srk_{}.dll\"", ID.replace('-', "_"))));
        assert!(manifest.contains(&format!("\"app\": \"{APP}\"")));
        assert!(manifest.contains(&format!("\"id\": \"{ID}\"")));
    }

    #[test]
    fn a_call_through_the_json_api_returns_the_new_state() {
        let mut m = module();
        let v = json::parse(&reply(&mut m, "state", "[]")).unwrap();
        assert_eq!(field(&v, &["call", "state"]).and_then(Json::as_str), Some("idle"));

        let v = json::parse(&reply(&mut m, "dial", "[]")).unwrap();
        assert_eq!(field(&v, &["call", "state"]).and_then(Json::as_str), Some("menu"));

        let v = json::parse(&reply(&mut m, "choose", "[\"ems\"]")).unwrap();
        assert_eq!(field(&v, &["call", "state"]).and_then(Json::as_str), Some("sent"));
        assert_eq!(field(&v, &["call", "service"]).and_then(Json::as_str), Some("ems"));
        let unit = field(&v, &["call", "unit"]).and_then(Json::as_str).unwrap().to_string();
        let scenes = match v.get("scenes") {
            Some(Json::Array(items)) => items,
            _ => panic!("scenes"),
        };
        let units = match scenes[0].get("units") {
            Some(Json::Array(items)) => items,
            _ => panic!("units"),
        };
        let sent = units
            .iter()
            .find(|u| u.get("id").and_then(Json::as_str) == Some(unit.as_str()))
            .expect("the sent unit is on the caller's scene");
        assert_eq!(sent.get("name").and_then(Json::as_str), Some("EMS 5"));
        assert_eq!(sent.get("status").and_then(Json::as_str), Some("enroute"));
        assert_eq!(sent.get("eta").and_then(Json::as_f64), Some(21.0));

        let v = json::parse(&reply(&mut m, "hangup", "[]")).unwrap();
        assert_eq!(field(&v, &["call", "state"]).and_then(Json::as_str), Some("idle"));
    }

    #[test]
    fn advance_returns_the_counted_down_state() {
        let mut m = module();
        let _ = reply(&mut m, "dispatch", "[\"self\"]");
        let v = json::parse(&reply(&mut m, "advance", "[1]")).unwrap();
        let scenes = match v.get("scenes") {
            Some(Json::Array(items)) => items,
            _ => panic!("scenes"),
        };
        let units = match scenes[0].get("units") {
            Some(Json::Array(items)) => items,
            _ => panic!("units"),
        };
        let patrol = units
            .iter()
            .find(|u| u.get("name").and_then(Json::as_str) == Some("Patrol 1"))
            .unwrap();
        assert_eq!(patrol.get("eta").and_then(Json::as_f64), Some(15.0));
        // Garbage arguments are not a crash: the state comes back unchanged.
        let before = m.core().clock();
        let v = json::parse(&reply(&mut m, "advance", "[\"soon\"]")).unwrap();
        assert_eq!(v.get("clock").and_then(Json::as_f64), Some(before));
        let v = json::parse(&reply(&mut m, "set", "[\"k9\"]")).unwrap();
        assert_eq!(field(&v, &["settings", "k9"]).and_then(|b| match b {
            Json::Bool(b) => Some(*b),
            _ => None,
        }), Some(true));
        let v = json::parse(&reply(&mut m, "set", "[\"k9\", false]")).unwrap();
        assert_eq!(field(&v, &["settings", "k9"]).and_then(|b| match b {
            Json::Bool(b) => Some(*b),
            _ => None,
        }), Some(false));
        assert_eq!(reply(&mut m, "nope", "[]"), "");
    }

    #[test]
    fn dispatch_names_the_unit_and_the_reply_is_stable() {
        let mut m = module();
        let v = json::parse(&reply(&mut m, "dispatch", "[\"wp\"]")).unwrap();
        let scenes = match v.get("scenes") {
            Some(Json::Array(items)) => items,
            _ => panic!("scenes"),
        };
        let units = match scenes[1].get("units") {
            Some(Json::Array(items)) => items,
            _ => panic!("units"),
        };
        assert!(units.iter().any(|u| u.get("name").and_then(Json::as_str) == Some("Patrol 1")));
        // The reply buffer is reused: a second call overwrites it in place
        // and stays valid until the next one.
        let a = reply(&mut m, "state", "[]");
        let b = reply(&mut m, "state", "[]");
        assert_eq!(a, b);
    }

    #[test]
    fn the_game_table_is_used_for_spawns() {
        use std::sync::atomic::{AtomicU32, Ordering};
        static CALLS: AtomicU32 = AtomicU32::new(0);
        extern "C" fn native(
            _ctx: *mut std::ffi::c_void,
            _hash: u64,
            _args: *const u64,
            _argc: u32,
            _returns: *mut u64,
        ) -> i32 {
            CALLS.fetch_add(1, Ordering::Relaxed);
            SRK_NATIVE_UNAVAILABLE
        }
        let mut host: SrkHostApiV1 = unsafe { std::mem::zeroed() };
        host.size = std::mem::size_of::<SrkHostApiV1>() as u32;
        host.abi_major = SRK_ABI_MAJOR;
        host.abi_minor = SRK_ABI_MINOR;
        let game = SrkGameApiV1 {
            size: std::mem::size_of::<SrkGameApiV1>() as u32,
            abi_major: SRK_ABI_MAJOR,
            abi_minor: SRK_ABI_MINOR,
            ctx: std::ptr::null_mut(),
            native: Some(native),
            native_hash: None,
        };
        let mut m = DispatchModule::new(host, &game as *const SrkGameApiV1);
        let v = json::parse(&reply(&mut m, "dispatch", "[\"wp\"]")).unwrap();
        // The core asked the game, through the table, where the waypoint is.
        assert!(CALLS.load(Ordering::Relaxed) >= 1, "the game table was used");
        let scenes = match v.get("scenes") {
            Some(Json::Array(items)) => items,
            _ => panic!("scenes"),
        };
        let units = match scenes[1].get("units") {
            Some(Json::Array(items)) => items,
            _ => panic!("units"),
        };
        // The fake game answered UNAVAILABLE to everything, so the waypoint
        // lookup failed and no unit was sent: nothing fake is shown.
        assert!(units.is_empty(), "{units:?}");

        // The exported create2 hands the same table to the module.
        let api = crate::srk_module_create2(&host, &game as *const SrkGameApiV1);
        assert!(!api.is_null());
        let api_ref = unsafe { &*api };
        assert_eq!(api_ref.size, std::mem::size_of::<SrkModuleV1>() as u32);
        if let Some(destroy) = api_ref.destroy {
            destroy(api_ref.instance);
        }
    }

    #[test]
    fn a_game_table_that_ends_before_native_hash_still_serves_the_module() {
        // A host built against the ABI before `native_hash` was appended
        // reports the shorter size.
        let zeroed: SrkGameApiV1 = unsafe { std::mem::zeroed() };
        let base = (std::mem::offset_of!(SrkGameApiV1, native_hash)
            + std::mem::size_of_val(&zeroed.native_hash)) as u32
            - std::mem::size_of_val(&zeroed.native_hash) as u32;
        let table = SrkGameApiV1 {
            size: base,
            abi_major: SRK_ABI_MAJOR,
            abi_minor: 0,
            ctx: std::ptr::null_mut(),
            native: None,
            native_hash: None,
        };
        let mut host: SrkHostApiV1 = unsafe { std::mem::zeroed() };
        host.size = std::mem::size_of::<SrkHostApiV1>() as u32;
        host.abi_major = SRK_ABI_MAJOR;
        host.abi_minor = SRK_ABI_MINOR;
        assert!(crate::link::Bridge::new(&table as *const SrkGameApiV1, &host).is_some());

        // A table shorter than that, or of another ABI, is refused.
        let short = SrkGameApiV1 { size: 24, ..table };
        assert!(crate::link::Bridge::new(&short as *const SrkGameApiV1, &host).is_none());
        let other = SrkGameApiV1 { abi_major: 2, ..table };
        assert!(crate::link::Bridge::new(&other as *const SrkGameApiV1, &host).is_none());
        assert!(crate::link::Bridge::new(std::ptr::null(), &host).is_none());
    }
}
