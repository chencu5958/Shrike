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
/// must say the same or Core refuses to load it. The core only writes log
/// lines: the app draws the screen and drives the clock.
pub const PERMISSIONS: u32 = SRK_PERM_LOG;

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
    pub fn new(host: SrkHostApiV1) -> Self {
        Self {
            host,
            core: Dispatch::new(),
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
        DispatchModule::new(host)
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
            .find(|u| u.get("name").and_then(Json::as_str) == Some("Patrol 12"))
            .unwrap();
        assert_eq!(patrol.get("eta").and_then(Json::as_f64), Some(13.0));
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
        assert!(units.iter().any(|u| u.get("name").and_then(Json::as_str) == Some("Patrol 13")));
        // The reply buffer is reused: a second call overwrites it in place
        // and stays valid until the next one.
        let a = reply(&mut m, "state", "[]");
        let b = reply(&mut m, "state", "[]");
        assert_eq!(a, b);
    }
}
