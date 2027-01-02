//! The Tuner behind `shrike.srk["tuner"]`: what the system is playing right
//! now and the transport controls, over the platform's media sessions
//! (Windows SMTC — any player: NetEase Cloud Music, Spotify, a browser), and
//! the game's own radio ([`radio`]) published up to the same surface.
//!
//! It only uses the public WinRT API and the game's own natives.
//!
//! The WinRT calls and the helper-exe client block, so they never run on the
//! script thread: a `shrike-tuner` worker thread ([`worker`]) owns the
//! platform (the cached session manager and the helper client), keeps a
//! snapshot of the current track, drains the system's media buttons and
//! carries out the commands it gets from a channel — `publish` included.
//! `now` and `sessions` only read the snapshot; `controls` only empties the
//! button buffer; every function returns at once.
//!
//! The natives must run on the script thread, so [`Tuner::tick`] polls the
//! game's radio there (throttled) and publishes it through the worker: while
//! the tuner app's screen is up, the game's radio shows up in the system's
//! media flyout as "Shrike Radio" — station, song, artist, timeline.

pub mod command;
pub mod radio;
pub mod worker;

use srk_abi::*;
use shrike_common::json::{self, Json};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;

use command::{Command, Update};
use radio::{Radio, State as RadioState};
use worker::Shared;

/// The id: the JS namespace is `shrike.srk["tuner"]`.
pub const ID: &str = "tuner";
/// The phone app whose screen owns the module's ticks. The Tuner polls the
/// system media on its own thread and the game's radio on the script tick
/// (while this app's screen is up); the app is the one that shows it.
pub const APP: &str = "tuner";
/// The functions exposed under `shrike.srk["tuner"]`.
pub const FUNCTIONS: [&str; 23] = [
    "now",
    "sessions",
    "play",
    "pause",
    "toggle",
    "next",
    "previous",
    "seek",
    "publish",
    "controls",
    "radio",
    "stations",
    "radio_next",
    "radio_previous",
    "radio_skip",
    "radio_seek",
    "radio_tune",
    "radio_off",
    "radio_on",
    "radio_register",
    "radio_unregister",
    "radio_tile",
    "radio_probe",
];
/// The permissions the module declares (`srk_abi::SRK_PERM_*`); `srk.json`
/// must say the same or Core refuses to load it. `native` for the game's
/// radio natives, `tick` for the script-thread radio poll that publishes it,
/// `ui` for adding a station to the game's radio list / wheel.
pub const PERMISSIONS: u32 = SRK_PERM_LOG | SRK_PERM_NATIVE | SRK_PERM_TICK | SRK_PERM_UI;

/// How often the tick (or a `radio` call from an app's own tick) polls the
/// game's radio (the natives are cheap but not free; the state changes at
/// most per track).
const RADIO_POLL_S: f64 = 0.2;
/// How often the worker re-publishes the radio timeline while nothing else
/// changed (the flyout's position needs a push to move).
const RADIO_TIMELINE_S: f64 = 1.0;

/// The Tuner: the reply buffer, the snapshot and the worker thread.
pub struct Tuner {
    host: SrkHostApiV1,
    /// The last reply handed to Core: NUL-terminated, valid until the next call.
    reply: Vec<u8>,
    shared: Arc<Shared>,
    /// The game's native surface (`srk_module_create2`), when Core gave one.
    game: Option<Radio>,
    /// The radio state the last script-thread poll saw.
    radio_state: Option<RadioState>,
    /// The radio state the worker last took a publish for.
    radio_published: Option<RadioState>,
    /// When the script thread last polled the radio / published it (the tick
    /// throttles by these, and so does a `radio` call an app drives from its
    /// own tick).
    radio_last_poll: Option<Instant>,
    radio_last_publish: Option<Instant>,
    /// When the script thread last logged the read-only radio probe.
    probe_last_log: Option<Instant>,
    /// The last probe line logged, so only context changes write to the log.
    probe_signature: Option<String>,
    /// Ticks Core drove while the app's screen was up.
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

/// The message for a refused / failed `radio_*` host call.
fn ui_error(what: &str, status: i32) -> &'static str {
    let _ = what;
    match status {
        SRK_UI_REFUSED => "the module did not declare the ui permission",
        SRK_UI_UNAVAILABLE => "the host has no game UI bridge",
        _ => "the game UI refused the call",
    }
}

