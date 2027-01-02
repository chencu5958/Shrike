//! The Tuner behind `shrike.srk["tuner"]`: what the system is playing right
//! now and the transport controls, over the platform's media sessions
//! (Windows SMTC — any player: NetEase Cloud Music, Spotify, a browser).
//!
//! It only uses the public WinRT API.
//!
//! The WinRT calls block, so they never run on the script thread: a
//! `shrike-tuner` worker thread ([`worker`]) owns the session manager, keeps a
//! snapshot of the current track and carries out the commands it gets from a
//! channel. `now` and `sessions` only read the snapshot; every command returns
//! at once.

pub mod command;
pub mod worker;

use srk_abi::*;
use shrike_common::json::{self, Json};
use std::collections::BTreeMap;
use std::sync::Arc;

use command::Command;
use worker::Shared;

/// The id: the JS namespace is `shrike.srk["tuner"]`.
pub const ID: &str = "tuner";
/// The phone app whose screen owns the module's ticks. The Tuner polls on its
/// own thread, so it asks for no tick permission; the app is the one that
/// shows it.
pub const APP: &str = "tuner";
/// The functions exposed under `shrike.srk["tuner"]`.
pub const FUNCTIONS: [&str; 8] =
    ["now", "sessions", "play", "pause", "toggle", "next", "previous", "seek"];
/// The permissions the module declares (`srk_abi::SRK_PERM_*`); `srk.json`
/// must say the same or Core refuses to load it.
pub const PERMISSIONS: u32 = SRK_PERM_LOG;

/// The Tuner: the reply buffer, the snapshot and the worker thread.
pub struct Tuner {
    host: SrkHostApiV1,
    /// The last reply handed to Core: NUL-terminated, valid until the next call.
    reply: Vec<u8>,
    shared: Arc<Shared>,
    /// Ticks Core drove while the app's screen was up (not used: the worker
    /// keeps the snapshot fresh).
    ticks: u64,
}

fn object(pairs: Vec<(&str, Json)>) -> Json {
    let mut map = BTreeMap::new();
    for (key, value) in pairs {
        map.insert(key.to_string(), value);
    }
    Json::Object(map)
}

fn text(value: &str) -> Json {
    Json::Str(value.to_string())
}

fn flag(value: bool) -> Json {
    Json::Bool(value)
}

fn count(value: i64) -> Json {
    Json::Number(value as f64)
}

/// The JSON shape of one track, shared by `now` and `sessions`.
fn track_json(track: &crate::platform::track::Track) -> Vec<(&'static str, Json)> {
    vec![
        ("playing", flag(track.status == "playing")),
        ("status", text(&track.status)),
        ("title", text(&track.title)),
        ("artist", text(&track.artist)),
        ("album", text(&track.album)),
        ("source", text(&track.source)),
        ("position_ms", count(track.position_ms)),
        ("duration_ms", count(track.duration_ms)),
        ("can_play", flag(track.can_play)),
        ("can_pause", flag(track.can_pause)),
        ("can_next", flag(track.can_next)),
        ("can_previous", flag(track.can_previous)),
        ("can_seek", flag(track.can_seek)),
        ("cover", text(&track.cover)),
    ]
}

/// A reply that names what went wrong instead of failing silently.
fn error(message: &str) -> String {
    json::stringify(&object(vec![
        ("ok", flag(false)),
        ("error", text(message)),
    ]))
}

impl Tuner {
    pub fn new(host: SrkHostApiV1) -> Self {
        let (tx, rx) = Shared::channel();
        let shared = Arc::new(Shared::new(tx));
        let worker_shared = shared.clone();
        let spawned = std::thread::Builder::new()
            .name("shrike-tuner".to_string())
            .spawn(move || worker::run(worker_shared, rx));
        let tuner = Self {
            host,
            reply: Vec::new(),
            shared,
            ticks: 0,
        };
        tuner.log(&format!(
            "tuner: created (host abi {}.{}, worker {})",
            host.abi_major,
            host.abi_minor,
            if spawned.is_ok() { "up" } else { "not started" }
        ));
        tuner
    }

    fn log(&self, message: &str) {
        if let Some(log) = self.host.log {
            log(self.host.ctx, message.as_ptr(), message.len());
        }
    }

    /// `func(args)`: the reply is a JSON value (or "" for none). The pointer
    /// stays valid until the next call.
    pub fn call(&mut self, func: &str, args: &str) -> *const u8 {
        let out = self.dispatch(func, args);
        self.reply.clear();
        self.reply.extend_from_slice(out.as_bytes());
        self.reply.push(0);
        self.reply.as_ptr()
    }

    fn dispatch(&mut self, func: &str, args: &str) -> String {
        let list = match json::parse(args) {
            Ok(Json::Array(list)) => list,
            _ => Vec::new(),
        };
        match func {
            "now" => self.now_json(),
            "sessions" => self.sessions_json(),
            "play" => self.command(Command::Play),
            "pause" => self.command(Command::Pause),
            "toggle" => self.command(Command::Toggle),
            "next" => self.command(Command::Next),
            "previous" => self.command(Command::Previous),
            "seek" => match list.first().and_then(Json::as_f64) {
                Some(ms) if ms >= 0.0 => self.command(Command::Seek(ms as i64)),
                _ => error("seek: the first argument must be milliseconds >= 0"),
            },
            other => error(&format!("tuner: unknown function {other:?}")),
        }
    }

    fn now_json(&self) -> String {
        let reply = self.shared.with_snapshot(|snapshot| {
            let mut pairs = vec![("ok", flag(true))];
            pairs.extend(track_json(&snapshot.current));
            pairs.push(("error", text(&snapshot.error)));
            json::stringify(&object(pairs))
        });
        reply.unwrap_or_else(|| error("tuner: the snapshot is locked"))
    }

    fn sessions_json(&self) -> String {
        let reply = self.shared.with_snapshot(|snapshot| {
            let list: Vec<Json> = snapshot
                .sessions
                .iter()
                .map(|track| object(track_json(track)))
                .collect();
            json::stringify(&object(vec![
                ("ok", flag(true)),
                ("sessions", Json::Array(list)),
                ("error", text(&snapshot.error)),
            ]))
        });
        reply.unwrap_or_else(|| error("tuner: the snapshot is locked"))
    }

    fn command(&self, command: Command) -> String {
        match self.shared.send(command) {
            Ok(()) => json::stringify(&object(vec![("ok", flag(true))])),
            Err(_) => error("tuner: the worker thread is gone"),
        }
    }

    /// Core's tick for the app that owns the module. The snapshot is kept
    /// fresh by the worker, so there is nothing to do here.
    pub fn tick(&mut self, _dt: f64) {
        self.ticks += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_default_track_is_json() {
        let track = crate::platform::track::Track::default();
        let text = json::stringify(&object(track_json(&track)));
        assert!(text.contains(r#""playing":false"#));
        assert!(text.contains(r#""status":"""#));
        assert!(text.contains(r#""position_ms":0"#));
        assert!(error("x").contains(r#""ok":false"#));
    }
}