impl Tuner {
    pub fn new(host: SrkHostApiV1, game: Option<Radio>) -> Self {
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
            game,
            radio_state: None,
            radio_published: None,
            radio_last_poll: None,
            radio_last_publish: None,
            probe_last_log: None,
            probe_signature: None,
            ticks: 0,
        };
        tuner.log(&format!(
            "tuner: created (host abi {}.{}, natives {}, worker {})",
            host.abi_major,
            host.abi_minor,
            if tuner.game.is_some() { "up" } else { "none" },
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
            "publish" => {
                let Some(obj) = list.first() else {
                    return error("publish: one object argument expected");
                };
                let s = |key: &str| obj.get(key).and_then(Json::as_str).unwrap_or("").to_string();
                let n = |key: &str| obj.get(key).and_then(Json::as_f64).unwrap_or(0.0) as i64;
                // Queued to the worker (it owns the blocking helper client):
                // this returns at once; a failure shows up as `error` in
                // `now` / `sessions`.
                let update = Update {
                    title: s("title"),
                    artist: s("artist"),
                    album: s("album"),
                    status: s("status"),
                    position_ms: n("position_ms"),
                    duration_ms: n("duration_ms"),
                    cover: s("cover"),
                    app: s("app"),
                };
                match self.shared.send(Command::Publish(Box::new(update))) {
                    Ok(()) => json::stringify(&object(vec![("ok", flag(true))])),
                    Err(_) => error("tuner: the worker thread is gone"),
                }
            }
            "controls" => {
                // The worker drains the helper's queue on its own thread;
                // this only empties the local buffer, so it never blocks.
                let buttons: Vec<Json> =
                    self.shared.take_buttons().into_iter().map(|b| text(&b)).collect();
                json::stringify(&object(vec![("ok", flag(true)), ("buttons", Json::Array(buttons))]))
            }
            // The game's radio. Every one of these runs on the script thread
            // (Core calls `call` there), which is what the natives need.
            "radio" => {
                if self.game.is_none() {
                    return error("radio: the module has no game native bridge");
                }
                let state = self.poll_radio();
                self.radio_state = Some(state.clone());
                self.radio_last_poll = Some(Instant::now());
                // A phone app (Shrike Music) drives this from its own tick
                // while its screen is up — that path publishes the radio to
                // the flyout exactly like the tick does.
                self.radio_consider(state.clone());
                radio::state_json(&state)
            }
            "stations" => match &self.game {
                Some(radio) => radio::stations_json(&radio.stations()),
                None => error("stations: the module has no game native bridge"),
            },
            "radio_probe" => match &self.game {
                Some(radio) => radio::probe_json(&radio.probe()),
                None => error("radio_probe: the module has no game native bridge"),
            },
            "radio_next" => self.radio_action(|radio| radio.next()),
            "radio_previous" => self.radio_action(|radio| radio.previous()),
            "radio_skip" => self.radio_action(|radio| radio.skip()),
            "radio_seek" => match list.first().and_then(Json::as_f64) {
                Some(seconds) if seconds >= 0.0 => {
                    self.radio_action(|radio| radio.seek(seconds as f32))
                }
                _ => error("radio_seek: the first argument must be seconds >= 0"),
            },
            "radio_tune" => match list.first().and_then(Json::as_f64) {
                Some(hash) if hash >= 0.0 && hash <= f64::from(u32::MAX) => {
                    let hash = hash as u32;
                    if radio::is_display_only(hash) {
                        return error("radio_tune: this station shares one FM slot and is display-only");
                    }
                    self.radio_action(|radio| radio.tune(hash))
                }
                _ => error("radio_tune: the first argument must be a station hash (u32)"),
            },
            "radio_off" => self.radio_action(|radio| radio.off()),
            // "开启电台" is also the FM force-on experiment: try the player
            // native with both BOOL meanings and log every answer + probe.
            "radio_on" => self.radio_force_on(),
            // The game's own radio station list / wheel (the host's game UI
            // table; needs the `ui` permission).
            "radio_register" => {
                let label = list.first().and_then(Json::as_str).unwrap_or("").trim().to_string();
                if label.is_empty() {
                    return error("radio_register: the first argument must be a station label");
                }
                let icon_key = list.get(1).and_then(Json::as_f64).unwrap_or(0.0) as u64;
                let Some(add) = self.host.radio_station_add else {
                    return error("radio_register: the host has no game UI bridge");
                };
                let mut id = 0u32;
                let status = add(
                    self.host.ctx,
                    label.as_ptr(),
                    label.len(),
                    icon_key,
                    &mut id,
                );
                if status != SRK_UI_OK || id == 0 {
                    return error(ui_error("radio_register", status));
                }
                self.log(&format!("tuner: radio station {label:?} -> id {id}"));
                json::stringify(&object(vec![
                    ("ok", flag(true)),
                    ("id", count(i64::from(id))),
                ]))
            }
            "radio_unregister" => {
                let Some(id) = list.first().and_then(Json::as_f64).map(|v| v as u32) else {
                    return error("radio_unregister: the first argument must be a station id");
                };
                let Some(remove) = self.host.radio_station_remove else {
                    return error("radio_unregister: the host has no game UI bridge");
                };
                let status = remove(self.host.ctx, id);
                json::stringify(&object(vec![
                    ("ok", flag(true)),
                    ("removed", flag(status == SRK_UI_OK)),
                ]))
            }
            "radio_tile" => {
                let Some(id) = list.first().and_then(Json::as_f64).map(|v| v as u32) else {
                    return error("radio_tile: the first argument must be a station id");
                };
                let icon_key = list.get(1).and_then(Json::as_f64).unwrap_or(0.0) as u64;
                let Some(tile) = self.host.radio_tile_set else {
                    return error("radio_tile: the host has no game UI bridge");
                };
                let status = tile(self.host.ctx, id, icon_key);
                json::stringify(&object(vec![
                    ("ok", flag(true)),
                    ("set", flag(status == SRK_UI_OK)),
                ]))
            }
            other => error(&format!("tuner: unknown function {other:?}")),
        }
    }

    /// One radio action on the game, answered plainly.
    fn radio_action(&mut self, action: impl FnOnce(&Radio) -> bool) -> String {
        let Some(radio) = self.game.as_ref() else {
            return error("radio: the module has no game native bridge");
        };
        let taken = action(radio);
        // Always re-read: a refused action still needs the UI to show the
        // game's actual state instead of the reading from before the press.
        let state = self.poll_radio();
        self.radio_state = Some(state.clone());
        self.radio_last_poll = Some(Instant::now());
        self.radio_consider(state);
        json::stringify(&object(vec![
            ("ok", flag(true)),
            ("taken", flag(taken)),
        ]))
    }

    /// The FM force-on experiment on the script thread: log the native answers
    /// and the before/after probes, then refresh and publish the radio state.
    fn radio_force_on(&mut self) -> String {
        let Some(radio) = self.game.as_ref() else {
            return error("radio: the module has no game native bridge");
        };
        let result = radio.force_on();
        self.log(&radio::force_on_log_line(&result));
        let state = self.poll_radio();
        self.radio_state = Some(state.clone());
        self.radio_last_poll = Some(Instant::now());
        self.radio_consider(state);
        json::stringify(&object(vec![
            ("ok", flag(true)),
            ("taken", flag(result.taken())),
        ]))
    }

    /// The script-thread radio reading with the retune debounce applied:
    /// while the game reports `IS_RADIO_RETUNING` the last settled state is
    /// kept (a station change would otherwise flash a half-tuned station /
    /// empty song to the flyout and to apps).
    fn poll_radio(&mut self) -> RadioState {
        let raw = match &self.game {
            Some(radio) => radio.state(),
            None => return RadioState::default(),
        };
        if raw.retuning
            && let Some(prev) = &self.radio_state
        {
            return prev.clone();
        }
        raw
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

    /// Core's tick for the app that owns the module (the script thread). The
    /// system snapshot is kept fresh by the worker; this polls the game's
    /// radio — throttled — and publishes it through the worker: on a track
    /// or station change at once, otherwise at most once a second so the
    /// flyout's timeline moves. (While another app's screen is up this does
    /// not run; the app then drives the same path through `radio` calls.)
    pub fn tick(&mut self, dt: f64) {
        let _ = dt;
        self.ticks += 1;
        let due = self
            .radio_last_poll
            .is_none_or(|t| t.elapsed().as_secs_f64() >= RADIO_POLL_S);
        if !due {
            return;
        }
        self.radio_poll_tick();
    }

    /// One script-thread radio poll plus the publish decision behind it.
    fn radio_poll_tick(&mut self) {
        if self.game.is_none() {
            return;
        }
        let state = self.poll_radio();
        self.radio_state = Some(state.clone());
        self.radio_last_poll = Some(Instant::now());
        self.radio_consider(state);

        // Read-only probe: log only when the context/answers change so a
        // session in the car, on foot without a headset and on foot with one
        // leaves three distinct lines in vise.log.
        let probe_due = self
            .probe_last_log
            .is_none_or(|t| t.elapsed().as_secs_f64() >= 0.5);
        if probe_due
            && let Some(radio) = &self.game
        {
            self.probe_last_log = Some(Instant::now());
            let line = radio::probe_log_line(&radio.probe());
            if self.probe_signature.as_deref() != Some(line.as_str()) {
                self.probe_signature = Some(line.clone());
                self.log(&line);
            }
        }
    }

    /// The publish decision shared by the tick and the `radio` call path: a
    /// track or station change publishes at once, otherwise the timeline is
    /// re-pushed at most once a second; off and already published as off
    /// says nothing.
    fn radio_consider(&mut self, state: RadioState) {
        let published_off = self.radio_published.as_ref().is_some_and(|last| !last.on);
        let changed = self
            .radio_published
            .as_ref()
            .is_none_or(|last| state.track_changed(last));
        let timeline = self
            .radio_last_publish
            .is_none_or(|t| t.elapsed().as_secs_f64() >= RADIO_TIMELINE_S);
        if (!state.on && published_off) || (!changed && !timeline) {
            return;
        }
        if self.shared.send(Command::Publish(Box::new(state.update()))).is_ok() {
            self.radio_published = Some(state);
            self.radio_last_publish = Some(Instant::now());
        }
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
